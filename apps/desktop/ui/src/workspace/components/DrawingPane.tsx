/**
 * DrawingPane — 積算 Screen の図面側（S3、docs/PANE-MECHANISM.md §7）。
 *
 * セッションが束ねた資料（PDF）をタブに、選んだ資料のページを画像で見せる。画像は native が pdftoppm で
 * 描いて `gfp:page` で返す（要求は container の `onRenderPage`、ここは表示だけ）。
 * 明細行の選択で container が `file` / `page` を動かす（出典の図番 → 台帳の図面）。
 *
 * 描けない資料（未ダウンロード / 台帳に無い / 案件外）は理由の文を出す（無反応にしない）。
 */
import { createEffect, For, Show } from "solid-js";
import type { SheetEntry } from "../sources";
import {
  drawingDocHint,
  type DrawingDoc,
  type PageEvent,
  type SourceRegionView,
} from "../../apps/estimate/estimate";

export type Zoom = "fit" | "actual";

type DrawingPaneProps = {
  /** 図面タスクでは積算への利用状況を表示しない。既存積算画面は既定のまま。 */
  purpose?: "estimate" | "cad";
  docs: DrawingDoc[];
  /** 選択中の資料（`DrawingDoc.file`）。null = 何も選べない */
  file: string | null;
  page: number;
  /** 表示中のページの画像。undefined = 未要求、null = 描画中 */
  image: PageEvent | null | undefined;
  /** 表示中のページの図面（台帳）。図番・図面名の見出しに使う */
  sheet: SheetEntry | null;
  /** 出典の領域（ページ比率、左上原点）。構造化された出典で飛んだときだけ。null = 無し */
  region: SourceRegionView | null;
  zoom: Zoom;
  onSelectDoc: (file: string) => void;
  onPage: (page: number) => void;
  onZoom: (zoom: Zoom) => void;
  onRetry: () => void;
};

export default function DrawingPane(props: DrawingPaneProps) {
  const current = () => props.docs.find((d) => d.file != null && d.file === props.file) ?? null;
  // 出典の領域を画面内に（画像が載った後 / 領域が変わった後の次フレームで）
  let regionEl: HTMLDivElement | undefined;
  const reveal = () =>
    requestAnimationFrame(() =>
      regionEl?.scrollIntoView({ block: "center", inline: "center", behavior: "smooth" }),
    );
  // 画像が変わる遷移は onLoad が担当し、同じ画像のまま領域だけ変わったときだけここで寄せる
  // （両方で呼ぶと smooth scroll が二重に走る。レビュー指摘）
  createEffect(
    () => [props.region, props.image?.png] as const,
    ([region, png], prev) => {
      if (region && prev && prev[1] === png) reveal();
    },
  );
  // 総ページ数: 描画結果（pdfinfo）> 台帳の枚数 > 不明
  const pages = () => props.image?.pages ?? current()?.pages ?? null;
  const canPrev = () => props.page > 1;
  const canNext = () => {
    const n = pages();
    return n == null || props.page < n;
  };
  const caption = () => {
    const s = props.sheet;
    if (!s) return "";
    const parts = [s.drawing_no, s.name].filter((x): x is string => x != null && x !== "");
    return parts.join(" ");
  };

  return (
    <div class="drawing">
      <div class="drawing-tabs" role="tablist" aria-label="資料">
        <For each={props.docs}>
          {(d) => (
            <button
              class={[
                "drawing-tab",
                {
                  active: d.file != null && d.file === props.file,
                  disabled: d.file == null,
                },
              ]}
              role="tab"
              aria-selected={d.file != null && d.file === props.file ? "true" : "false"}
              disabled={d.file == null}
              onClick={() => d.file != null && props.onSelectDoc(d.file)}
              title={d.status === "ok" ? (d.file ?? d.label) : drawingDocHint(d.status)}
            >
              <span class="drawing-tab-label">{d.label}</span>
              <Show when={!d.bundled && props.purpose !== "cad"}>
                <span
                  class="sources-badge"
                  title="積算セッションに束ねていない受領図（参照のみ）。チャットで「この図面も束ねて」と頼むと数量根拠に使えます"
                >
                  未使用
                </span>
              </Show>
              <Show when={d.primary}>
                <span class="sources-badge confirmed" title="主図面（床面積最大 = 積算の基準）">
                  主
                </span>
              </Show>
              <Show when={d.status === "revised"}>
                <span class="sources-badge warn">差替後</span>
              </Show>
              <Show when={d.status === "placeholder"}>
                <span class="sources-badge warn">未DL</span>
              </Show>
              <Show when={d.status === "missing"}>
                <span class="sources-badge warn">見つからない</span>
              </Show>
            </button>
          )}
        </For>
      </div>

      <Show
        when={current()}
        fallback={
          <p class="drawing-empty">
            {props.docs.length === 0
              ? "積算セッションに束ねた図面がここに出ます。"
              : "表示できる図面がありません（案件フォルダ外の図面 / 古い積算）。"}
          </p>
        }
      >
        {(doc) => (
          <>
            <div class="drawing-bar">
              <span class="drawing-caption" title={doc().file ?? undefined}>
                {caption() !== "" ? caption() : doc().label}
              </span>
              <span class="drawing-nav">
                <button
                  class="drawing-nav-btn"
                  disabled={!canPrev()}
                  onClick={() => props.onPage(props.page - 1)}
                  title="前のページ"
                >
                  ‹
                </button>
                <span class="drawing-page">
                  {props.page}
                  <Show when={pages() != null}> / {pages()}</Show>
                </span>
                <button
                  class="drawing-nav-btn"
                  disabled={!canNext()}
                  onClick={() => props.onPage(props.page + 1)}
                  title="次のページ"
                >
                  ›
                </button>
                <button
                  class="drawing-nav-btn zoom"
                  onClick={() => props.onZoom(props.zoom === "fit" ? "actual" : "fit")}
                  title={props.zoom === "fit" ? "原寸で見る（スクロール）" : "幅に合わせる"}
                >
                  {props.zoom === "fit" ? "原寸" : "幅"}
                </button>
              </span>
            </div>
            <Show when={drawingDocHint(doc().status) !== ""}>
              <p class={["drawing-hint", { warn: doc().status !== "revised" }]}>
                {drawingDocHint(doc().status)}
              </p>
            </Show>
            <Show when={!doc().bundled && props.purpose !== "cad"}>
              <p class="drawing-hint">
                積算セッションに束ねていない受領図です（参照のみ）。チャットで「この図面も束ねて」と頼むと数量根拠に使えます。
              </p>
            </Show>
            <div class={["drawing-canvas", { actual: props.zoom === "actual" }]}>
              <Show
                when={props.image?.png}
                fallback={
                  <Show
                    when={props.image?.error}
                    fallback={<p class="drawing-status">{props.image === null ? "描画中…" : ""}</p>}
                  >
                    {(err) => (
                      <div class="drawing-status error" role="alert">
                        <p>{err()}</p>
                        <button class="sources-rescan" onClick={() => props.onRetry()}>
                          再試行
                        </button>
                      </div>
                    )}
                  </Show>
                }
              >
                {(png) => (
                  <div class="drawing-sheet">
                    <img
                      class="drawing-img"
                      src={png()}
                      alt={`${doc().label} ${props.page} ページ`}
                      draggable={false}
                      onLoad={() => props.region && reveal()}
                    />
                    <Show when={props.region}>
                      {(r) => (
                        <div
                          class="drawing-region"
                          ref={(el) => (regionEl = el)}
                          style={{
                            left: `${r().x0 * 100}%`,
                            top: `${r().y0 * 100}%`,
                            width: `${(r().x1 - r().x0) * 100}%`,
                            height: `${(r().y1 - r().y0) * 100}%`,
                          }}
                          title="出典の領域（積算士がここを読んだ）"
                        />
                      )}
                    </Show>
                  </div>
                )}
              </Show>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}
