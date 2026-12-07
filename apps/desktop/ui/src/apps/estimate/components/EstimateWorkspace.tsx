/** 6STEPの閲覧。正本の更新操作は持たず、選択した案だけを読む。 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { CUButton } from "@chronista-club/creo-ui/controls";
import Confirmations from "./Confirmations";
import Premises from "./Premises";
import Strategy from "./Strategy";
import Quantities from "./Quantities";
import QuantityCalculation from "./QuantityCalculation";
import Costing from "./Costing";
import ReviewVersions from "./ReviewVersions";
import DocumentViewer, { type DocumentSelection } from "./DocumentViewer";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import type { SourcesEvent } from "../../../workspace/sources";
import { confidenceLabel, formatQty, formatYen, type ItemView } from "../estimate";
import {
  ESTIMATE_STEPS, cadQuantitiesImportPrompt, compareVersions, estimateContextSummary, estimateInitialPrompt,
  estimateMessage, estimateStepQuickAction, itemNeedsAttention, matchesWorkspace,
  type EstimateStep, type WorkspaceEvent, type WorkspaceRequest, type WorkspaceView,
} from "../workspace";

interface Props {
  workTasks?: JSX.Element;
  projectId: string;
  projectName: string;
  sessionId: string | null;
  step: EstimateStep;
  sources: SourcesEvent | null;
  onSession: (id: string | null) => void;
  onStep: (step: EstimateStep) => void;
  onAsk: (text: string) => boolean;
  onHistory: (revision: number | null) => void;
  onOpenCadQuantities?: () => void;
  onOpenDelivery?: () => void;
}
const emptyView = (): WorkspaceView => ({sessions:[],session:null,error:null});

export default function EstimateWorkspace(props: Props) {
  const [document, setDocument] = createSignal<(DocumentSelection & {revision?:number})|null>(null);
  const [view, setView] = createSignal(emptyView());
  const [quantitySelections,setQuantitySelections]=createSignal<Record<string,string>>({});
  const [pricingFilter, setPricingFilter] = createSignal<"all" | "attention">("all");
  const quantityKey=()=>JSON.stringify([props.projectId,props.sessionId,revision()??"current"]);
  const [pending, setPending] = createSignal<WorkspaceRequest | null>(null);
  const [askStatus, setAskStatus] = createSignal("");
  const [revision, setRevisionSignal] = createSignal<number | null>(null);
  let currentRevision: number | null = null;
  const setRevision = (next: number | null) => { currentRevision = next; setRevisionSignal(next); };
  const [comparison, setComparisonSignal] = createSignal<number | null>(null);
  let currentComparison: number | null = null;
  const setComparison = (next: number | null) => { currentComparison = next; setComparisonSignal(next); };
  let revisionSelect: HTMLSelectElement | undefined;
  let compareSelect: HTMLSelectElement | undefined;
  let planSelect: HTMLSelectElement | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let readProject: string | null = null;
  let readSession: string | null = null;
  const request = (overrideRev?: number | null | MouseEvent, overrideComp?: number | null) => {
    const hasRev = arguments.length > 0 && !(overrideRev && typeof overrideRev === "object" && "currentTarget" in overrideRev);
    const rev = hasRev ? (overrideRev as number | null) : currentRevision;
    const comp = arguments.length > 1 ? overrideComp! : currentComparison;
    setDocument(null);
    clearTimeout(timer);
    const identity: WorkspaceRequest = {project_id:props.projectId,session_id:props.sessionId,request_id:requestId(),revision:rev,compare_revision:comp};
    const sameProject = readProject === props.projectId;
    const sameSession = sameProject && readSession === props.sessionId;
    readProject = props.projectId; readSession = props.sessionId;
    setView(previous => ({...emptyView(),sessions:sameProject ? previous.sessions : [],versions:sameSession ? previous.versions : [],archived:sameSession && previous.archived}));
    if (!window.ipc) {
      setPending(null); setView(previous => ({...previous,error:"GFP デスクトップアプリで開いてください。"})); return;
    }
    setPending(identity);
    timer = setTimeout(() => {
      if (pending()?.request_id !== identity.request_id) return;
      setPending(null); setView(previous => ({...previous,error:"読込結果を確認できませんでした。再読込してください。"}));
    }, 15000);
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"estimate_read",...identity}}));
  };
  const receive = (event: Event) => {
    const reply = (event as CustomEvent<WorkspaceEvent>).detail;
    if (!matchesWorkspace(pending(),reply)) return;
    clearTimeout(timer); setPending(null);
    if (reply.view.session && reply.view.session.id !== props.sessionId) {
      setView({...emptyView(),error:"選択した積算案と読込結果が一致しません。再読込してください。"}); return;
    }
    setView(reply.view);
  };
  const changed = (event: Event) => {
    if ((event as CustomEvent<{project_id:string}>).detail.project_id === props.projectId) request();
  };
  window.addEventListener("gfp:estimate-workspace",receive);
  // 旧画面の最新案は表示に使わず、同じ案IDを読み直すきっかけにだけする。
  window.addEventListener("gfp:estimate",changed);
  // shellの別属性（STEPやチャット開閉）の変化で同じ対象を読み直さない。
  const projectId = createMemo(() => props.projectId);
  const sessionId = createMemo(() => props.sessionId);
  createEffect(() => [projectId(),sessionId()] as const, () => { setRevision(null); setComparison(null); props.onHistory(null); request(null, null); });
  // optionの置換が選択を先頭へ戻すため、DOM更新後に明示IDを適用する。
  createEffect(
    () => [view().sessions, view().versions, props.sessionId, revision(), comparison()] as const,
    ([, , sid, rev, comp]) => {
      if (planSelect) planSelect.value = sid ?? "";
      if (revisionSelect) revisionSelect.value = rev == null ? "" : String(rev);
      if (compareSelect) compareSelect.value = comp == null ? "" : String(comp);
    },
  );
  onCleanup(() => {
    clearTimeout(timer);
    window.removeEventListener("gfp:estimate-workspace",receive);
    window.removeEventListener("gfp:estimate",changed);
    props.onHistory(null);
  });
  const step = () => ESTIMATE_STEPS.find(s => s.id === props.step)!;
  const stepIndex = () => ESTIMATE_STEPS.findIndex(s => s.id === props.step);
  const stepAction = () => estimateStepQuickAction(props.step);
  const session = () => view().session;
  const premiseTargets = createMemo(()=>new Set(session()?.premise_reviews?.flatMap(r=>r.review_item_ids)??[]));
  const notes = createMemo(() => session()?.items.filter(item => item.note?.trim()) ?? []);
  const checkpoints = createMemo(() => {
    const current = session();
    if (!current) return [];
    const fields = [
      {label:"出典欄未記録",count:current.items.filter(item => !item.sources.length).length},
      {label:"数量の確度未記録",count:current.items.filter(item => !item.quantity_confidence).length},
      {label:"単価根拠欄未記録",count:current.items.filter(item => !item.price_basis).length},
    ];
    const points=fields.filter(field => field.count > 0).map(field => `${field.label} ${field.count}行`);
    if(premiseTargets().size)points.push(`前提の採用・訂正により要確認 ${premiseTargets().size}行`);
    if(current.premise_reviews?.some(r=>r.scope_unknown))points.push("前提の影響範囲に未特定があります");
    if(current.premise_reviews?.some(r=>r.changed_confirmation_ids.length||r.changed_document_ids.length))points.push("前提の採用根拠に変更・欠落があります");
    return points;
  });
  const ask = (prompt: string) => {
    const version = session() ? `保存版: ${session()!.revision}\n\n` : "";
    const inserted = props.onAsk(estimateMessage(version + prompt, props.projectId, props.sessionId, props.step, revision()));
    setAskStatus(inserted ? "相談文をチャットの入力欄に入れました。内容を確認して送信してください。" : "入力中の文章を残しています。送信または整理してから、もう一度相談文を入れられます。");
  };
  const askKey = createMemo(() => `${projectId()}\u0000${sessionId() ?? ""}\u0000${props.step}`);
  createEffect(askKey, (_, prev) => { if (prev !== undefined) setAskStatus(""); });
  const total = () => session()?.items.reduce((sum, item) => sum + item.amount,0) ?? 0;
  const differences = createMemo(() => view().comparison && session() ? compareVersions(view().comparison!,session()!) : []);
  const comparisonTotal = () => view().comparison?.items.reduce((sum,item) => sum + item.amount,0) ?? 0;
  const scope = (item?: ItemView) => item ? item.price_basis?.scope || "未記録" : "—";
  const detail = (item?: ItemView) => item ? [item.category,item.spec,item.note].filter(Boolean).join(" / ") || "未記録" : "—";
  const quantityLabel = (item: ItemView) => item.quantity_confidence ? confidenceLabel(item.quantity_confidence) : "数量の確度未記録";
  const priceLabel = (item: ItemView) => item.price_basis ? confidenceLabel(item.price_basis.confidence) : "単価根拠欄は未記録";

  return <section class="estimate-workspace" aria-label="積算v2">
    <header class="estimate-workspace-heading">
      <div><span class="workflow-eyebrow">{props.projectName}</span><h1>積算</h1></div>
      <label class="estimate-workspace-plan">積算案
        <select ref={el => (planSelect = el)} aria-label="積算案" onChange={e => props.onSession(e.currentTarget.value || null)}>
          <option value="">案を選択してください</option>
          <Show when={props.sessionId && !view().sessions.some(s => s.id === props.sessionId)}><option value={props.sessionId!}>{props.sessionId}（未読込）</option></Show>
          <For each={view().sessions}>{s => <option value={s.id}>{s.project_name || "名称未設定"} · {s.id.slice(-8)} · 版{s.revision}</option>}</For>
        </select>
      </label>
      <CUButton variant="ghost" size="s" onClick={request} disabled={!!pending()}>再読込</CUButton>
    </header>
    <Show when={props.sessionId && (view().versions?.length ?? 0) > 0}>
      <div class="estimate-history-controls" aria-label="積算の履歴">
        <label>表示する版<select ref={el => (revisionSelect = el)} aria-label="表示する版" onChange={e => {
          const selected = e.currentTarget.value ? Number(e.currentTarget.value) : null;
          setRevision(selected); props.onHistory(selected); request(selected, currentComparison);
        }}><option value="">現在の版</option><For each={view().versions}>{v => <option value={v.revision}>版{v.revision} · {v.updated_at ? v.updated_at.slice(0,16).replace("T"," ") : v.project_name}</option>}</For></select></label>
        <label>比較元の版<select ref={el => (compareSelect = el)} aria-label="比較元の版" onChange={e => {
          const selectedComp = e.currentTarget.value ? Number(e.currentTarget.value) : null;
          setComparison(selectedComp); request(currentRevision, selectedComp);
        }}><option value="">比較しない</option><For each={view().versions}>{v => <option value={v.revision}>版{v.revision}</option>}</For></select></label>
        <Show when={revision() != null}><span class="estimate-history-badge">過去版・閲覧専用</span></Show>
      </div>
    </Show>
    <nav class="estimate-step-nav" aria-label="積算のSTEP">
      <For each={ESTIMATE_STEPS}>{(s,index) => <CUButton variant="ghost" data-step={index()+1} aria-current={s.id === props.step ? "step" : undefined} onClick={() => props.onStep(s.id)}>{s.label}</CUButton>}</For>
    </nav>
    <div class="estimate-step-heading"><div><p class="workflow-eyebrow">STEP {ESTIMATE_STEPS.findIndex(s => s.id === props.step)+1} / 6 · 閲覧中</p><h2>{step().label}</h2><p>{step().handoff}</p></div>
      <div class="estimate-step-heading-actions">
        <CUButton variant="secondary" size="s" onClick={() => ask(stepAction().prompt)}>{stepAction().label}</CUButton>
        <Show when={props.step === "quantities"}>
          <CUButton variant="outline" size="s" onClick={() => ask(cadQuantitiesImportPrompt())}>CAD の数量を取り込む・照合（チャットで頼む）</CUButton>
          <Show when={props.onOpenCadQuantities}>
            {openCad => <CUButton variant="ghost" size="s" onClick={() => openCad()()}>CAD の数量STEPを開く</CUButton>}
          </Show>
        </Show>
        <CUButton variant="outline" size="s" onClick={() => ask(`${step().label}について、保存されている内容と不足・未確定の点を整理して。`)}>チャットで確認する</CUButton>
        <Show when={props.step === "review" && props.onOpenDelivery}>
          <CUButton variant="ghost" size="s" onClick={() => props.onOpenDelivery!()}>成果品・納品を開く</CUButton>
        </Show>
      </div>
    </div>
    <Show when={askStatus()}><p class="estimate-ask-status" role="status">{askStatus()}</p></Show>
    <Show when={pending()}><p role="status">積算案を読込中…</p></Show>
    <Show when={view().error}><p class="sources-error" role="alert">{view().error}</p></Show>
    <Show when={!pending() && !view().error && !props.sessionId}>
      <div class="estimate-workspace-empty">
        <p>{view().sessions.length ? "積算案を選ぶと、保存された数量・金額・根拠を6STEPで確認できます。" : "この案件には保存された積算案がありません。チャットで資料の確認から始められます。"}</p>
        <Show when={view().sessions.length > 0}>
          <div class="estimate-session-quick-list" aria-label="保存済みの積算案">
            <For each={view().sessions}>{s =>
              <button type="button" class="estimate-session-card" data-session-pick={s.id} onClick={() => props.onSession(s.id)}>
                <strong>{s.project_name || "名称未設定"}</strong>
                <span>版{s.revision} · {s.id.slice(-8)} を開く</span>
              </button>
            }</For>
          </div>
        </Show>
        <div class="estimate-empty-actions">
          <CUButton variant="secondary" size="s" onClick={() => ask(estimateInitialPrompt(props.projectName, props.sources?.snapshot?.files.length ?? 0))}>資料から積算案を作る（チャットで頼む）</CUButton>
        </div>
      </div>
    </Show>
    <Premises projectId={props.projectId} sessionId={props.sessionId} session={session()??null} state={view().confirmation_state}
      historical={revision()!=null} visible={props.step==="assumptions"} onReload={request} onAsk={ask}
      onOpen={(ref,filename,adoptedRevision)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:adoptedRevision})}/>
    <Strategy projectId={props.projectId} sessionId={props.sessionId} session={session()??null} state={view().confirmation_state}
      historical={revision()!=null} visible={props.step==="strategy"} onReload={request}
      onOpen={(ref,filename,savedRevision)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:savedRevision})}/>
    <Show when={session()}>{s => {
      const summary = () => estimateContextSummary(s())!;
      const attentionPricingItems = () => s().items.filter(item => itemNeedsAttention(item, premiseTargets()));
      const shownPricingItems = () => pricingFilter() === "attention" ? attentionPricingItems() : s().items;
      return <>
      <div class="estimate-workspace-context" aria-label="積算案の状況">
        <span><strong>{s().project_name || "名称未設定"}</strong> · 保存版 {s().revision}</span>
        <span>資料 <strong>{summary().documentCount}</strong>件 · 明細 <strong>{summary().itemCount}</strong>行（確定 <strong>{summary().confirmedCount}</strong> / 要確定 <strong>{summary().pendingItemCount}</strong>）</span>
        <span>保存合計 <strong>{formatYen(summary().totalAmount)} 円</strong></span>
        <Show when={summary().unresolvedConfirmationCount > 0}><span>未解決の確認事項 <strong>{summary().unresolvedConfirmationCount} 件</strong></span></Show>
        <details class="estimate-workspace-identity"><summary>案ID</summary><code>{s().id}</code></details>
      </div>
      <Show when={view().comparison}>{previous =>
        <section class="estimate-workspace-card" aria-label="版の比較">
          <h3>版{previous().revision} → 版{s().revision} の比較</h3>
          <p>合計 {formatYen(comparisonTotal())} → {formatYen(total())} 円（差額 {formatYen(total()-comparisonTotal())} 円）</p>
          <p>資料 {previous().documents.length} → {s().documents.length} 件 · 変更のある明細 {differences().length} 行</p>
          <Show when={differences().length} fallback={<p>表示対象の明細に差分はありません。</p>}>
            <div class="estimate-workspace-table"><table><thead><tr><th>明細</th><th>数量</th><th>単価（円）</th><th>金額（円）</th><th>包含範囲・根拠</th></tr></thead>
              <tbody><For each={differences()}>{row => <tr>
                <td><strong>{row.after?.name || row.before?.name || row.id}</strong><small>{!row.before ? "追加" : !row.after ? "削除" : "変更"}</small><Show when={row.before?.name !== row.after?.name}><small>{row.before?.name ?? "—"} → {row.after?.name ?? "—"}</small></Show></td>
                <td>{row.before ? formatQty(row.before.quantity) : "—"} → {row.after ? formatQty(row.after.quantity) : "—"}<small>{row.before?.unit ?? "—"} → {row.after?.unit ?? "—"}</small></td>
                <td>{row.before ? formatYen(row.before.unit_price) : "—"} → {row.after ? formatYen(row.after.unit_price) : "—"}<small>基本料 {row.before?.base_price == null ? "なし" : formatYen(row.before.base_price)} → {row.after?.base_price == null ? "なし" : formatYen(row.after.base_price)}</small></td>
                <td>{row.before ? formatYen(row.before.amount) : "—"} → {row.after ? formatYen(row.after.amount) : "—"}</td>
                <td>{scope(row.before)} → {scope(row.after)}<details><summary>仕様・メモの比較</summary><p>比較元: {detail(row.before)}</p><p>表示版: {detail(row.after)}</p></details></td>
              </tr>}</For></tbody></table></div>
          </Show>
        </section>
      }</Show>
      <Show when={document()}>{selected=><DocumentViewer projectId={props.projectId} sessionId={s().id} revision={selected().revision??s().revision} selection={selected()}
        onClose={()=>setDocument(null)} onAsk={()=>ask(`資料: ${selected().filename}（資料ID: ${selected().documentId}） · ${selected().original==="adopted"?"採用PDF":"現在原本"}\n読取履歴未記録。資料の不足・差替え・出典について確認事項を整理して。`)}/>}</Show>
      <div class="estimate-workspace-content">
      <div class="estimate-workspace-result">
      <Show when={props.step === "documents"}>
        <div class="estimate-workspace-card"><h3>積算案に紐づく資料</h3>
          <p>読取履歴未記録。出典の記録やPDFの表示を、読取済み・全面確認済みとは扱いません。</p>
          <Show when={s().documents.length} fallback={<p>資料の紐付けは未記録です。</p>}>
            <ul class="estimate-document-list"><For each={s().documents}>{doc => {
              const state=()=>view().document_states?.find(value=>value.document_id===doc.id);
              return <li><strong>{doc.filename || doc.id}</strong><p>{doc.source_path ?? "旧原本コピー / 参照先未記録"}</p>
                <p>採用PDF: {state()?.adopted==="available" ? "保存内容との一致を確認" : state()?.adopted==="unavailable" ? "不足・未取得・不一致" : view().archived ? "保管参照あり・実体未確認" : "保管参照未記録"}</p>
                <Show when={state()?.adopted_error}><p role="status">{state()?.adopted_error}</p></Show>
                <p>現在原本: {state()?.current==="matching" ? "保存内容との一致を確認" : state()?.current==="changed" ? "差替えあり（採用PDFとは異なる）" : state()?.current==="unavailable" ? "不足・未取得・参照不明" : "内容の一致は不明"}</p>
                <Show when={state()?.current_error}><p role="status">{state()?.current_error}</p></Show>
                <div class="estimate-document-controls">
                  <button disabled={!view().archived} onClick={()=>setDocument({documentId:doc.id,filename:doc.filename||doc.id,original:"adopted",page:1,region:null})}>採用PDFを開く</button>
                  <button onClick={()=>setDocument({documentId:doc.id,filename:doc.filename||doc.id,original:"current",page:1,region:null})}>現在原本を開く</button>
                  <button onClick={()=>ask(`資料: ${doc.filename || doc.id}（資料ID: ${doc.id}）\n採用PDF: ${state()?.adopted_error || state()?.adopted || "未記録"}\n現在原本: ${state()?.current_error || state()?.current || "不明"}\n読取履歴未記録。資料の不足・差替えと確認事項を整理して。`)}>この資料を相談する</button>
                </div>
              </li>;
            }}</For></ul>
          </Show>
          <p>現在の案件資料 {props.sources?.snapshot?.files.length ?? 0} ファイル。採用変更・読取履歴の保存は行いません。</p>
          <Show when={!view().archived}><p>履歴は次の積算更新時から保存されます。その時点で、更新前の版と採用PDFも保管します。</p></Show>
        </div>
      </Show>
      <Show when={props.step === "assumptions" || props.step === "strategy"}>
        <section class="estimate-workspace-card" aria-label="前提メモ"><p class="workflow-eyebrow">保存済み明細から</p><h3>{props.step === "assumptions" ? "前提メモ" : "方針づくりの材料"}</h3>
          <p>明細に残されたメモを読み、今回の対象範囲・仮条件・作業順を整理します。明細メモは前提カードへ自動採用されません。</p>
          <Show when={notes().length} fallback={<p class="estimate-workspace-muted">根拠メモはまだ記録されていません。資料と対象範囲の確認から始められます。</p>}>
            <ul class="estimate-note-list"><For each={notes()}>{item => <li><div class="estimate-note-title"><span>{item.category}</span><strong>{item.name || item.id}</strong></div>
              <p class="estimate-note-body">{item.note}</p>
              <CUButton variant="ghost" size="s" onClick={() => ask(`対象: ${item.name || item.id}（明細ID: ${item.id}）\n保存されたメモ:\n${item.note}\n\nこのメモの前提・適用範囲・確認待ちを整理して。`)}>このメモを相談する</CUButton>
            </li>}</For></ul>
          </Show>
        </section>
      </Show>
      <div hidden={props.step!=="quantities"}>
        <Quantities projectId={props.projectId} session={s()} historical={revision()!=null} archived={!!view().archived} documentStates={view().document_states??[]}
          selectedId={quantitySelections()[quantityKey()]} onSelect={id=>{setQuantitySelections(all=>({...all,[quantityKey()]:id}));setDocument(null);}} onStep={props.onStep} onAsk={ask}
          onOpen={(ref,filename)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:s().revision})}/>
      </div>
      <Show when={props.step === "pricing"}>
        <div class="estimate-workspace-card">
          <div class="estimate-card-head">
            <div>
              <h3>{props.step === "quantities" ? "保存された数量" : "保存された金額"}</h3>
              <p>明細 {s().items.length} 行。根拠・数量の確度・単価の確度はそれぞれ確認します。</p>
            </div>
            <Show when={s().items.length > 0}>
              <div class="estimate-filter-pills" role="group" aria-label="金額明細の絞り込み">
                <CUButton size="s" variant="ghost" aria-pressed={pricingFilter() === "all" ? "true" : "false"} onClick={() => setPricingFilter("all")}>すべて ({s().items.length})</CUButton>
                <CUButton size="s" variant="ghost" aria-pressed={pricingFilter() === "attention" ? "true" : "false"} onClick={() => setPricingFilter("attention")}>要確認・未確定のみ ({attentionPricingItems().length})</CUButton>
              </div>
            </Show>
          </div>
          <Show when={s().items.length} fallback={<p>明細はまだありません。</p>}>
            <Show when={shownPricingItems().length} fallback={<p>要確認・未確定の明細はありません。</p>}>
              <div class="estimate-workspace-table"><table><thead><tr><th>対象 / 根拠</th><th>数量</th><Show when={props.step === "pricing"}><th>単価 / 基本料（円）</th><th>金額（円）</th></Show><th>確認状態</th></tr></thead>
                <tbody><For each={shownPricingItems()}>{item => <tr><td><details><summary><small>{item.category}</small><strong>{item.name || item.id}</strong><span>{item.spec}</span></summary>
                  <p>{item.note || "根拠メモ未記録"}</p>
                  <Show when={item.sources.length} fallback={<p>出典欄は未記録です。根拠メモも確認してください。</p>}><ul><For each={item.sources}>{ref => <li>{s().documents.find(d => d.id === ref.document_id)?.filename ?? `参照資料不明: ${ref.document_id}`} · p{ref.page} {ref.drawing_no} {ref.note}
                    <Show when={s().documents.find(d=>d.id===ref.document_id)}>{doc=><button disabled={!view().archived || !Number.isSafeInteger(ref.page) || ref.page<1} onClick={()=>setDocument({documentId:doc().id,filename:doc().filename||doc().id,original:"adopted",page:ref.page,region:ref.region})}>出典を開く</button>}</Show>
                    <Show when={!s().documents.some(d=>d.id===ref.document_id)}><button onClick={()=>ask(`明細: ${item.name}（${item.id}）\n参照資料不明: ${ref.document_id} · p${ref.page}\n出典の不足を確認して。`)}>不明な出典を相談する</button></Show>
                  </li>}</For></ul></Show>
                  <Show when={item.price_basis} fallback={<p>単価根拠欄は未記録</p>}>{basis => <p>単価根拠: {basis().source} · {basis().version}<br/>包含範囲: {basis().scope || "未記録"}<br/>地域: {basis().region || "未記録"}</p>}</Show>
                </details></td><td>{formatQty(item.quantity)} {item.unit}</td>
                  <Show when={props.step === "pricing"}><td>{formatYen(item.unit_price)}<Show when={item.base_price != null}><small>基本料 {formatYen(item.base_price!)}</small></Show></td><td>{formatYen(item.amount)}<Show when={item.amount === 0}><small>保存値0円・算定状況は根拠を確認</small></Show></td></Show>
                  <td><Show when={premiseTargets().has(item.id)}><small class="estimate-confirmation-status">前提の採用・訂正により要確認</small></Show><small>{quantityLabel(item)}</small><small>{priceLabel(item)}</small><small>{item.sources.length ? `出典 ${item.sources.length} 件` : "出典欄は未記録"}</small></td>
                </tr>}</For></tbody></table></div>
            </Show>
          </Show>
        </div>
      </Show>

      </div>
      <aside class="estimate-workspace-card estimate-checkpoints" aria-label="確認ポイント">
        <p class="workflow-eyebrow">保存欄と自動チェックから</p><h3>確認ポイント</h3>
        <Show when={checkpoints().length || s().flags.length} fallback={<p>未記録欄と自動チェックの指摘はありません。資料の不足や拾い漏れは、根拠を見て確認します。</p>}>
          <ul><For each={checkpoints()}>{point => <li>{point}</li>}</For><For each={s().flags}>{flag => <li>{flag.message}</li>}</For></ul>
          <p class="estimate-workspace-muted">未記録の欄があっても、根拠メモに説明が残っている場合があります。</p>
        </Show>
        <CUButton variant="outline" size="s" onClick={() => ask(`確認ポイント:\n${[...checkpoints(),...s().flags.map(flag => flag.message)].join("\n") || "未記録欄・自動チェックの指摘なし"}\n\n資料の不足や拾い漏れも含め、根拠メモと照合して確認する順序を整理して。`)}>確認ポイントを相談する</CUButton>
      </aside>
      </div>
    </>; }}</Show>
    <QuantityCalculation projectId={props.projectId} sessionId={props.sessionId} session={session()??null}
      selectedId={quantitySelections()[quantityKey()]} state={view().confirmation_state} historical={revision()!=null}
      visible={props.step==="quantities"} onReload={request}
      onOpen={(ref,filename,savedRevision)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:savedRevision})}/>
    <Costing projectId={props.projectId} sessionId={props.sessionId} session={session()??null}
      state={view().confirmation_state} historical={revision()!=null} visible={props.step==="quantities" || props.step==="pricing"} onReload={request}
      onOpen={(ref,filename,savedRevision)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:savedRevision})}/>
    <ReviewVersions projectId={props.projectId} sessionId={props.sessionId} visible={props.step==="review"}
      revision={revision()} state={view().confirmation_state} onReload={request}
      onVersion={savedRevision=>{setRevision(savedRevision);setComparison(null);props.onHistory(savedRevision);request(savedRevision, null);}}
      onOpen={(ref,filename,savedRevision)=>setDocument({documentId:ref.document_id,filename,original:"adopted",page:ref.page,region:ref.region,revision:savedRevision})}/>
    <details class="estimate-confirmations-drawer" open={props.step === "documents" || props.step === "assumptions"}>
      <summary>確認事項と回答 <span>{session()?.confirmations?.length ?? 0} 件</span></summary>
      <Confirmations projectId={props.projectId} sessionId={props.sessionId} session={session() ?? null} state={view().confirmation_state} error={view().confirmation_error} historical={revision() != null} onReload={request} onAsk={ask}/>
    </details>
    {props.workTasks}
    <footer class="estimate-workspace-footer">
      <section class="estimate-handoff" aria-label="次へ渡すもの"><p class="workflow-eyebrow">次へ渡すもの</p><p>{step().handoff}</p><small>ここで整理した内容を、チャットで確認できます。</small></section>
      <nav class="estimate-step-actions" aria-label="STEPを移動">
        <CUButton variant="ghost" disabled={stepIndex() === 0} onClick={() => props.onStep(ESTIMATE_STEPS[stepIndex()-1].id)}>前のSTEP</CUButton>
        <CUButton variant="secondary" disabled={stepIndex() === ESTIMATE_STEPS.length-1} onClick={() => props.onStep(ESTIMATE_STEPS[stepIndex()+1].id)}>次のSTEPを見る</CUButton>
      </nav>
    </footer>
  </section>;
}
