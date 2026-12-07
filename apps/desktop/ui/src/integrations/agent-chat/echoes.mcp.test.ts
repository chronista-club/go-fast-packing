import { describe, expect, test } from "bun:test";
import { emptyChatState, foldInto, gfpMcpStatus, mcpDotClass, mcpRowLabel, type McpRowState } from "./echoes";

const local = (bin: string | null, live: string | null = null): McpRowState => ({
  auth: { local_binary: bin },
  live,
});

describe("積算 MCP 行", () => {
  test("未取得のうちは確認中を表示する", () => {
    const m: McpRowState = { auth: null, live: null };
    expect(mcpRowLabel(m)).toBe("状態を確認中…");
    expect(mcpDotClass(m)).toBe("");
  });
  test("バイナリが見つからなければ赤で案内する", () => {
    const m = local(null);
    expect(mcpRowLabel(m)).toContain("見つかりません");
    expect(mcpDotClass(m)).toBe("ng");
  });
  test("見つかっていて未接続なら「次の送信で接続」", () => {
    const m = local("/app/gfp-estimate");
    expect(mcpRowLabel(m)).toBe("ローカル（次の送信で接続）");
    expect(mcpDotClass(m)).toBe("");
  });
  test("版が gfp-app と違えば赤で警告する", () => {
    const m: McpRowState = {
      auth: {
        local_binary: "/old/gfp-estimate",
        local_version: "0.1.0",
        local_version_ok: false,
      },
      live: "connected",
    };
    expect(mcpRowLabel(m)).toContain("版が違います");
    expect(mcpRowLabel(m)).toContain("0.1.0");
    expect(mcpDotClass(m)).toBe("ng");
  });
  test("接続中は緑、起動失敗は赤", () => {
    expect(mcpRowLabel(local("/b", "connected"))).toBe("ローカル・接続中");
    expect(mcpDotClass(local("/b", "connected"))).toBe("ok");
    expect(mcpDotClass(local("/b", "failed"))).toBe("ng");
  });
});

test("MCPの接続通知は既存の他サーバ状態を保持する", () => {
  const state = emptyChatState();
  foldInto(state, {kind:"session_init",session_id:"s",mcp_servers:[{name:"personal",status:"connected"}]});
  foldInto(state, JSON.parse('{"kind":"mcp_status","server":"gfp-estimate","status":"connected"}'));
  expect(gfpMcpStatus(state.header)).toBe("connected");
  expect(state.header?.mcp?.find(m => m.name === "personal")?.status).toBe("connected");
  foldInto(state, JSON.parse('{"kind":"mcp_status","server":"gfp-estimate","status":"failed"}'));
  expect(gfpMcpStatus(state.header)).toBe("failed");
});

test("Codexのturn終了後は次回接続を案内する", () => {
  expect(mcpRowLabel(local("/bin/gfp-estimate", "disconnected"))).toBe("ローカル（次の送信で接続）");
});
