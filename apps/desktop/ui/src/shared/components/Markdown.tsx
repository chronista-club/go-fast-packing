/**
 * Markdown — Agent の本文を markdown として描画する（C2）。
 *
 * 積算は**表で語る仕事**（明細・面積表・部材リスト）なので、素のテキスト表示では
 * Agent の回答が読めない。解析は marked、サニタイズは DOMPurify、装飾は creo-ui の
 * デザイントークン（`.md-body` の CSS）に任せる。
 *
 * creo-ui の `md-view` パッケージ（WASM 版 mdast パーサ）を将来使えるようにするため、
 * 描画は**本コンポーネント 1 箇所に閉じ込める**。md-view が npm 公開され WASM 依存が
 * 解けたら、ここの中身だけ差し替えれば全面に効く。
 *
 * **リンクは必ず native へ委譲する**: WebView 内で `<a href>` の遷移を許すと、単一 HTML
 * を焼き込んでいる gfp-app では戻る手段が無く復帰不能になる（2026-08-28 実機で発生し
 * アプリ強制終了に至った）。クリックは preventDefault し `{kind:"open"}` IPC で送る。
 */
import DOMPurify from "dompurify";
import { marked } from "marked";
import mermaid from "mermaid";
import { createEffect } from "solid-js";

// mermaid の初期化は 1 回だけ。dark テーマ + creo トークンに寄せた配色。
// startOnLoad=false: 描画タイミングは本コンポーネントが制御する（streaming 中の
// 未完成定義を勝手に描かせない）。
let mermaidReady = false;
function ensureMermaid() {
  if (mermaidReady) return;
  mermaid.initialize({
    startOnLoad: false,
    theme: "dark",
    securityLevel: "strict",
    fontFamily: "var(--typography-family-sans, system-ui)",
    // **htmlLabels は必ず false**: 既定の true だとラベルが <foreignObject> 内の HTML に
    // なり、SVG プロファイルの DOMPurify で丸ごと落ちて「図形だけ出て文字が消える」
    // （2026-08-28 実機で発生）。false なら SVG <text> で出るのでサニタイザを通る。
    htmlLabels: false, // mermaid 11 はトップレベル指定も見る（flowchart 配下だけでは効かない）
    flowchart: { htmlLabels: false },
    class: { htmlLabels: false },
    sequence: { useMaxWidth: true },
    er: { useMaxWidth: true },
    gantt: { useMaxWidth: true },
  });
  mermaidReady = true;
}

/** 連番 id（mermaid.render は一意 id を要求する）。 */
let mermaidSeq = 0;

/** markdown → sanitize 済み HTML（純関数）。 */
export function renderMarkdown(text: string): string {
  // GFM（表・打ち消し線・タスクリスト）を有効化。breaks = 改行をそのまま <br> に
  // （チャットの体感に合わせる。markdown の厳密仕様より会話の読みやすさを優先）。
  const html = marked.parse(text, { gfm: true, breaks: true, async: false }) as string;
  // security review 2026-08-28 の指摘に対する多層防御:
  // - form / formaction: submit は下の onClick（a[href] だけを見る）を素通りし、IPC も
  //   介さず native のトップレベル遷移として発火する = 復帰不能事故の別経路。native 側の
  //   navigation handler が最後の砦だが、そもそも生成させない
  // - style: `background-image:url(https://evil/…)` が描画時に外部 GET を飛ばす受動
  //   ビーコンになる（prompt injection 成功の確認に使える）。装飾は creo トークン側の
  //   CSS が担うので、本文に inline style は要らない
  return DOMPurify.sanitize(html, {
    FORBID_TAGS: ["form", "input", "button"],
    FORBID_ATTR: ["formaction", "style"],
  });
}

/**
 * href を native へ渡す payload に変換する（純関数）。
 * http/https 以外は null = 何もしない（native 側でも同じ検査をする二重の防波堤）。
 */
export function linkOpenPayload(href: string): string | null {
  if (!href.startsWith("http://") && !href.startsWith("https://")) return null;
  return JSON.stringify({ kind: "open", url: href });
}

export default function Markdown(props: { text: string; class?: string }) {
  let el: HTMLDivElement | undefined;

  // 描画のたびに: ①リンク属性の保険 ②mermaid ブロックを図に差し替え。
  createEffect(
    () => props.text,
    () => {
      if (!el) return;
    el.querySelectorAll("a[href]").forEach((a) => a.setAttribute("rel", "noreferrer"));

    // ```mermaid ブロック → SVG。streaming 中は定義が未完成で render が投げるため、
    // 失敗したらコードブロックのまま静かに残す（完成した時点で図になる）。
    const blocks = el.querySelectorAll<HTMLElement>("pre > code.language-mermaid");
    if (blocks.length === 0) return;
    ensureMermaid();
    blocks.forEach((code) => {
      const src = code.textContent ?? "";
      if (!src.trim()) return;
      const id = `mmd-${++mermaidSeq}`;
      mermaid
        .render(id, src)
        .then(({ svg }) => {
          const pre = code.parentElement;
          if (!pre || !pre.isConnected) return;
          const clean = DOMPurify.sanitize(svg, {
            USE_PROFILES: { svg: true, svgFilters: true },
          });
          // ラベルが <foreignObject>（HTML）で来ると SVG プロファイルのサニタイズで
          // 落ち、「図形は出るが文字が消える」状態になる（2026-08-28 実機で発生）。
          // htmlLabels:false で防いでいるが、mermaid の版が変わって再発した時に
          // 気づけるよう検出だけ残す（正常時は無言）。
          const droppedLabels = (svg.match(/<foreignObject/gi) ?? []).length;
          if (droppedLabels > 0) {
            console.warn(
              `[mermaid] foreignObject を ${droppedLabels} 個検出 — htmlLabels 設定が効いていない可能性（ノードの文字が消えます）`,
            );
          }
          const holder = document.createElement("div");
          holder.className = "md-mermaid";
          holder.innerHTML = clean;
          pre.replaceWith(holder);
        })
        .catch((err) => {
          // 未完成 / 構文エラー: コードブロックのまま（次の増分で再試行される）。
          // ただし観測できないと直せないので warn には出す。
          console.warn(`[mermaid] render failed id=${id}: ${String(err).slice(0, 200)}`);
        });
    });
    },
  );

  // click と auxclick（中クリック）の両方を抑止する。中ボタンは click ではなく
  // auxclick を発火するため、click だけ購読していると preventDefault を回避できた
  // （security review 2026-08-28）。
  const onClick = (e: MouseEvent) => {
    const anchor = (e.target as HTMLElement | null)?.closest?.("a[href]");
    if (!anchor) return;
    // WebView 内遷移は常に止める（復帰不能になるため、開けない URL でも遷移させない）。
    e.preventDefault();
    // 中クリック / Cmd+クリックは「新しいウィンドウで開く」要求になり得るので伝播も断つ。
    e.stopPropagation();
    const payload = linkOpenPayload(anchor.getAttribute("href") ?? "");
    // 主ボタン以外（中クリック等）でも system browser 委譲は同じ挙動でよい。
    if (payload) window.ipc?.postMessage(payload);
  };

  return (
    <div
      ref={el}
      class={props.class ? `md-body ${props.class}` : "md-body"}
      onClick={onClick}
      onAuxClick={onClick}
      innerHTML={renderMarkdown(props.text)}
    />
  );
}
