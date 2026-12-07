/** 同じ案件の資料・図面タスク・積算タスクをつなぐ作業場。 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { requestId } from "../../integrations/agent-chat/ai-settings";
import type { ScreenKind, PhaseFacts } from "../../apps/estimate/phases";
import type { SourcesEvent } from "../sources";
import { drawingDocsOf, pageKey, type PageEvent } from "../../apps/estimate/estimate";
import { emptyWorkflow, projectFlowOverview, receiveWorkflow, sourcesQuickPrompt, taskPrompt, type TaskDraft, type TaskSource, type ToolKind, type WorkflowEvent, type WorkflowState, type WorkTask } from "../workflow";
import DrawingPane from "./DrawingPane";
import PlanPane from "../../apps/cad/components/PlanPane";
import { currentDocument, type PlanView } from "../../apps/cad/plan";
import { cadMessage, cadQuickAction } from "../../apps/cad/workspace";

interface Props {
  renderEstimate: (workTasks: JSX.Element) => JSX.Element;
  /** CAD の作業場（design 39）。渡されたら図面タスクを折りたたみとして作業場の中へ置く。無ければ従来の図面タスク画面 */
  renderCad?: (workTasks: JSX.Element) => JSX.Element;
  projectId: string | null; projectName: string | null; screen: ScreenKind;
  sources: SourcesEvent | null; pages: Map<string, PageEvent | null>;
  /** 図面文書の描画（design 16、`gfp:plan`） */
  plan: PlanView;
  /** 案件全体の事実（資料・積算案・納品台帳） */
  facts?: PhaseFacts;
  onNavigate: (screen: ScreenKind) => void;
  onOpenEstimateSession?: (sessionId: string) => void;
  onRenderPage: (file: string, page: number) => void;
  onRetryPage: (file: string, page: number) => void;
  onAskCompanion: (prompt: string) => void;
  onAsk?: (prompt: string) => boolean;
}
interface Editor { id: string | null; draft: TaskDraft; dirty: boolean }
const editorFor = (tool: ToolKind): Editor => ({id:null,dirty:false,draft:{tool,title:"",instructions:"",status:"todo",source:null,origin_task_id:null}});
const labels = {todo:"未着手",doing:"進行中",done:"完了"};

export default function ProjectWorkflow(props: Props) {
  const [states, setStates] = createSignal<Record<string, WorkflowState>>({});
  const [editors, setEditors] = createSignal<Record<string, Editor>>({});
  const [taskPanels, setTaskPanels] = createSignal<Record<string, boolean>>({});
  const taskPanelOpen = () => taskPanels()[props.projectId ?? ""] ?? false;
  const setTaskPanelOpen = (open: boolean) => setTaskPanels(all => ({...all,[props.projectId ?? ""]:open}));
  const [zoom, setZoom] = createSignal<"fit" | "actual">("fit");
  const tool = (): ToolKind => ["estimate-tool", "estimate-v2"].includes(props.screen) ? "estimate" : "cad";
  const key = () => `${props.projectId}:${tool()}`;
  const editor = () => editors()[key()] ?? editorFor(tool());
  const state = () => states()[props.projectId ?? ""] ?? emptyWorkflow();
  const data = () => state().data;
  const snapshot = () => props.sources?.snapshot ?? null;
  const tasks = () => data()?.ledger.tasks ?? [];
  const visibleTasks = () => tasks().filter(t => t.tool === tool());
  const savedTask = () => tasks().find(t => t.id === editor().id);
  const docs = createMemo(() => drawingDocsOf(null, snapshot()));
  const source = () => editor().draft.source;
  const isPdf = () => docs().some(d => d.file === source()?.file);
  const sourceChanged = () => {
    const ref = source();
    if (!ref || !snapshot()) return false;
    const current = snapshot()?.files.find(f => f.path === ref.file);
    return !current || (ref.sha256 != null && current.sha256 != null && ref.sha256 !== current.sha256);
  };
  const edit = (change: Partial<TaskDraft>) => setEditors(all => ({...all,[key()]:{...editor(),dirty:true,draft:{...editor().draft,...change}}}));
  const select = (task: WorkTask) => {
    if (editor().dirty || editors()[`${props.projectId}:${task.tool}`]?.dirty || state().pending) return;
    setEditors(all => ({...all,[`${props.projectId}:${task.tool}`]:{id:task.id,dirty:false,draft:{tool:task.tool,title:task.title,instructions:task.instructions,status:task.status,source:task.source,origin_task_id:task.origin_task_id}}}));
    // 作業場の中の折りたたみに入るタスクは、選んだときに欄を開く（積算v2、CAD の作業場）。
    if (task.tool === "estimate" || (task.tool === "cad" && props.renderCad)) setTaskPanelOpen(true);
    props.onNavigate(task.tool === "cad" ? "cad" : "estimate-v2");
  };
  const pendingSaves = new Map<string, {key: string; id: string | null}>();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  function request(action: Record<string, unknown>, saving = false) {
    const project = props.projectId;
    if (!project || state().pending) return;
    const id = requestId();
    if (!window.ipc) {
      setStates(all => ({...all,[project]:{...(all[project] ?? emptyWorkflow()),error:"GFP デスクトップアプリで利用できます。"}}));
      return;
    }
    if (saving) pendingSaves.set(id,{key:key(),id:editor().id});
    setStates(all => ({...all,[project]:{...(all[project] ?? emptyWorkflow()),pending:id,error:null}}));
    timers.set(id,setTimeout(() => {
      pendingSaves.delete(id); timers.delete(id);
      setStates(all => all[project]?.pending !== id ? all : ({...all,[project]:{...all[project],pending:null,error:"保存・読込の結果を確認できません。再読込して確認してください。"}}));
    },15000));
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"workflow",project_id:project,request_id:id,action}}));
  }
  const receive = (e: Event) => {
    const event = (e as CustomEvent<WorkflowEvent>).detail;
    const previous = states()[event.project_id];
    if (!previous || previous.pending !== event.request_id) return;
    clearTimeout(timers.get(event.request_id)); timers.delete(event.request_id);
    setStates(all => ({...all,[event.project_id]:receiveWorkflow(previous,event.project_id,event)}));
    const saved = pendingSaves.get(event.request_id); pendingSaves.delete(event.request_id);
    if (saved && event.data && !event.error) {
      const task = saved.id ? event.data.ledger.tasks.find(t => t.id === saved.id) : event.data.ledger.tasks.at(-1);
      if (task) setEditors(all => ({...all,[saved.key]:{id:task.id,dirty:false,draft:{tool:task.tool,title:task.title,instructions:task.instructions,status:task.status,source:task.source,origin_task_id:task.origin_task_id}}}));
    }
  };
  window.addEventListener("gfp:workflow",receive);
  onCleanup(() => {window.removeEventListener("gfp:workflow",receive); for (const t of timers.values()) clearTimeout(t);});
  createEffect(() => props.projectId, id => {if (id) request({type:"load"});});
  createEffect(
    () => [props.screen, source(), isPdf(), sourceChanged()] as const,
    ([screen, ref, pdf, changed]) => {
      if (screen === "cad" && ref && Number.isInteger(ref.page) && ref.page > 0 && pdf && !changed) props.onRenderPage(ref.file,ref.page);
    },
  );
  const chooseSource = (file: string, page = 1) => {
    const snap = snapshot();
    const item = snap?.files.find(f => f.path === file);
    const ref: TaskSource | null = snap && item ? {file,page,snapshot_id:snap.id,sha256:item.sha256 ?? null} : null;
    edit({source:ref});
  };
  const handoff = () => {
    const task = savedTask(); const target = `${props.projectId}:estimate`;
    if (!task || editor().dirty || editors()[target]?.dirty) return;
    setEditors(all => ({...all,[target]:{id:null,dirty:true,draft:{tool:"estimate",title:`${task.title} の積算`,instructions:task.instructions,status:"todo",source:task.source,origin_task_id:task.id}}}));
    setTaskPanelOpen(true);
    props.onNavigate("estimate-v2");
  };
  const reset = () => setEditors(all => ({...all,[key()]:editorFor(tool())}));
  const save = () => {
    const current = data();
    if (!current) return;
    request({type:"save",expected_revision:current.ledger.revision,id:editor().id,task:editor().draft},true);
  };

  // 作業場（積算v2 / CAD）の中の折りたたみとして描くとき。見出しと図面パネルは作業場が持つ。
  const embedded = () => props.screen === "estimate-v2" || (props.screen === "cad" && !!props.renderCad);
  const flow = createMemo(() => projectFlowOverview(props.sources, props.plan, props.facts, tasks()));
  const taskContent = () => <section class="project-workflow" aria-label="プロジェクトの作業">
    <header class="workflow-heading">
      <Show when={!embedded()}><div><span class="workflow-eyebrow">{props.projectName}</span><h1>{props.screen === "project" ? "プロジェクト" : tool() === "cad" ? "CAD · 図面タスク" : "作業タスク"}</h1></div></Show>
      <button disabled={!!state().pending} onClick={() => request({type:"load"})}>{embedded() ? "タスクを再読込" : "再読込"}</button>
    </header>
    <Show when={state().error}><p role="alert" class="sources-error">{state().error} 入力中の内容は保持しています。</p></Show>
    <Show when={state().pending}><p role="status">読み込み・保存中…</p></Show>
    <Show when={data()}>{current => <>
      <Show when={props.screen === "project"}>
        <div class="workflow-location">
          <Show when={current().box_source} fallback={<p>案件フォルダの GFP に作業を保存します。</p>}>{box => <>
            <p>Box / {box().name} <button onClick={() => window.ipc?.postMessage(JSON.stringify({kind:"open",url:`https://app.box.com/folder/${box().folder_id}`}))}>Box で開く</button></p>
            <p>資料の初回受領日 {box().received_at.slice(0,10)} · 作業は下記の案件フォルダに保存します。</p>
          </>}</Show>
          <p>GFP の保存先 <code>{current().gfp_dir}</code></p>
        </div>
        <section class="workflow-flow-dashboard" aria-label="案件の一貫フロー">
          <article class="workflow-flow-stage" data-flow-stage="sources">
            <header><span class="workflow-eyebrow">STEP 1 · 受領と整理</span><h2>資料</h2></header>
            <p>ファイル {flow().sources.fileCount} 件 · 図面シート {flow().sources.sheetCount} 枚<Show when={flow().sources.label}>{label => <> · {label()}</>}</Show></p>
            <div class="workflow-flow-actions">
              <button onClick={() => props.onNavigate("sources")}>共通資料を開く · {flow().sources.fileCount} ファイル</button>
              <button onClick={() => (props.onAsk ?? props.onAskCompanion)(sourcesQuickPrompt(props.projectName, flow().sources.fileCount, flow().sources.sheetCount))}>資料の構成を整理する（チャットで頼む）</button>
            </div>
          </article>
          <article class="workflow-flow-stage" data-flow-stage="cad">
            <header><span class="workflow-eyebrow">STEP 2 · 作図と空間数量</span><h2>CAD</h2></header>
            <p>図面文書 {flow().cad.documentCount} 件 · {flow().cad.floorCount} 階 / {flow().cad.roomCount} 室 · 展開図 {flow().cad.elevationCount} 面</p>
            <div class="workflow-flow-actions">
              <button class="workflow-tool" onClick={() => props.onNavigate("cad")}><strong>CAD</strong><span>図面の確認・修正依頼をまとめる</span><small>図面タスク {flow().cad.activeTaskCount} 件進行中</small></button>
              <button onClick={() => {
                const doc = currentDocument(props.plan);
                const action = cadQuickAction(props.sources?.snapshot?.files, doc);
                (props.onAsk ?? props.onAskCompanion)(cadMessage(action.prompt, props.projectId ?? "", doc?.path ?? null, action.step));
              }}>{cadQuickAction(props.sources?.snapshot?.files, currentDocument(props.plan)).label}</button>
            </div>
          </article>
          <article class="workflow-flow-stage" data-flow-stage="estimate">
            <header><span class="workflow-eyebrow">STEP 3 · 6STEP積算</span><h2>積算</h2></header>
            <Show when={flow().estimate.primarySession} fallback={<p>保存された積算案はまだありません（積算案 {flow().estimate.sessionCount} 件）。</p>}>{s =>
              <p>積算案 {flow().estimate.sessionCount} 件 · 最新: <strong>{s().projectName}</strong>（版{s().revision} · 明細 {s().itemCount} 行 · 要確認 {s().pendingConfirmations} 行）</p>
            }</Show>
            <div class="workflow-flow-actions">
              <button class="workflow-tool" onClick={() => props.onNavigate("estimate-v2")}><strong>積算</strong><span>資料と図面タスクから積算を進める</span><small>積算タスク {flow().estimate.activeTaskCount} 件進行中</small></button>
              <Show when={flow().estimate.primarySession}>{s =>
                <button onClick={() => props.onOpenEstimateSession ? props.onOpenEstimateSession(s().id) : props.onNavigate("estimate-v2")}>積算案「{s().projectName}」（版{s().revision}）を開く</button>
              }</Show>
            </div>
          </article>
          <article class="workflow-flow-stage" data-flow-stage="delivery">
            <header><span class="workflow-eyebrow">STEP 4 · 清書と提出</span><h2>成果品・納品</h2></header>
            <p>CAD清書物 {flow().delivery.cadExportCount} 件 · 納品台帳の積算CSV {flow().delivery.deliveryCount} 件</p>
            <div class="workflow-flow-actions">
              <button class="workflow-tool" onClick={() => props.onNavigate("delivery")}><strong>成果品・納品</strong><span>CAD清書物と積算CSVを一覧・出力する</span><small>CAD清書 {flow().delivery.cadExportCount} 件 · 積算CSV {flow().delivery.deliveryCount} 件</small></button>
            </div>
          </article>
        </section>
        <h2>案件のタスク</h2>
        <Show when={tasks().length} fallback={<p>ツールを選んで、この案件の最初のタスクを作成してください。</p>}>
          <ul class="workflow-task-list"><For each={tasks()}>{task => <li><button disabled={editor().dirty || !!state().pending} onClick={() => select(task)}>{task.tool === "cad" ? "図面" : "積算"} · {task.title}<span>{labels[task.status]}</span></button></li>}</For></ul>
        </Show>
      </Show>
      <Show when={props.screen !== "project"}>
        <p class="workflow-intro">{tool() === "cad"
          ? (props.renderCad ? "図面を参照して作業内容を保存し、Agent に依頼できます。" : "図面文書（plan.gfp）の描画がここに出ます。図面を参照して作業内容を保存し、Agent に依頼できます。")
          : "作業内容を保存し、Agent に積算を依頼できます。結果は積算明細で確認します。"}</p>
        <Show when={tool() === "cad" && !props.renderCad}><PlanPane view={props.plan} scope={props.projectId ?? ""} onAskCompanion={props.onAskCompanion} /></Show>
        <div class="workflow-workspace">
          <aside class="workflow-task-sidebar">
            <button disabled={editor().dirty || !!state().pending} onClick={reset}>＋ 新しいタスク</button>
            <ul class="workflow-task-list"><For each={visibleTasks()}>{task => <li><button aria-current={task.id === editor().id ? "true" : undefined} disabled={editor().dirty || !!state().pending} onClick={() => select(task)}>{task.title}<span>{labels[task.status]}</span></button></li>}</For></ul>
          </aside>
          <div class="workflow-editor">
            <form onSubmit={e => {e.preventDefault();save();}}>
              <fieldset disabled={!!state().pending}>
                <label>タスク名<input name="task-title" value={editor().draft.title} onInput={e => edit({title:e.currentTarget.value})} maxlength={200} required /></label>
                <label>作業内容<textarea name="task-instructions" value={editor().draft.instructions} onInput={e => edit({instructions:e.currentTarget.value})} maxlength={10000} placeholder="確認したい箇所や、作成・修正したい図面を記入" /></label>
                <div class="workflow-fields">
                  <label>状態<select name="task-status" value={editor().draft.status} onChange={e => edit({status:e.currentTarget.value as TaskDraft["status"]})}><option value="todo">未着手</option><option value="doing">進行中</option><option value="done">完了</option></select></label>
                  <label>参照資料<select name="task-source" value={source()?.file ?? ""} onChange={e => chooseSource(e.currentTarget.value)}><option value="">指定なし</option><Show when={source() && !snapshot()?.files.some(f => f.path === source()?.file)}><option value={source()?.file}>{source()?.file}（現在の資料にありません）</option></Show><For each={snapshot()?.files ?? []}>{file => <option value={file.path}>{file.path}</option>}</For></select></label>
                  <label>ページ<input name="task-page" type="number" min="1" max="100000" disabled={!source()} value={source()?.page ?? 1} onInput={e => { const ref=source(); if(ref) edit({source:{...ref,page:e.currentTarget.valueAsNumber}}); }} /></label>
                </div>
                <Show when={editor().draft.origin_task_id}><p>引継ぎ元: {tasks().find(t => t.id === editor().draft.origin_task_id)?.title ?? editor().draft.origin_task_id}</p></Show>
                <Show when={sourceChanged()}><p role="alert">参照した資料が更新・削除されています。資料を選び直して、内容を確認してください。</p></Show>
                <div class="workflow-actions">
                  <button type="submit" disabled={!editor().dirty || !editor().draft.title.trim() || (source() != null && (!Number.isInteger(source()?.page) || source()!.page < 1))}>保存</button>
                  <Show when={editor().dirty}><span role="status">未保存</span><button type="button" onClick={reset}>下書きを破棄</button></Show>
                  <Show when={!editor().dirty && savedTask()}><span role="status">保存済み</span></Show>
                </div>
              </fieldset>
            </form>
            <div class="workflow-actions">
              <button disabled={!savedTask() || editor().dirty || !!state().pending || sourceChanged()} onClick={() => {const task=savedTask();if(task) props.onAskCompanion(taskPrompt(task));}}>チャットに依頼文を入れる</button>
              <Show when={tool() === "cad"}><button disabled={!savedTask() || editor().dirty || !!state().pending || editors()[`${props.projectId}:estimate`]?.dirty} onClick={handoff}>積算に引き継ぐ</button></Show>
            </div>
            <Show when={tool() === "cad" && source() && isPdf() && !sourceChanged()}>
              <div class="workflow-preview"><DrawingPane purpose="cad" docs={docs()} file={source()!.file} page={source()!.page} image={props.pages.get(pageKey(source()!.file,source()!.page))} sheet={snapshot()?.sheets.find(s => s.file === source()!.file && s.page === source()!.page) ?? null} region={null} zoom={zoom()} onSelectDoc={file => chooseSource(file)} onPage={page => edit({source:{...source()!,page}})} onZoom={setZoom} onRetry={() => props.onRetryPage(source()!.file,source()!.page)} /></div>
            </Show>
          </div>
        </div>
      </Show>
    </>}</Show>
  </section>;

  // 一つの台帳・下書き管理をホーム/CAD/積算で共有し、画面往復でも破棄しない。
  return <>
    <Show when={!embedded()}>{taskContent()}</Show>
    <Show when={props.screen === "cad" && props.renderCad}>{props.renderCad!(
      <details class="estimate-work-tasks" open={taskPanelOpen()} onToggle={e => setTaskPanelOpen(e.currentTarget.open)}>
        <summary>図面タスク <span>{tasks().filter(t => t.tool === "cad" && t.status !== "done").length} 件進行中</span></summary>
        {taskContent()}
      </details>
    )}</Show>
    <Show when={props.screen === "estimate-v2"}>{props.renderEstimate(
      <details class="estimate-work-tasks" open={taskPanelOpen()} onToggle={e => setTaskPanelOpen(e.currentTarget.open)}>
        <summary>作業タスク <span>{tasks().filter(t => t.tool === "estimate" && t.status !== "done").length} 件進行中</span></summary>
        {taskContent()}
      </details>
    )}</Show>
  </>;
}
