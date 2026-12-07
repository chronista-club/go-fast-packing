import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import type { SessionView, SourceRefView } from "../estimate";
import { confirmationId, type ConfirmationState } from "../confirmations";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import { sameCalculation } from "../calculation";
import { costForm, costModel, rowPrice, type CostForm, type CostRowForm, type CostRequest, type Correction, type PreviewState, type PriceBasis } from "../costing";
import { InputSnapshot } from "./QuantityCalculation";
interface Props {projectId:string;sessionId:string|null;session:SessionView|null;state?:ConfirmationState|null;historical:boolean;visible:boolean;onReload:()=>void;onOpen:(ref:SourceRefView,filename:string,revision:number)=>void}
interface Attempt {project_id:string;session_id:string;request_id:string;request:CostRequest}
interface PreviewAttempt {project_id:string;session_id:string;request_id:string;correction:Correction|null;target:ConfirmationState["target"];version:ConfirmationState["current"]}
interface Local {form:CostForm|null;id:string|null;correction:CostRowForm|null;attempt:Attempt|null;previewAttempt:PreviewAttempt|null;preview:PreviewState|null;busy:boolean;error:string;message:string;readAtSend:ConfirmationState|null}
const fresh=():Local=>({form:null,id:null,correction:null,attempt:null,previewAttempt:null,preview:null,busy:false,error:"",message:"",readAtSend:null});
function PriceEditor(props:{row:CostRowForm;prefix:string;change:(patch:Partial<CostRowForm>)=>void;rate?:boolean}) {
 const basis=(patch:Partial<PriceBasis>)=>props.change({basis:{...props.row.basis,...patch}});
 return <div class="calculation-dimensions">
  <Show when={!props.rate}><label>単価（円）<input aria-label={`${props.prefix}の単価`} inputmode="numeric" value={props.row.unit_price} onInput={e=>props.change({unit_price:e.currentTarget.value})}/></label><label>基本料（円・空欄はなし）<input aria-label={`${props.prefix}の基本料`} inputmode="numeric" value={props.row.base_price} onInput={e=>props.change({base_price:e.currentTarget.value})}/></label></Show>
  <label>含む範囲<textarea aria-label={`${props.prefix}の包含範囲`} value={props.row.scope} onInput={e=>props.change({scope:e.currentTarget.value})}/></label>
  <label>根拠の種類<select aria-label={`${props.prefix}の根拠種類`} value={props.row.basis.kind} onChange={e=>basis({kind:e.currentTarget.value as PriceBasis["kind"]})}><option value="manual">手動記録</option><option value="supplier">業者回答</option><option value="historical">過去単価</option><option value="default">標準単価</option></select></label>
  <label>根拠・資料名<input aria-label={`${props.prefix}の単価根拠`} value={props.row.basis.source} onInput={e=>basis({source:e.currentTarget.value})}/></label>
  <label>根拠の版・回答番号<input aria-label={`${props.prefix}の根拠版`} value={props.row.basis.version} onInput={e=>basis({version:e.currentTarget.value})}/></label>
  <label>価格の確度<select aria-label={`${props.prefix}の価格確度`} value={props.row.basis.confidence} onChange={e=>basis({confidence:e.currentTarget.value as PriceBasis["confidence"]})}><option value="assumed">推定</option><option value="placeholder">仮置き</option><option value="confirmed">確定という入力記録</option></select></label>
  <label>地域<input aria-label={`${props.prefix}の地域`} value={props.row.basis.region} onInput={e=>basis({region:e.currentTarget.value})}/></label>
 </div>;
}
export default function Costing(props:Props) {
 const [drafts,setDrafts]=createSignal<Record<string,Local>>({});const timers=new Map<string,ReturnType<typeof setTimeout>>();
 const key=()=>JSON.stringify([props.projectId,props.sessionId]);const local=()=>drafts()[key()]??fresh();
 const change=(patch:Partial<Local>,target=key())=>setDrafts(all=>({...all,[target]:{...(all[target]??fresh()),...patch}}));
 const saved=()=>props.session?.costing;const review=()=>props.session?.costing_review;
 const form=()=>local().form??costForm(props.session?.items??[],saved()?.draft.content);
 const model=()=>costModel(form());const dirty=()=>!sameCalculation(model(),saved()?.draft.content);
 const editable=()=>!props.historical&&!!props.sessionId&&props.session?.id===props.sessionId&&props.state?.target.session_id===props.sessionId&&props.state?.current.revision===props.session?.revision;
 const locked=()=>local().busy||!!local().attempt;
 const edit=(f:CostForm)=>change({form:f,preview:null,previewAttempt:null,message:""});
 const editRow=(index:number,patch:Partial<CostRowForm>)=>edit({...form(),rows:form().rows.map((r,i)=>i===index?{...r,...patch}:r)});
 const preview=()=>editable()&&!dirty()&&local().preview&&sameCalculation(local().preview!.current,props.state?.current)?local().preview:null;
 createEffect(
  () => ({ target: key(), current: props.state?.current, l: drafts()[key()] }),
  ({ target, current, l }) => {
   if(l?.preview&&!sameCalculation(l.preview.current,current)||l?.previewAttempt&&!sameCalculation(l.previewAttempt.version,current)){
    clearTimeout(timers.get(target));change({preview:null,previewAttempt:null,busy:!!l?.attempt},target);
   }
  },
 );
 const arm=(target:string,id:string)=>{clearTimeout(timers.get(target));timers.set(target,setTimeout(()=>{const l=drafts()[target];if(l?.attempt?.request_id===id||l?.previewAttempt?.request_id===id)change({busy:false,error:l.attempt?"保存結果が不明です。同じ操作を照合してください。":"差分の取得が完了していません。再度確認してください。",previewAttempt:null},target);},30000));};
 const send=(attempt:Attempt,target=key())=>{
  if(!window.ipc||!editable())return;change({attempt,busy:true,error:"",message:"",preview:null,previewAttempt:null,readAtSend:props.state??null},target);arm(target,attempt.request_id);
  window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"costing_update",...attempt}}));
 };
 const save=()=>{
  if(!editable()||locked()||!model()||!props.state)return;
  const id=saved()?.id??local().id??confirmationId();change({id});
  send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{target:{...props.state.target},expected:{...props.state.current},operation_id:confirmationId(),intent:{kind:"costing.save",reason:"数量と費用の関係・根拠を保存",data:{id,content:model()}}}});
 };
 const askPreview=(correction:Correction|null=null)=>{
  if(!window.ipc||!editable()||locked()||dirty()||!props.state)return;
  const a:PreviewAttempt={project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),correction,target:{...props.state.target},version:{...props.state.current}};
  change({previewAttempt:a,preview:null,busy:true,error:"",message:""});arm(key(),a.request_id);
  window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"costing_preview",project_id:a.project_id,session_id:a.session_id,request_id:a.request_id,correction}}));
 };
 const adopt=()=>{
  const state=preview();if(!state||locked())return;const p=state.preview;
  send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{target:state.target,expected:state.current,operation_id:confirmationId(),intent:{kind:p.correction?"costing.reprice":"costing.adopt",reason:p.correction?"価格訂正と関連経費の差分を確認":"数量と関連費用の採用差分を確認",data:{draft_revision:p.draft_revision,result_id:p.result_id,result_revision:p.result_revision,preview_digest:p.digest,correction:p.correction}}}});
 };
 const receivePreview=(event:Event)=>{
  const reply=(event as CustomEvent).detail;if(!reply)return;
  const entry=Object.entries(drafts()).find(([,l])=>l.previewAttempt&&l.previewAttempt.request_id===reply.request_id&&l.previewAttempt.project_id===reply.project_id&&l.previewAttempt.session_id===reply.session_id);
  if(!entry)return;const [target,l]=entry;clearTimeout(timers.get(target));
  const a=l.previewAttempt!,state=reply.state as PreviewState|undefined;
  if(reply.error){change({busy:false,previewAttempt:null,error:String(reply.error)},target);return;}
  if(!state||!sameCalculation(state.target,a.target)||!sameCalculation(state.current,a.version)||!sameCalculation(state.preview.correction,a.correction)){
   change({busy:false,previewAttempt:null,error:"差分の対象・保存版が変わりました。読み直してください。"},target);return;
  }
  change({busy:false,previewAttempt:null,preview:state,error:""},target);
 };
 const receiveSave=(event:Event)=>{
  const reply=(event as CustomEvent).detail;if(!reply)return;
  const entry=Object.entries(drafts()).find(([,l])=>l.attempt&&l.attempt.request_id===reply.request_id&&l.attempt.project_id===reply.project_id&&l.attempt.session_id===reply.session_id&&l.attempt.request.operation_id===reply.operation_id);
  if(!entry)return;const [target,l]=entry,a=l.attempt!;clearTimeout(timers.get(target));
  if(reply.error){change({busy:false,error:String(reply.error)},target);return;}
  if(!reply.receipt||!sameCalculation(reply.receipt.target,a.request.target)){change({busy:false,error:"保存結果の対象が一致しません。同じ操作を照合してください。"},target);return;}
  change({busy:false,attempt:null,form:null,correction:null,error:"",message:"保存しました。数量確度・保留条件は維持しています。"},target);
  if(props.projectId===a.project_id&&props.sessionId===a.session_id&&!props.historical)props.onReload();
 };
 window.addEventListener("gfp:costing-preview",receivePreview);window.addEventListener("gfp:costing-saved",receiveSave);
 onCleanup(()=>{window.removeEventListener("gfp:costing-preview",receivePreview);window.removeEventListener("gfp:costing-saved",receiveSave);for(const timer of timers.values())clearTimeout(timer);});
 const name=(id:string)=>props.session?.items.find(i=>i.id===id)?.name||id;
 return <section class="estimate-workspace-card estimate-calculation" aria-label="数量と関連費用の採用" hidden={!props.visible||!props.session}>
  <h3>数量と関連費用の採用</h3><p>材料・打設の数量と、固定費・率経費をまとめて確認します。採用しても数量確度・未回答・保留条件は変わりません。</p>
  <p><strong>{review()?.needs_review?"要見直し（前回採用の金額を保持）":saved()?.adopted?"採用済み":saved()?"モデル保存済み・未採用":"未記録・見積未反映"}</strong></p>
  <Show when={saved()}><p>費用モデルの保存後は、従来の明細編集による数量・単価の変更、明細の追加・削除、案の削除を制限します。変更はこの欄で差分を確認して採用してください。</p></Show>
  <For each={review()?.problems??[]}>{p=><p class="calculation-warning">{p}</p>}</For>
  <Show when={props.historical}><p>この保存版は閲覧専用です。</p></Show>
  <Show when={saved()?.adopted}>{a=><details><summary>採用時の数量・価格・根拠を確認</summary><p>採用版{a().revision} · 保存版{a().saved_revision} · 数量結果版{a().result.revision} · 金額モデル版{a().draft.revision}</p><p>採用総額 {a().preview.after_total.toLocaleString()} 円</p><InputSnapshot label="採用数量が使用した入力と出典" draft={a().result.draft} onOpen={props.onOpen}/><For each={a().draft.content.nodes}>{n=><p>{name(n.item_id)}: {n.method.kind==="rate"?`${(n.method.basis_points??0)/100}% × [${n.method.target_ids.map(name).join("、")}]`: `${n.price?.unit_price??"未設定"}円、基本料${n.price?.base_price??0}円`} · {n.scope} · 根拠 {n.price?.basis.source??(n.method.kind==="rate"?n.method.basis?.source:"")} / {n.price?.basis.version??(n.method.kind==="rate"?n.method.basis?.version:"")}</p>}</For><For each={Object.entries(a().retained_exact??{})}>{([id,record])=><p>{name(id)}は非連動として保持: {record.values.quantity_decimal} × {record.values.unit_price}円 + 基本料{record.values.base_price??0}円 = {record.values.amount}円（過去の採用値）</p>}</For></details>}</Show>
  <Show when={local().busy}><p role="status">処理中…</p></Show><Show when={local().error&&!props.historical}><p role="alert">{local().error}</p></Show><Show when={local().message&&!props.historical}><p role="status">{local().message}</p></Show>
  <Show when={local().attempt&&!local().busy&&editable()}><div class="calculation-actions"><CUButton size="s" onClick={()=>send({...local().attempt!,request_id:requestId()})}>採用の同じ操作を照合</CUButton><CUButton size="s" variant="outline" onClick={props.onReload}>採用の現在版を読み直す</CUButton><Show when={props.state!==local().readAtSend}><CUButton size="s" variant="ghost" onClick={()=>change({attempt:null,error:"",message:"元の操作の取消ではありません。保存内容を確認してから新しい操作を準備してください。"})}>費用入力を保持して新しい操作を準備</CUButton></Show></div></Show>
  <Show when={editable()}><details open={!saved()}><summary>費用の関係と根拠を編集</summary><fieldset disabled={locked()}><label>採用する土間計算<select aria-label="採用する土間計算" disabled={!!saved()} value={form().calculation_id} onChange={e=>edit({...form(),calculation_id:e.currentTarget.value})}><option value="">計算対象を選択</option><For each={props.session?.quantity_calculations??[]}>{c=><option value={c.id}>{name(c.item_id)}</option>}</For></select></label>
   <For each={form().rows} keyed={false}>{(r,index)=><fieldset><legend>{name(r().item_id)}（{r().item_id}）</legend><label>費用分類<select aria-label={`${r().item_id}の費用分類`} value={r().kind} onChange={e=>editRow(index,{kind:e.currentTarget.value as CostRowForm["kind"]})}><option value="">未分類</option><option value="material">土間材料</option><option value="placement">同じ数量の打設</option><option value="fixed">固定費</option><option value="rate">率経費</option><option value="unrelated">今回の変更と非連動</option></select></label>
    <Show when={r().kind==="unrelated"}><label>非連動とする理由<textarea aria-label={`${r().item_id}の非連動理由`} value={r().reason} onInput={e=>editRow(index,{reason:e.currentTarget.value})}/></label></Show>
    <Show when={r().kind&&r().kind!=="unrelated"}><Show when={r().kind==="placement"}><label>同じ数量を使う材料<select aria-label={`${r().item_id}の材料参照`} value={r().material_item_id} onChange={e=>editRow(index,{material_item_id:e.currentTarget.value})}><option value="">材料行を選択</option><For each={form().rows.filter(n=>n.kind==="material")}>{n=><option value={n.item_id}>{name(n.item_id)}</option>}</For></select></label></Show>
     <Show when={r().kind==="rate"}><label>率（%・小数2桁まで）<input aria-label={`${r().item_id}の経費率`} value={r().percent} onInput={e=>editRow(index,{percent:e.currentTarget.value})}/></label><p>率を掛ける行（選択行の金額を一度ずつ合算）</p><For each={form().rows.filter(n=>n.item_id!==r().item_id&&n.kind&&n.kind!=="unrelated")}>{n=><label><input type="checkbox" checked={r().target_ids.includes(n.item_id)} onChange={e=>editRow(index,{target_ids:e.currentTarget.checked?[...r().target_ids,n.item_id]:r().target_ids.filter(id=>id!==n.item_id)})}/>{name(n.item_id)}</label>}</For></Show>
     <PriceEditor row={r()} prefix={r().item_id} rate={r().kind==="rate"} change={patch=>editRow(index,patch)}/>
    </Show>
   </fieldset>}</For>
   <p>未分類の行が残っている間は採用できません。材料・打設はm³、固定費・経費は式の明細を使います。</p><CUButton size="s" disabled={!model()||!dirty()} onClick={save}>費用モデルを保存</CUButton>
  </fieldset></details>
  <div class="calculation-actions"><CUButton size="s" disabled={locked()||dirty()||!saved()||!review()?.can_adopt} onClick={()=>askPreview()}>採用差分を確認</CUButton></div>
  <Show when={saved()?.adopted&&!review()?.needs_review&&!dirty()}><details><summary>価格だけ訂正する</summary><fieldset disabled={locked()}><label>訂正する行<select aria-label="価格訂正の対象" value={local().correction?.item_id??""} onChange={e=>change({correction:form().rows.find(r=>r.item_id===e.currentTarget.value)??null,preview:null,previewAttempt:null})}><option value="">行を選択</option><For each={form().rows.filter(r=>["material","placement","fixed"].includes(r.kind))}>{r=><option value={r.item_id}>{name(r.item_id)}</option>}</For></select></label><Show when={local().correction}>{r=><><PriceEditor row={r()} prefix="価格訂正" change={patch=>change({correction:{...r(),...patch},preview:null,previewAttempt:null})}/><p>数量計算を変えず、関連経費まで再計算します。訂正した根拠の版を記録してください。</p><CUButton size="s" disabled={!rowPrice(r())} onClick={()=>askPreview({item_id:r().item_id,price:rowPrice(r())!})}>価格訂正の差分を確認</CUButton></>}</Show></fieldset></details></Show>
  </Show>
  <Show when={preview()}>{state=><article aria-label="採用差分" class="calculation-snapshot"><h4>{state().preview.correction?"価格訂正の差分":"数量と関連費用の採用差分"}</h4><p>数量は小数3桁、円未満は四捨五入。保存版{state().current.revision} · 数量結果版{state().preview.result_revision}</p><div style="overflow-x:auto"><table><thead><tr><th>明細</th><th>数量 前 → 後</th><th>単価 前 → 後</th><th>基本料 前 → 後</th><th>金額 前 → 後（円）</th></tr></thead><tbody><For each={state().preview.rows}>{r=><tr><th>{name(r.item_id)}</th><td>{r.before.quantity_decimal??r.before.quantity} → {r.after.quantity_decimal??r.after.quantity}</td><td>{r.before.unit_price} → {r.after.unit_price}</td><td>{r.before.base_price??0} → {r.after.base_price??0}</td><td>{r.before.amount} → {r.after.amount}</td></tr>}</For></tbody></table></div>
   <For each={state().preview.rows}>{r=><p>{name(r.item_id)}の価格根拠: {r.before.price_basis?`${r.before.price_basis.source} / ${r.before.price_basis.version} / ${r.before.price_basis.scope}`:"未記録"} → {r.after.price_basis?`${r.after.price_basis.source} / ${r.after.price_basis.version} / ${r.after.price_basis.scope}`:"未記録"}</p>}</For>
   <For each={saved()?.draft.content.nodes.filter(n=>n.method.kind==="rate")??[]}>{n=>{const rate=n.method.kind==="rate"?n.method:null;const rows=()=>state().preview.rows.filter(r=>rate?.target_ids.includes(r.item_id));return <p>{name(n.item_id)}: {rate?.target_ids.map(name).join(" + ")} の金額合計（{rows().reduce((sum,r)=>sum+r.before.amount,0)} → {rows().reduce((sum,r)=>sum+r.after.amount,0)}円）× {(rate?.basis_points??0)/100}%、円へ四捨五入</p>;}}</For>
   <p>総額 {state().preview.before_total.toLocaleString()} → {state().preview.after_total.toLocaleString()} 円（差 {state().preview.difference.toLocaleString()} 円）</p><CUButton size="s" disabled={locked()} onClick={adopt}>この差分を採用</CUButton></article>}</Show>
 </section>;
}
