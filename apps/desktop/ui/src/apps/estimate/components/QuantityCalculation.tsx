import { createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { confirmationId, type ConfirmationState } from "../confirmations";
import { blankEvidence, calculationInput, calculationStale, fromCalculation, sameCalculation, type CalculationDraft, type CalculationEvidence, type CalculationForm, type CalculationRequest, type DeductionForm } from "../calculation";
import type { SessionView, SourceRefView } from "../estimate";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import { certainty } from "../quantities";
interface Props {
  projectId:string;sessionId:string|null;session:SessionView|null;selectedId?:string;state?:ConfirmationState|null;
  historical:boolean;visible:boolean;onReload:()=>void;
  onOpen:(ref:SourceRefView,filename:string,revision:number)=>void;
}
interface Attempt {project_id:string;session_id:string;request_id:string;request:CalculationRequest}
interface Local {form:CalculationForm|null;id:string|null;attempt:Attempt|null;readAtSend:ConfirmationState|null;busy:boolean;error:string;message:string}
const fresh=():Local=>({form:null,id:null,attempt:null,readAtSend:null,busy:false,error:"",message:""});
const dimensions=[{key:"width",label:"幅"},{key:"length",label:"奥行"},{key:"thickness",label:"厚さ"}] as const;
function EvidenceEditor(props:{label:string;value:CalculationEvidence;documents:SessionView["documents"];onChange:(value:CalculationEvidence)=>void}) {
  const change=(patch:Partial<CalculationEvidence>)=>props.onChange({...props.value,...patch});
  const source=(index:number,patch:Partial<SourceRefView>)=>change({sources:props.value.sources.map((s,i)=>i===index?{...s,...patch}:s)});
  return <div class="calculation-evidence">
    <label>{props.label}の根拠<textarea aria-label={`${props.label}の根拠`} value={props.value.note} maxlength={16000} onInput={e=>change({note:e.currentTarget.value})}/></label>
    <label>{props.label}の入力確度<select aria-label={`${props.label}の入力確度`} value={props.value.confidence} onChange={e=>change({confidence:e.currentTarget.value as CalculationEvidence["confidence"]})}><option value="assumed">推定</option><option value="placeholder">仮置き</option><option value="confirmed">確定という入力記録</option></select></label>
    <For each={props.value.sources} keyed={false}>{(ref,index)=><div class="calculation-source-edit">
      <label>出典資料<select aria-label={`${props.label}の出典${index+1}`} value={ref().document_id} onChange={e=>source(index,{document_id:e.currentTarget.value,region:null})}>
        <option value="">資料を選択</option><Show when={ref().document_id&&!props.documents.some(d=>d.id===ref().document_id)}><option value={ref().document_id}>{ref().document_id}（参照先なし）</option></Show><For each={props.documents}>{d=><option value={d.id}>{d.filename||d.id}</option>}</For>
      </select></label>
      <label>ページ<input aria-label={`${props.label}の出典ページ${index+1}`} type="number" min="1" step="1" value={ref().page} onInput={e=>source(index,{page:Number(e.currentTarget.value)})}/></label>
      <Show when={ref().region}><small>保存された出典領域を保持: {JSON.stringify(ref().region)}</small></Show>
      <CUButton type="button" size="s" variant="ghost" onClick={()=>change({sources:props.value.sources.filter((_,i)=>i!==index)})}>この出典を外す</CUButton>
    </div>}</For>
    <CUButton type="button" size="s" variant="ghost" disabled={props.value.sources.length>=64||!props.documents.length} onClick={()=>change({sources:[...props.value.sources,{document_id:props.documents[0].id,page:1,region:null,drawing_no:null,note:null}]})}>{props.label}の出典を追加</CUButton>
  </div>;
}
export function InputSnapshot(props:{draft:CalculationDraft;label:string;onOpen:Props["onOpen"]}) {
  const evidence=(label:string,value:CalculationEvidence)=><div><p>{label}: {value.note} · {certainty(value.confidence)}</p>
    <Show when={!value.sources.length}><p>{label}の出典欄は未記録です。</p></Show><For each={value.sources}>{ref=>{
      const doc=()=>props.draft.strategy?.draft.basis.documents.find(d=>d.id===ref.document_id);
      return <p>{doc()?.filename||ref.document_id} · p{ref.page} · 読取履歴未記録 <CUButton size="s" variant="ghost" data-calculation-source="true" disabled={!Number.isSafeInteger(ref.page)||ref.page<1} onClick={()=>props.onOpen(ref,doc()?.filename||ref.document_id,props.draft.saved_revision)}>試算入力の出典を開く</CUButton></p>;
    }}</For></div>;
  return <article class="calculation-snapshot" aria-label={props.label}>
    <h4>{props.label}</h4><p>入力版{props.draft.revision} · 保存版{props.draft.saved_revision} · 対象 {props.draft.target.name}（{props.draft.target.id}）</p>
    <p>{props.draft.strategy?`使用する作業基準: 確定版${props.draft.strategy.revision}`:"作業基準は未確定です。"}</p>
    <Show when={props.draft.input.kind==="included"?props.draft.input.model:null} fallback={<p>対象外: {props.draft.input.kind==="excluded"?props.draft.input.reason:""}</p>}>{model=><>
      <p>幅 {model().width.mm} mm × 奥行 {model().length.mm} mm × 厚さ {model().thickness.mm} mm</p>
      <For each={dimensions}>{d=>evidence(d.label,model()[d.key].evidence)}</For>
      <p>全厚の長方形控除 {model().deductions.length}件（相手明細の実形状との一致は未検証）</p>
      <For each={model().deductions}>{d=><div><p>控除 {d.id} · 相手 {d.counterpart_item_id} · 左下位置 ({d.x_mm}, {d.y_mm}) mm · {d.width_mm} × {d.length_mm} mm</p>{evidence("控除根拠",d.evidence)}</div>}</For>
    </>}</Show>
    <details><summary>入力時の保留条件・確認待ち</summary><p>{props.draft.strategy?.draft.content.hold_policy||"基準未確定"}</p>
      <For each={props.draft.strategy?.draft.basis.premises??[]}>{p=><p>{p.draft.title}: {p.draft.statement} · {p.draft.status} · {p.adopted?"採用内容あり":"未採用"}</p>}</For>
      <For each={props.draft.strategy?.draft.basis.confirmations??[]}>{c=><p>{c.question}: {c.answer?.text||"未回答"}</p>}</For>
      <p>これらの条件は計算しても解消せず、明細の数量確度も変更しません。</p>
    </details>
  </article>;
}
export default function QuantityCalculation(props:Props) {
  const [drafts,setDrafts]=createSignal<Record<string,Local>>({});
  const timers=new Map<string,ReturnType<typeof setTimeout>>();
  const itemId=()=>props.selectedId??props.session?.items[0]?.id;
  const key=()=>JSON.stringify([props.projectId,props.sessionId,itemId()]);
  const local=()=>drafts()[key()]??fresh();
  const change=(patch:Partial<Local>,target=key())=>setDrafts(all=>({...all,[target]:{...(all[target]??fresh()),...patch}}));
  const saved=()=>props.session?.quantity_calculations?.find(c=>c.item_id===itemId());
  const review=()=>props.session?.quantity_calculation_reviews?.find(r=>r.id===saved()?.id);
  const form=()=>local().form??fromCalculation(saved()?.draft.input);
  const input=()=>calculationInput(form());
  const dirty=()=>!input()||!sameCalculation(input(),saved()?.draft.input);
  const editable=()=>!props.historical&&!!itemId()&&!!props.session?.items.some(i=>i.id===itemId())&&props.session?.id===props.sessionId&&props.state?.target.session_id===props.sessionId&&props.state?.current.revision===props.session?.revision;
  const edit=(patch:Partial<CalculationForm>)=>change({form:{...form(),...patch},message:""});
  const editDimension=(name:"width"|"length"|"thickness",patch:Partial<CalculationForm["model"]["width"]>)=>edit({model:{...form().model,[name]:{...form().model[name],...patch}}});
  const editDeduction=(index:number,patch:Partial<DeductionForm>)=>edit({model:{...form().model,deductions:form().model.deductions.map((d,i)=>i===index?{...d,...patch}:d)}});
  const send=(attempt:Attempt,target=key())=>{
    if(!window.ipc||!editable())return;
    clearTimeout(timers.get(target));change({attempt,readAtSend:props.state??null,busy:true,error:"",message:""},target);
    timers.set(target,setTimeout(()=>{if(drafts()[target]?.attempt?.request_id===attempt.request_id)change({busy:false,error:"保存結果が不明です。同じ操作を照合してください。"},target);},15000));
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"quantity_calculation_update",...attempt}}));
  };
  const save=(kind:CalculationRequest["intent"]["kind"])=>{
    if(!editable()||!props.state||local().attempt)return;
    const id=saved()?.id??local().id??confirmationId();change({id});
    const data=kind==="quantity_calculation.save"?{id,item_id:itemId()!,input:input()!}:{id,draft_revision:saved()!.draft.revision};
    send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{target:{...props.state.target},expected:{...props.state.current},operation_id:confirmationId(),intent:{kind,reason:kind==="quantity_calculation.save"?"土間試算の入力を保存":"保存済み入力から試算候補を計算",data}}});
  };
  const receive=(event:Event)=>{
    const reply=(event as CustomEvent).detail;if(!reply)return;
    const entry=Object.entries(drafts()).find(([,l])=>l.attempt&&l.attempt.project_id===reply.project_id&&l.attempt.session_id===reply.session_id&&l.attempt.request_id===reply.request_id&&l.attempt.request.operation_id===reply.operation_id);
    if(!entry)return;const[target,old]=entry;const attempt=old.attempt!;
    clearTimeout(timers.get(target));
    if(reply.error){change({busy:false,error:String(reply.error)},target);return;}
    if(!reply.receipt||reply.receipt.target?.project_id!==attempt.request.target.project_id||reply.receipt.target?.session_id!==attempt.session_id){change({busy:false,error:"保存結果の対象が一致しません。同じ操作を照合してください。"},target);return;}
    const submitted=attempt.request.intent.data.input;
    const matches=submitted&&old.form&&sameCalculation(calculationInput(old.form),submitted);
    change({form:matches?null:old.form,attempt:null,busy:false,error:"",message:submitted?"試算入力を保存しました。採用状態は下の欄で確認できます。":"試算結果を保存しました。採用状態は下の欄で確認できます。"},target);
    // 同じ案の別対象を表示中でも保存snapshotを更新する。対象別の未保存入力はmapで保持する。
    if(props.projectId===attempt.project_id&&props.sessionId===attempt.session_id&&!props.historical)props.onReload();
  };
  window.addEventListener("gfp:quantity-calculation-saved",receive);
  onCleanup(()=>{window.removeEventListener("gfp:quantity-calculation-saved",receive);for(const t of timers.values())clearTimeout(t);});
  return <section class="estimate-workspace-card estimate-calculation" hidden={!props.visible||!props.session||!itemId()} aria-label="土間の試算候補">
    <style>{`.estimate-calculation[hidden]{display:none}.estimate-calculation{margin-block:16px}.estimate-calculation label{display:grid;gap:5px}.estimate-calculation input,.estimate-calculation textarea,.estimate-calculation select{font:inherit;color:inherit;background:var(--color-surface-bg-base,#202020);border:1px solid var(--color-border-default,#666);border-radius:5px;padding:7px;max-width:100%}.estimate-calculation textarea{min-height:55px;resize:vertical}.estimate-calculation fieldset,.estimate-calculation .calculation-snapshot{border:1px solid var(--color-border-default,#666);border-radius:8px;padding:14px;margin-block:12px;min-width:0}.estimate-calculation .calculation-dimensions{display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:10px}.estimate-calculation .calculation-evidence{display:grid;gap:8px;margin-top:8px}.estimate-calculation .calculation-actions{display:flex;flex-wrap:wrap;gap:8px;margin-block:12px}.estimate-calculation .calculation-warning{color:var(--color-text-warning,#dfaa61)}.estimate-calculation p{white-space:pre-wrap;overflow-wrap:anywhere}`}</style>
    <h3>土間の試算候補 · {props.session?.items.find(i=>i.id===itemId())?.name||itemId()}</h3>
    <p><strong>{saved() && props.session?.costing?.adopted?.result.id===saved()?.id ? (props.session?.costing_review?.needs_review ? "採用済み数量は要見直し" : "採用済みの数量結果あり") : "試算候補・見積未反映"}</strong>。数量と関連費用の採用欄で、金額の差分を確認できます。</p>
    <p>長方形・一定厚・全厚の長方形控除に対応します。段差・異厚・擦付け・複雑な形状は対象外です。</p>
    <Show when={props.historical}><p>この保存版は閲覧専用です。</p></Show>
    <Show when={local().message&&!props.historical}><p role="status">{local().message}</p></Show><Show when={local().busy}><p role="status">試算を保存中…</p></Show><Show when={local().error&&!props.historical}><p role="alert">{local().error}</p></Show>
    <Show when={local().attempt&&!local().busy&&editable()}><div class="calculation-actions"><CUButton size="s" variant="outline" onClick={()=>send({...local().attempt!,request_id:requestId()})}>試算の同じ操作を照合</CUButton><CUButton size="s" variant="ghost" onClick={props.onReload}>試算の現在版を読み直す</CUButton><Show when={props.state!==local().readAtSend}><CUButton size="s" variant="ghost" onClick={()=>change({attempt:null,error:"",message:"元の操作の取消ではありません。保存内容と入力を確認してから新しく保存してください。"})}>試算入力を保持して新しい操作を準備</CUButton></Show></div></Show>
    <Show when={saved()} fallback={<p>この対象の計算入力・結果は未記録です。未算定と保存数量0を混同しません。</p>}>{record=><>
      <Show when={calculationStale(review())}><p class="calculation-warning">要見直し: {[
        review()?.draft_changed&&"入力訂正",review()?.strategy_changed&&"作業基準の変更",review()?.upstream_changed&&"上流の変更",review()?.target_changed&&"対象の変更",review()?.missing_item_ids.length&&"明細参照の欠落",review()?.invalid_sources&&"出典の不正・欠落",review()?.basis_unconfirmed&&"基準未確定",
      ].filter(Boolean).join("、")}</p></Show>
      <InputSnapshot draft={record().draft} label="保存済みの試算入力" onOpen={props.onOpen}/>
      <Show when={record().result} fallback={<p>結果は未算定です。</p>}>{result=><article class="calculation-snapshot" aria-label="試算結果">
        <h4>{review()?.draft_changed?"旧入力の結果（訂正前）":"保存された試算結果"} · 結果版{result().revision}</h4>
        <p>結果の保存版{result().saved_revision} · 使用入力版{result().draft.revision}</p>
        <p>計上候補 {result().output.candidate_m3} m³ · 丸め前 {result().output.raw_m3} m³ · 正確値 {result().output.exact_mm3} mm³</p>
        <p>長方形土間 v{result().output.rule_version}: （幅 × 奥行 − 控除面積の合計）× 厚さ。m³小数3桁へ四捨五入。</p>
        <p>別経路の算術検算（残存セルの積上げ）: {result().output.check.exact_mm3} mm³ · 差 {result().output.check.difference_mm3} mm³ · 許容差 {result().output.check.tolerance_mm3} mm³</p>
        <For each={result().output.deductions}>{d=><p>控除 {d.id}: {d.exact_mm3} mm³</p>}</For>
        <p>図面読取・設計適用の独立検証は未実施。両計算は同じ入力を使うため、入力誤りの検出を保証しません。</p>
        <details><summary>この結果が使用した入力と出典</summary><InputSnapshot draft={result().draft} label="結果が使用した入力" onOpen={props.onOpen}/></details>
      </article>}</Show>
    </>}</Show>
    <Show when={editable()}><form onSubmit={e=>{e.preventDefault();if(input())save("quantity_calculation.save");}}>
      <label>今回の対象<select aria-label="試算の対象区分" value={form().kind} onChange={e=>edit({kind:e.currentTarget.value as CalculationForm["kind"]})}><option value="included">計算対象</option><option value="excluded">対象外（理由を記録）</option></select></label>
      <Show when={form().kind==="excluded"} fallback={<>
        <div class="calculation-dimensions"><For each={dimensions}>{d=><fieldset><legend>{d.label}</legend><label>{d.label} mm<input aria-label={`${d.label} mm`} inputmode="numeric" value={form().model[d.key].mm} onInput={e=>editDimension(d.key,{mm:e.currentTarget.value})}/></label><EvidenceEditor label={d.label} value={form().model[d.key].evidence} documents={props.session?.documents??[]} onChange={evidence=>editDimension(d.key,{evidence})}/></fieldset>}</For></div>
        <p>寸法は1〜1,000,000の整数mm。控除位置は外形左下を原点とし、右方向をx、奥行方向をyとします。</p>
        <For each={form().model.deductions} keyed={false}>{(d,index)=><fieldset><legend>全厚控除 {index+1}</legend>
          <label>控除名<input aria-label={`控除${index+1}の名前`} value={d().id} onInput={e=>editDeduction(index,{id:e.currentTarget.value})}/></label>
          <label>控除相手<select aria-label={`控除${index+1}の相手`} value={d().counterpart_item_id} onChange={e=>editDeduction(index,{counterpart_item_id:e.currentTarget.value})}><option value="">明細を選択</option><For each={props.session?.items.filter(i=>i.id!==itemId())??[]}>{i=><option value={i.id}>{i.name}（{i.id}）</option>}</For></select></label>
          <For each={[{key:"x_mm",label:"x位置"},{key:"y_mm",label:"y位置"},{key:"width_mm",label:"幅"},{key:"length_mm",label:"奥行"}] as const}>{field=><label>{field.label} mm<input aria-label={`控除${index+1}の${field.label}`} inputmode="numeric" value={d()[field.key]} onInput={e=>editDeduction(index,{[field.key]:e.currentTarget.value})}/></label>}</For>
          <EvidenceEditor label={`控除${index+1}`} value={d().evidence} documents={props.session?.documents??[]} onChange={evidence=>editDeduction(index,{evidence})}/><CUButton type="button" size="s" variant="ghost" onClick={()=>edit({model:{...form().model,deductions:form().model.deductions.filter((_,i)=>i!==index)}})}>この控除を外す</CUButton>
        </fieldset>}</For>
        <CUButton type="button" size="s" variant="outline" disabled={form().model.deductions.length>=32} onClick={()=>edit({model:{...form().model,deductions:[...form().model.deductions,{id:confirmationId(),counterpart_item_id:"",x_mm:"0",y_mm:"0",width_mm:"",length_mm:"",evidence:blankEvidence()}]}})}>全厚控除を追加</CUButton>
      </>}><label>対象外の理由<textarea aria-label="試算の対象外理由" maxlength={16000} value={form().reason} onInput={e=>edit({reason:e.currentTarget.value})}/></label></Show>
      <p>{dirty()?"未保存の試算入力があります。保存してから計算してください。":"保存済みの試算入力を表示しています。基準を更新した場合は入力を再保存してください。"}</p>
      <div class="calculation-actions"><CUButton type="submit" size="s" variant="outline" disabled={!!local().attempt||!input()}>試算入力を保存</CUButton><CUButton type="button" size="s" variant="secondary" disabled={!!local().attempt||!saved()||dirty()||saved()?.draft.input.kind!=="included"} onClick={()=>save("quantity_calculation.calculate")}>保存済み入力で計算</CUButton></div>
      <p>入力中の値は見積の数量・単価・金額へ反映しません。計算時に作業基準と参照先を再確認します。</p>
    </form></Show>
  </section>;
}
