import { test, expect } from "bun:test";
import { emptySettings, receiveSettings, historyState } from "./ai-settings";

test("古い設定応答で新しい選択や保存失敗を上書きしない", () => {
  const pending = { ...emptySettings(), pending: "new" };
  const old = receiveSettings(pending, {
    request_id: "old",
    engine: "claude",
    installed: { claude: true, codex: true },
    error: null,
  });
  expect(old).toBe(pending);
  const current = receiveSettings(pending, {
    request_id: "new",
    engine: "codex",
    installed: { claude: true, codex: true },
    error: null,
  });
  expect(current.engine).toBe("codex");
  expect(current.pending).toBeNull();
});
test("履歴は閲覧用に復元し、生成中の状態を再開しない", () => {
  const state = historyState([
    { kind: "user_message", text: "質問" },
    { kind: "message_chunk", text: "回答途中" },
    {
      kind: "permission_request",
      request_id: "old",
      tool_name: "Bash",
      input: { command: "echo hello" },
    },
  ]);
  expect(state.turns.length).toBe(2);
  expect(state.streaming).toBe(false);
  expect(state.pendingPermissions).toEqual([]);
});

// テーマの保存（settings.kdl、native が保存。WebView は null origin で localStorage を使えない）。
test("起動時の設定応答で保存済みのテーマを受け取る。未保存は null", () => {
  const pending = { ...emptySettings(), pending: "boot" };
  const saved = receiveSettings(pending, {
    request_id: "boot", engine: "codex", installed: { claude: true, codex: true }, error: null, theme: "sora",
  });
  expect(saved.theme).toBe("sora");
  const legacy = receiveSettings(pending, {
    request_id: "boot", engine: "codex", installed: { claude: true, codex: true }, error: null,
  });
  expect(legacy.theme).toBeNull();
});

test("テーマの保存待ちは Agent の選択の保存待ちと独立し、互いの結果で解けない", () => {
  const both = { ...emptySettings(), engine: "claude" as const, pending: "ai", themePending: "theme" };
  const themeDone = receiveSettings(both, {
    request_id: "theme", engine: "claude", installed: { claude: true, codex: true }, error: null, theme: "mint",
  });
  expect(themeDone.theme).toBe("mint");
  expect(themeDone.themePending).toBeNull();
  expect(themeDone.pending).toBe("ai");
  const aiDone = receiveSettings(themeDone, {
    request_id: "ai", engine: "codex", installed: { claude: true, codex: true }, error: null, theme: "mint",
  });
  expect(aiDone.engine).toBe("codex");
  expect(aiDone.pending).toBeNull();
});

test("テーマの保存失敗はテーマのエラーに出し、確定値を変えない", () => {
  const state = { ...emptySettings(), theme: "oldschool", themePending: "t" };
  const failed = receiveSettings(state, {
    request_id: "t", engine: "codex", installed: { claude: true, codex: true }, error: "書き込めません", theme: "oldschool",
  });
  expect(failed.theme).toBe("oldschool");
  expect(failed.themeError).toBe("書き込めません");
  expect(failed.error).toBeNull();
  expect(failed.themePending).toBeNull();
});

test("Gemini (agy) の選択と検出状態を受け取れる", () => {
  const pending = { ...emptySettings(), pending: "gemini-req" };
  const updated = receiveSettings(pending, {
    request_id: "gemini-req",
    engine: "agy",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  expect(updated.engine).toBe("agy");
  expect(updated.installed?.agy).toBe(true);
});
