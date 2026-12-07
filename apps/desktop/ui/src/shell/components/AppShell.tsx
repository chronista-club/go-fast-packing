/**
 * AppShell — 「工程 = 画面」の器（docs/PANE-MECHANISM.md §2）。
 *
 * 原理:「中央 = その人がいまやること、左右 = いつも同じ道具」。
 * Header / Sidebar / Stage / Companion の 4 スロットを CSS grid で並べるだけで、
 * 各スロットの中身は知らない（差し込み口に徹する）。
 *
 * Companion の左右位置は未確定のため `side` で切り替えられる（grid-template-areas
 * の宣言だけが変わり、子コンポーネントは不変）。Stage が中央であることは設計原理
 * そのものなので動かさない。
 */
import { createSignal, For, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import folderIcon from "@phosphor-icons/core/assets/regular/folder-simple.svg";
import houseIcon from "@phosphor-icons/core/assets/regular/house.svg";
import { clickLeftRail, railOf, SHELL_RAILS, type ShellRailId, type ShellScene } from "../route";
import WindowBar from "./WindowBar";

export type CompanionSide = "left" | "right";

type AppShellProps = {
  header: JSX.Element;
  sidebar: JSX.Element;
  stage: JSX.Element;
  companion: JSX.Element;
  /** チャットパネルの位置（既定 right）。使ってみて決めるための設定。 */
  companionSide: CompanionSide;
  /** 3x3 Principal Layout（design 43）の pseudo-route */
  route?: string;
  /** 現在の Scene（workspace / drive / settings） */
  scene?: ShellScene;
  /** 左 Rail（cases / drive / settings）の選択通知 */
  onSelectRail?: (rail: ShellRailId) => void;
};

export default function AppShell(props: AppShellProps) {
  // ウインドウ単位。案件の切替では開閉をリセットしない。
  const [sidebarOpen, setSidebarOpen] = createSignal(true);
  const [peekOpen, setPeekOpen] = createSignal(true);
  const toggleSidebar = () => setSidebarOpen(open => !open);
  const activeRail = () => railOf(props.route ?? "/cases");
  const topRails = () => SHELL_RAILS.filter(r => r.anchor === "top");
  const bottomRails = () => SHELL_RAILS.filter(r => r.anchor === "bottom");
  const handleRailClick = (clicked: ShellRailId) => {
    const next = clickLeftRail(activeRail(), clicked, peekOpen());
    setPeekOpen(next.peekOpen);
    props.onSelectRail?.(next.nextRail);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing || !event.metaKey || !event.shiftKey || event.ctrlKey || event.altKey) return;
    // Shift+[ は配列・OSにより key が [ または { になる。
    if (event.key !== "[" && event.key !== "{") return;
    event.preventDefault();
    if (!event.repeat) toggleSidebar();
  };
  document.addEventListener("keydown",onKeyDown);
  onCleanup(() => document.removeEventListener("keydown",onKeyDown));
  return (
    <div
      class="app-shell"
      data-companion={props.companionSide}
      data-sidebar-open={String(sidebarOpen())}
      data-peek-open={String(peekOpen())}
      data-route={props.route ?? "/cases"}
      data-scene={props.scene ?? "workspace"}
    >
      <WindowBar sidebarOpen={sidebarOpen()} onToggleSidebar={toggleSidebar} />
      <header class="app-header" data-region="upEdge">{props.header}</header>
      <div id="app-sidebar" class="app-sidebar" data-region="leftEdge" hidden={!sidebarOpen()}>
        <nav class="app-left-rail" aria-label="Rail">
          <div class="app-rail-group">
            <For each={topRails()}>{rail =>
              <button
                type="button"
                class="app-rail-btn"
                data-rail={rail.id}
                aria-label={rail.label}
                title={rail.label}
                aria-current={activeRail() === rail.id ? "page" : undefined}
                onClick={() => handleRailClick(rail.id)}
              >
                <span class="phosphor-icon" aria-hidden="true" innerHTML={rail.id === "cases" ? houseIcon : folderIcon} />
              </button>
            }</For>
          </div>
          <div class="app-rail-group app-rail-bottom">
            <For each={bottomRails()}>{rail =>
              <button
                type="button"
                class="app-rail-btn"
                data-rail={rail.id}
                aria-label={rail.label}
                title={rail.label}
                aria-current={activeRail() === rail.id ? "page" : undefined}
                onClick={() => handleRailClick(rail.id)}
              >
                <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                  <circle cx="12" cy="12" r="3" />
                  <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h0a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h0a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v0a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
                </svg>
              </button>
            }</For>
          </div>
        </nav>
        <div class="app-left-peek" data-peek="cases" data-expanded={String(peekOpen())} hidden={!peekOpen()}>
          {props.sidebar}
        </div>
      </div>
      <main class="app-stage" data-region="center">{props.stage}</main>
      <div class="app-companion" data-region="rightEdge">{props.companion}</div>
    </div>
  );
}
