import { createEffect, createMemo, createSignal, createUniqueId, For, onCleanup, Show } from "solid-js";
import type { ScreenKind } from "../../apps/estimate/phases";
import { SCREENS, TIERS, screenEntry } from "../packages";
import homeIcon from "@phosphor-icons/core/assets/regular/house.svg";
import filesIcon from "@phosphor-icons/core/assets/regular/files.svg";
import estimateIcon from "@phosphor-icons/core/assets/regular/calculator.svg";
import cadIcon from "@phosphor-icons/core/assets/regular/blueprint.svg";
import bimIcon from "@phosphor-icons/core/assets/regular/cube-transparent.svg";
import modelIcon from "@phosphor-icons/core/assets/regular/cube.svg";
import surveyIcon from "@phosphor-icons/core/assets/regular/map-trifold.svg";
import reviewIcon from "@phosphor-icons/core/assets/regular/clipboard-text.svg";
import siteIcon from "@phosphor-icons/core/assets/regular/hard-hat.svg";
import deliveryIcon from "@phosphor-icons/core/assets/regular/package.svg";
import checkIcon from "@phosphor-icons/core/assets/regular/check.svg";
import caretIcon from "@phosphor-icons/core/assets/regular/caret-down.svg";

const ICONS = { project: homeIcon, sources: filesIcon, "estimate-v2": estimateIcon, cad: cadIcon,
  "bim-cim": bimIcon, model: modelIcon, survey: surveyIcon, "drawing-review": reviewIcon,
  site: siteIcon, delivery: deliveryIcon };

type Props = {
  projectName: string | null;
  screen: ScreenKind;
  onScreenChange: (screen: ScreenKind) => void;
};

/** 共通機能と専門パッケージの入口（spec 38）。選択は画面状態から導き、メニューは開閉だけを持つ。 */
export default function ScreenPicker(props: Props) {
  const id = createUniqueId();
  const [open, setOpen] = createSignal(false);
  const [position, setPosition] = createSignal({ left: "0px", top: "0px", width: "360px", "max-height": "680px" });
  const selected = createMemo(() => screenEntry(props.screen) ?? SCREENS[0]);
  let root!: HTMLDivElement;
  let trigger!: HTMLButtonElement;
  let menu: HTMLDivElement | undefined;
  const items = () => Array.from(menu?.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]') ?? []);
  const close = (restoreFocus = false) => {
    setOpen(false);
    if (restoreFocus) trigger.focus();
  };
  const place = () => {
    const rect = trigger.getBoundingClientRect();
    const width = Math.min(360, Math.max(0, window.innerWidth - 24));
    const top = rect.bottom + 8;
    setPosition({ left: `${Math.max(12, Math.min(rect.left, window.innerWidth - width - 12))}px`,
      top: `${top}px`, width: `${width}px`, "max-height": `${Math.max(0, Math.min(680, window.innerHeight - top - 12))}px` });
  };
  const focusItem = (index: number) => {
    const entries = items();
    entries.forEach((entry, i) => { entry.tabIndex = i === index ? 0 : -1; });
    entries[index]?.focus();
    entries[index]?.scrollIntoView?.({ block: "nearest" });
  };
  const show = (edge?: "first" | "last") => {
    if (!props.projectName) return;
    place();
    setOpen(true);
    queueMicrotask(() => {
      if (!open()) return;
      // 表示順（区分ごとのグループ）で数える。定義配列の添字に依存しない。
      const entries = items();
      focusItem(edge === "first" ? 0 : edge === "last" ? entries.length - 1
        : entries.findIndex(entry => entry.dataset.screen === selected().screen));
    });
  };
  const onMenuKeyDown = (event: KeyboardEvent) => {
    if (event.isComposing || event.defaultPrevented) return;
    const entries = items();
    const current = entries.indexOf(document.activeElement as HTMLButtonElement);
    switch (event.key) {
      case "ArrowDown": event.preventDefault(); focusItem((current + 1) % entries.length); break;
      case "ArrowUp": event.preventDefault(); focusItem((current - 1 + entries.length) % entries.length); break;
      case "Home": event.preventDefault(); focusItem(0); break;
      case "End": event.preventDefault(); focusItem(entries.length - 1); break;
      case "Escape": event.preventDefault(); event.stopPropagation(); close(true); break;
      // triggerを基点に通常のTab順へ戻す。メニュー内へフォーカスを閉じ込めない。
      case "Tab": close(true); break;
    }
  };
  const outside = (event: Event) => {
    if (open() && event.target instanceof Node && !root.contains(event.target)) close();
  };
  document.addEventListener("pointerdown", outside, true);
  document.addEventListener("focusin", outside);
  const resize = () => { if (open()) place(); };
  window.addEventListener("resize", resize);
  onCleanup(() => {
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("focusin", outside);
    window.removeEventListener("resize", resize);
  });
  createEffect(() => [props.projectName, props.screen] as const, () => close(), { defer: true });

  return <div class="package-picker" ref={root}>
    <button ref={trigger} type="button" class="screen-picker-trigger" aria-label="画面を切り替え"
      aria-describedby={`${id}-current`} aria-haspopup="menu" aria-expanded={open() ? "true" : "false"}
      aria-controls={open() ? `${id}-menu` : undefined} disabled={!props.projectName}
      data-screen={props.projectName ? selected().screen : ""}
      onClick={() => open() ? close() : show()}
      onKeyDown={event => {
        if (!event.isComposing && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
          event.preventDefault(); show(event.key === "ArrowDown" ? "first" : "last");
        }
      }}>
      <span class="phosphor-icon" aria-hidden="true" innerHTML={ICONS[selected().screen]} />
      <span id={`${id}-current`}>{props.projectName ? selected().label : "案件を選択してください"}</span>
      <span class="phosphor-icon screen-picker-caret" aria-hidden="true" innerHTML={caretIcon} />
    </button>
    <Show when={open()}>
      <div ref={el => (menu = el)} id={`${id}-menu`} role="menu" aria-label="画面を選択" class="screen-picker-menu"
        style={position()} onKeyDown={onMenuKeyDown}>
        <For each={TIERS}>{tier => <div role="group" class="screen-picker-group" aria-labelledby={`${id}-${tier.tier}-heading`}>
        <div class="screen-picker-heading" id={`${id}-${tier.tier}-heading`} role="presentation">{tier.label}</div>
        <For each={SCREENS.filter(entry => entry.tier === tier.tier)}>{entry => <button type="button" role="menuitemradio" class="screen-picker-card"
          data-screen={entry.screen} aria-checked={entry.screen === selected().screen ? "true" : "false"}
          aria-labelledby={`${id}-${entry.screen}-name`}
          aria-describedby={`${id}-${entry.screen}-description${entry.ready ? "" : ` ${id}-${entry.screen}-status`}`}
          tabindex={-1} onClick={() => { props.onScreenChange(entry.screen); close(true); }}>
          {/* ビルド時に取り込んだ公式SVGのみを使用する。 */}
          <span class="screen-picker-icon phosphor-icon" aria-hidden="true" innerHTML={ICONS[entry.screen]} />
          <span class="screen-picker-copy">
            <span class="screen-picker-title"><span class="screen-picker-name" id={`${id}-${entry.screen}-name`}>{entry.label}</span>
              <Show when={!entry.ready}><span class="screen-picker-badge" id={`${id}-${entry.screen}-status`}>準備中</span></Show>
            </span>
            <span class="screen-picker-description" id={`${id}-${entry.screen}-description`}>{entry.description}</span>
          </span>
          <Show when={entry.screen === selected().screen}><span class="screen-picker-check phosphor-icon" aria-hidden="true" innerHTML={checkIcon} /></Show>
        </button>}</For>
        </div>}</For>
      </div>
    </Show>
  </div>;
}
