import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { premiseLabels } from "../premises";
import { answerLabels, confirmationId, type ConfirmationState } from "../confirmations";
import { sameCalculation as same } from "../calculation";
import { confidenceLabel, type SourceRefView } from "../estimate";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import { quantityStatus, type ReviewInput, type ReviewSummary, type ReviewState, type ReviewPreview, type RestorePreview, type ReviewQuery, type ReviewRequest, type VersionState, type SavedSource } from "../reviews";
interface Props {projectId:string;sessionId:string|null;visible:boolean;revision:number|null;state?:ConfirmationState|null;onReload:()=>void;onVersion:(revision:number|null)=>void;onOpen:(source:SourceRefView,filename:string,revision:number)=>void}
interface Identity {project_id:string;session_id:string;request_id:string}
interface ReadAttempt extends Identity {query:ReviewQuery;expected:ConfirmationState|null}
interface WriteAttempt extends Identity {request:ReviewRequest}
interface ExportAttempt extends Identity {version_id:string;source:SavedSource;target:ConfirmationState["target"]}
interface Local {reconciled:boolean;input:ReviewInput;state:ReviewState|null;pending:ReadAttempt|null;attempt:WriteAttempt|null;exporting:ExportAttempt|null;preview:ReviewPreview|null;restore:RestorePreview|null;viewed:VersionState|null;restoreSource:SavedSource|null;reason:string;busy:boolean;error:string;message:string}
const blank=():Local=>({reconciled:false,input:{name:"",reviewer:"",scope:"",comment:"",acknowledged_unresolved:false},state:null,pending:null,attempt:null,exporting:null,preview:null,restore:null,viewed:null,restoreSource:null,reason:"",busy:false,error:"",message:""});
const yen=(n:number)=>n.toLocaleString();
function Summary(props:{value:ReviewSummary;onOpen:Props["onOpen"];sourceRevision?:number}) {
 return <article class="review-summary"><p class="estimate-workspace-total">{yen(props.value.total)} 円 <small>保存版 {props.value.revision}</small></p>
  <p>対象明細 {props.value.rows.length} 行。全工種の算定完了・設計保証を示すものではありません。</p>
  <details open={props.value.issues.length<=12}><summary>未解決事項・未記録・要見直し {props.value.issues.length} 件</summary><Show when={props.value.issues.length} fallback={<p>この保存記録から検出された未解決事項はありません。全面確認の保証ではありません。</p>}><ul><For each={props.value.issues}>{i=><li>{i.message}<Show when={i.item_ids.length}><small>（対象: {i.item_ids.join("、")}）</small></Show></li>}</For></ul></Show></details>
  <details open={props.value.rows.length<=12}><summary>数量・価格・根拠と含む範囲</summary><div class="estimate-workspace-table"><table><thead><tr><th>明細</th><th>数量 / 確度</th><th>単価・基本料 / 確度</th><th>金額</th><th>根拠と範囲</th></tr></thead><tbody><For each={props.value.rows}>{r=><tr><th>{r.item.name}<small>{r.item.category} / {r.item.spec}</small></th><td>{r.item.quantity_decimal??r.item.quantity} {r.item.unit}<small>{confidenceLabel(r.item.quantity_confidence??r.item.confidence)} · {quantityStatus[r.quantity_status]??r.quantity_status}</small></td><td>{yen(r.item.unit_price)} 円 + {yen(r.item.base_price??0)} 円<small>{r.item.price_basis?confidenceLabel(r.item.price_basis.confidence):"根拠未記録"}</small></td><td>{yen(r.amount)} 円</td><td>{r.quantity_basis}<small>{r.inclusion}</small><small>{r.amount_basis}</small><small>単価: {r.item.price_basis?`${r.item.price_basis.source} / ${r.item.price_basis.version} / ${r.item.price_basis.scope}`:"未記録"}</small><small>{r.item.note}</small><For each={r.item.sources??[]}>{s=><CUButton size="s" variant="ghost" onClick={()=>props.onOpen(s,props.value.documents.find(d=>d.id===s.document_id)?.filename??s.document_id,(props.sourceRevision??props.value.revision))}>出典 p{s.page}</CUButton>}</For></td></tr>}</For></tbody></table></div></details>
  <details><summary>前提・仮条件と確認事項</summary><For each={props.value.premises??[]}>{p=><article><h5>{p.draft.title} · {premiseLabels[p.draft.status]}</h5><p>{p.draft.statement} / 適用: {p.draft.application}</p><p>根拠: {p.draft.evidence} / {p.adopted?`採用記録あり（保存版${p.adopted.revision}）`:"未採用"}</p><Show when={p.adopted&&!same(p.draft,p.adopted.content)}><p>採用時の条件: {p.adopted!.content.statement} / {p.adopted!.content.application}</p></Show></article>}</For><For each={props.value.confirmations??[]}>{c=><p>{c.question}: {c.answer?`${answerLabels[c.answer.status]} / ${c.answer.text}`:"未回答"}<small>{c.evidence}</small></p>}</For></details>
  <Show when={props.value.strategy}>{s=><details><summary>積算方針と保留の扱い</summary><p>保存済み下書き: {s().draft.content.summary}</p><p>{s().draft.content.work_order.join(" → ")}</p><p>{s().draft.content.hold_policy}</p><Show when={s().confirmed}>{c=><p>確定時: {c().draft.content.summary} / 保留: {c().draft.content.hold_policy}（根拠保存版 {c().draft.saved_revision}）</p>}</Show></details>}</Show>
  <Show when={props.value.documents.length}><details><summary>この保存版の採用資料 {props.value.documents.length} 件</summary><For each={props.value.documents}>{d=><p><CUButton size="s" variant="ghost" data-review-document={d.id} onClick={()=>props.onOpen({document_id:d.id,page:1,region:null,drawing_no:null,note:null},d.filename,(props.sourceRevision??props.value.revision))}>{d.filename}</CUButton><small>{d.sha256??"hash未記録"}</small></p>}</For></details></Show>
 </article>;
}
export default function ReviewVersions(props:Props){
 const [locals,setLocals]=createSignal<Record<string,Local>>({});const timers=new Map<string,ReturnType<typeof setTimeout>>();
 const key=()=>JSON.stringify([props.projectId,props.sessionId]);const local=()=>locals()[key()]??blank();
 const change=(patch:Partial<Local>,target=key())=>setLocals(all=>({...all,[target]:{...(all[target]??blank()),...patch}}));
 const historical=()=>props.revision!==null;
 const editable=()=>!historical()&&!!props.state&&!!local().state&&same(props.state.target,local().state!.target)&&same(props.state.current,local().state!.current)&&props.state.target.session_id===props.sessionId;
 const locked=()=>local().busy||!!local().attempt;
 const identify=():Identity=>({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId()});
 const arm=(target:string,id:string)=>{clearTimeout(timers.get(target));timers.set(target,setTimeout(()=>{const l=locals()[target];if([l?.pending?.request_id,l?.attempt?.request_id,l?.exporting?.request_id].includes(id))change({busy:false,pending:null,exporting:null,error:l.attempt?"保存結果が不明です。同じ操作を照合してください。":"結果を確認できませんでした。読み直してください。"},target);},30000));};
 const read=(query:ReviewQuery)=>{
  if(!window.ipc||!props.sessionId||(local().attempt&&query.kind!=="current"))return;
  const pending:ReadAttempt={...identify(),query,expected:props.state??null};
  change({pending,busy:true,error:"",preview:null,restore:null});arm(key(),pending.request_id);
  window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"review_read",project_id:pending.project_id,session_id:pending.session_id,request_id:pending.request_id,query}}));
 };
 createEffect(()=>[key(),props.visible,props.state,props.revision] as const,([,visible,st,rev])=>{
  if(!visible||!props.sessionId)return;
  if(local().viewed&&rev!==local().viewed!.version.source.revision)change({viewed:null});
  const preview=local().preview??local().restore;
  if(preview&&(!st||!same(preview.current,st.current)||historical()))change({preview:null,restore:null});
  if(!historical()&&st&&!local().attempt)read({kind:"current"});
 });
 const edit=(patch:Partial<ReviewInput>)=>{if(locked())return;change({input:{...local().input,...patch},preview:null,restore:null,message:""});};
 const completeInput=()=>!!local().input.name.trim()&&!!local().input.reviewer.trim()&&!!local().input.scope.trim()&&local().input.acknowledged_unresolved;
 const send=(attempt:WriteAttempt)=>{
  if(!window.ipc||historical()||!props.sessionId)return;
  change({attempt,reconciled:false,pending:null,busy:true,error:"",message:"",preview:null,restore:null});arm(key(),attempt.request_id);
  window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"review_update",project_id:attempt.project_id,session_id:attempt.session_id,request_id:attempt.request_id,request:attempt.request}}));
 };
 const record=()=>{const p=local().preview;if(!p||locked()||!editable()||!same(p.input,local().input))return;send({...identify(),request:{target:p.target,expected:p.current,operation_id:confirmationId(),intent:{kind:"review.create",reason:"未解決事項を含む確認版を記録",data:{input:p.input,preview_digest:p.digest}}}});};
 const restore=()=>{const p=local().restore;if(!p||locked()||!editable()||!local().reason.trim())return;send({...identify(),request:{target:p.target,expected:p.current,operation_id:confirmationId(),intent:{kind:"review.restore",reason:local().reason,data:{source:p.source,preview_digest:p.digest}}}});};
 const receive=(event:Event)=>{
  const reply=(event as CustomEvent).detail;if(!reply)return;
  const entry=Object.entries(locals()).find(([,l])=>l.pending&&l.pending.request_id===reply.request_id&&l.pending.project_id===reply.project_id&&l.pending.session_id===reply.session_id);if(!entry)return;
  const [target,l]=entry;clearTimeout(timers.get(target));const a=l.pending!;
  if(target!==key()){change({pending:null,busy:false},target);return;}
  if(reply.error){change({pending:null,busy:false,error:String(reply.error)});return;}
  const state=reply.state;
  if(!state||state.target?.session_id!==a.session_id||a.expected&&!same(state.target,a.expected.target)){change({pending:null,busy:false,error:"確認結果の対象が一致しません。読み直してください。"});return;}
  const finish={pending:null,busy:false,error:""};
  if(a.query.kind==="current") {change({...finish,state,reconciled:!!l.attempt});return;}
  if(a.query.kind==="version") {
   const known=l.state?.versions.find(v=>v.id===(a.query as {version_id:string}).version_id);
   if(!state.version||state.version.id!==a.query.version_id||!known||!same(state.version.source,known.source)){change({...finish,error:"確認版のID・保存版が一致しません。読み直してください。"});return;}
   change({...finish,viewed:state,restoreSource:state.version.source});props.onVersion(state.version.source.revision);return;
  }
  if(historical()||!a.expected||!same(state.current,a.expected.current)||!same(props.state?.current,a.expected.current)){change({...finish,error:"保存版が変わりました。差分を読み直してください。"});return;}
  if(a.query.kind==="preview") {
   if(!same(state.input,a.query.input)||!same(l.input,a.query.input)||state.source?.revision!==state.current.revision||state.summary?.revision!==state.current.revision){change({...finish,error:"確認内容が変わりました。もう一度確認してください。"});return;}
   change({...finish,preview:state});
  }else {
   if(!same(state.source,a.query.source)){change({...finish,error:"復元元の保存版が一致しません。"});return;}
   change({...finish,restore:state});
  }
 };
 const saved=(event:Event)=>{
  const reply=(event as CustomEvent).detail;if(!reply)return;
  const entry=Object.entries(locals()).find(([,l])=>l.attempt&&l.attempt.request_id===reply.request_id&&l.attempt.project_id===reply.project_id&&l.attempt.session_id===reply.session_id&&l.attempt.request.operation_id===reply.operation_id);if(!entry)return;
  const [target,l]=entry;clearTimeout(timers.get(target));const a=l.attempt!,r=reply.receipt;
  if(reply.error){change({busy:false,error:String(reply.error)},target);return;}
  if(!r||!Number.isSafeInteger(r.applied?.revision)||!Number.isSafeInteger(r.current?.revision)||!same(r.target,a.request.target)||r.applied?.revision<a.request.expected.revision+1||r.current?.revision<r.applied?.revision){change({busy:false,error:"保存結果を照合できません。同じ操作を照合してください。"},target);return;}
  change({attempt:null,busy:false,error:"",message:a.request.intent.kind==="review.restore"?"新しい版として復元しました。保持した記録と要見直しを確認してください。":"条件付き確認版を記録しました。未解決事項は保持しています。",preview:null,restore:null,viewed:null,restoreSource:null},target);
  if(target===key()&&!historical())props.onReload();
 };
 const exportCsv=()=>{
  const v=local().viewed;if(!window.ipc||!v||locked()||props.revision!==v.version.source.revision)return;
  const exporting:ExportAttempt={...identify(),version_id:v.version.id,source:v.version.source,target:v.target};change({exporting,busy:true,error:"",message:""});arm(key(),exporting.request_id);
  window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"review_export",project_id:exporting.project_id,session_id:exporting.session_id,request_id:exporting.request_id,version_id:exporting.version_id}}));
 };
 const exported=(event:Event)=>{
  const reply=(event as CustomEvent).detail;if(!reply)return;
  const entry=Object.entries(locals()).find(([,l])=>l.exporting&&l.exporting.request_id===reply.request_id&&l.exporting.project_id===reply.project_id&&l.exporting.session_id===reply.session_id&&l.exporting.version_id===reply.version_id);if(!entry)return;
  const [target,l]=entry;clearTimeout(timers.get(target));const a=l.exporting!,r=reply.receipt;
  if(reply.error){change({exporting:null,busy:false,error:String(reply.error)},target);return;}
  if(!r||!same(r.target,a.target)||r.version_id!==a.version_id||!same(r.source,a.source)){change({exporting:null,busy:false,error:"出力結果の確認版が一致しません。"},target);return;}
  change({exporting:null,busy:false,error:"",message:`確認版のCSVを出力しました: ${r.path}`},target);
 };
 window.addEventListener("gfp:review-read",receive);window.addEventListener("gfp:review-saved",saved);window.addEventListener("gfp:review-exported",exported);
 onCleanup(()=>{window.removeEventListener("gfp:review-read",receive);window.removeEventListener("gfp:review-saved",saved);window.removeEventListener("gfp:review-exported",exported);for(const t of timers.values())clearTimeout(t);});
 const current=()=>{change({viewed:null,preview:null,restore:null});props.onVersion(null);};
 return <section class="estimate-workspace-card estimate-calculation estimate-review-versions" aria-label="条件付き確認版" hidden={!props.visible||!props.sessionId}>
  <h3>見積確認と確認版</h3><p>確認した範囲と未解決事項を、当時の数量・金額・資料版と一緒に残します。確認者名は入力記録です。</p>
  <Show when={local().busy}><p role="status">処理中…</p></Show><Show when={local().error}><p role="alert">{local().error}</p></Show><Show when={local().message}><p role="status">{local().message}</p></Show>
  <Show when={local().attempt&&!local().busy&&!historical()}><div class="calculation-actions"><CUButton size="s" onClick={()=>send({...local().attempt!,request_id:requestId()})}>確認版の同じ操作を照合</CUButton><CUButton size="s" variant="outline" onClick={()=>read({kind:"current"})}>確認版の現在状態を読み直す</CUButton><Show when={local().reconciled}><CUButton size="s" variant="ghost" onClick={()=>{change({attempt:null,reconciled:false,error:"",message:"元の操作の取消ではありません。読み直した記録を確認して新しい操作を準備してください。"});props.onReload();}}>入力を保持して新しい確認操作を準備</CUButton></Show></div></Show>
  <div class="calculation-actions"><CUButton size="s" variant="ghost" disabled={locked()} onClick={()=>read({kind:"current"})}>確認版一覧を読み直す</CUButton><Show when={historical()}><CUButton size="s" variant="outline" disabled={locked()} onClick={current}>現在版に戻る</CUButton></Show></div>
  <label>確認版一覧<select aria-label="確認版を選択" value={local().viewed?.version.id??""} disabled={locked()} onChange={e=>{if(e.currentTarget.value)read({kind:"version",version_id:e.currentTarget.value});else current();}}><option value="">確認版を選択</option><For each={local().state?.versions??[]}>{v=><option value={v.id}>{v.input.name} · 元版{v.source.revision} · {v.input.reviewer}</option>}</For></select></label>
  <Show when={props.revision===local().viewed?.version.source.revision ? local().viewed : null}>{v=><article aria-label="確認版の閲覧"><h4>{v().version.input.name} · 閲覧専用</h4><p>確認者の入力記録: {v().version.input.reviewer} / 範囲: {v().version.input.scope}</p><p>{v().version.input.comment}</p><p>確認版ID: {v().version.id} · 元保存版 {v().version.source.revision}</p><details><summary>保存版の識別情報</summary><p>{v().version.source.sha256} / {v().version.source.size} bytes</p></details><Summary value={v().version.summary} onOpen={props.onOpen}/><CUButton size="s" disabled={locked()} onClick={exportCsv}>この確認版をCSVへ出力</CUButton><p>数量・価格の訂正や復元は「現在版に戻る」から行います。</p></article>}</Show>
  <Show when={historical()&&!local().viewed}><p>通常の保存履歴を閲覧中です。確認版の作成・復元は現在版へ戻って行います。</p></Show>
  <Show when={!historical()}>
   <Show when={local().state}><Summary value={local().state!.summary} onOpen={props.onOpen}/></Show>
   <Show when={local().state&&!editable()}><p role="alert">表示中の案と確認結果の保存版が違います。積算案を再読込してください。</p></Show>
   <fieldset disabled={locked()}><legend>条件付き確認版を残す</legend>
    <label>確認版の名前<input aria-label="確認版の名前" value={local().input.name} onInput={e=>edit({name:e.currentTarget.value})}/></label>
    <label>確認者の入力記録<input aria-label="確認者の入力記録" value={local().input.reviewer} onInput={e=>edit({reviewer:e.currentTarget.value})}/></label>
    <label>確認した範囲<textarea aria-label="確認した範囲" value={local().input.scope} onInput={e=>edit({scope:e.currentTarget.value})}/></label>
    <label>コメント<textarea aria-label="確認コメント" value={local().input.comment} onInput={e=>edit({comment:e.currentTarget.value})}/></label>
    <label><input type="checkbox" aria-label="未解決事項を承知" checked={local().input.acknowledged_unresolved} onChange={e=>edit({acknowledged_unresolved:e.currentTarget.checked})}/>未回答・仮条件・未算定・未記録・要見直しを含む条件付き確認として記録する</label>
    <p>本人認証・設計や価格の保証・未回答の解消を意味しません。</p>
    <Show when={local().state&&!local().state!.history.length}><p>この案の変更履歴は未記録です。先に案の保存操作を行ってください。</p></Show>
    <CUButton size="s" disabled={!editable()||!completeInput()||!local().state?.history.length} onClick={()=>read({kind:"preview",input:{...local().input}})}>確認版の保存前に確認</CUButton>
   </fieldset>
   <Show when={local().preview}>{p=><article class="calculation-snapshot" aria-label="確認版の保存前確認"><h4>{p().input.name} を記録する内容</h4><p>元保存版 {p().source.revision} / {p().input.reviewer} / {p().input.scope}</p><p>{p().input.comment}</p><Summary value={p().summary} onOpen={props.onOpen}/><CUButton size="s" disabled={locked()||!editable()} onClick={record}>この内容で確認版を記録</CUButton></article>}</Show>
   <details><summary>過去の積算データを新しい版として復元</summary><p>現在の確認事項・前提・照合記録・手動指摘を保持します。全内容を昔の状態に戻す操作ではありません。</p><fieldset disabled={locked()}><label>復元元の保存版<select aria-label="復元元の保存版" value={local().restoreSource?JSON.stringify(local().restoreSource):""} onChange={e=>change({restoreSource:local().state?.history.find(h=>JSON.stringify(h.source)===e.currentTarget.value)?.source??null,restore:null})}><option value="" selected={!local().restoreSource}>保存版を選択</option><For each={local().state?.history.filter(h=>h.source.revision<(local().state?.current.revision??0))??[]}>{h=><option value={JSON.stringify(h.source)} selected={same(local().restoreSource,h.source)}>版{h.source.revision} · {yen(h.total)}円</option>}</For></select></label><label>復元する理由<textarea aria-label="復元する理由" value={local().reason} onInput={e=>change({reason:e.currentTarget.value})}/></label><CUButton size="s" disabled={!editable()||!local().restoreSource||!local().reason.trim()} onClick={()=>read({kind:"restore_preview",source:local().restoreSource!})}>復元する差分を確認</CUButton></fieldset></details>
   <Show when={local().restore}>{p=><article class="calculation-snapshot" aria-label="復元差分"><h4>保存版 {p().source.revision} の積算データから新しい版を作る</h4><p>{yen(p().before.total)} → {yen(p().after.total)} 円（差 {yen(p().difference)} 円）</p><h5>復元する項目</h5><ul><For each={p().restored_fields}>{s=><li>{s}</li>}</For></ul><h5>現在のまま保持する項目</h5><ul><For each={p().retained_fields}>{s=><li>{s}</li>}</For></ul><p>変更のある項目: {p().changed_fields.join("、")||"なし"}</p><details><summary>復元前の明細と根拠</summary><Summary value={p().before} onOpen={props.onOpen}/></details><h5>復元後の内容と要見直し</h5><Summary value={p().after} onOpen={props.onOpen} sourceRevision={p().source.revision}/><p>理由: {local().reason}</p><CUButton size="s" disabled={locked()||!editable()||!local().reason.trim()} onClick={restore}>この差分で新しい版を作る</CUButton></article>}</Show>
  </Show>
 </section>;
}
