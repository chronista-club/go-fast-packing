import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import {
  confidenceLabel,
  confirmPatch,
  diffSummary,
  duplicateRows,
  fileKindLabel,
  fileStatusLabel,
  otherFiles,
  receivedLabel,
  removedRows,
  sheetRows,
  snapshotFormOf,
  type SnapshotForm,
  type SnapshotPatch,
  type SourcesEvent,
} from "../sources";

type SourcesScreenProps = {
  sources: SourcesEvent | null;
  onRescan: () => void;
  onUpdateSnapshot: (snapshotId: string, patch: SnapshotPatch) => void;
};

export default function SourcesScreen(props: SourcesScreenProps) {
  const snap = () => props.sources?.snapshot ?? null;
  const scanning = () => props.sources?.scanning === true;
  const diff = () => props.sources?.diff ?? null;
  const rows = () => {
    const s = snap();
    return s ? sheetRows(s, diff()) : [];
  };
  const summary = () => diffSummary(diff());
  const dups = () => duplicateRows(diff());
  const removed = () => removedRows(diff());
  const others = () => {
    const s = snap();
    return s ? otherFiles(s) : [];
  };

  const [form, setForm] = createSignal<SnapshotForm>(snapshotFormOf(snap()));
  const snapId = createMemo(() => snap()?.id);
  createEffect(snapId, () => { setForm(snapshotFormOf(snap())); });
  // 同文言の連続失敗も毎回通知するため、error 文字列ではなくイベント参照を購読する。
  const sourcesEvent = createMemo(() => props.sources);
  const [shownError, setShownError] = createSignal<string | null>(null);
  createEffect(
    sourcesEvent,
    (ev) => {
      setShownError(ev?.error ?? null);
      if (ev?.error) setForm(snapshotFormOf(snap()));
    },
    { defer: true },
  );
  const patch = () => {
    const s = snap();
    return s ? confirmPatch(s, form()) : null;
  };
  const confirm = () => {
    const s = snap();
    const p = patch();
    setShownError(null);
    if (s && p) props.onUpdateSnapshot(s.id, p);
  };
  const setField = (k: keyof SnapshotForm, v: string) => {
    setShownError(null);
    setForm((f) => ({ ...f, [k]: v }));
  };

  return (
    <div class="screen-sources">
      <div class="sources-head">
        <div class="sources-head-main">
          <span class="sources-title">{receivedLabel(snap())}</span>
          <Show when={snap()}>
            {(s) => (
              <>
                <span class={["sources-badge", { confirmed: s().confidence === "confirmed" }]}>
                  {confidenceLabel(s().confidence)}
                </span>
                <span class="sources-meta">
                  図面 {s().sheets.length} 枚 / ファイル {s().files.length}
                </span>
              </>
            )}
          </Show>
          <Show when={scanning()}>
            <span class="sources-scanning">案件フォルダを見ています…</span>
          </Show>
        </div>
        <button
          class="sources-rescan"
          disabled={scanning() || props.sources == null}
          onClick={() => props.onRescan()}
          title="案件フォルダを今すぐ見直す（普段は開いたときに自動で見ます）"
        >
          再スキャン
        </button>
      </div>

      {/* R4: 前回の受領図からの差分。伝えることが無ければ出ない */}
      <Show when={summary()}>{(t) => <p class="sources-diff">{t()}</p>}</Show>

      {/* 確定の失敗（保存されていない）。台帳が無い失敗（案件フォルダ未検出）でも出るよう
          フォームの外に置く（レビュー指摘: フォーム内だと snapshot 無しの瞬間に一緒に消える） */}
      <Show when={shownError()}>{(e) => <p class="sources-error" role="alert">{e()}</p>}</Show>

      <Show when={snap()}>
        <form
          class="sources-form"
          onSubmit={(e) => {
            e.preventDefault();
            confirm();
          }}
        >
          <label class="sources-field">
            <span>受領日</span>
            <input
              type="date"
              value={form().received_at}
              onInput={(e) => setField("received_at", e.currentTarget.value)}
            />
          </label>
          <label class="sources-field">
            <span>発行元</span>
            <input
              type="text"
              placeholder="設計事務所 / 元請"
              value={form().issuer}
              onInput={(e) => setField("issuer", e.currentTarget.value)}
            />
          </label>
          <label class="sources-field grow">
            <span>表示名</span>
            <input
              type="text"
              placeholder="例: 7月15日受領図（構造差替）"
              value={form().label}
              onInput={(e) => setField("label", e.currentTarget.value)}
            />
          </label>
          <button
            type="submit"
            class="sources-confirm"
            disabled={patch() == null}
            title="受領日・発行元・表示名を確定します（変更が無ければ GFP の推定をそのまま確定）"
          >
            確定
          </button>
        </form>
      </Show>

      <Show
        when={snap()}
        fallback={
          <p class="sources-empty">
            {scanning()
              ? "案件フォルダを見ています…"
              : "案件フォルダの図面がここに並びます。案件フォルダが紐付いていれば、開いたときに自動で読みます。"}
          </p>
        }
      >
        <Show
          when={rows().length > 0}
          fallback={
            <p class="sources-empty">
              図面の目次はまだありません。PDF が無いか、未ダウンロード / 読めない状態です（下の一覧）。
            </p>
          }
        >
          <table class="sources-table">
            <thead>
              <tr>
                <th>図番</th>
                <th>図面名</th>
                <th>分野</th>
                <th>ファイル</th>
                <th class="num">頁</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(r) => (
                  <tr class={{ "needs-vision": r.needsVision }}>
                    <td class="mono">
                      {r.drawingNo}
                      <Show when={r.duplicate}>
                        <span
                          class="sources-badge warn"
                          title="同じ図番の図面が他にもあります（改訂図の混在や重複綴じの疑い。下の「図番重複」で所在を確認）"
                        >
                          重複
                        </span>
                      </Show>
                    </td>
                    <td>
                      {r.name}
                      <Show when={r.change === "new"}>
                        <span class="sources-badge new" title="前回の受領図には無かった図面">
                          新
                        </span>
                      </Show>
                      <Show when={r.change === "revised"}>
                        <span class="sources-badge warn" title="前回と同じファイル名で中身が変わった図面（改訂図）">
                          差替
                        </span>
                      </Show>
                      <Show when={r.needsVision}>
                        <span class="sources-badge" title="図番か図面名を読めなかったページ。目視で補ってください">
                          要目視
                        </span>
                      </Show>
                    </td>
                    <td>{r.discipline}</td>
                    <td class="file" title={r.file}>
                      {r.fileName}
                    </td>
                    <td class="num">{r.page}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>

        <Show when={dups().length > 0}>
          <h3 class="sources-subhead">図番重複</h3>
          <ul class="sources-dup">
            <For each={dups()}>
              {(d) => (
                <li>
                  <span class="mono">{d.drawingNo}</span>
                  <span class="sources-path">{d.where}</span>
                </li>
              )}
            </For>
          </ul>
        </Show>

        <Show when={removed().length > 0}>
          <h3 class="sources-subhead">消えた図面（前回の受領図にはあった）</h3>
          <ul class="sources-dup">
            <For each={removed()}>
              {(r) => (
                <li title={r.file}>
                  <span class="mono">{r.drawingNo}</span>
                  <span>{r.name}</span>
                  <span class="sources-path">
                    {r.fileName} {r.page}頁
                  </span>
                </li>
              )}
            </For>
          </ul>
        </Show>

        <Show when={others().length > 0}>
          <h3 class="sources-subhead">その他の資料</h3>
          <ul class="sources-other">
            <For each={others()}>
              {(f) => (
                <li title={f.path}>
                  <span class="sources-kind">{fileKindLabel(f.kind)}</span>
                  <span class="sources-path">{f.path}</span>
                  <Show when={fileStatusLabel(f) !== ""}>
                    <span class={["sources-badge", { warn: f.status !== "listed" }]}>
                      {fileStatusLabel(f)}
                    </span>
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </Show>
    </div>
  );
}
