/**
 * AppHeader — アプリ全体軸のヘッダ（docs/PANE-MECHANISM.md §2）。
 *
 * ここに置くのは「アプリ / プロジェクトの属性」だけ。会話の属性（model picker・
 * コストメーター・context ゲージ）は Companion 側に属するため持ち上げない。
 *
 * S2: PhaseStrip（工程ストリップ = ナビ）がここに入る。R2 の暫定タブ（会話 / 資料）は
 * 置き換わった — 会話は Screen ではなくチャットパネル（Companion）に移った。
 */
import { For, Show } from "solid-js";
import type { CompanionSide } from "./AppShell";
import { type PhaseKind, type PhaseState, type ScreenKind } from "../../apps/estimate/phases";
import { screenEntry } from "../packages";
import { MAIN_WORKFLOW_SCREENS } from "../route";
import ScreenPicker from "./ScreenPicker";

type AppHeaderProps = {
  /** active なプロジェクト名（未確定なら null）。 */
  projectName: string | null;
  /** Stage に出ている Screen。 */
  screen: ScreenKind;
  states: Record<PhaseKind, PhaseState>;
  current: PhaseKind;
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
      {/* チャットパネルの左右位置。「使ってみて決める」ための設定（PANE-MECHANISM §2）。 */}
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
