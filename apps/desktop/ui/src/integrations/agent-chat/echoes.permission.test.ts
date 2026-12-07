/**
 * 承認（C3）の純関数テスト — `bun test` で走る。
 *
 * 承認は「答えないと会話が止まる」経路であり、かつ input の見せ方が安全に直結する
 * （要約で危険な部分が隠れると許可の意味が消える）。ここは推測ではなく実測 wire を
 * fixture に固定して守る。
 */
import { describe, expect, test } from "bun:test";
import {
  denyMessage,
  dropPermission,
  emptyChatState,
  foldInto,
  PERMISSION_MODE_OPTIONS,
  permissionInputBody,
  permissionModeLabel,
  sessionScopedSuggestions,
  type PermissionRequest,
} from "./echoes";

/** 2026-08-28 の spike で claude 2.1.250 が実際に吐いた can_use_tool（加工なし）。 */
const MEASURED: PermissionRequest = {
  request_id: "f6f322cc-1723-4214-aedc-874202b6034f",
  tool_name: "Bash",
  display_name: "Bash",
  input: { command: "touch probe.txt", description: "Create empty probe.txt file" },
  description: "Create empty probe.txt file",
  suggestions: [
    {
      type: "addRules",
      rules: [{ toolName: "Bash", ruleContent: "touch probe.txt" }],
      behavior: "allow",
      destination: "localSettings",
    },
  ],
  tool_use_id: "toolu_01HMhRmvE365GXaXsGro6qkT",
};

describe("permissionInputBody", () => {
  test("Bash の command は全文そのまま（省略しない）", () => {
    const long = "rm -rf /Users/dev/Library/Application Support/works.gfp.app/projects/very-long-path";
    const req = { ...MEASURED, input: { command: long } };
    // 省略・要約は一切しない。危険な部分が隠れた状態で許可させないため。
    expect(permissionInputBody(req)).toBe(long);
  });

  test("command を持たない tool は input 全体を JSON で見せる", () => {
    const req = { ...MEASURED, tool_name: "Edit", input: { file_path: "/a/b.txt", old_string: "x" } };
    const body = permissionInputBody(req);
    expect(body).toContain("file_path");
    expect(body).toContain("/a/b.txt");
  });

  test("input が無い要求でも落ちない", () => {
    expect(permissionInputBody({ ...MEASURED, input: null })).toBe("");
    expect(permissionInputBody({ ...MEASURED, input: undefined })).toBe("");
  });
});

describe("sessionScopedSuggestions", () => {
  test("destination を session に寄せる（設定ファイルへ恒久ルールを書かない）", () => {
    const out = sessionScopedSuggestions(MEASURED);
    expect(out).not.toBeNull();
    expect(out!.length).toBe(1);
    const first = out![0] as Record<string, unknown>;
    expect(first.destination).toBe("session");
    // 提案の中身（ルール本体）は解釈せず保つ。
    expect(first.type).toBe("addRules");
    expect(first.rules).toEqual([{ toolName: "Bash", ruleContent: "touch probe.txt" }]);
  });

  test("setMode 提案は混ぜない（モードセレクタの領域）", () => {
    const req = {
      ...MEASURED,
      suggestions: [{ type: "setMode", mode: "acceptEdits", destination: "session" }],
    };
    expect(sessionScopedSuggestions(req)).toBeNull();
  });

  test("提案が無い要求では null（ボタンを出さない）", () => {
    expect(sessionScopedSuggestions({ ...MEASURED, suggestions: [] })).toBeNull();
    expect(sessionScopedSuggestions({ ...MEASURED, suggestions: undefined })).toBeNull();
  });
});

describe("foldInto（承認）", () => {
  test("permission_request は pending に積まれる", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    expect(s.pendingPermissions.length).toBe(1);
    expect(s.pendingPermissions[0].tool_name).toBe("Bash");
    // kind は剥がして保持する（PermissionRequest として扱えること）。
    expect((s.pendingPermissions[0] as unknown as Record<string, unknown>).kind).toBeUndefined();
  });

  test("同 request_id の重複は増やさない（再接続で二重に届いても冪等）", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    foldInto(s, { kind: "permission_request", ...MEASURED });
    expect(s.pendingPermissions.length).toBe(1);
  });

  test("並列 tool の複数要求を同時に保持できる", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    foldInto(s, { kind: "permission_request", ...MEASURED, request_id: "rid-2" });
    expect(s.pendingPermissions.map((p) => p.request_id)).toEqual([
      MEASURED.request_id,
      "rid-2",
    ]);
  });

  test("permission_cancelled は該当カードだけ閉じる", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    foldInto(s, { kind: "permission_request", ...MEASURED, request_id: "rid-2" });
    foldInto(s, { kind: "permission_cancelled", request_id: "rid-2" });
    expect(s.pendingPermissions.map((p) => p.request_id)).toEqual([MEASURED.request_id]);
  });

  test("engine 途絶（error）でカードを残さない", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    foldInto(s, { kind: "error", message: "接続が途絶しました" });
    // 応答先が消えた後の「押しても何も起きないボタン」を画面に残さない。
    expect(s.pendingPermissions).toEqual([]);
  });

  test("replay_start でカードを消す（過去会話に生きた要求は無い）", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    foldInto(s, { kind: "replay_start" });
    expect(s.pendingPermissions).toEqual([]);
  });

  test("permission_mode はセレクタの SSOT を更新する", () => {
    const s = emptyChatState();
    expect(s.permissionMode).toBeNull();
    foldInto(s, { kind: "permission_mode", mode: "manual" });
    expect(s.permissionMode).toBe("manual");
  });
});

describe("dropPermission", () => {
  test("応答送信後に GUI 側でカードを閉じられる", () => {
    const s = emptyChatState();
    foldInto(s, { kind: "permission_request", ...MEASURED });
    dropPermission(s, MEASURED.request_id);
    expect(s.pendingPermissions).toEqual([]);
    // 未知 id は no-op（二重クリックで落ちない）。
    dropPermission(s, "unknown");
    expect(s.pendingPermissions).toEqual([]);
  });
});

describe("表示ラベル / 拒否文言", () => {
  test("claude のモードラベルは CC の UI 文言そのまま（独自語彙を作らない）", () => {
    expect(permissionModeLabel("auto")).toBe("auto mode");
    expect(permissionModeLabel("default")).toBe("manual mode");
    expect(permissionModeLabel("acceptEdits")).toBe("accept edits");
    expect(permissionModeLabel("bypassPermissions")).toBe("bypass permissions");
    expect(permissionModeLabel("dontAsk")).toBe("don't ask");
    expect(permissionModeLabel("mystery")).toBe("mystery");
    expect(permissionModeLabel(null)).toBe("");
  });

  test("claude の選択肢は CC の Shift+Tab 循環集合と同じ 6 つ・同じ順", () => {
    expect(PERMISSION_MODE_OPTIONS.map((o) => o.mode)).toEqual([
      "default",
      "acceptEdits",
      "plan",
      "auto",
      "bypassPermissions",
      "dontAsk",
    ]);
  });


  test("拒否文言は Agent が次の手を選べる内容になっている", () => {
    const m = denyMessage();
    expect(m).toContain("拒否");
    // 「別の手段」への誘導が入っていること（deny を行き止まりにしない）。
    expect(m).toContain("別の手段");
  });
});
