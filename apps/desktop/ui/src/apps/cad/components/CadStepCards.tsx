import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { pageKey, type PageEvent } from "../../estimate/estimate";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import { formatUpdated, type PlanDocument, type PlanFloorReport, type SketchStateView } from "../plan";
import type { SourcesEvent } from "../../../workspace/sources";
import {
  EXPORT_FORMATS, areaGap, elevationSketchPrompt, exportLabel, exportPrompt, formatM2, formatMm,
  importedSketchPath, keepLabel, nextSketchFilename, quantitiesHandoffPrompt, quantitiesPrompt,
  roomLinkLabel, roomsWithoutElevation, sketchActionLabel, sketchFiles,
  tracePrompt, unfoldPrompt, unlinkedElevations, type CadStep, type GridModuleMm,
} from "../workspace";
import { resolveFloorSketch, sketchReflectPrompt, sketchStatusLabel } from "../sketch-state";

type Props = {
  projectId?: string;
  step: CadStep;
  document: PlanDocument | null;
  sketchState?: SketchStateView | null;
  sources: SourcesEvent | null;
  pages?: Map<string, PageEvent | null>;
  onRenderPage?: (file: string, page: number) => void;
  onRetryPage?: (file: string, page: number) => void;
  onAsk: (prompt: string) => void;
  onRescanSources?: () => void;
  onOpenPlanStep?: () => void;
  onOpenEstimateQuantities?: () => void;
  onOpenDelivery?: () => void;
};

type SketchImportedEvent = {
  project_id: string;
  request_id: string;
  path: string | null;
  error: string | null;
};

type SketchStateSavedEvent = {
  project_id: string;
  request_id: string;
  error: string | null;
};

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

const formatSize = (bytes: number) => `${Math.max(1, Math.round(bytes / 1024)).toLocaleString("ja-JP")} KB`;

export default function CadStepCards(props: Props) {
  const report = () => props.document?.report ?? null;
  const parseError = () => props.document?.parse_error ?? null;
  const floors = (): PlanFloorReport[] => report()?.floors ?? [];
  const floorNames = createMemo(() => floors().map(f => f.name));
  const exports = () => props.document?.exports ?? [];

  const pdfs = () => props.sources?.snapshot?.files.filter(f => f.kind === "pdf").map(f => f.path) ?? [];
  const [tracePdf, setTracePdf] = createSignal("");
  const [tracePage, setTracePage] = createSignal(1);
  const [traceFloor, setTraceFloor] = createSignal("");
  const tracePdfChosen = () => pdfs().includes(tracePdf()) ? tracePdf() : "";
  const traceTarget = () => floorNames().includes(traceFloor()) ? traceFloor() : (floorNames()[0] ?? "");
  const traceReady = () => !!tracePdfChosen() && !!traceTarget() && Number.isInteger(tracePage()) && tracePage() >= 1;

  const sketches = createMemo(() => sketchFiles(props.sources?.snapshot?.files));
  const sketchPaths = createMemo(() => sketches().map(f => f.path));
  const [retakeFile, setRetakeFile] = createSignal("");
  const [retakeFloor, setRetakeFloor] = createSignal("");
  const [gridModuleOverride, setGridModuleOverride] = createSignal<GridModuleMm | "unset">("unset");
  const [importing, setImporting] = createSignal<{ id: string; floor: string } | null>(null);
  const [savingStateId, setSavingStateId] = createSignal<string | null>(null);
  const [importStatus, setImportStatus] = createSignal<{ text: string; error: boolean } | null>(null);
  let fileInputEl: HTMLInputElement | undefined;
  const retakeFloorChosen = () => {
    const typed = retakeFloor().trim();
    if (typed) return typed;
    return floorNames()[0] ?? "1F";
  };
  const resolvedSketch = createMemo(() =>
    resolveFloorSketch(
      retakeFloorChosen(),
      props.sketchState,
      props.sources?.snapshot?.files,
      retakeFile() || null,
    ),
  );
  const gridModule = (): GridModuleMm => {
    const ov = gridModuleOverride();
    return ov === "unset" ? resolvedSketch().grid_module_mm : ov;
  };
  createEffect(retakeFloorChosen, (_, prev) => {
    if (prev !== undefined) {
      setGridModuleOverride("unset");
      setRetakeFile("");
    }
  });
  const retakeChosen = () => {
    const explicit = retakeFile();
    if (explicit && sketchPaths().includes(explicit)) return explicit;
    return resolvedSketch().latest?.path ?? "";
  };
  const nextRetakeName = () => nextSketchFilename(sketchPaths(), retakeChosen(), retakeFloorChosen());
  const retakePage = () => {
    const file = retakeChosen();
    return file ? props.pages?.get(pageKey(file, 1)) : undefined;
  };
  createEffect(
    () => [props.step, retakeChosen()] as const,
    ([step, file]) => {
      if (step === "underlay" && file) props.onRenderPage?.(file, 1);
    },
  );

  const importSketchFile = async (file: File | null | undefined) => {
    const projectId = props.projectId ?? props.sources?.project_id;
    if (!file || !projectId || importing() || !window.ipc) return;
    const targetFloor = retakeFloorChosen();
    const targetPath = importedSketchPath(sketchPaths(), retakeChosen(), targetFloor, file.name);
    const reqId = requestId();
    setImporting({ id: reqId, floor: targetFloor });
    setImportStatus(null);
    try {
      const buffer = await file.arrayBuffer();
      if ((props.projectId ?? props.sources?.project_id) !== projectId || importing()?.id !== reqId) return;
      const b64 = bytesToBase64(new Uint8Array(buffer));
      window.ipc.postMessage(JSON.stringify({
        kind: "pane",
        cmd: {
          type: "import_sketch",
          project_id: projectId,
          request_id: reqId,
          target_path: targetPath,
          data_base64: b64,
          floor: targetFloor,
        },
      }));
    } catch (e) {
      if (importing()?.id !== reqId) return;
      setImporting(null);
      setImportStatus({ text: `ファイルの読み取りに失敗しました: ${String(e)}`, error: true });
    }
  };

  const onSketchImported = (e: Event) => {
    const detail = (e as CustomEvent<SketchImportedEvent>).detail;
    const activeProject = props.projectId ?? props.sources?.project_id;
    const pending = importing();
    if (!detail || !pending || detail.request_id !== pending.id || (activeProject && detail.project_id !== activeProject)) return;
    setImporting(null);
    if (detail.error || !detail.path) {
      setImportStatus({ text: detail.error ?? "取り込みに失敗しました。", error: true });
      return;
    }
    if (pending.floor === retakeFloorChosen()) {
      setRetakeFile(detail.path);
      props.onRenderPage?.(detail.path, 1);
    }
    setImportStatus({ text: `案件フォルダへ ${detail.path} として保存し、最新の手書き状態へ記録しました。`, error: false });
  };
  const onSketchStateSaved = (e: Event) => {
    const detail = (e as CustomEvent<SketchStateSavedEvent>).detail;
    const activeProject = props.projectId ?? props.sources?.project_id;
    if (!detail || detail.request_id !== savingStateId() || (activeProject && detail.project_id !== activeProject)) return;
    setSavingStateId(null);
    if (detail.error) {
      setImportStatus({ text: detail.error, error: true });
    } else {
      setImportStatus({ text: "手書きの反映状態を保存しました。", error: false });
    }
  };
  const updateSketchState = (action: "mark_applied" | "clear_applied") => {
    const projectId = props.projectId ?? props.sources?.project_id;
    if (!projectId || savingStateId() || !window.ipc) return;
    const reqId = requestId();
    const resolved = resolvedSketch();
    setSavingStateId(reqId);
    setImportStatus(null);
    window.ipc.postMessage(JSON.stringify({
      kind: "pane",
      cmd: {
        type: "sketch_state_update",
        project_id: projectId,
        request_id: reqId,
        floor: retakeFloorChosen(),
        action,
        path: action === "mark_applied" ? (retakeChosen() || resolved.latest?.path || undefined) : undefined,
        mtime_ms: action === "mark_applied" ? (resolved.latest?.mtime_ms ?? undefined) : undefined,
        plan_version: action === "mark_applied" ? (props.document?.version ?? undefined) : undefined,
        grid_module_mm: gridModule() ?? undefined,
      },
    }));
  };
  onSettled(() => {
    window.addEventListener("gfp:sketch-imported", onSketchImported);
    window.addEventListener("gfp:sketch-state-saved", onSketchStateSaved);
  });
  onCleanup(() => {
    window.removeEventListener("gfp:sketch-imported", onSketchImported);
    window.removeEventListener("gfp:sketch-state-saved", onSketchStateSaved);
  });

  const [elevSketchFile, setElevSketchFile] = createSignal("");
  const [elevSketchFloor, setElevSketchFloor] = createSignal("");
  const [elevSketchRoom, setElevSketchRoom] = createSignal("");
  const elevSketchChosen = () => sketchPaths().includes(elevSketchFile()) ? elevSketchFile() : (sketchPaths()[0] ?? "");
  const elevFloorChosen = () => floorNames().includes(elevSketchFloor()) ? elevSketchFloor() : (floorNames()[0] ?? "1F");
  const elevFloorRooms = () => floors().find(f => f.name === elevFloorChosen())?.rooms.map(r => r.name) ?? [];
  const elevRoomChosen = () => elevFloorRooms().includes(elevSketchRoom()) ? elevSketchRoom() : "";

  const projectKey = createMemo(() => props.projectId ?? props.sources?.project_id ?? "");
  createEffect(projectKey, (_, prev) => {
    if (prev === undefined) return;
    setImporting(null);
    setSavingStateId(null);
    setImportStatus(null);
    setRetakeFile("");
    setRetakeFloor("");
    setGridModuleOverride("unset");
    setElevSketchFile("");
    setElevSketchFloor("");
    setElevSketchRoom("");
    setTracePdf("");
    setTracePage(1);
    setTraceFloor("");
  });

  return <>
    {/* 下図: 手書き図面からの書き起こし・撮り直し差分更新を主役（1枚目）に置き、既存 PDF の下図敷きを2枚目に並べる */}
    <Show when={props.step === "underlay"}>
      <section
        class="cad-workspace-card"
        aria-label="手書き図面・撮り直し"
        onDragOver={e => e.preventDefault()}
        onDrop={e => {
          e.preventDefault();
          const dropped = e.dataTransfer?.files?.[0];
          if (dropped) void importSketchFile(dropped);
        }}
      >
        <p class="workflow-eyebrow">手書き図面の状態と CAD 反映（{retakeFloorChosen()}）</p>
        <div class="cad-sketch-state-bar" aria-label="手書き状態の同期状況">
          <span class={`cad-sketch-badge cad-sketch-badge--${resolvedSketch().status}`}>
            {sketchStatusLabel(resolvedSketch().status)}
          </span>
          <Show when={resolvedSketch().latest} fallback={<span>手書き未取込（ドロップまたは「写真・PDFを取り込む」で <code>{nextRetakeName()}</code> として保存）</span>}>
            {lat => <span>直近: <code>{lat().path}</code></span>}
          </Show>
          <Show when={resolvedSketch().applied}>
            {app => <span>前回反映: <code>{app().path}</code><Show when={resolvedSketch().applied_at_ms}>{t => ` (${formatUpdated(t())})`}</Show></span>}
          </Show>
        </div>
        <Show when={props.sketchState?.error}>
          {err => <p class="sources-error" role="alert">{err()}</p>}
        </Show>
        <div class="cad-trace-form">
          <input
            ref={el => (fileInputEl = el)}
            type="file"
            accept="image/*,.heic,.heif,.pdf"
            aria-label="写真・PDFファイルを選択"
            class="cad-sketch-file-input"
            onChange={e => {
              const picked = e.currentTarget.files?.[0];
              if (picked) void importSketchFile(picked);
              e.currentTarget.value = "";
            }}
          />
          <CUButton
            variant="secondary"
            size="s"
            disabled={!!importing()}
            onClick={() => fileInputEl?.click()}
          >
            {importing() ? "取り込み中…" : "写真・PDFを取り込む"}
          </CUButton>
          <label>手書き・撮り直し資料<select aria-label="手書き・撮り直し資料" value={retakeChosen()} onChange={e => setRetakeFile(e.currentTarget.value)} disabled={!sketchPaths().length}>
            <Show when={sketchPaths().length} fallback={<option value="">画像・PDF 資料がありません</option>}>
              <Show when={!retakeChosen()}><option value="">この階の手書き未選択</option></Show>
              <For each={sketchPaths()}>{(path, idx) => <option value={path}>{idx() === 0 ? `${path}（最新）` : path}</option>}</For>
            </Show>
          </select></label>
          <label>対象の階<input aria-label="手書き図面の階" type="text" value={retakeFloor()} onInput={e => setRetakeFloor(e.currentTarget.value)} placeholder={floorNames()[0] ?? "1F"} /></label>
          <label>基準グリッド<select
            aria-label="基準グリッド"
            value={gridModule() == null ? "" : String(gridModule())}
            onChange={e => {
              const v = e.currentTarget.value;
              setGridModuleOverride(v === "910" ? 910 : v === "1000" ? 1000 : null);
            }}
          >
            <option value="">指定なし（図面の表記に従う）</option>
            <option value="910">910 mm（尺モジュール）</option>
            <option value="1000">1000 mm（メーターモジュール）</option>
          </select></label>
          <CUButton
            variant="outline"
            size="s"
            disabled={!retakeChosen() || !retakeFloorChosen() || !!parseError()}
            onClick={() => {
              const prompt = sketchReflectPrompt(resolvedSketch(), gridModule(), floorNames().includes(retakeFloorChosen()));
              if (prompt) props.onAsk(prompt);
            }}
          >
            {resolvedSketch().status === "diff"
              ? "最新の手書き差分をCADに反映（チャットで頼む）"
              : sketchActionLabel(floorNames().includes(retakeFloorChosen()))}
          </CUButton>
          <Show when={resolvedSketch().status === "pending" || resolvedSketch().status === "diff"}>
            <CUButton variant="ghost" size="s" disabled={!!savingStateId() || !window.ipc} onClick={() => updateSketchState("mark_applied")}>
              {savingStateId() ? "保存中…" : "反映済みにする"}
            </CUButton>
          </Show>
          <Show when={resolvedSketch().status === "synced"}>
            <CUButton variant="ghost" size="s" disabled={!!savingStateId() || !window.ipc} onClick={() => updateSketchState("clear_applied")}>
              未反映に戻す
            </CUButton>
          </Show>
          <Show when={props.onRescanSources}>
            {rescan => <CUButton variant="ghost" size="s" disabled={!!props.sources?.scanning} onClick={() => rescan()()}>{props.sources?.scanning ? "スキャン中…" : "資料を再スキャン"}</CUButton>}
          </Show>
          <Show when={props.onOpenPlanStep}>
            {openPlan => <CUButton variant="ghost" size="s" onClick={() => openPlan()()}>平面で確認・直接編集する</CUButton>}
          </Show>
        </div>
        <Show when={importStatus()}>{st => <p class="cad-ask-status" role={st().error ? "alert" : "status"}>{st().text}</p>}</Show>
        <Show when={retakeChosen() ? retakePage() : null}>{page => (
          <div class="cad-sketch-preview" aria-label="手書き原図プレビュー">
            <div class="cad-sketch-preview-head">
              <span>手書き原図プレビュー: <code>{retakeChosen()}</code></span>
              <Show when={page().error && props.onRetryPage}>
                <CUButton variant="ghost" size="s" onClick={() => props.onRetryPage!(retakeChosen(), 1)}>再試行</CUButton>
              </Show>
            </div>
            <Show when={page().png} fallback={<Show when={page().error}>{err => <p class="sources-error" role="status">{err()}</p>}</Show>}>
              {src => <img class="cad-sketch-preview-img" src={src()} alt={`手書き原図 ${retakeChosen()}`} />}
            </Show>
          </div>
        )}</Show>
        <small>前の版を残したまま撮り直すときは、「写真・PDFを取り込む」を押すか、次の連番 <code>{nextRetakeName()}</code> で案件フォルダへ保存して「資料を再スキャン」を押すと、すぐ最新として選べます。</small>
      </section>

      <details class="cad-workspace-card cad-underlay-details" aria-label="下図">
        <summary>既存の製図 PDF を下図として敷く場合（オプション · <code>plan_trace</code>）</summary>
        <Show when={floors().length} fallback={<p>{parseError() ? "図面文書が読めないので階を出せません。plan_read の parse_error を見て plan_patch で直してから。" : "図面文書に階がまだありません。上の手書き図面から階を起こすか、Agent に building と floor の骨を plan_write で書いてもらってから下図を敷きます。"}</p>}>
          <ul><For each={floors()}>{f => <li><strong>{f.name}</strong> 下図: {f.underlay ?? "無し"} · 候補線 {f.sketch_lines} 本</li>}</For></ul>
        </Show>
        <div class="cad-trace-form">
          <label>下図にする資料<select aria-label="下図にする資料" value={tracePdfChosen()} onChange={e => setTracePdf(e.currentTarget.value)}>
            <option value="">資料を選ぶ</option><For each={pdfs()}>{p => <option value={p}>{p}</option>}</For></select></label>
          <label>頁<input aria-label="頁" type="number" min="1" value={tracePage()} onInput={e => setTracePage(Number(e.currentTarget.value))} /></label>
          <label>敷く階<select aria-label="下図を敷く階" value={traceTarget()} onChange={e => setTraceFloor(e.currentTarget.value)} disabled={!floorNames().length}>
            <Show when={floorNames().length} fallback={<option value="">階がありません</option>}><For each={floorNames()}>{name => <option value={name}>{name}</option>}</For></Show></select></label>
          <CUButton variant="outline" size="s" disabled={!traceReady()} onClick={() => props.onAsk(tracePrompt(tracePdfChosen(), tracePage(), traceTarget()))}>下図にする（チャットで頼む）</CUButton>
        </div>
        <small>縮尺の検出と壁候補は Agent が報告します。通り芯の候補は下図と見比べてから書きます（自動で確定しません）。</small>
      </details>
    </Show>

    {/* 平面: 検証の違反・注意、階ごとの部屋と面積 */}
    <Show when={props.step === "plan" && report()}>{r => <>
      <Show when={r().errors.length}>
        <section class="cad-workspace-card" aria-label="検証の違反"><p class="workflow-eyebrow">違反 {r().errors.length} 件 · 直すまで書き出しに渡しません</p>
          <ul><For each={r().errors}>{issue => <li>{issue.message}</li>}</For></ul></section>
      </Show>
      <Show when={r().warnings.length}>
        <section class="cad-workspace-card" aria-label="検証の注意"><p class="workflow-eyebrow">注意 {r().warnings.length} 件</p>
          <ul><For each={r().warnings}>{issue => <li>{issue.message}</li>}</For></ul></section>
      </Show>
      <For each={r().floors}>{f => <section class="cad-workspace-card" aria-label={`${f.name} の部屋`}>
        <p class="workflow-eyebrow">{f.name}</p>
        <p>Σ部屋 {formatM2(f.rooms_area_m2)} · 外壁の輪 {f.floor_area_m2 == null ? "閉じていない" : formatM2(f.floor_area_m2)}<Show when={areaGap(f) != null}> · 差 {formatM2(Math.abs(areaGap(f)!))}{  areaGap(f)! <= -0.005 ? "（Σ部屋が輪より大きい）" : ""}</Show></p>
        <div class="cad-workspace-table"><table><thead><tr><th>部屋</th><th>用途</th><th>芯面積</th><th>床面積</th></tr></thead>
          <tbody><For each={f.rooms}>{room => <tr><td>{room.name}</td><td>{room.use ?? "—"}</td><td>{formatM2(room.area_m2)}</td><td>{room.floor_area ? "入る" : "床面積に入らない"}</td></tr>}</For></tbody></table></div>
        <Show when={f.spans_x.length || f.spans_y.length}>
          <small>通り芯 X: {f.spans_x.map(([n, v]) => `${n} ${formatMm(v)}`).join(" / ") || "—"} · Y: {f.spans_y.map(([n, v]) => `${n} ${formatMm(v)}`).join(" / ") || "—"}</small>
        </Show>
      </section>}</For>
    </>}</Show>

    {/* 展開図: 部屋ごとの面・要確認と、まだ無い部屋を起こす */}
    <Show when={props.step === "elevation"}>
      <For each={floors()}>{f => <section class="cad-workspace-card" aria-label={`${f.name} の展開図`}>
        <p class="workflow-eyebrow">{f.name} の展開図 {(f.elevations ?? []).length} 室</p>
        <For each={f.elevations ?? []}>{e => <details open>
          <summary><strong>{e.name}</strong> {roomLinkLabel(f, e.room)} · 天井高 {formatMm(e.height_mm)} · 面 {e.faces.length} · 壁面 {formatM2(e.wall_net_m2)}（開口 {formatM2(e.openings_m2)} を引いた幾何。柱は未控除で、仕上数量ではない）</summary>
          <Show when={e.to_confirm.length} fallback={<p>寸法の要確認はありません。</p>}>
            <ul aria-label={`${e.name} の要確認`}><For each={e.to_confirm}>{t => <li>{t}</li>}</For></ul>
          </Show>
        </details>}</For>
        <Show when={unlinkedElevations(f).length}>
          <p>平面の部屋と紐付かない展開図（実測メモから起こしたもの、部屋の改名で紐付けが切れたもの）。平面との照合はできません。</p>
          <ul aria-label="平面と紐付かない展開図"><For each={unlinkedElevations(f)}>{u => <li>{u.name}<small>（{u.reason}）</small></li>}</For></ul>
        </Show>
        <Show when={roomsWithoutElevation(f).length}>
          <p>展開図が紐付いていない部屋（展開図の room で照合。名前の一致では補わない）。天井高は Agent が確かめてから起こします。</p>
          <div class="cad-workspace-actions"><For each={roomsWithoutElevation(f)}>{room => <CUButton variant="outline" size="s" onClick={() => props.onAsk(unfoldPrompt(f.name, room))}>展開図を起こす: {room}</CUButton>}</For></div>
        </Show>
      </section>}</For>

      <section class="cad-workspace-card" aria-label="実測メモ・撮り直しから展開図">
        <p class="workflow-eyebrow">実測メモ・撮り直し写真から展開図（連番・差分更新）</p>
        <p>手書きの実測メモ（4 面の寸法・開口・仕上メモ）や撮り直し写真から、展開図の書き起こしや差分更新を頼めます。書いていない寸法は仮（<code>#null</code> / <code>guess</code>）のまま残します。</p>
        <div class="cad-trace-form">
          <label>実測メモ資料<select aria-label="実測メモ資料" value={elevSketchChosen()} onChange={e => setElevSketchFile(e.currentTarget.value)} disabled={!sketchPaths().length}>
            <Show when={sketchPaths().length} fallback={<option value="">画像・PDF 資料がありません</option>}>
              <For each={sketchPaths()}>{(path, idx) => <option value={path}>{idx() === 0 ? `${path}（最新）` : path}</option>}</For>
            </Show>
          </select></label>
          <label>階<select aria-label="実測メモの階" value={elevFloorChosen()} onChange={e => setElevSketchFloor(e.currentTarget.value)} disabled={!floorNames().length}>
            <Show when={floorNames().length} fallback={<option value="1F">1F</option>}><For each={floorNames()}>{name => <option value={name}>{name}</option>}</For></Show>
          </select></label>
          <label>対象の部屋（任意）<select aria-label="実測メモの部屋" value={elevRoomChosen()} onChange={e => setElevSketchRoom(e.currentTarget.value)} disabled={!elevFloorRooms().length}>
            <option value="">写真の室名を使う</option>
            <For each={elevFloorRooms()}>{room => <option value={room}>{room}</option>}</For>
          </select></label>
          <CUButton
            variant="outline"
            size="s"
            disabled={!elevSketchChosen() || !!parseError()}
            onClick={() => props.onAsk(elevationSketchPrompt(elevSketchChosen(), elevFloorChosen(), elevRoomChosen() || null))}
          >
            実測メモ写真から展開図を起こす（チャットで頼む）
          </CUButton>
          <Show when={props.onRescanSources}>
            {rescan => <CUButton variant="ghost" size="s" disabled={!!props.sources?.scanning} onClick={() => rescan()()}>{props.sources?.scanning ? "スキャン中…" : "資料を再スキャン"}</CUButton>}
          </Show>
        </div>
      </section>
    </Show>

    {/* 数量: 展開図ごとに積算へ渡す数量を頼む */}
    <Show when={props.step === "quantities"}>
      <section class="cad-workspace-card" aria-label="数量の材料">
        <p class="workflow-eyebrow">展開図ごとに数量を出す</p>
        <p>行にするのは finish（仕上の範囲）と、交換・新設の建具（keep=#false）だけ。書いていない面は Agent が問いを返し、行にしません。</p>
        <Show when={(report()?.errors.length ?? 0) > 0}><p role="status">検証の違反があるため記入状況は出ません。平面の STEP で違反を直してから。</p></Show>
        <Show when={floors().some(f => (f.elevations ?? []).length)} fallback={<p>{parseError() ? "図面文書が読めないので展開図を出せません。先に plan_patch で直してから。" : "展開図がまだありません。展開図の STEP で起こしてから数量を出します。"}</p>}>
          <ul><For each={floors()}>{f => <For each={f.elevations ?? []}>{e => <li>
            <div><strong>{e.name}</strong>（{f.name} · {roomLinkLabel(f, e.room)}） 寸法の要確認 {e.to_confirm.length} 件
              <CUButton variant="outline" size="s" onClick={() => props.onAsk(quantitiesPrompt(f.name, e.name))}>数量を出す: {e.name}</CUButton></div>
            <Show when={(report()?.errors.length ?? 0) === 0 && e.quantity_scope?.finishes.length ? e.quantity_scope : undefined}>{scope => <div class="cad-scope" aria-label={`${e.name} の記入状況`}>
              <p><small>仕上（finish）</small>{scope().finishes.map(s => `${s.part}: ${s.specified ? (s.spec ?? "仕様未記入") : "未記入"}`).join(" / ")}</p>
              <Show when={scope().openings.length}><p><small>建具（keep）</small>{scope().openings.map(o => `${o.face} ${o.ordinal}${o.name ? ` ${o.name}` : ""}: ${keepLabel(o.keep)}`).join(" / ")}</p></Show>
              <Show when={scope().to_confirm.length}><p><small>記入の要確認 {scope().to_confirm.length} 件</small></p><ul><For each={scope().to_confirm}>{t => <li>{t}</li>}</For></ul></Show>
            </div>}</Show>
          </li>}</For>}</For></ul>
        </Show>
        <div class="cad-workspace-actions">
          <CUButton
            variant="outline"
            size="s"
            disabled={!!parseError() || (report()?.errors.length ?? 0) > 0 || !floors().some(f => (f.elevations ?? []).length)}
            onClick={() => props.onAsk(quantitiesHandoffPrompt())}
          >
            数量を積算へ引き継ぐ（チャットで頼む）
          </CUButton>
          <Show when={props.onOpenEstimateQuantities}>
            {open => <CUButton variant="ghost" size="s" onClick={() => open()()}>積算の数量拾いSTEPを開く</CUButton>}
          </Show>
        </div>
      </section>
    </Show>

    {/* 清書: 書き出した物と、形式を選んで頼む */}
    <Show when={props.step === "export"}>
      <section class="cad-workspace-card" aria-label="書き出した清書物">
        <p class="workflow-eyebrow">書き出した清書物</p>
        <Show when={exports().length} fallback={<p>まだ書き出していません。</p>}>
          <ul><For each={exports()}>{e => <li><strong>{exportLabel(e.kind)}</strong> <code>{e.path}</code> <small>更新 {formatUpdated(e.mtime_ms)} · {formatSize(e.size)}</small></li>}</For></ul>
          <small>GFP 直下の同名ファイルを並べたもの。今の図面文書から作られた保証や、納品の記録ではありません。</small>
        </Show>
        <div class="cad-workspace-actions">
          <For each={EXPORT_FORMATS}>{f => <CUButton variant="outline" size="s" onClick={() => props.onAsk(exportPrompt(f.kind))}>{f.label}を書き出す</CUButton>}</For>
          <Show when={props.onOpenDelivery}>
            {open => <CUButton variant="ghost" size="s" onClick={() => open()()}>成果品・納品を開く</CUButton>}
          </Show>
        </div>
      </section>
    </Show>

  </>;
}
