/**
 * codex_config — Codex の入力設定（model / effort / モード / 実効権限）の snapshot と保存結果（design 11）。
 * VP と同じ規律: 設定結果は会話の終了イベントではない。保存結果は要求 ID が一致したときだけ反映し、
 * 遅れた成功 ACK が新しい host snapshot を巻き戻さない。
 */
import { describe, expect, test } from "bun:test";
import { emptyChatState, foldInto } from "./echoes";

const config = {
  models: [{ model: "test-model", label: "Test", efforts: ["low", "high"], default_effort: "low" }],
  model: "test-model", effort: "high", selection: null, error: null,
};

describe("codex_config（Codex の入力設定）", () => {
  test("snapshot を保持し、会話本文と生成状態を変えない", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "message_chunk", text: "working" });
    foldInto(s, { kind: "codex_config", config, request_id: null, error: null });
    expect(s.codexConfig).toEqual(config);
    expect(s.streaming).toBe(true);
    expect(s.turns).toEqual([{ role: "assistant", blocks: [{ kind: "text", text: "working" }] }]);
  });

  test("保存の拒否は進行中の応答を終わらせず、エラーを残す", () => {
    const s = emptyChatState();
    s.codexSettingsRequest = "request-1";
    foldInto(s, { kind: "message_chunk", text: "working" });
    foldInto(s, { kind: "codex_config", config: null, request_id: "request-1", error: "応答中は変更できません" });
    expect(s.streaming).toBe(true);
    expect(s.codexSettingsRequest).toBeNull();
    expect(s.codexSettingsError).toBe("応答中は変更できません");
  });

  test("古い保存結果は現在の要求を完了させない", () => {
    const s = emptyChatState();
    s.codexSettingsRequest = "current";
    foldInto(s, { kind: "codex_config", config: null, request_id: "old", error: "old failure" });
    expect(s.codexSettingsRequest).toBe("current");
    expect(s.codexSettingsError).toBeNull();
  });

  test("遅れた成功 ACK が新しい host snapshot を巻き戻さない", () => {
    const s = emptyChatState();
    const native = { ...config, selection: { model: "B", effort: "high" } };
    s.codexSettingsRequest = "request-A";
    foldInto(s, { kind: "codex_config", config: native, request_id: null, error: null });
    foldInto(s, { kind: "codex_config", config: { ...native, selection: { model: "A", effort: "low" } }, request_id: "request-A", error: null });
    expect(s.codexConfig?.selection?.model).toBe("B");
    expect(s.codexSettingsRequest).toBeNull();
  });

  test("replay（案件の切替）で前の会話の設定を持ち越さない", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "codex_config", config, request_id: null, error: null });
    s.codexSettingsRequest = "pending";
    s.codexSettingsError = "前の失敗";
    foldInto(s, { kind: "replay_start" });
    expect(s.codexConfig).toBeNull();
    expect(s.codexSettingsRequest).toBeNull();
    expect(s.codexSettingsError).toBeNull();
  });
});

test("attach時のモデル取得失敗を表示し、再取得成功で消す", () => {
  const s = emptyChatState();
  foldInto(s, { kind: "codex_config", config: null, request_id: null, error: "Codex に接続できません" });
  expect(s.codexSettingsError).toBe("Codex に接続できません");
  foldInto(s, { kind: "codex_config", config: {models: [], model: null, effort: null, selection: null, error: null}, request_id: null, error: null });
  expect(s.codexSettingsError).toBeNull();
});
