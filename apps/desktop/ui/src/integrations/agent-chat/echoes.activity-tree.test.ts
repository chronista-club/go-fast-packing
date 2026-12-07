/**
 * ActivityTree / ToolGroupRow / toolOneLiner の純関数テスト（VP doc 57: chat tool tree 踏襲）。
 *
 * チャットパネルで連続する ToolUse と思考ブロックを 1 行の live root に折り畳み、
 * 対話（本文・承認カード）が流れ落ちないようにする契約を固定する。
 */
import { describe, expect, test } from "bun:test";
import {
  activityRunStatus,
  classifyActivityRun,
  classifyToolRun,
  emptyChatState,
  foldInto,
  formatToolInput,
  formatToolResult,
  headLine,
  shortenPath,
  toolGroupStatus,
  toolOneLiner,
  type Block,
  type ToolBlock,
} from "./echoes";

let seq = 0;
function tool(name: string, done = true, error = false, input?: unknown): ToolBlock {
  return {
    kind: "tool",
    id: `${name}-${++seq}`,
    name,
    summary: "",
    done,
    error,
    input,
    result: "",
  };
}

function think(text = "思考中"): Block {
  return { kind: "thinking", text };
}

function text(body = "回答"): Block {
  return { kind: "text", text: body };
}

describe("shortenPath / headLine / toolOneLiner", () => {
  test("shortenPath は親 1 段 + basename に短縮する", () => {
    expect(shortenPath("/Users/dev/repos/go-fast-packing/src/App.tsx")).toBe("src/App.tsx");
    expect(shortenPath("src/App.tsx")).toBe("src/App.tsx");
    expect(shortenPath("App.tsx")).toBe("App.tsx");
  });

  test("headLine は先頭の非空行を取り出す", () => {
    expect(headLine("\n  \n1 行目\n2 行目")).toBe("1 行目");
    expect(headLine("   ")).toBeNull();
  });

  test("toolOneLiner は Bash / Read / MCP toolSummary から 1 ライナーを導出する", () => {
    expect(toolOneLiner("Bash", { command: "cargo test", description: "テスト実行" })).toBe("テスト実行");
    expect(toolOneLiner("Read", { file_path: "/a/b/c/sessions.kdl" })).toBe("c/sessions.kdl");
    expect(
      toolOneLiner("mcp_gfp-estimate_CreateSession", {
        project_name: "青葉様邸新築工事",
        toolSummary: "Create estimate session",
      }),
    ).toBe("Create estimate session");
    expect(toolOneLiner("Bash", {})).toBeNull();
  });

  test("formatToolInput / formatToolResult は空値を null に正規化する", () => {
    expect(formatToolInput({})).toBeNull();
    expect(formatToolInput(null)).toBeNull();
    expect(formatToolInput({ a: 1 })).toContain('"a": 1');
    expect(formatToolResult("")).toBeNull();
    expect(formatToolResult("ok")).toBe("ok");
  });
});

describe("classifyToolRun / toolGroupStatus（連続同名 tool の ×N 集約）", () => {
  test("連続する同名 tool を head + member に分類する", () => {
    const a = tool("Read");
    const b = tool("Read");
    const c = tool("Bash");
    const blocks: Block[] = [a, b, c];
    const r0 = classifyToolRun(blocks, 0);
    expect(r0.role).toBe("head");
    if (r0.role === "head") expect(r0.run).toEqual([a, b]);
    expect(classifyToolRun(blocks, 1)).toEqual({ role: "member" });
    expect(classifyToolRun(blocks, 2)).toEqual({ role: "single" });
  });

  test("toolGroupStatus は 1 件でも未完了なら running + 完了数を返す", () => {
    expect(toolGroupStatus([tool("Read", true), tool("Read", false)])).toEqual({
      running: true,
      label: "1/2",
    });
    expect(toolGroupStatus([tool("Read", true), tool("Read", true)])).toEqual({
      running: false,
      label: "✓",
    });
    expect(toolGroupStatus([tool("Read", true, true), tool("Read", true)])).toEqual({
      running: false,
      label: "✗",
    });
  });
});

describe("classifyActivityRun / activityRunStatus（tool + 思考の連続塊の折り畳み）", () => {
  test("異名 tool と thinking の連鎖を 1 つの head に束ね、text で区切る", () => {
    const blocks: Block[] = [
      text("確認します"),
      think("図面を確認"),
      tool("mcp_gfp-estimate_ListSessions"),
      tool("mcp_gfp-law_law_browse"),
      think("続けて CreateSession"),
      tool("mcp_gfp-estimate_CreateSession"),
      text("登録しました"),
    ];
    expect(classifyActivityRun(blocks, 0).role).toBe("plain");
    const head = classifyActivityRun(blocks, 1);
    expect(head.role).toBe("head");
    if (head.role === "head") expect(head.run.length).toBe(5);
    expect(classifyActivityRun(blocks, 2).role).toBe("member");
    expect(classifyActivityRun(blocks, 3).role).toBe("member");
    expect(classifyActivityRun(blocks, 4).role).toBe("member");
    expect(classifyActivityRun(blocks, 5).role).toBe("member");
    expect(classifyActivityRun(blocks, 6).role).toBe("plain");
  });

  test("単発 tool または thinking のみの塊は root を作らない（plain）", () => {
    expect(classifyActivityRun([text(), tool("Bash"), text()], 1).role).toBe("plain");
    expect(classifyActivityRun([text(), think("A"), think("B"), text()], 1).role).toBe("plain");
  });

  test("activityRunStatus は走行中に未完了 tool の 1 ライナーと進捗を返し、完了後に収束する", () => {
    const t1 = tool("mcp_gfp-estimate_ListSessions", true, false, { toolSummary: "List sessions" });
    const t2 = tool("mcp_gfp-estimate_CreateSession", false, false, {
      toolSummary: "Create estimate session",
    });
    const run: Block[] = [think("準備"), t1, t2];
    const running = activityRunStatus(run);
    expect(running.running).toBe(true);
    expect(running.doneTools).toBe(1);
    expect(running.totalTools).toBe(2);
    expect(running.liner).toBe("Create estimate session");

    t2.done = true;
    const settled = activityRunStatus(run);
    expect(settled.running).toBe(false);
    expect(settled.doneTools).toBe(2);
    expect(settled.totalTools).toBe(2);
    expect(settled.anyError).toBe(false);
    expect(settled.liner).toBeNull();
  });

  test("foldInto で tool_call の input が保持され、詳細展開と 1 ライナー導出に使える", () => {
    const s = emptyChatState();
    foldInto(s, {
      kind: "tool_call",
      id: "t-1",
      name: "Bash",
      input: { command: "ls -la", description: "ファイル一覧" },
    });
    foldInto(s, {
      kind: "tool_call_update",
      tool_use_id: "t-1",
      content: "total 0",
      is_error: false,
    });
    const turn = s.turns[0];
    expect(turn?.role).toBe("assistant");
    if (turn?.role === "assistant") {
      const b = turn.blocks[0];
      expect(b?.kind).toBe("tool");
      if (b?.kind === "tool") {
        expect(b.input).toEqual({ command: "ls -la", description: "ファイル一覧" });
        expect(b.result).toBe("total 0");
      }
    }
  });
});
