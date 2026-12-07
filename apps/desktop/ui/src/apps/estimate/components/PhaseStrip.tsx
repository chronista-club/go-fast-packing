/**
 * PhaseStrip — 工程ストリップ = ナビ（docs/PANE-MECHANISM.md §6、S2）。
 *
 * ヘッダ常設の工程帯。資料 → 抽出 → 積算 → 精緻化 → 納品 を点列で並べ、工程を選ぶとその Screen が
 * 舞台に立つ。現在地（●）・完了（✓）・未着手（○）を視覚区別する。判定は `phases.ts` の純関数。
 * 承認（検印）は v1 では出さない。
 */
import { For } from "solid-js";
import { PHASES, type PhaseKind, type PhaseState, type ScreenKind } from "../phases";

type PhaseStripProps = {
  states: Record<PhaseKind, PhaseState>;
  /** 工程の現在地（左から最初の未完了）。 */
  current: PhaseKind;
  /** 舞台に出ている Screen。 */
  screen: ScreenKind;
  onSelect: (screen: ScreenKind) => void;
};

const MARK: Record<PhaseState, string> = { done: "✓", doing: "●", todo: "○" };
const STATE_LABEL: Record<PhaseState, string> = { done: "完了", doing: "進行中", todo: "未着手" };

export default function PhaseStrip(props: PhaseStripProps) {
  return (
    <nav class="phasestrip" aria-label="工程">
      <For each={PHASES}>
        {(p) => {
          const state = () => props.states[p.kind];
          return (
            <button
              class={[
                "phasestrip-phase",
                {
                  active: props.screen === p.kind,
                  current: props.current === p.kind,
                  done: state() === "done",
                  doing: state() === "doing",
                  todo: state() === "todo",
                },
              ]}
              onClick={() => props.onSelect(p.kind)}
              title={`${p.label}: ${props.current === p.kind && state() !== "done" ? "現在地" : STATE_LABEL[state()]}`}
              aria-current={props.screen === p.kind ? "page" : undefined}
            >
              <span class="phasestrip-mark">{state() === "todo" && props.current === p.kind ? "●" : MARK[state()]}</span>
              <span class="phasestrip-label">{p.label}</span>
            </button>
          );
        }}
      </For>
    </nav>
  );
}
