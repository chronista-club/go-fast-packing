import { createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import type { SessionView } from "../estimate";
import { answerLabels, confirmationId, type Answer, type AnswerStatus, type ConfirmationRequest, type ConfirmationState } from "../confirmations";
import { requestId } from "../../../integrations/agent-chat/ai-settings";

interface Props {
  projectId:string; sessionId:string|null; session:SessionView|null;
  state?:ConfirmationState|null; error?:string|null; historical:boolean;
  onReload:()=>void; onAsk:(text:string)=>void;
}
interface Attempt {project_id:string;session_id:string;request_id:string;request:ConfirmationRequest}
interface Draft {question:string;evidence:string;items:string[];answers:Record<string,Answer>;attempt:Attempt|null;busy:boolean;message:string;error:string}
const fresh = ():Draft => ({question:"",evidence:"",items:[],answers:{},attempt:null,busy:false,message:"",error:""});

export default function Confirmations(props:Props) {
  const [drafts,setDrafts] = createSignal<Record<string,Draft>>({});
  const timers = new Map<string,ReturnType<typeof setTimeout>>();
  const keyOf = (project:string,session:string|null) => JSON.stringify([project,session]);
  const key = () => keyOf(props.projectId,props.sessionId);
  const draft = () => drafts()[key()] ?? fresh();
  const change = (patch:Partial<Draft>, target=key()) => setDrafts(all=>({...all,[target]:{...(all[target]??fresh()),...patch}}));
  const editable = () => !props.historical && props.session != null && props.state?.target.session_id === props.sessionId && Number.isSafeInteger(props.state?.current.revision);
  const send = (attempt:Attempt) => {
    if (!window.ipc || !editable()) return;
    const target=keyOf(attempt.project_id,attempt.session_id);
    clearTimeout(timers.get(target));
    change({attempt,busy:true,message:"",error:""},target);
    timers.set(target,setTimeout(()=>{
      if (drafts()[target]?.attempt?.request_id !== attempt.request_id) return;
      change({busy:false,error:"保存結果を確認できませんでした。同じ操作で保存結果を照合できます。"},target);
    },15000));
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"confirmation_update",...attempt}}));
  };
  const save = (kind:ConfirmationRequest["intent"]["kind"], data:Record<string,unknown>) => {
    const state=props.state;
    if (!state || !editable() || draft().busy) return;
    send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{
      target:{...state.target},expected:{...state.current},operation_id:confirmationId(),
      intent:{kind,reason:kind === "confirmation.add" ? "確認事項を記録" : "回答原文を記録・訂正",data},
    }});
  };
  const receive = (event:Event) => {
    const reply=(event as CustomEvent).detail;
    if (!reply) return;
    const target=keyOf(reply.project_id,reply.session_id);
    const old=drafts()[target], attempt=old?.attempt;
    if (!attempt || attempt.request_id !== reply.request_id || attempt.request.operation_id !== reply.operation_id) return;
    clearTimeout(timers.get(target));
    if (reply.error) {
      change({busy:false,error:String(reply.error),message:""},target);return;
    }
    const receipt=reply.receipt;
    if (!receipt || receipt.target?.project_id !== attempt.request.target.project_id || receipt.target?.session_id !== attempt.session_id) {
      change({busy:false,error:"保存結果の対象が一致しません。再読込して確認してください。"},target);return;
    }
    const data=attempt.request.intent.data;
    const patch:Partial<Draft>={busy:false,attempt:null,error:"",message:"保存しました。"};
    if (attempt.request.intent.kind === "confirmation.add" && old.question === data.question && old.evidence === data.evidence && JSON.stringify(old.items) === JSON.stringify(data.item_ids)) {
      Object.assign(patch,{question:"",evidence:"",items:[]});
    }
    if (attempt.request.intent.kind === "confirmation.answer") {
      const id=String(data.id), answers={...old.answers};
      if (JSON.stringify(answers[id]) === JSON.stringify(data.answer)) { delete answers[id];patch.answers=answers; }
    }
    change(patch,target);
    if (key() === target && !props.historical) props.onReload();
  };
  window.addEventListener("gfp:confirmation-saved",receive);
  onCleanup(()=>{window.removeEventListener("gfp:confirmation-saved",receive);for(const timer of timers.values())clearTimeout(timer);});
  const answer = (id:string, saved:Answer|null):Answer => draft().answers[id] ?? saved ?? {text:"",status:"recorded"};
  const editAnswer = (id:string, saved:Answer|null, patch:Partial<Answer>) => change({answers:{...draft().answers,[id]:{...answer(id,saved),...patch}}});

  return <Show when={props.session}>{session => <section class="estimate-workspace-card estimate-confirmations" aria-label="確認事項と回答">
    <div class="estimate-confirmations-title"><h3>確認事項と回答</h3><span>{session().confirmations?.length ?? 0}件</span></div>
    <p>回答の記録だけでは、条件の採用や数量の確定にはなりません。</p>
    <Show when={draft().message}><p role="status">{draft().message}</p></Show>
    <Show when={draft().busy}><p role="status">確認事項を保存中…</p></Show>
    <Show when={draft().error}><p role="alert" class="sources-error">{draft().error}</p></Show>
    <Show when={draft().attempt && !draft().busy && editable()}>
      <div class="estimate-confirmations-actions">
        <CUButton variant="outline" size="s" onClick={()=>send({...draft().attempt!,request_id:requestId()})}>同じ操作で保存結果を照合</CUButton>
        <CUButton variant="ghost" size="s" onClick={props.onReload}>現在版を読み直す</CUButton>
      </div>
    </Show>
    <Show when={!props.historical && props.error}><p class="sources-error">保存情報を取得できません: {props.error}</p></Show>
    <Show when={editable()}>
      <details class="estimate-confirmation-editor"><summary>確認事項を追加</summary>
      <form class="estimate-confirmation-form" onSubmit={e=>{e.preventDefault();save("confirmation.add",{id:confirmationId(),question:draft().question,evidence:draft().evidence,item_ids:[...draft().items]});}}>
        <label>確認したい内容<textarea aria-label="確認したい内容" required maxlength={8000} value={draft().question} disabled={draft().busy} onInput={e=>change({question:e.currentTarget.value,message:""})}/></label>
        <label>根拠メモ<textarea aria-label="根拠メモ" maxlength={8000} placeholder="図面名・頁・記載の違いなど" value={draft().evidence} disabled={draft().busy} onInput={e=>change({evidence:e.currentTarget.value,message:""})}/></label>
        <Show when={session().items.length}><label>影響する明細<select multiple aria-label="影響する明細" disabled={draft().busy} onChange={e=>change({items:Array.from(e.currentTarget.selectedOptions,o=>o.value)})}>
          <For each={session().items}>{item=><option value={item.id} selected={draft().items.includes(item.id)}>{item.name || item.id}</option>}</For>
        </select><small>必要な明細だけ選択できます。</small></label></Show>
        <CUButton type="submit" variant="outline" size="s" disabled={draft().busy || !draft().question.trim()}>確認事項を保存</CUButton>
      </form>
      </details>
    </Show>
    <Show when={props.historical}><p>この版の確認事項は閲覧専用です。</p></Show>
    <Show when={session().confirmations?.length} fallback={<p class="estimate-workspace-muted">保存された確認事項はありません。</p>}>
      <ul class="estimate-confirmation-list"><For each={session().confirmations}>{record=><li id={`confirmation-${record.id}`}>
        <div class="estimate-confirmations-title"><strong>{record.question}</strong><span class="estimate-confirmation-status">{record.answer ? answerLabels[record.answer.status] : "未回答"}</span></div>
        <Show when={record.evidence}><p class="estimate-note-body">{record.evidence}</p></Show>
        <Show when={record.item_ids.length}><p>関連明細: {record.item_ids.map(id=>session().items.find(i=>i.id===id)?.name || `${id}（参照先なし）`).join("、")}</p></Show>
        <Show when={record.answer}><blockquote class="estimate-note-body">{record.answer!.text}</blockquote></Show>
        <CUButton variant="ghost" size="s" onClick={()=>props.onAsk(`確認事項ID: ${record.id}\n確認したい内容: ${record.question}\n根拠メモ: ${record.evidence}\n回答: ${record.answer?.text ?? "未回答"}\n回答状態: ${record.answer ? answerLabels[record.answer.status] : "未回答"}\n\nこの確認事項を相談したい。回答の記録を条件採用や数量確定として扱わないで。`)}>この確認事項を相談する</CUButton>
        <Show when={editable()}><details class="estimate-confirmation-editor"><summary>回答を記録・訂正</summary><form class="estimate-confirmation-form" onSubmit={e=>{e.preventDefault();save("confirmation.answer",{id:record.id,answer:{...answer(record.id,record.answer)}});}}>
          <label>回答原文<textarea aria-label="回答原文" required maxlength={8000} disabled={draft().busy} value={answer(record.id,record.answer).text} onInput={e=>editAnswer(record.id,record.answer,{text:e.currentTarget.value})}/></label>
          <label>回答の状態<select aria-label="回答の状態" disabled={draft().busy} value={answer(record.id,record.answer).status} onChange={e=>editAnswer(record.id,record.answer,{status:e.currentTarget.value as AnswerStatus})}>
            <For each={Object.entries(answerLabels)}>{([value,label])=><option value={value}>{label}</option>}</For>
          </select></label>
          <CUButton type="submit" variant="outline" size="s" disabled={draft().busy || !answer(record.id,record.answer).text.trim()}>回答を保存</CUButton>
        </form></details></Show>
      </li>}</For></ul>
    </Show>
  </section>}</Show>;
}
