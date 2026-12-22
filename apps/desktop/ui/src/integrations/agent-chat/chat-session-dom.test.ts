import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLTextAreaElement } from "happy-dom";

let bundle: string;
const windows: Window[] = [];

beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { flush } from 'solid-js';
        import '../../main';
        const origDispatch = window.dispatchEvent.bind(window);
        window.dispatchEvent = function(e) { const r = origDispatch(e); try { flush(); } catch {} return r; };
        const origElemDispatch = EventTarget.prototype.dispatchEvent;
        EventTarget.prototype.dispatchEvent = function(e) { const r = origElemDispatch.call(this, e); try { flush(); } catch {} return r; };
        const origClick = HTMLElement.prototype.click;
        HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
        flush();`,
      resolveDir: import.meta.dir,
      loader: "tsx",
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "browser",
    preserveSymlinks: true,
    plugins: [solidPlugin()],
    loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});

afterEach(() => {
  for (const win of windows.splice(0)) win.happyDOM.abort();
});

function mountApp(settleSettings = true) {
  const win = new Window({
    settings: {
      enableJavaScriptEvaluation: true,
      suppressInsecureJavaScriptEnvironmentWarning: true,
    },
  });
  windows.push(win);
  Object.defineProperty(win, "localStorage", {
    get() {
      throw new win.DOMException("opaque origin", "SecurityError");
    },
  });
  win.document.body.innerHTML = '<div id="root"></div>';
  const messages: { kind: string; cmd: Record<string, any> }[] = [];
  const emit = (name: string, detail: object) =>
    win.dispatchEvent(new win.CustomEvent(name, { detail }));
  Object.assign(win, {
    ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) },
  });
  win.eval(bundle);
  const latest = (type: string) =>
    messages.filter((m) => m.cmd?.type === type).at(-1)?.cmd;
  if (settleSettings) {
    emit("gfp:ai-settings", {
      request_id: latest("get_settings")!.request_id,
      engine: "agy",
      installed: { claude: true, codex: true, agy: true },
      error: null,
    });
  }
  return { win, doc: win.document, messages, emit, latest };
}

test("Gemini の stop_turn は request_id 一致の応答だけを反映し、会話本文を汚さず engine_exited でも停止を終端する", () => {
  const m = mountApp();
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "agy", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });

  const stopBtn = () =>
    m.doc.querySelector<HTMLButtonElement>('button[aria-label="応答を停止"]');
  expect(stopBtn()).not.toBeNull();
  stopBtn()!.click();

  const stopCmd = m.latest("stop_turn");
  expect(stopCmd?.project_id).toBe("case-a");
  expect(typeof stopCmd?.request_id).toBe("string");
  expect(stopBtn()?.disabled).toBe(true);
  expect(stopBtn()?.textContent).toContain("停止中");

  // 古い request_id のエラーは無視する
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: "stale-request-id",
    error: "古い失敗",
  });
  expect(m.doc.querySelector(".chat-stop-error")).toBeNull();
  expect(stopBtn()?.disabled).toBe(true);

  // 一致する request_id の失敗は .chat-stop-error にだけ出て再試行でき、会話本文には混入しない
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: stopCmd!.request_id,
    error: "停止できる Gemini の会話がありません",
  });
  expect(m.doc.querySelector(".chat-stop-error")?.textContent).toBe(
    "停止できる Gemini の会話がありません",
  );
  expect(m.doc.querySelector(".chat-log")?.textContent ?? "").not.toContain(
    "停止できる Gemini の会話がありません",
  );
  expect(stopBtn()?.disabled).toBe(false);

  // 再試行の ACK (error: null) は完了扱いせず停止中を維持し、engine_exited で停止と busy を終端する
  stopBtn()!.click();
  const retryCmd = m.latest("stop_turn");
  expect(retryCmd?.request_id).not.toBe(stopCmd!.request_id);
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: retryCmd!.request_id,
    error: null,
  });
  expect(m.doc.querySelector(".chat-stop-error")).toBeNull();
  expect(stopBtn()?.disabled).toBe(true);

  m.emit("gfp:echoes-event", {
    project_id: "case-a",
    event: { kind: "engine_exited", message: "cancelled" },
  });
  expect(stopBtn()).toBeNull();
  const sendBtn = [...m.doc.querySelectorAll<HTMLButtonElement>(".chat-input button")].find(
    (b) => b.textContent?.trim() === "送信",
  );
  expect(sendBtn?.disabled).toBe(false);
});

test("案件未選択時は設定読込前を含めチャットの入力欄・画像添付・送信ボタンを非活性にして「送信」ラベルと案内を維持し、案件選択で活性化する", () => {
  const m = mountApp(false);
  const bootSendBtn = m.doc.querySelector<HTMLButtonElement>(".chat-input button:last-of-type")!;
  expect(bootSendBtn.disabled).toBe(true);
  expect(bootSendBtn.textContent?.trim()).toBe("送信");

  m.emit("gfp:ai-settings", {
    request_id: m.latest("get_settings")!.request_id,
    engine: "agy",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  m.emit("gfp:echoes-sessions", { active_project_id: "", projects: [] });

  const textarea = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const attachBtn = m.doc.querySelector<HTMLButtonElement>('button[aria-label="画像を添付"]')!;
  const sendBtn = () =>
    [...m.doc.querySelectorAll<HTMLButtonElement>(".chat-input button")].find(
      (b) => b.textContent?.trim() === "送信",
    );

  expect(textarea.disabled).toBe(true);
  expect(textarea.placeholder).toBe("左のサイドバーでプロジェクトを選ぶとチャットできます");
  expect(attachBtn.disabled).toBe(true);
  expect(sendBtn()).toBeDefined();
  expect(sendBtn()!.disabled).toBe(true);

  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "agy", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });

  expect(textarea.disabled).toBe(false);
  expect(textarea.placeholder).toBe("メッセージを入力（Enter で送信 / Shift+Enter で改行）");
  expect(attachBtn.disabled).toBe(false);
  expect(sendBtn()!.disabled).toBe(false);
});

test("応答中でも Claude は Enter で今すぐ送信でき、応答後に送信キューは turn_completed で自動送信する", () => {
  const m = mountApp(false);
  m.emit("gfp:ai-settings", {
    request_id: m.latest("get_settings")!.request_id,
    engine: "claude",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "claude", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });

  const textarea = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const sendBtn = () => m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-send")!;
  const queueBtn = () => m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-queue")!;

  expect(sendBtn().textContent?.trim()).toBe("今すぐ送信");
  expect(sendBtn().disabled).toBe(false);
  expect(queueBtn().textContent?.trim()).toBe("応答後に送信");

  // IME 変換中の Enter では送信しない
  textarea.value = "割り込みメッセージ";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  textarea.dispatchEvent(new m.win.KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true }));
  expect(m.latest("submit")).toBeUndefined();

  // 通常 Enter で即座に submit（今すぐ送信）される
  textarea.dispatchEvent(new m.win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(m.latest("submit")).toMatchObject({ type: "submit", project_id: "case-a", text: expect.stringContaining("割り込みメッセージ") });
  expect(textarea.value).toBe("");

  // 応答後に送信キューへ積む → turn_completed で自動送信
  textarea.value = "次に確認して";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  queueBtn().click();
  expect(textarea.value).toBe("");
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')!.textContent).toContain("次に確認して");

  // error ではキューを流さない
  const submitCountBefore = m.messages.filter((x) => x.cmd?.type === "submit").length;
  m.emit("gfp:echoes-event", { project_id: "case-a", event: { kind: "error", message: "一時エラー" } });
  expect(m.messages.filter((x) => x.cmd?.type === "submit").length).toBe(submitCountBefore);

  // turn_completed でキュー先頭を自動送信し、列を空にする
  m.emit("gfp:echoes-event", { project_id: "case-a", event: { kind: "turn_completed" } });
  expect(m.messages.filter((x) => x.cmd?.type === "submit").length).toBe(submitCountBefore + 1);
  expect(m.latest("submit")).toMatchObject({ type: "submit", project_id: "case-a", text: expect.stringContaining("次に確認して") });
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')).toBeNull();
});

test("応答中の Gemini (agy) は Enter で今すぐ送信でき、応答後に送信キューも turn_completed で自動送信する", () => {
  const m = mountApp(false);
  m.emit("gfp:ai-settings", {
    request_id: m.latest("get_settings")!.request_id,
    engine: "agy",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "agy", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });

  const textarea = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const sendBtn = () => m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-send")!;
  const queueBtn = () => m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-queue")!;
  expect(sendBtn().textContent?.trim()).toBe("今すぐ送信");
  expect(sendBtn().disabled).toBe(false);
  expect(queueBtn().textContent?.trim()).toBe("応答後に送信");

  // Enter で即座に submit（今すぐ送信）され、チャットへ反映される
  textarea.value = "茶沢通り沿いでお願い";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  textarea.dispatchEvent(new m.win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(textarea.value).toBe("");
  expect(m.latest("submit")).toMatchObject({ type: "submit", project_id: "case-a", text: expect.stringContaining("茶沢通り沿いでお願い") });

  // 副ボタンで応答後に送信キューへ予約 → turn_completed で自動送信
  textarea.value = "次これお願い";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  queueBtn().click();
  expect(textarea.value).toBe("");
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')!.textContent).toContain("次これお願い");

  const submitCountBefore = m.messages.filter((x) => x.cmd?.type === "submit").length;
  m.emit("gfp:echoes-event", { project_id: "case-a", event: { kind: "turn_completed" } });
  expect(m.messages.filter((x) => x.cmd?.type === "submit").length).toBe(submitCountBefore + 1);
  expect(m.latest("submit")).toMatchObject({ type: "submit", project_id: "case-a", text: expect.stringContaining("次これお願い") });
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')).toBeNull();

  // 停止処理中（cancel_grace）は即時送信を止め、応答後に送信モードへ倒す
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });
  const stopBtn = m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-stop")!;
  stopBtn.click();
  expect(sendBtn().textContent?.trim()).toBe("応答後に送信");
  const submitCountStopping = m.messages.filter((x) => x.cmd?.type === "submit").length;
  textarea.value = "停止中の入力";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  textarea.dispatchEvent(new m.win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(m.messages.filter((x) => x.cmd?.type === "submit").length).toBe(submitCountStopping);
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')!.textContent).toContain("停止中の入力");
});

test("応答中の Codex は Enter で応答後に送信キューへそのまま予約でき、turn_completed で自動送信する", () => {
  const m = mountApp(false);
  m.emit("gfp:ai-settings", {
    request_id: m.latest("get_settings")!.request_id,
    engine: "codex",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "codex", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });

  const textarea = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const primaryBtn = m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-send")!;
  expect(primaryBtn.textContent?.trim()).toBe("応答後に送信");

  textarea.value = "次これお願い";
  textarea.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  textarea.dispatchEvent(new m.win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(textarea.value).toBe("");
  expect(m.latest("submit")).toBeUndefined();
  expect(m.doc.querySelector('[aria-label="応答後に送信する列"]')!.textContent).toContain("次これお願い");

  m.emit("gfp:echoes-event", { project_id: "case-a", event: { kind: "turn_completed" } });
  expect(m.latest("submit")).toMatchObject({ type: "submit", project_id: "case-a", text: expect.stringContaining("次これお願い") });
});
