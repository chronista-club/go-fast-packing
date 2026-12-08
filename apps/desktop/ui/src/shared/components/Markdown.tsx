import DOMPurify from "dompurify";
import { marked } from "marked";
import mermaid from "mermaid";
import { createEffect } from "solid-js";

let mermaidReady = false;
function ensureMermaid() {
  if (mermaidReady) return;
  mermaid.initialize({
    startOnLoad: false,
    theme: "dark",
    securityLevel: "strict",
    fontFamily: "var(--typography-family-sans, system-ui)",
    // Mermaid 11 はトップレベル指定も見るため両方 false にし、DOMPurify で <foreignObject> ラベルが消えるのを防ぐ。
    htmlLabels: false,
    flowchart: { htmlLabels: false },
    class: { htmlLabels: false },
    sequence: { useMaxWidth: true },
    er: { useMaxWidth: true },
    gantt: { useMaxWidth: true },
  });
  mermaidReady = true;
}

let mermaidSeq = 0;

export function renderMarkdown(text: string): string {
  const html = marked.parse(text, { gfm: true, breaks: true, async: false }) as string;
  return DOMPurify.sanitize(html, {
    FORBID_TAGS: ["form", "input", "button"],
    FORBID_ATTR: ["formaction", "style"],
  });
}

export function linkOpenPayload(href: string): string | null {
  if (!href.startsWith("http://") && !href.startsWith("https://")) return null;
  return JSON.stringify({ kind: "open", url: href });
}

export default function Markdown(props: { text: string; class?: string }) {
  let el: HTMLDivElement | undefined;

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
          console.warn(`[mermaid] render failed id=${id}: ${String(err).slice(0, 200)}`);
        });
    });
    },
  );

  const onClick = (e: MouseEvent) => {
    const anchor = (e.target as HTMLElement | null)?.closest?.("a[href]");
    if (!anchor) return;
    // WebView 内遷移は常に止める（復帰不能になるため、開けない URL でも遷移させない）。
    e.preventDefault();
    e.stopPropagation();
    const payload = linkOpenPayload(anchor.getAttribute("href") ?? "");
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
