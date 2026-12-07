/**
 * EstimateScreen — 積算 Screen v1（S3、docs/PANE-MECHANISM.md §7）: **図面↔明細の固定ペア**。
 *
 * 左 = 図面（DrawingPane: セッションが束ねた PDF のページ表示）、右 = 明細（工事種別ごとの行 + 小計 +
 * 決定論クロスチェックの flags）。行を選ぶと、その根拠（note）の図番を台帳の図面に結んで図面側が
 * そのページへ動く（APP-UX-VISION §4「行選択で図面が該当領域へジャンプ」の v1 = ページ単位）。
 *
 * **編集はしない** — 明細の編集は Agent（積算士）経由の既存ループ。SessionChanged（積算 MCP の変更系 tool の
 * 結果 / turn 完了）で native が `gfp:estimate` を配り直し、変わった行が光る（`glowIdsOf`）。
 *
 * 表示 + 選択状態だけの component。IPC（render_page）は container（App.tsx）が持つ。
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { receivedLabel, type SourcesEvent } from "../../../workspace/sources";
import {
  confidenceLabel,
  declaredButUnresolved,
  drawingDocsOf,
  formatQty,
  formatYen,
  glowIdsOf,
  pageKey,
  pendingCount,
  pickDrawingFile,
  refsOf,
  sectionsOf,
  severityLabel,
  sourceLabel,
  targetOf,
  totalOf,
  type EstimateView,
  type PageEvent,
  type SessionView,
  type SheetRef,
  type SourceRegionView,
} from "../estimate";
import { nextStepHint, nextStepPrompt, type PhaseKind } from "../phases";
import DrawingPane, { type Zoom } from "../../../workspace/components/DrawingPane";

type EstimateScreenProps = {
  /** active プロジェクトの積算 Screen の材料（`gfp:estimate`）。 */
  view: EstimateView;
  /** 資料台帳（図面の目次 = 出典の照合、ファイルの現在値 = 差替 / 未DL の判定）。 */
  sources: SourcesEvent | null;
  /** 図面ページのキャッシュ（`pageKey` → 応答。null = 描画中）。project 単位。 */
  pages: Map<string, PageEvent | null>;
  onRenderPage: (file: string, page: number) => void;
  onRetryPage: (file: string, page: number) => void;
  /** 「チャットに依頼文を入れる」: 依頼文を入力欄に入れてフォーカスする。 */
  onAskCompanion: (prompt: string) => void;
};

/** 発光の長さ（ms）。CSS の `estimate-glow` と揃える。 */
const GLOW_MS = 2200;

export default function EstimateScreen(props: EstimateScreenProps) {
  const session = (): SessionView | null => props.view.session;
  const snapshot = () => props.sources?.snapshot ?? null;
  const sheets = () => snapshot()?.sheets ?? [];
  const sections = createMemo(() => sectionsOf(session()?.items ?? []));
  const total = () => totalOf(sections());
  const pending = () => pendingCount(session()?.items ?? []);
  const docs = createMemo(() => drawingDocsOf(session(), snapshot()));

  // 受領図の pin（L-3）: 台帳の最新と同じなら受領図の名前、古ければ「古い受領図による」
  const pinLabel = () => {
    const s = session();
    const snap = snapshot();
    if (!s?.snapshot_id) return null;
    if (snap && snap.id === s.snapshot_id) return receivedLabel(snap);
    return snap ? "古い受領図による" : "受領図に pin 済み";
  };
  const pinBehind = () => {
    const s = session();
    const snap = snapshot();
    return s?.snapshot_id != null && snap != null && snap.id !== s.snapshot_id;
  };

  // ── 選択（明細行 / 図面の資料・ページ） ───────────────────────────────
  const [selectedId, setSelectedId] = createSignal<string | null>(null);
  const [file, setFile] = createSignal<string | null>(null);
  const [page, setPage] = createSignal(1);
  const [zoom, setZoom] = createSignal<Zoom>("fit");
  // 出典の領域（構造化された出典で飛んだときだけ。ページ送り / 資料切替で消える）
  const [region, setRegion] = createSignal<SourceRegionView | null>(null);
  const selected = () => session()?.items.find((i) => i.id === selectedId()) ?? null;
  // 出典: 構造化（sources、v3）があればそれだけ、無ければ note の図番 heuristics
  const selectedRefs = createMemo(() => {
    const it = selected();
    return it ? refsOf(it, session()?.documents ?? [], sheets()) : [];
  });

  // 別のセッション（別案件 / 作り直し）に変わったら選択をほどく。同じセッションの更新では保つ
  // （Agent が行を直している最中に選択と図面が飛ばないように）。
  const sessionId = createMemo(() => session()?.id ?? null);
  createEffect(
    sessionId,
    () => {
      setSelectedId(null);
      setFile(null);
      setPage(1);
      setRegion(null);
    },
  );
  // 資料の一覧が変わったときだけ選び直す（未選択なら主図面、選んでいた資料が消えたら主図面へ）。
  // `docs` の変化だけに反応させ、file() の変化には反応させない — 出典ジャンプ（showRef）で入れた file をここで
  // 巻き戻さないため（レビュー指摘）。選び直しの規則は純関数 pickDrawingFile。
  createEffect(
    docs,
    (ds) => {
      const next = pickDrawingFile(ds, file());
      if (next === file()) return;
      setFile(next);
      setPage(1);
    },
  );
  // 表示するページが決まったら（未要求なら）描画を頼む。応答はキャッシュに入って自動で描かれる。
  createEffect(
    () => [file(), page(), props.pages] as const,
    ([f, p, pages]) => {
      if (f == null) return;
      if (!pages.has(pageKey(f, p))) props.onRenderPage(f, p);
    },
  );
  const image = () => {
    const f = file();
    return f == null ? undefined : props.pages.get(pageKey(f, page()));
  };
  const currentSheet = () => {
    const f = file();
    const p = page();
    return sheets().find((s) => s.file === f && s.page === p) ?? null;
  };
  const showRef = (ref: SheetRef) => {
    setFile(ref.file);
    setPage(ref.page);
    setRegion(ref.region ?? null);
  };
  const selectItem = (id: string) => {
    setSelectedId(id);
    const it = session()?.items.find((i) => i.id === id);
    const target = it ? targetOf(it, session()?.documents ?? [], sheets()) : null;
    // 出典の無い行では前の行の矩形を残さない（図面側は動かさないが、領域の印は消す。レビュー指摘）
    if (target) showRef(target);
    else setRegion(null);
  };

  // ── 発光（SessionChanged で変わった行） ─────────────────────────────
  const [glow, setGlow] = createSignal<Set<string>>(new Set());
  let glowTimer: number | undefined;
  createEffect(
    session,
    (next, prev) => {
      const ids = glowIdsOf(prev ?? null, next);
      if (ids.size === 0) return;
      setGlow(ids);
      if (glowTimer !== undefined) clearTimeout(glowTimer);
      glowTimer = setTimeout(() => setGlow(new Set()), GLOW_MS) as unknown as number;
    },
  );
  onCleanup(() => {
    if (glowTimer !== undefined) clearTimeout(glowTimer);
  });

  // ── 空状態の次の一手（工程ビューと同じ文） ────────────────────────────
  const emptyKind = (): PhaseKind => (session() ? "estimate" : "extract");
  const emptyHint = () => nextStepHint(emptyKind(), session() ? "doing" : "todo");
  const emptyPrompt = () => nextStepPrompt(emptyKind(), session() ? "doing" : "todo");

  return (
    <div class="screen-estimate">
      <section class="estimate-drawing" aria-label="図面">
        <DrawingPane
          docs={docs()}
          file={file()}
          page={page()}
          image={image()}
          sheet={currentSheet()}
          region={region()}
          zoom={zoom()}
          onSelectDoc={(f) => {
            setFile(f);
            setPage(1);
            setRegion(null);
          }}
          onPage={(p) => {
            setPage(p);
            setRegion(null);
          }}
          onZoom={setZoom}
          onRetry={() => {
            const f = file();
            if (f != null) props.onRetryPage(f, page());
          }}
        />
      </section>

      <section class="estimate-items" aria-label="明細">
        <div class="estimate-head">
          <div class="estimate-head-main">
            <span class="estimate-title">{session()?.project_name ?? "積算"}</span>
            <Show when={session()}>
              {(s) => (
                <>
                  <span class="estimate-meta">
                    revision {s().revision} ・ 明細 {s().items.length} 行
                    <Show when={pending() > 0}> ・ 要確定 {pending()} 行</Show>
                  </span>
                  <Show when={pinLabel()}>
                    {(l) => (
                      <span
                        class={["sources-badge", { warn: pinBehind(), confirmed: !pinBehind() }]}
                        title={
                          pinBehind()
                            ? "積算の根拠にした受領図より新しい受領図が台帳にあります（資料画面で差分を確認）"
                            : "この受領図を根拠に積算しています"
                        }
                      >
                        {l()}
                      </span>
                    )}
                  </Show>
                </>
              )}
            </Show>
          </div>
        </div>

        <Show when={props.view.store_error}>
          {(e) => (
            <p class="sources-error" role="alert">
              積算セッションを読めません: {e()}
            </p>
          )}
        </Show>

        <Show
          when={session() && session()!.items.length > 0}
          fallback={
            <div class="phase-next estimate-empty">
              <span class="phase-next-label">次の一手</span>
              <p>{session() ? "明細がまだありません。" : "積算セッションがまだありません。"}{emptyHint()}</p>
              <Show when={emptyPrompt() !== ""}>
                <button
                  class="phase-next-btn"
                  onClick={() => props.onAskCompanion(emptyPrompt())}
                  title={`入力欄に「${emptyPrompt()}」を入れます（送信は Enter）`}
                >
                  チャットに依頼文を入れる
                </button>
              </Show>
            </div>
          }
        >
          <Show when={(session()?.flags.length ?? 0) > 0}>
            <ul class="estimate-flags" aria-label="決定論クロスチェック">
              <For each={session()!.flags}>
                {(f) => (
                  <li class={{ critical: f.severity === "critical", warn: f.severity === "warn" }}>
                    <span class="estimate-flag-sev">{severityLabel(f.severity)}</span>
                    <span class="estimate-flag-msg" title={f.check}>
                      {f.message}
                    </span>
                  </li>
                )}
              </For>
            </ul>
          </Show>

          <div class="estimate-table-wrap">
            <table class="estimate-table">
              <thead>
                <tr>
                  <th>名称</th>
                  <th>仕様</th>
                  <th class="num">数量</th>
                  <th>単位</th>
                  <th class="num">単価</th>
                  <th class="num">金額</th>
                  <th>確度</th>
                </tr>
              </thead>
              <For each={sections()}>
                {(sec) => (
                  <tbody>
                    <tr class="estimate-section">
                      <th colspan={5}>{sec.category}</th>
                      <td class="num">{formatYen(sec.subtotal)}</td>
                      <td />
                    </tr>
                    <For each={sec.items}>
                      {(it) => (
                        <tr
                          class={[
                            "estimate-row",
                            {
                              selected: selectedId() === it.id,
                              glow: glow().has(it.id),
                              pending: it.confidence !== "confirmed",
                              placeholder: it.confidence === "placeholder",
                            },
                          ]}
                          onClick={() => selectItem(it.id)}
                          title={it.note}
                        >
                          <td class="name">{it.name}</td>
                          <td class="spec">{it.spec}</td>
                          <td class="num">{formatQty(it.quantity)}</td>
                          <td class="unit">{it.unit}</td>
                          <td class="num">
                            <Show when={it.base_price != null}>
                              <span class="estimate-base" title="基本料（数量に依らず掛かる固定費）">
                                基本 {formatYen(it.base_price!)} +{" "}
                              </span>
                            </Show>
                            {formatYen(it.unit_price)}
                          </td>
                          <td class="num amount">{formatYen(it.amount)}</td>
                          <td class="conf">
                            <span
                              class={[
                                "sources-badge",
                                {
                                  confirmed: it.confidence === "confirmed",
                                  warn: it.confidence === "placeholder",
                                },
                              ]}
                              title={`${confidenceLabel(it.confidence)}（${sourceLabel(it.source)}）`}
                            >
                              <Show when={it.quantity_confidence} fallback={confidenceLabel(it.confidence)}>
                                数量:{confidenceLabel(it.quantity_confidence!)} / 単価:{it.price_basis ? confidenceLabel(it.price_basis.confidence) : "根拠未設定"}
                              </Show>
                            </span>
                            <Show when={it.price_basis}>
                              <small title={`${it.price_basis!.region} ${it.price_basis!.scope}`}>
                                {it.price_basis!.source}（{it.price_basis!.version}）
                              </small>
                            </Show>
                          </td>
                        </tr>
                      )}
                    </For>
                  </tbody>
                )}
              </For>
              <tfoot>
                <tr class="estimate-total">
                  <th colspan={5}>合計（税抜・値引き前）</th>
                  <td class="num">{formatYen(total())}</td>
                  <td />
                </tr>
              </tfoot>
            </table>
          </div>

          <Show when={selected()}>
            {(it) => (
              <div class="estimate-detail">
                <div class="estimate-detail-head">
                  <span class="estimate-detail-name">{it().name}</span>
                  <span class="estimate-meta">{sourceLabel(it().source)}</span>
                </div>
                <p class="estimate-detail-note">{it().note !== "" ? it().note : "（根拠メモなし）"}</p>
                <div class="estimate-detail-refs">
                  <Show
                    when={selectedRefs().length > 0}
                    fallback={
                      <span class="estimate-meta">
                        {declaredButUnresolved(it(), session()?.documents ?? [], sheets())
                          ? "宣言された出典の資料が案件フォルダにありません（案件外の資料 / 旧データ。図面側はそのまま）"
                          : "出典の図番が根拠メモにありません（図面側はそのまま）"}
                      </span>
                    }
                  >
                    <span class="estimate-meta">出典:</span>
                    <For each={selectedRefs()}>
                      {(r) => (
                        <button
                          class={[
                            "estimate-ref",
                            {
                              active: file() === r.file && page() === r.page,
                              structured: r.structured === true,
                            },
                          ]}
                          onClick={() => showRef(r)}
                          title={
                            (r.structured
                              ? `積算士が宣言した出典${r.region ? "（領域あり）" : ""}${r.note ? `: ${r.note}` : ""}`
                              : "根拠メモの図番から推定した出典") + `（${r.file} ${r.page} ページ）`
                          }
                        >
                          {r.drawingNo}
                        </button>
                      )}
                    </For>
                  </Show>
                </div>
              </div>
            )}
          </Show>
        </Show>
      </section>
    </div>
  );
}
