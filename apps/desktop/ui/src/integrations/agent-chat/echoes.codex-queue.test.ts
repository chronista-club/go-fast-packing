/**
 * codex_queue — Codex 本体の送信待ちの列と、列への操作（codex_input）の結果（design 12）。
 * VP と同じ規律: 列の中身は host の snapshot だけが変える。操作の結果は要求 ID が一致したときだけ反映する。
 */
import { describe, expect, test } from "bun:test";
import { emptyChatState, foldInto } from "./echoes";

const queue = { thread_id: "thread", turn_id: "turn", ready: true, items: [{ id: "q1", client_id: "c1", text: "次に", editable: true }], error: null };

describe("codex_queue（送信待ちの列）", () => {
  test("snapshot が列を置き換え、会話本文と生成状態を変えない", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "message_chunk", text: "working" });
    foldInto(s, { kind: "codex_queue", queue, request_id: null, error: null });
    expect(s.codexQueue).toEqual(queue);
    expect(s.streaming).toBe(true);
  });

  test("操作の成功は送信中の入力を解き、失敗は入力を残してエラーにする", () => {
    const s = emptyChatState();
    s.codexInput = { id: "r1", text: "追加", images: [], status: "sending", error: null };
    foldInto(s, { kind: "codex_queue", queue: null, request_id: "r1", error: null });
    expect(s.codexInput).toBeNull();

    s.codexInput = { id: "r2", text: "追加", images: [{ media_type: "image/png", data: "AA==" }], status: "sending", error: null };
    foldInto(s, { kind: "codex_queue", queue: null, request_id: "r2", error: "上限です" });
    expect(s.codexInput).toEqual({ id: "r2", text: "追加", images: [{ media_type: "image/png", data: "AA==" }], status: "failed", error: "上限です" });
  });

  test("別の要求の結果と、結果に付いた列は反映しない（列は snapshot だけ）", () => {
    const s = emptyChatState();
    s.codexInput = { id: "current", text: "追加", images: [], status: "sending", error: null };
    foldInto(s, { kind: "codex_queue", queue, request_id: "old", error: "old" });
    expect(s.codexInput?.status).toBe("sending");
    expect(s.codexQueue).toBeNull();
  });

  test("engine の終了で列は操作不可になり、replay で前の会話の列を持ち越さない", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "codex_queue", queue, request_id: null, error: null });
    foldInto(s, { kind: "engine_exited", message: "exit" });
    expect(s.codexQueue?.ready).toBe(false);
    expect(s.codexQueue?.turn_id).toBeNull();
    s.codexQueueEdits = { q1: "編集中" };
    s.codexInput = { id: "r", text: "x", images: [], status: "failed", error: "e" };
    foldInto(s, { kind: "replay_start" });
    expect(s.codexQueue).toBeNull();
    expect(s.codexQueueEdits).toEqual({});
    expect(s.codexInput).toBeNull();
  });
});
