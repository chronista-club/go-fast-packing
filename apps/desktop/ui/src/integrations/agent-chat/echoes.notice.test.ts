// 設計記録: Codexの診断通知はToolUseでもturn終了でもない。
import { expect, test } from "bun:test";
import { emptyChatState, foldInto } from "./echoes";

test("診断通知は承認待ちと実行状態を保持する", () => {
  const state = emptyChatState();
  state.streaming = true;
  foldInto(state, {kind:"permission_request", request_id:"pending", tool_name:"Bash", input:{command:"pwd"}, suggestions:[]});
  foldInto(state, JSON.parse('{"kind":"notice","message":"起動時の警告"}'));
  expect(state.streaming).toBe(true);
  expect(state.pendingPermissions.map(p => p.request_id)).toEqual(["pending"]);
  expect(state.turns).toEqual([{role:"assistant", blocks:[{kind:"notice", text:"起動時の警告"}]}]);
});

test("保存済みのCodex警告ToolUseも通知として読み直す", () => {
  const state = emptyChatState();
  foldInto(state, {kind:"tool_call", id:"item_0", name:"error", input:{type:"error", message:"起動時の警告"}});
  foldInto(state, {kind:"tool_call_update", tool_use_id:"item_0", content:"old result", is_error:false});
  expect(state.streaming).toBe(false);
  expect(state.turns).toEqual([{role:"assistant", blocks:[{kind:"notice", text:"起動時の警告"}]}]);
});
