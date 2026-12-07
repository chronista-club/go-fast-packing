/**
 * 積算 MCP 行の純関数（docs/LOCAL-FIRST.md）。
 *
 * local（既定）は鍵が無いので credential を見ず、バイナリの有無と生きた接続だけを言い、
 * Login / Logout ボタンを出さない。live（opt-in）は旧来どおり。mode を欠く旧 event は live 扱い。
 */
import { describe, expect, test } from "bun:test";
import { emptyChatState, foldInto, gfpMcpStatus, mcpDotClass, mcpRowLabel, mcpShowsButton, type McpRowState } from "./echoes";

const local = (bin: string | null, live: string | null = null): McpRowState => ({
  auth: { credentialed: false, mode: "local", local_binary: bin },
  live,
  pending: false,
});

describe("積算 MCP 行（local）", () => {
  test("バイナリが見つからなければ赤で案内する", () => {
    const m = local(null);
    expect(mcpRowLabel(m)).toContain("見つかりません");
    expect(mcpDotClass(m)).toBe("ng");
    expect(mcpShowsButton(m)).toBe(false);
  });
  test("見つかっていて未接続なら「次の送信で接続」", () => {
    const m = local("/app/gfp-estimate");
    expect(mcpRowLabel(m)).toBe("ローカル（次の送信で接続）");
    expect(mcpDotClass(m)).toBe("");
    expect(mcpShowsButton(m)).toBe(false);
  });
  test("版が gfp-app と違えば赤で警告する", () => {
    const m: McpRowState = {
      auth: {
        credentialed: false,
        mode: "local",
        local_binary: "/old/gfp-estimate",
        local_version: "0.1.0",
        local_version_ok: false,
      },
      live: "connected",
      pending: false,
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

describe("積算 MCP 行（live / 旧 event）", () => {
  test("mode を欠く旧 event は live 扱いでボタンが出る", () => {
    const m: McpRowState = { auth: { credentialed: false }, live: null, pending: false };
    expect(mcpRowLabel(m)).toBe("未ログイン");
    expect(mcpShowsButton(m)).toBe(true);
  });
  test("未取得のうちはボタンを出さない", () => {
    const m: McpRowState = { auth: null, live: null, pending: false };
    expect(mcpRowLabel(m)).toBe("状態を確認中…");
    expect(mcpShowsButton(m)).toBe(false);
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
