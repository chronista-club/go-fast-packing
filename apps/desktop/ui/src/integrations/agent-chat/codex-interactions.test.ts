import { expect, test } from "bun:test";
import { canAllowForSession, emptyChatState, foldInto } from "./echoes";
test("Codex の未回答 snapshot は置換し、終了・再生では失効する", () => {
  const state = emptyChatState();
  const request = { request_id: "host:1", kind: "question", title: "質問", detail: {}, questions: [] };
  foldInto(state, { kind: "codex_requests", requests: [request] } as any);
  expect((state as any).codexRequests).toEqual([request]);
  foldInto(state, { kind: "codex_requests", requests: [] } as any);
  expect((state as any).codexRequests).toEqual([]);
  for (const event of [{ kind: "error", message: "途絶" }, { kind: "replay_start" }, { kind: "turn_completed", session_id: "t" }]) {
    foldInto(state, { kind: "codex_requests", requests: [request] } as any);
    foldInto(state, event as any);
    expect((state as any).codexRequests).toEqual([]);
  }
});

test("回答の失敗ではカードを保持し、確認済みの成功だけで閉じる", () => {
  const state = emptyChatState();
  const request = { request_id: "h:1", kind: "command", title: "確認", detail: {}, questions: [], can_accept: true, can_remember: false };
  foldInto(state, {kind:"codex_requests", requests:[request]});
  state.codexSending.push("h:1");
  foldInto(state, {kind:"codex_response", request_id:"h:1", error:"送信できません"});
  expect(state.codexSending).toEqual([]);
  expect(state.codexRequests).toEqual([request]);
  expect(state.codexErrors["h:1"]).toBe("送信できません");
  foldInto(state, {kind:"codex_response", request_id:"h:1", error:null});
  expect(state.codexRequests).toEqual([]);
  expect(state.codexErrors).toEqual({});
});

test("Codex の選択と適用済み権限を区別し、切断で実効表示を消す", () => {
  const state=emptyChatState();
  foldInto(state, {kind:"codex_permission_state", conversation_key:"c1", selected:"full_access", effective:"standard", error:null} as any);
  expect((state as any).codexPermission.selected).toBe("full_access");
  expect((state as any).codexPermission.effective).toBe("standard");
  foldInto(state, {kind:"codex_permission_applied", mode:"full_access"} as any);
  expect((state as any).codexPermission.effective).toBe("full_access");
  foldInto(state, {kind:"error",message:"切断"});
  expect((state as any).codexPermission.effective).toBeNull();
});

test("「この会話では許可」は Codex が会話中の記憶を示した MCP 承認にだけ出す", () => {
  const base = { request_id: "h:1", kind: "mcp_approval", title: "MCP", detail: {}, questions: [], can_accept: true };
  expect(canAllowForSession({ ...base, can_remember: true })).toBe(true);
  expect(canAllowForSession({ ...base, can_remember: false })).toBe(false);
  expect(canAllowForSession(base)).toBe(false); // 旧 native は欠ける
  expect(canAllowForSession({ ...base, can_remember: true, can_accept: false })).toBe(false);
  expect(canAllowForSession({ ...base, kind: "command", can_remember: true })).toBe(false);
});
