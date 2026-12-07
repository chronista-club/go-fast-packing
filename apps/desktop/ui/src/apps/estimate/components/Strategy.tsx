import { createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { answerLabels, confirmationId, type ConfirmationState } from "../confirmations";
import { premiseLabels, type PremiseContent } from "../premises";
import { strategyChanged, type StrategyContent, type StrategyDraft, type StrategyDifference, type StrategyRequest } from "../strategy";
import type { SessionView, SourceRefView } from "../estimate";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
interface Props {
  projectId:string;sessionId:string|null;session:SessionView|null;state?:ConfirmationState|null;
  historical:boolean;visible:boolean;onReload:()=>void;
  onOpen:(ref:SourceRefView,filename:string,revision:number)=>void;
}
interface Input {summary:string;workOrder:string;holdPolicy:string}
interface Attempt {project_id:string;session_id:string;request_id:string;request:StrategyRequest}
interface Local {input:Input|null;readAtSend:ConfirmationState|null;attempt:Attempt|null;busy:boolean;error:string;message:string}
const fresh=():Local=>({input:null,readAtSend:null,attempt:null,busy:false,error:"",message:""});
const fromContent=(c?:StrategyContent):Input=>({summary:c?.summary??"",workOrder:c?.work_order.join("\n")??"",holdPolicy:c?.hold_policy??""});
const toContent=(i:Input):StrategyContent=>({summary:i.summary,work_order:i.workOrder.split("\n").map(s=>s.trim()).filter(Boolean),hold_policy:i.holdPolicy});
const same=(a:StrategyContent,b:StrategyContent|undefined)=>!!b&&a.summary===b.summary&&a.hold_policy===b.hold_policy&&a.work_order.length===b.work_order.length&&a.work_order.every((step,index)=>step===b.work_order[index]);

function Snapshot(props:{draft:StrategyDraft;revision?:number;diff?:StrategyDifference|null;onOpen:Props["onOpen"]}) {
  const basis=()=>props.draft.basis;
  const itemName=(id:string)=>basis().items.find(i=>i.id===id)?.name||`${id}（参照先なし）`;
  const scope=(value:PremiseContent["scope"])=>value.kind==="session"?"案全体":value.kind==="unspecified"?"対象不明":value.ids.map(itemName).join("、");
  return <article class="strategy-snapshot" aria-label={props.revision==null?"保存済み方針の下書き":"確定済みの作業基準"}>
    <h4>{props.revision==null?"下書き・未確定":`確定済みの作業基準 · 確定版${props.revision}`}</h4>
    <p>保存版{props.draft.saved_revision} · 保存元の上流版{props.draft.source_revision}</p>
    <Show when={strategyChanged(props.diff)}><p class="strategy-warning">要見直し: {[
      props.diff?.documents_changed&&"資料",props.diff?.premises_changed&&"前提",props.diff?.confirmations_changed&&"確認事項・回答",props.diff?.items_changed&&"対象明細",
    ].filter(Boolean).join("、")}が保存時から変わっています。固定した内容は保持しています。</p></Show>
    <Show when={!props.diff}><p>現在の上流との比較結果は未取得です。</p></Show>
    <p class="strategy-text">{props.draft.content.summary}</p>
    <strong>作業順</strong><ol><For each={props.draft.content.work_order}>{step=><li class="strategy-text">{step}</li>}</For></ol>
    <strong>保留の扱い</strong><p class="strategy-text">{props.draft.content.hold_policy}</p>
    <details><summary>この保存版に束ねた資料・条件・確認待ち</summary>
      <p>読取履歴未記録。資料参照に差がなくても、実体の取得・一致・読取済みを意味しません。</p>
      <Show when={props.diff?.unknown_document_ids.length}><p>照合情報が不足する資料: {props.diff!.unknown_document_ids.map(id=>basis().documents.find(d=>d.id===id)?.filename||id).join("、")}</p></Show>
      <h5>資料</h5><Show when={basis().documents.length} fallback={<p>資料は未記録です。</p>}><ul><For each={basis().documents}>{d=><li>{d.filename||d.id} · 読取履歴未記録 <CUButton size="s" variant="ghost" onClick={()=>props.onOpen({document_id:d.id,page:1,region:null,drawing_no:null,note:null},d.filename,props.draft.saved_revision)}>この基準の資料を開く</CUButton></li>}</For></ul></Show>
      <h5>前提・採用条件</h5><Show when={basis().premises.length} fallback={<p>前提は未記録です。</p>}><ul><For each={basis().premises}>{p=><li>
        <strong>{p.draft.title} · {p.adopted?"採用済み内容あり":"未採用"}</strong><p>保存済み下書き · {premiseLabels[p.draft.status]} · {scope(p.draft.scope)}</p><p class="strategy-text">{p.draft.statement}</p>
        <Show when={p.adopted}>{a=><div><p>採用版{a().revision} · {premiseLabels[a().content.status]} · {scope(a().content.scope)}</p><p class="strategy-text">{a().content.statement}</p><p class="strategy-text">採用根拠: {a().content.evidence}</p><For each={a().answers}>{answer=><p>{answer.question}: 採用時 {answerLabels[answer.answer.status]} · {answer.answer.text}</p>}</For></div>}</Show>
      </li>}</For></ul></Show>
      <For each={basis().premise_reviews}>{r=><div><Show when={r.scope_unknown}><p>前提の影響対象不明</p></Show><Show when={r.review_item_ids.length}><p>要確認: {r.review_item_ids.map(itemName).join("、")}</p></Show><Show when={r.missing_item_ids.length}><p>対象明細が欠落: {r.missing_item_ids.join("、")}</p></Show><Show when={r.changed_document_ids.length||r.changed_confirmation_ids.length}><p>採用根拠に変更・欠落あり</p></Show><Show when={r.draft_changed}><p>前提の下書きと採用内容に相違あり</p></Show></div>}</For>
      <h5>確認事項・回答</h5><Show when={basis().confirmations.length} fallback={<p>確認事項は未記録です。</p>}><ul><For each={basis().confirmations}>{c=><li>{c.question} · {c.answer?answerLabels[c.answer.status]:"未回答"}<p class="strategy-text">{c.answer?.text||c.evidence}</p></li>}</For></ul></Show>
      <h5>対象明細</h5><Show when={basis().items.length} fallback={<p>対象明細は未記録です。</p>}><ul><For each={basis().items}>{i=><li>{i.name||i.id}</li>}</For></ul></Show>
    </details>
    <p>確定は作業基準の固定です。積算完了・保留解消・全面確認済みを意味しません。</p>
  </article>;
}

export default function Strategy(props:Props) {
  const [drafts,setDrafts]=createSignal<Record<string,Local>>({});
  const timers=new Map<string,ReturnType<typeof setTimeout>>();
  const keyOf=(project:string,session:string|null)=>JSON.stringify([project,session]);
  const key=()=>keyOf(props.projectId,props.sessionId);
  const local=()=>drafts()[key()]??fresh();
  const change=(patch:Partial<Local>,target=key())=>setDrafts(all=>({...all,[target]:{...(all[target]??fresh()),...patch}}));
  const saved=()=>props.session?.strategy;
  const review=()=>props.session?.strategy_review;
  const input=()=>local().input??fromContent(saved()?.draft.content);
  const content=()=>{
    const current=input(),previous=saved()?.draft.content;
    const result=toContent(current);
    // MCPの有効な保存値（項目内改行や空白）を、未編集の画面表示で組み替えない。
    if(previous&&current.workOrder===fromContent(previous).workOrder)result.work_order=[...previous.work_order];
    return result;
  };
  const dirty=()=>!same(content(),saved()?.draft.content);
  const editable=()=>!props.historical&&!!props.session&&props.session.id===props.sessionId&&props.state?.target.session_id===props.sessionId&&props.state.current.revision===props.session.revision;
  const edit=(patch:Partial<Input>)=>change({input:{...input(),...patch},message:""});
  const send=(attempt:Attempt)=>{
    if(!window.ipc||!editable())return;
    const target=keyOf(attempt.project_id,attempt.session_id);
    clearTimeout(timers.get(target));change({attempt,readAtSend:props.state??null,busy:true,error:"",message:""},target);
    timers.set(target,setTimeout(()=>{if(drafts()[target]?.attempt?.request_id===attempt.request_id)change({busy:false,error:"保存結果が不明です。同じ操作を照合してください。"},target);},15000));
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"strategy_update",...attempt}}));
  };
  const save=(kind:StrategyRequest["intent"]["kind"])=>{
    if(!editable()||!props.state||local().attempt)return;
    send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{target:{...props.state.target},expected:{...props.state.current},operation_id:confirmationId(),intent:{kind,reason:kind==="strategy.save"?"方針の下書きと上流状態を保存":"保存済み方針を作業基準として明示確定",data:kind==="strategy.save"?{content:content()}:{}}}});
  };
  const receive=(event:Event)=>{
    const reply=(event as CustomEvent).detail;if(!reply)return;
    const target=keyOf(reply.project_id,reply.session_id),old=drafts()[target],attempt=old?.attempt;
    if(!attempt||reply.request_id!==attempt.request_id||reply.operation_id!==attempt.request.operation_id)return;
    clearTimeout(timers.get(target));
    if(reply.error){change({busy:false,error:String(reply.error)},target);return;}
    if(!reply.receipt||reply.receipt.target?.project_id!==attempt.request.target.project_id||reply.receipt.target?.session_id!==attempt.session_id){change({busy:false,error:"保存結果の対象が一致しません。同じ操作を照合してください。"},target);return;}
    const content=attempt.request.intent.data.content;
    const submitted=content?fromContent(content):null;
    const matchesInput=content&&old.input&&(same(toContent(old.input),content)||(submitted&&old.input.summary===submitted.summary&&old.input.workOrder===submitted.workOrder&&old.input.holdPolicy===submitted.holdPolicy));
    change({input:matchesInput?null:old.input,attempt:null,busy:false,error:"",message:content?"下書きを保存しました。確定は別操作です。":"作業基準を確定しました。未解決事項と数量・金額はそのままです。"},target);
    if(key()===target&&!props.historical)props.onReload();
  };
  window.addEventListener("gfp:strategy-saved",receive);
  onCleanup(()=>{window.removeEventListener("gfp:strategy-saved",receive);for(const timer of timers.values())clearTimeout(timer);});
  return <section class="estimate-workspace-card estimate-strategy" hidden={!props.visible||!props.session} aria-label="方針の下書きと作業基準">
    <style>{`.estimate-strategy[hidden]{display:none}.estimate-strategy{margin-block:16px}.estimate-strategy h3{margin:0}.estimate-strategy .strategy-snapshot{border:1px solid var(--color-border-default,#666);border-radius:8px;padding:16px;margin-block:14px}.estimate-strategy .strategy-form{display:grid;gap:12px;max-width:780px}.estimate-strategy label{display:grid;gap:6px}.estimate-strategy textarea{font:inherit;color:inherit;background:transparent;border:1px solid var(--color-border-default,#666);border-radius:6px;padding:8px;min-height:70px;resize:vertical}.estimate-strategy .strategy-actions{display:flex;flex-wrap:wrap;gap:8px;margin-block:10px}.estimate-strategy .strategy-text{white-space:pre-wrap;overflow-wrap:anywhere}.estimate-strategy .strategy-warning{color:var(--color-text-warning,#dfaa61)}`}</style>
    <h3>後続へ渡す方針をまとめる</h3><p>資料・条件・確認待ちと作業順を一緒に保存し、保存済みの内容を明示的に確定します。</p>
    <Show when={props.historical}><p>この版の方針は閲覧専用です。</p></Show>
    <Show when={local().message}><p role="status">{local().message}</p></Show><Show when={local().busy}><p role="status">方針を保存中…</p></Show><Show when={local().error}><p role="alert">{local().error}</p></Show>
    <Show when={local().attempt&&!local().busy&&editable()}><div class="strategy-actions">
      <CUButton size="s" variant="outline" onClick={()=>send({...local().attempt!,request_id:requestId()})}>方針の同じ操作を照合</CUButton>
      <CUButton size="s" variant="ghost" onClick={props.onReload}>方針の現在版を読み直す</CUButton>
      <Show when={props.state&&props.state!==local().readAtSend}><CUButton size="s" variant="ghost" onClick={()=>change({attempt:null,error:"",message:"元の操作を取り消した意味ではありません。保存内容と入力を確認してから新しく保存してください。"})}>方針の入力を保持して新しい操作を準備</CUButton></Show>
    </div></Show>
    <Show when={saved()} fallback={<p>方針は未記録です。</p>}>{s=><>
      <Show when={s().confirmed} fallback={<p>確定した作業基準はありません。</p>}>{c=><Snapshot draft={c().draft} revision={c().revision} diff={review()?.confirmed} onOpen={props.onOpen}/>}</Show>
      <Show when={review()?.draft_changed}><p>保存済み下書きは確定基準と異なります。再確定までは確定基準を保持します。</p></Show>
      <Snapshot draft={s().draft} diff={review()?.draft} onOpen={props.onOpen}/>
    </>}</Show>
    <Show when={editable()}><form class="strategy-form" onSubmit={e=>{e.preventDefault();save("strategy.save");}}>
      <label>方針の本文<textarea aria-label="方針の本文" required maxlength={32000} value={input().summary} disabled={local().busy} onInput={e=>edit({summary:e.currentTarget.value})}/></label>
      <label>作業順（1行に1つ）<textarea aria-label="方針の作業順" required value={input().workOrder} disabled={local().busy} onInput={e=>edit({workOrder:e.currentTarget.value})}/></label>
      <label>保留の扱い<textarea aria-label="方針の保留の扱い" required maxlength={32000} value={input().holdPolicy} disabled={local().busy} onInput={e=>edit({holdPolicy:e.currentTarget.value})}/></label>
      <p>{dirty()?"未保存の入力があります。保存してから確定してください。":"保存済みの本文を表示しています。上流を確認したら、同じ本文でも基準を再保存できます。"}</p>
      <div class="strategy-actions"><CUButton type="submit" size="s" variant="outline" disabled={!!local().attempt||!input().summary.trim()||!input().holdPolicy.trim()||!toContent(input()).work_order.length}>方針の下書きを保存</CUButton>
        <CUButton type="button" size="s" variant="secondary" disabled={!!local().attempt||!saved()||dirty()||!review()||strategyChanged(review()?.draft)} onClick={()=>save("strategy.confirm")}>保存済み方針を確定</CUButton></div>
      <p>未採用・仮条件・保留・対象不明・未回答も、その状態で基準に残ります。確定しても解消しません。</p>
    </form></Show>
  </section>;
}
