import { describe, expect, test } from "bun:test";
import {
  composerModeOf,
  dequeueFollowup,
  enqueueFollowup,
  isTurnClosingForFollowup,
  removeFollowup,
  supportsSteer,
} from "./composer-mode";

describe("ComposerMode と応答後送信キュー（VP 準拠）", () => {
  test("応答中の既定モードは claude/agy が即時送信、codex が応答後送信になる", () => {
    expect(supportsSteer("claude")).toBe(true);
    expect(supportsSteer("agy")).toBe(true);
    expect(supportsSteer("codex")).toBe(false);
    expect(composerModeOf(false, "claude")).toBe("idle");
    expect(composerModeOf(false, "agy")).toBe("idle");
    expect(composerModeOf(true, "claude")).toBe("steer_streaming");
    expect(composerModeOf(true, "agy")).toBe("steer_streaming");
    expect(composerModeOf(true, "agy", true)).toBe("queue_only_streaming");
    expect(composerModeOf(true, "claude", true)).toBe("queue_only_streaming");
    expect(composerModeOf(true, "codex")).toBe("queue_only_streaming");
    expect(composerModeOf(true, null)).toBe("queue_only_streaming");
  });

  test("turn_completed のみを応答後送信のトリガとみなす", () => {
    expect(isTurnClosingForFollowup("turn_completed")).toBe(true);
    expect(isTurnClosingForFollowup("engine_exited")).toBe(false);
    expect(isTurnClosingForFollowup("permission_request")).toBe(false);
    expect(isTurnClosingForFollowup("error")).toBe(false);
    expect(isTurnClosingForFollowup("assistant_delta")).toBe(false);
  });

  test("案件別の応答後送信キューは FIFO で取り出し・個別取消できる", () => {
    const q0 = new Map();
    const q1 = enqueueFollowup(q0, "case-a", { id: "1", text: "一通目", images: [] });
    const q2 = enqueueFollowup(q1, "case-a", { id: "2", text: "二通目", images: [] });
    const q3 = enqueueFollowup(q2, "case-b", { id: "3", text: "別案件", images: [] });

    const { next: q4, item } = dequeueFollowup(q3, "case-a");
    expect(item?.text).toBe("一通目");
    expect(q4.get("case-a")?.map(x => x.text)).toEqual(["二通目"]);
    expect(q4.get("case-b")?.map(x => x.text)).toEqual(["別案件"]);

    const q5 = removeFollowup(q4, "case-a", "2");
    expect(q5.has("case-a")).toBe(false);
    expect(q5.get("case-b")?.length).toBe(1);
  });
});
