import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";

type CompanionProps = {
  open: boolean;
  onToggle: () => void;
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
