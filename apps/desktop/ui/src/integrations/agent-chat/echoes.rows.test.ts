/**
 * computeRows — sidebar 行の正規化（docs/PROJECT-LAYOUT.md §4.2 の「見つからない」を含む）。
 *
 * available は native が L2 で載せ始めた項目。旧 native からの event では欠けるため、
 * 欠けたら「読めている」扱いに倒す（欠けたら消える、では L1 以前のレコードが全部消える）。
 */
import { describe, expect, test } from "bun:test";
import {
  agyChoiceLabel,
  agyOptionLabel,
  computeRows,
  DEFAULT_CHAT_CONTROL_PLACEMENT,
  ENGINE_IDS,
  engineLabel,
  toggleChatControlPlacement,
} from "./echoes";

describe("computeRows（案件フォルダの可用性）", () => {
  test("available=false は行に残り、フラグで区別される（削除ではない）", () => {
    const rows = computeRows([
      { id: "a", name: "架空製作所第1工場", last_active_ms: 2, engine: "claude", available: true },
      { id: "b", name: "架空精機工場棟増築", last_active_ms: 1, engine: "claude", available: false },
    ]);
    expect(rows.map((r) => r.id)).toEqual(["a", "b"]);
    expect(rows[0].available).toBe(true);
    expect(rows[1].available).toBe(false);
  });

  test("available を欠く旧 event は読めている扱い（後方互換）", () => {
    const rows = computeRows([{ id: "x", name: "旧", last_active_ms: 0 }]);
    expect(rows[0].available).toBe(true);
    expect(rows[0].engine).toBe("claude");
  });

  test("Gemini (agy) の表示名と設定ラベルが実務者向け日本語へ写像される", () => {
    expect(ENGINE_IDS).toEqual(["claude", "codex", "agy"]);
    expect(engineLabel("claude")).toBe("Claude");
    expect(engineLabel("codex")).toBe("Codex");
    expect(engineLabel("agy")).toBe("Gemini");
    expect(agyOptionLabel("model", "Model")).toBe("モデル");
    expect(agyOptionLabel("thought_level", "Thinking Level")).toBe("思考の深さ");
    expect(agyOptionLabel("mode", "Mode")).toBe("進め方");
    expect(agyChoiceLabel("thought_level", "high", "High")).toBe("じっくり");
    expect(agyChoiceLabel("mode", "plan", "Plan")).toBe("計画してから実行");
  });

  test("ChatControlBar の配置先を下部（composer）と上部（header）で往復切替できる", () => {
    expect(DEFAULT_CHAT_CONTROL_PLACEMENT).toBe("composer");
    expect(toggleChatControlPlacement("composer")).toBe("header");
    expect(toggleChatControlPlacement("header")).toBe("composer");
  });
});
