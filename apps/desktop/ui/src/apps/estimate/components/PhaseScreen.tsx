/**
 * PhaseScreen — 工程ビュー（S2）。専用画面がまだ無い工程（抽出 / 積算 / 精緻化 / 納品）の Screen。
 *
 * その工程の要約（`phaseSummary`）と次の一手（`nextStepHint`）を出す。編集はしない — 明細の編集は
 * Agent（積算士）経由の既存ループ、積算の専用画面（図面↔明細ペア）は S3。表示専用の component。
 */
import { For, Show } from "solid-js";
import {
  nextStepHint,
  nextStepPrompt,
  PHASES,
  phaseSummary,
  type PhaseFacts,
  type PhaseKind,
  type PhaseState,
} from "../phases";

type PhaseScreenProps = {
  kind: PhaseKind;
  facts: PhaseFacts;
  state: PhaseState;
  /** 「チャットに依頼文を入れる」: 依頼文を入力欄に入れてフォーカスする（畳まれていれば開く）。 */
  onAskCompanion: (prompt: string) => void;
};

const STATE_LABEL: Record<PhaseState, string> = { done: "完了", doing: "進行中", todo: "未着手" };

export default function PhaseScreen(props: PhaseScreenProps) {
  const label = () => PHASES.find((p) => p.kind === props.kind)?.label ?? props.kind;
  const lines = () => phaseSummary(props.kind, props.facts);
  const hint = () => nextStepHint(props.kind, props.state);
  const prompt = () => nextStepPrompt(props.kind, props.state);
  return (
    <div class="screen-phase">
      <div class="phase-head">
        <span class="phase-title">{label()}</span>
        <span class={["sources-badge", { confirmed: props.state === "done", warn: props.state === "doing" }]}>
          {STATE_LABEL[props.state]}
        </span>
      </div>
      <ul class="phase-facts">
        <For each={lines()}>{(l) => <li>{l}</li>}</For>
      </ul>
      <Show when={hint() !== ""}>
        <div class="phase-next">
          <span class="phase-next-label">次の一手</span>
          <p>{hint()}</p>
          <Show when={prompt() !== ""}>
            <button
              class="phase-next-btn"
              onClick={() => props.onAskCompanion(prompt())}
              title={`入力欄に「${prompt()}」を入れます（送信は Enter）`}
            >
              チャットに依頼文を入れる
            </button>
          </Show>
        </div>
      </Show>
    </div>
  );
}
