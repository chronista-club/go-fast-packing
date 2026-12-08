import { describe, expect, test } from "bun:test";
import { emptyChatState, foldInto, type EchoesEvent } from "./echoes";

const msg = (item_id: string, text: string, append: boolean): EchoesEvent => ({
  kind: "codex_message",
  item_id,
  text,
  questions: [],
  append,
});

describe("codex_message（item 単位の発話）", () => {
  test("delta は同じ item に追記され、completed の全文で置き換わる", () => {
    const s = emptyChatState();
    foldInto(s, msg("t/m", "積算", true));
    foldInto(s, msg("t/m", "します", true));
    expect(s.streaming).toBe(true);
    expect(s.turns).toEqual([{ role: "assistant", blocks: [{ kind: "text", text: "積算します", itemId: "t/m" }] }]);
    foldInto(s, msg("t/m", "積算しました。", false));
    expect(s.turns).toEqual([{ role: "assistant", blocks: [{ kind: "text", text: "積算しました。", itemId: "t/m" }] }]);
  });

  test("tool を挟んだ別 item は別の本文ブロックになる", () => {
    const s = emptyChatState();
    foldInto(s, msg("t/a", "確認します", false));
    foldInto(s, { kind: "tool_call", id: "c", name: "mcp__gfp-estimate__GetSession", input: { session_id: "s" } });
    foldInto(s, msg("t/b", "明細は", true));
    foldInto(s, msg("t/a", "確認します。", false));
    const turn = s.turns[0];
    if (turn.role !== "assistant") throw new Error("assistant turn expected");
    expect(turn.blocks.map((b) => (b.kind === "text" ? b.text : b.kind))).toEqual(["確認します。", "tool", "明細は"]);
  });

  test.each([false, true])("replay は旧ログ・deltaを含むログのどちらでも本文が重複しない（delta: %s）", (withDeltas) => {
    const s = emptyChatState();
    foldInto(s, { kind: "replay_start" });
    foldInto(s, { kind: "user_message", text: "見積もって" });
    if (withDeltas) {
      foldInto(s, msg("t/m", "積算", true));
      foldInto(s, msg("t/m", "します", true));
    }
    foldInto(s, msg("t/m", "積算しました。", false));
    foldInto(s, { kind: "turn_completed", session_id: "thread" });
    expect(s.turns).toEqual([
      { role: "user", text: "見積もって" },
      { role: "assistant", blocks: [{ kind: "text", text: "積算しました。", itemId: "t/m" }] },
    ]);
    expect(s.streaming).toBe(false);
  });

  test("停止した本文を replay し、続く会話とは別の turn に残す", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "replay_start" });
    foldInto(s, { kind: "user_message", text: "数字を順に書いて" });
    foldInto(s, msg("stopped/message", "1\n2\n", true));
    foldInto(s, msg("stopped/message", "3\n", true));
    foldInto(s, { kind: "turn_completed", session_id: "thread" });
    expect(s.streaming).toBe(false);
    foldInto(s, { kind: "user_message", text: "ありがとう" });
    foldInto(s, msg("next/message", "どういたしまして", false));
    foldInto(s, { kind: "turn_completed", session_id: "thread" });
    expect(s.turns).toEqual([
      { role: "user", text: "数字を順に書いて" },
      { role: "assistant", blocks: [{ kind: "text", text: "1\n2\n3\n", itemId: "stopped/message" }] },
      { role: "user", text: "ありがとう" },
      { role: "assistant", blocks: [{ kind: "text", text: "どういたしまして", itemId: "next/message" }] },
    ]);
    expect(s.streaming).toBe(false);
  });

  test("空の completed は turn もブロックも作らない", () => {
    const s = emptyChatState();
    foldInto(s, msg("t/m", "", false));
    expect(s.turns).toEqual([]);
  });

  test("replay_end は TurnCompleted を含まない Claude 等の過去発話 replay 後も in_flight に合わせて streaming を確定する", () => {
    const idle = emptyChatState();
    foldInto(idle, { kind: "replay_start" });
    foldInto(idle, { kind: "user_message", text: "こんにちは" });
    foldInto(idle, { kind: "message_chunk", text: "過去のアシスタント応答" });
    expect(idle.streaming).toBe(true);
    foldInto(idle, { kind: "replay_end", in_flight: false });
    expect(idle.streaming).toBe(false);

    const running = emptyChatState();
    foldInto(running, { kind: "replay_start" });
    foldInto(running, { kind: "message_chunk", text: "生成中の応答" });
    foldInto(running, { kind: "replay_end", in_flight: true });
    expect(running.streaming).toBe(true);
  });
});
