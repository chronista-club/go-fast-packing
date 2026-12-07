import { createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { answerLabels, confirmationId, type ConfirmationState } from "../confirmations";
import { emptyPremise, premiseLabels, type PremiseContent, type PremiseRequest, type PremiseStatus } from "../premises";
import type { SessionView, SourceRefView } from "../estimate";
import { requestId } from "../../../integrations/agent-chat/ai-settings";

interface Props {
  projectId:string;sessionId:string|null;session:SessionView|null;state?:ConfirmationState|null;
  historical:boolean;visible:boolean;onReload:()=>void;onAsk:(text:string)=>void;
  onOpen:(ref:SourceRefView,filename:string,revision:number)=>void;
}
interface Attempt {project_id:string;session_id:string;request_id:string;request:PremiseRequest}
interface PlanDraft {
  selected:string;edits:Record<string,PremiseContent>;readAtSend:ConfirmationState|null;attempt:Attempt|null;busy:boolean;error:string;message:string;
}
const fresh=():PlanDraft=>({selected:"new",edits:{},readAtSend:null,attempt:null,busy:false,error:"",message:""});
const clone=<T,>(value:T):T=>JSON.parse(JSON.stringify(value));
export default function Premises(props:Props) {
  const [drafts,setDrafts]=createSignal<Record<string,PlanDraft>>({});
  const timers=new Map<string,ReturnType<typeof setTimeout>>();
  const keyOf=(project:string,session:string|null)=>JSON.stringify([project,session]);
  const key=()=>keyOf(props.projectId,props.sessionId);
  const local=()=>drafts()[key()]??fresh();
  const change=(patch:Partial<PlanDraft>,target=key())=>setDrafts(all=>({...all,[target]:{...(all[target]??fresh()),...patch}}));
  const records=()=>props.session?.premises??[];
  const saved=()=>records().find(p=>p.id===local().selected);
  const content=()=>local().edits[local().selected]??saved()?.draft??emptyPremise();
  const dirty=()=>JSON.stringify(content())!==JSON.stringify(saved()?.draft);
  const editable=()=>!props.historical && !!props.session && props.session.id===props.sessionId
    && props.state?.target.session_id===props.sessionId && props.state.current.revision===props.session.revision;
  const edit=(patch:Partial<PremiseContent>)=>change({edits:{...local().edits,[local().selected]:{...content(),...patch}},message:""});
  const send=(attempt:Attempt)=>{
    if(!window.ipc||!editable())return;
    const target=keyOf(attempt.project_id,attempt.session_id);
    clearTimeout(timers.get(target));change({attempt,readAtSend:props.state??null,busy:true,error:"",message:""},target);
    timers.set(target,setTimeout(()=>{
      if(drafts()[target]?.attempt?.request_id===attempt.request_id)
        change({busy:false,error:"保存結果が不明です。同じ操作を照合してください。"},target);
    },15000));
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"premise_update",...attempt}}));
  };
  const save=(kind:PremiseRequest["intent"]["kind"],id:string,data?:PremiseContent)=>{
    if(!editable()||!props.state||local().attempt)return;
    send({project_id:props.projectId,session_id:props.sessionId!,request_id:requestId(),request:{
      target:{...props.state.target},expected:{...props.state.current},operation_id:confirmationId(),
      intent:{kind,reason:kind==="premise.save"?"前提の下書きを保存":"保存済み前提を明示採用",data:{id,...(data?{draft:clone(data)}:{})}},
    }});
  };
  const saveDraft=()=>{
    const id=local().selected==="new"?confirmationId():local().selected;
    const data=clone(content());
    const edits={...local().edits};if(local().selected==="new")delete edits.new;
    // 固定IDを保存し、応答喪失時にも同じ入力で照合する。
    change({selected:id,edits:{...edits,[id]:data}});
    save("premise.save",id,data);
  };
  const receive=(event:Event)=>{
    const reply=(event as CustomEvent).detail;if(!reply)return;
    const target=keyOf(reply.project_id,reply.session_id),old=drafts()[target],attempt=old?.attempt;
    if(!attempt||reply.request_id!==attempt.request_id||reply.operation_id!==attempt.request.operation_id)return;
    clearTimeout(timers.get(target));
    if(reply.error){change({busy:false,error:String(reply.error)},target);return;}
    if(!reply.receipt||reply.receipt.target?.project_id!==attempt.request.target.project_id||reply.receipt.target?.session_id!==attempt.session_id){
      change({busy:false,error:"保存結果の対象が一致しません。同じ操作を照合してください。"},target);return;
    }
    const edits={...old.edits},data=attempt.request.intent.data;
    if(data.draft&&JSON.stringify(edits[data.id])===JSON.stringify(data.draft))delete edits[data.id];
    change({edits,attempt:null,busy:false,error:"",message:attempt.request.intent.kind==="premise.save"?"下書きを保存しました。採用は別操作です。":"採用しました。対象の明細は要確認です。数量・金額は変えていません。"},target);
    if(key()===target&&!props.historical)props.onReload();
  };
  window.addEventListener("gfp:premise-saved",receive);
  onCleanup(()=>{window.removeEventListener("gfp:premise-saved",receive);for(const t of timers.values())clearTimeout(t);});
  const itemName=(id:string)=>props.session?.items.find(i=>i.id===id)?.name||`${id}（参照先なし）`;
  const scopeLabel=(scope:PremiseContent["scope"])=>scope.kind==="session"?"案全体（追加明細も要確認）":scope.kind==="unspecified"?"適用先未特定":scope.ids.map(itemName).join("、");
  const sourceEdit=(index:number,patch:Partial<SourceRefView>)=>edit({sources:content().sources.map((s,i)=>i===index?{...s,...patch}:s)});
  return <section hidden={!props.visible||!props.session} class="estimate-workspace-card estimate-premises" aria-label="前提の下書きと採用">
    <style>{`.estimate-premises {margin-block:16px}.estimate-premises[hidden]{display:none}.estimate-premises h3{margin:0}.estimate-premises .premise-list{list-style:none;padding:0;display:grid;gap:16px}.estimate-premises .premise-record{border:1px solid var(--color-border-default,#555);border-radius:10px;padding:16px}.estimate-premises .premise-form{display:grid;gap:12px;max-width:780px}.estimate-premises label{display:grid;gap:6px}.estimate-premises textarea,.estimate-premises input,.estimate-premises select{font:inherit;color:inherit;background:transparent;border:1px solid var(--color-border-default,#666);border-radius:6px;padding:8px;min-width:0;max-width:100%}.estimate-premises textarea{min-height:70px;resize:vertical}.estimate-premises input[type=checkbox]{width:auto}.estimate-premises .premise-check{display:flex;gap:8px;align-items:baseline}.estimate-premises .premise-actions{display:flex;gap:8px;flex-wrap:wrap;margin-block:10px}.estimate-premises .premise-source{display:flex;gap:8px;flex-wrap:wrap;align-items:end}.estimate-premises .premise-source label{flex:1;min-width:100px}.estimate-premises .premise-badge{font-size:.85em;border:1px solid currentColor;border-radius:5px;padding:2px 7px}.estimate-premises .premise-warning{color:var(--color-text-warning,#dfaa61)}.estimate-premises blockquote{white-space:pre-wrap;margin:10px 0;padding-left:12px;border-left:3px solid currentColor}.estimate-premises .premise-snapshot{background:var(--color-surface-bg-subtle,transparent);padding:12px;border-radius:6px}.estimate-premises .premise-text{white-space:pre-wrap;overflow-wrap:anywhere}`}</style>
    <h3>前提を整理する</h3><p>下書きと採用内容を分けて保存します。採用後も数量・金額は変わりません。</p>
    <Show when={props.historical}><p>この版の前提は閲覧専用です。</p></Show>
    <Show when={local().message}><p role="status">{local().message}</p></Show>
    <Show when={local().busy}><p role="status">前提を保存中…</p></Show>
    <Show when={local().error}><p role="alert">{local().error}</p></Show>
    <Show when={local().attempt&&!local().busy&&editable()}><div class="premise-actions">
      <CUButton variant="outline" size="s" onClick={()=>send({...local().attempt!,request_id:requestId()})}>前提の同じ操作を照合</CUButton>
      <CUButton variant="ghost" size="s" onClick={props.onReload}>前提の現在版を読み直す</CUButton>
      <Show when={props.state && props.state!==local().readAtSend}>
        <CUButton variant="ghost" size="s" onClick={()=>change({attempt:null,error:"",message:"元の操作を取り消した意味ではありません。現在の保存内容と入力を確認してから新しく保存してください。"})}>入力を保持して新しい操作を準備</CUButton>
      </Show>
    </div></Show>
    <Show when={records().length} fallback={<p>前提は未記録です。既存メモや回答は自動採用しません。</p>}>
      <ul class="premise-list"><For each={records()}>{record=>{
        const review=()=>props.session?.premise_reviews?.find(r=>r.premise_id===record.id);
        return <li class="premise-record">
          <h4>{record.draft.title} <span class="premise-badge">{record.adopted?"採用済み内容あり":"未採用"}</span></h4>
          <p>保存済み下書き · {premiseLabels[record.draft.status]} · {scopeLabel(record.draft.scope)}</p>
          <p class="premise-text">{record.draft.statement}</p>
          <Show when={record.adopted}>{adopted=><div class="premise-snapshot">
            <strong>採用済み · 版{adopted().revision} · {premiseLabels[adopted().content.status]}</strong>
            <p>{scopeLabel(adopted().content.scope)} · {adopted().content.application||"適用箇所の説明未記録"}</p>
            <blockquote>{adopted().content.statement}</blockquote><p class="premise-text">判断根拠: {adopted().content.evidence}</p>
            <For each={adopted().answers}>{a=><div><a href={`#confirmation-${a.id}`}>{a.question}</a> · 採用時: {answerLabels[a.answer.status]}<blockquote>{a.answer.text}</blockquote></div>}</For>
            <For each={adopted().documents}>{d=><p>{d.filename} · p{d.source.page} · 採用時の資料
              <CUButton size="s" variant="ghost" onClick={()=>props.onOpen(d.source,d.filename,adopted().revision)}>採用時の出典を開く</CUButton>
            </p>}</For>
            <p>資料の実体はPDFを開いて確認してください。参照情報に差がなくても、取得済み・内容一致とは限りません。</p>
          </div>}</Show>
          <Show when={review()?.draft_changed}><p class="premise-warning">保存済み下書きは採用内容と異なります。</p></Show>
          <Show when={review()?.scope_unknown||record.review_scope_unknown}><p class="premise-warning">影響範囲は未特定です。確認対象をすべて把握した状態ではありません。</p></Show>
          <Show when={(review()?.review_item_ids??record.review_item_ids).length}><p class="premise-warning">要確認: {(review()?.review_item_ids??record.review_item_ids).map(itemName).join("、")}</p></Show>
          <Show when={review()?.changed_confirmation_ids.length||review()?.changed_document_ids.length}><p class="premise-warning">採用後の回答・資料参照に変更または欠落があります。採用時の根拠は保持しています。再確認してください。</p></Show>
          <div class="premise-actions"><Show when={editable()}>
            <CUButton size="s" variant="outline" disabled={local().busy} onClick={()=>change({selected:record.id,message:""})}>下書きを編集</CUButton>
            <CUButton size="s" variant="outline" disabled={!!local().attempt||record.draft.status==="on_hold"||!!local().edits[record.id]&&JSON.stringify(local().edits[record.id])!==JSON.stringify(record.draft)} onClick={()=>save("premise.adopt",record.id)}>保存済み下書きを採用</CUButton>
          </Show><CUButton size="s" variant="ghost" onClick={()=>props.onAsk(`前提: ${record.draft.title}\n下書き: ${record.draft.statement}\n採用内容: ${record.adopted?.content.statement??"未採用"}\n適用範囲: ${scopeLabel(record.draft.scope)}\n\n条件と根拠・確認待ちを相談したい。数量や金額はまだ変えないで。`)}>この前提を相談する</CUButton></div>
        </li>;
      }}</For></ul>
    </Show>
    <Show when={editable()}>
      <div class="premise-actions"><CUButton size="s" variant="ghost" disabled={local().busy} onClick={()=>change({selected:"new",message:""})}>新しい前提</CUButton><span>{local().selected==="new"?"新規の下書き":saved()?.draft.title??"保存結果を確認中"} · {dirty()?"未保存の入力あり":"保存内容を表示"}</span></div>
      <form class="premise-form" onSubmit={e=>{e.preventDefault();saveDraft();}}>
        <label>見出し<input aria-label="前提の見出し" required maxlength={8000} value={content().title} disabled={local().busy} onInput={e=>edit({title:e.currentTarget.value})}/></label>
        <label>条件・仮定の内容<textarea aria-label="前提の内容" required maxlength={8000} value={content().statement} disabled={local().busy} onInput={e=>edit({statement:e.currentTarget.value})}/></label>
        <label>適用箇所<input aria-label="前提の適用箇所" maxlength={8000} value={content().application} disabled={local().busy} onInput={e=>edit({application:e.currentTarget.value})}/></label>
        <label>状態<select aria-label="前提の状態" value={content().status} disabled={local().busy} onChange={e=>edit({status:e.currentTarget.value as PremiseStatus})}><For each={Object.entries(premiseLabels)}>{([v,label])=><option value={v}>{label}</option>}</For></select></label>
        <label>適用範囲<select aria-label="前提の適用範囲" value={content().scope.kind} disabled={local().busy} onChange={e=>edit({scope:e.currentTarget.value==="items"?{kind:"items",ids:[]}:{kind:e.currentTarget.value as "session"|"unspecified"}})}><option value="unspecified">未特定</option><option value="session">案全体</option><option value="items">明細を指定</option></select></label>
        <Show when={content().scope.kind==="items"}><fieldset><legend>対象明細</legend><For each={props.session?.items}>{item=><label class="premise-check"><input type="checkbox" disabled={local().busy} checked={content().scope.kind==="items"&&(content().scope as {ids:string[]}).ids.includes(item.id)} onChange={e=>{const ids=(content().scope as {ids:string[]}).ids;edit({scope:{kind:"items",ids:e.currentTarget.checked?[...ids,item.id]:ids.filter(id=>id!==item.id)}});}}/>{item.name||item.id}</label>}</For></fieldset></Show>
        <label>根拠・判断理由<textarea aria-label="前提の根拠" maxlength={8000} value={content().evidence} disabled={local().busy} onInput={e=>edit({evidence:e.currentTarget.value})}/><small>採用時は判断理由が必要です。</small></label>
        <fieldset><legend>根拠とする確認事項・回答</legend><Show when={props.session?.confirmations?.length} fallback={<p>確認事項は未記録です。</p>}><For each={props.session?.confirmations}>{c=><label class="premise-check"><input type="checkbox" disabled={local().busy} checked={content().confirmation_ids.includes(c.id)} onChange={e=>edit({confirmation_ids:e.currentTarget.checked?[...content().confirmation_ids,c.id]:content().confirmation_ids.filter(id=>id!==c.id)})}/>{c.question} · {c.answer?answerLabels[c.answer.status]:"未回答（採用不可）"}</label>}</For></Show></fieldset>
        <fieldset><legend>資料の出典</legend><p>資料・ページを変えると、その出典の図番・領域・メモを外します。</p><For each={content().sources} keyed={false}>{(ref,index)=><div class="premise-source"><label>資料<select aria-label="前提の資料" disabled={local().busy} value={ref().document_id} onChange={e=>sourceEdit(index,{document_id:e.currentTarget.value,page:1,region:null,drawing_no:null,note:null})}><option value="">選択してください</option><For each={props.session?.documents}>{d=><option value={d.id}>{d.filename||d.id}</option>}</For></select></label><label>ページ<input aria-label="前提のページ" type="number" min="1" step="1" value={ref().page} disabled={local().busy} onInput={e=>sourceEdit(index,{page:Number(e.currentTarget.value),region:null,drawing_no:null,note:null})}/></label><CUButton size="s" variant="ghost" disabled={local().busy} onClick={()=>edit({sources:content().sources.filter((_,i)=>i!==index)})}>出典を外す</CUButton></div>}</For><CUButton size="s" variant="ghost" disabled={local().busy} onClick={()=>edit({sources:[...content().sources,{document_id:props.session?.documents[0]?.id??"",page:1,region:null,drawing_no:null,note:null}]})}>出典を追加</CUButton></fieldset>
        <CUButton type="submit" size="s" variant="outline" disabled={!!local().attempt||!content().title.trim()||!content().statement.trim()||!dirty()}>下書きを保存</CUButton>
        <p>下書きを保存してから、一覧の「保存済み下書きを採用」で採用します。保留中は採用できません。</p>
      </form>
    </Show>
  </section>;
}
