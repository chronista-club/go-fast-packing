import { expect, test } from "bun:test";
import { CONVERSATION_EVENT_FIXTURES as F } from "@chronista-club/agent-chat/fixtures";
import { canAllowForSession, emptyChatState, foldInto } from "./echoes";

test("共有 Rust fixture の MCP 状態と会話内承認を GFP が保持する", () => {
  const state = emptyChatState();
  foldInto(state, F.session_init_full);
  foldInto(state, F.mcp_status);
  expect(state.header?.mcp).toContainEqual({name: "gfp-estimate", status: "connected"});
  foldInto(state, F.codex_requests);
  expect(canAllowForSession(state.codexRequests[0])).toBe(true);
  foldInto(state, F.notice);
  expect(state.codexRequests).toHaveLength(1);
  foldInto(state, F.codex_response);
  expect(state.codexRequests).toHaveLength(0);
});
