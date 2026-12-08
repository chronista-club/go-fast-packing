import { For, Show } from "solid-js";
import type { CompanionSide } from "./AppShell";
import { type ScreenKind } from "../../apps/estimate/phases";
import { screenEntry } from "../packages";
import { MAIN_WORKFLOW_SCREENS } from "../route";
import ScreenPicker from "./ScreenPicker";

type AppHeaderProps = {
  projectName: string | null;
  screen: ScreenKind;
  onScreenChange: (screen: ScreenKind) => void;
  companionSide: CompanionSide;
  onToggleCompanionSide: () => void;
};

export default function AppHeader(props: AppHeaderProps) {
  const activeScreen = () => screenEntry(props.screen)?.screen ?? "project";
  return (
    <>
      <span class="app-header-brand">GFP</span>
      <Show when={props.projectName}>
        <span class="app-header-project">{props.projectName}</span>
      </Show>
      <ScreenPicker projectName={props.projectName} screen={props.screen} onScreenChange={props.onScreenChange} />
      <Show when={props.projectName}>
        <nav class="app-header-quick-nav" aria-label="主要画面">
          <For each={MAIN_WORKFLOW_SCREENS}>{item =>
            <button
              type="button"
              class="app-header-quick-pill"
              data-quick-screen={item.screen}
              aria-current={activeScreen() === item.screen ? "page" : undefined}
              onClick={() => props.onScreenChange(item.screen)}
            >{item.shortLabel}</button>
          }</For>
        </nav>
      </Show>
      {/* チャットパネルの左右位置切替。 */}
      <button
        class="app-header-side-toggle"
        onClick={props.onToggleCompanionSide}
        title={`チャットパネルを${props.companionSide === "right" ? "左" : "右"}へ`}
      >
        {props.companionSide === "right" ? "◧" : "◨"}
      </button>
    </>
  );
}
