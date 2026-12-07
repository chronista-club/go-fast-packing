/**
 * Companion — チャットパネル（docs/PANE-MECHANISM.md §2）。
 *
 * CHAT の常駐先。**Screen ではない**（全工程画面に存在する道具）。S2 でチャット
 * （ChatLog + Composer）がここへ引っ越した。
 *
 * 折りたたみは幅 0 にせず細いレール（48px）を残す:「チャットは常駐」という設計原理を
 * 視覚的に保ち、実行中ターンの気配（busy）も消さないため。畳んでも子は **unmount しない**
 * （display:none で隠す） — DOM と入力値を保ち、作り直しで失う描画状態を避ける。display:none でも
 * フォーカスは外れ、WKWebView はスクロール位置を捨てるので、開いたときに App が末尾へ戻す。
 */
import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";

type CompanionProps = {
  open: boolean;
  onToggle: () => void;
  /** engine が応答中か（畳んだレールでも気配を出す）。 */
  busy?: boolean;
  children?: JSX.Element;
};

export default function Companion(props: CompanionProps) {
  return (
    <aside aria-label="Agent とのチャット" class={["companion", { open: props.open }]}>
      <button
        class="companion-toggle"
        data-rail="chat"
        aria-current={props.open ? "page" : undefined}
        onClick={props.onToggle}
        title={props.open ? "Agent とのチャットを畳む" : "Agent とのチャットを開く"}
        aria-expanded={props.open ? "true" : "false"}
      >
        <span class={["companion-toggle-icon", { busy: props.busy === true }]}>
          ◈
        </span>
        <Show when={props.open}>
          <span class="companion-toggle-label">CHAT</span>
        </Show>
      </button>
      <div class={["companion-body", { hidden: !props.open }]} data-peek="chat" data-expanded={String(props.open)}>
        {props.children}
      </div>
    </aside>
  );
}
