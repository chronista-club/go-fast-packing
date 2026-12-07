import { beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLElement } from "happy-dom";

let bundle: string;
beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { render } from '@solidjs/web'; import { createComponent, createSignal, flush } from 'solid-js';
        import AppShell from './components/AppShell';
        import AppHeader from './components/AppHeader';
        const input = document.createElement("input"); input.value = "draft";
        const [screen,setScreen] = createSignal("project");
        const [project,setProject] = createSignal("案件");
        window.setProject = next => { setProject(next); flush(); };
        window.setScreen = next => { setScreen(next); flush(); };
        window.currentScreen = screen;
        window.flush = flush;
        const header = () => createComponent(AppHeader, {get projectName() {return project();}, get screen() {return screen();},
          states: {sources:"todo",extract:"todo",estimate:"todo",refine:"todo",deliver:"todo"}, current: "sources",
          onScreenChange(next) {setScreen(next);}, companionSide: "right", onToggleCompanionSide() {}});
        render(() => createComponent(AppShell, {get header() {return header();}, sidebar: input, stage: "stage", companion: "chat", companionSide: "right"}), document.body);
        flush();`,
      resolveDir: import.meta.dir, loader: "tsx", sourcefile: "shell-fixture.tsx",
    },
    bundle: true, write: false, format: "iife", platform: "browser",
    preserveSymlinks: true, plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});

// 設計記録 / 設計記録（spec 38: 共通4機能・専門6パッケージ）
test("名前と説明のある10枚のカードを共通と専門パッケージに分けて選び、現在の選択を示す", async () => {
  const { win, doc, messages } = mount();
  const picker = doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]');
  expect(picker).not.toBeNull();
  expect(picker!.textContent).toContain("案件ホーム");
  expect(picker!.getAttribute("aria-expanded")).toBe("false");
  picker!.click(); (win as any).flush(); await Promise.resolve();
  const items = Array.from(doc.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'));
  expect(items.map(item => item.querySelector('.screen-picker-name')?.textContent)).toEqual([
    "案件ホーム", "資料", "図面レビュー", "成果品・納品", "積算", "CAD", "BIM/CIM", "3Dモデリング", "測量・造成", "現場",
  ]);
  const groups = Array.from(doc.querySelectorAll<HTMLElement>('[role="menu"] [role="group"]'));
  expect(groups.map(group => doc.getElementById(group.getAttribute("aria-labelledby")!)?.textContent)).toEqual(["共通", "専門パッケージ"]);
  expect(groups.map(group => Array.from(group.querySelectorAll<HTMLElement>('[role="menuitemradio"]')).map(item => item.dataset.screen))).toEqual([
    ["project", "sources", "drawing-review", "delivery"],
    ["estimate-v2", "cad", "bim-cim", "model", "survey", "site"],
  ]);
  expect(items.every(item => !!item.querySelector('.screen-picker-description')?.textContent)).toBe(true);
  expect(items.filter(item => item.textContent!.includes("準備中"))).toHaveLength(5);
  expect(items[0].getAttribute("aria-checked")).toBe("true");
  expect(doc.activeElement).toBe(items[0]);
  expect(doc.querySelector('.app-header-project')!.nextElementSibling!.contains(picker!)).toBe(true);
  for (const value of ["sources", "estimate-v2", "cad", "bim-cim", "model", "survey", "drawing-review", "site", "delivery", "project"]) {
    if (picker!.getAttribute("aria-expanded") !== "true") { picker!.click(); (win as any).flush(); await Promise.resolve(); }
    const item = doc.querySelector<HTMLButtonElement>(`[role="menuitemradio"][data-screen="${value}"]`)!;
    item.click(); (win as any).flush();
    expect((win as any).currentScreen()).toBe(value);
    expect(picker!.dataset.screen).toBe(value);
    expect(doc.querySelector('[role="menu"]')).toBeNull();
    expect(doc.activeElement).toBe(picker!);
  }
  (win as any).setScreen("estimate-tool");
  expect(picker!.textContent).toContain("積算");
  expect(picker!.dataset.screen).toBe("estimate-v2");
  expect(messages).toEqual([]);
});

test("キーボードでカードを移動・選択し、Escapeと外側操作で閉じる", async () => {
  const { win, doc } = mount();
  const picker = doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]');
  expect(picker).not.toBeNull();
  const key = (target: any, key: string) => { target.dispatchEvent(new win.KeyboardEvent("keydown", {key,bubbles:true,cancelable:true})); (win as any).flush(); };
  picker!.focus(); key(picker, "ArrowDown"); await Promise.resolve();
  const items = Array.from(doc.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'));
  expect(doc.activeElement).toBe(items[0]);
  key(items[0], "ArrowDown"); expect(doc.activeElement).toBe(items[1]);
  expect((win as any).currentScreen()).toBe("project");
  key(items[1], "End"); expect(doc.activeElement).toBe(items[9]);
  key(items[9], "Home"); expect(doc.activeElement).toBe(items[0]);
  key(items[0], "Escape");
  expect(doc.querySelector('[role="menu"]')).toBeNull();
  expect(doc.activeElement).toBe(picker!);
  picker!.click(); (win as any).flush(); await Promise.resolve();
  doc.querySelector('.app-stage')!.dispatchEvent(new win.PointerEvent("pointerdown",{bubbles:true})); (win as any).flush();
  expect(picker!.getAttribute("aria-expanded")).toBe("false");
  picker!.click(); (win as any).flush(); await Promise.resolve();
  key(doc.activeElement, "Tab");
  expect(doc.querySelector('[role="menu"]')).toBeNull();
  picker!.click(); (win as any).flush(); await Promise.resolve();
  const outside = doc.querySelector<HTMLButtonElement>('.app-header-side-toggle')!;
  outside.focus(); (win as any).flush();
  expect(doc.querySelector('[role="menu"]')).toBeNull();
  expect(doc.activeElement).toBe(outside);
});

test("案件未選択ではカードを開かず、案件や画面が変わると閉じる", async () => {
  const { win, doc } = mount();
  const picker = doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]');
  expect(picker).not.toBeNull();
  picker!.click(); (win as any).flush(); await Promise.resolve();
  (win as any).setProject(null);
  expect(picker!.disabled).toBe(true);
  expect(picker!.textContent).toContain("案件を選択してください");
  expect(doc.querySelector('[role="menu"]')).toBeNull();
  picker!.click(); (win as any).flush(); expect(doc.querySelector('[role="menu"]')).toBeNull();
  (win as any).setProject("案件");
  expect(picker!.disabled).toBe(false);
  expect(picker!.textContent).toContain("案件ホーム");
  picker!.click(); (win as any).flush(); await Promise.resolve();
  (win as any).setScreen("sources");
  expect(doc.querySelector('[role="menu"]')).toBeNull();
  expect(picker!.textContent).toContain("資料");
});

function mount(mac = true) {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  const messages: string[] = [];
  Object.assign(win, { __GFP_TITLEBAR__: mac, ipc: { postMessage: (s: string) => messages.push(s) } });
  win.eval(bundle);
  return { win, doc: win.document, messages };
}

test("GFPと案件名をヘッダに表示し、上段のトグルで開閉しても入力とDOMを保持する", () => {
  const { win, doc } = mount();
  const header = doc.querySelector('.app-header')!;
  expect(header.firstElementChild?.textContent).toBe("GFP");
  expect(header.children[1]?.textContent).toBe("案件");
  expect(doc.querySelector('.window-bar')!.textContent).not.toContain("GFP");
  const toggle = doc.querySelector<HTMLButtonElement>('button[aria-controls="app-sidebar"]');
  expect(toggle).not.toBeNull();
  const sidebar = doc.getElementById("app-sidebar") as HTMLElement;
  const input = sidebar.querySelector("input")!;
  input.value = "編集中";
  expect(toggle!.getAttribute("aria-expanded")).toBe("true");
  toggle!.click(); (win as any).flush();
  expect(toggle!.getAttribute("aria-expanded")).toBe("false");
  expect(sidebar.hidden).toBe(true);
  toggle!.click(); (win as any).flush();
  expect(sidebar.hidden).toBe(false);
  expect(sidebar.querySelector("input")).toBe(input);
  expect(input.value).toBe("編集中");
});

test("macOS の空白を左ボタンで押した時だけ native drag を依頼する", () => {
  const { win, doc, messages } = mount();
  const drag = doc.querySelector(".window-drag-region");
  expect(drag).not.toBeNull();
  drag!.dispatchEvent(new win.MouseEvent("mousedown", { button: 2, bubbles: true }));
  expect(messages).toEqual([]);
  drag!.dispatchEvent(new win.MouseEvent("mousedown", { button: 0, bubbles: true }));
  expect(messages.map(s => JSON.parse(s))).toEqual([{ kind: "window", cmd: "drag" }]);
  doc.querySelector('button[aria-controls="app-sidebar"]')!.dispatchEvent(new win.MouseEvent("mousedown", { button: 0, bubbles: true }));
  expect(messages).toHaveLength(1);
});

test("通常のタイトルバーがある環境でもトグルを使え、native drag は送らない", () => {
  const { win, doc, messages } = mount(false);
  expect(doc.querySelector('button[aria-controls="app-sidebar"]')).not.toBeNull();
  doc.querySelector(".window-drag-region")!.dispatchEvent(new win.MouseEvent("mousedown", { button: 0, bubbles: true }));
  expect(messages).toEqual([]);
  expect(doc.querySelector(".window-bar")!.getAttribute("data-overlay")).toBe("false");
});

test("3x3 Edge Ring の data-region（upEdge / leftEdge / center / rightEdge）とヘッダ主要5画面の1クリック直結ナビが動く", () => {
  const { win, doc } = mount();
  expect(doc.querySelector('.app-header')?.getAttribute("data-region")).toBe("upEdge");
  expect(doc.getElementById('app-sidebar')?.getAttribute("data-region")).toBe("leftEdge");
  expect(doc.querySelector('.app-stage')?.getAttribute("data-region")).toBe("center");
  expect(doc.querySelector('.app-companion')?.getAttribute("data-region")).toBe("rightEdge");

  const quickNav = doc.querySelector<HTMLElement>('nav[aria-label="主要画面"]');
  expect(quickNav).not.toBeNull();
  const pills = Array.from(quickNav!.querySelectorAll<HTMLButtonElement>("button[data-quick-screen]"));
  expect(pills.map(p => [p.dataset.quickScreen, p.textContent])).toEqual([
    ["project", "ホーム"],
    ["sources", "資料"],
    ["cad", "CAD"],
    ["estimate-v2", "積算"],
    ["delivery", "成果品・納品"],
  ]);
  expect(pills[0].getAttribute("aria-current")).toBe("page");

  pills[2].click(); (win as any).flush();
  expect((win as any).currentScreen()).toBe("cad");
  expect(pills[2].getAttribute("aria-current")).toBe("page");

  (win as any).setScreen("extract");
  expect(pills[3].getAttribute("aria-current")).toBe("page");

  (win as any).setProject(null);
  expect(doc.querySelector('nav[aria-label="主要画面"]')).toBeNull();
});

test("左 Edge の Rail 列（cases / drive / settings）で peek の slim 折りたたみ（DOM・入力保持）と Rail 選択が動く", () => {
  const { win, doc } = mount();
  const sidebar = doc.getElementById("app-sidebar")!;
  const railNav = sidebar.querySelector<HTMLElement>('nav[aria-label="Rail"]');
  expect(railNav).not.toBeNull();
  const railButtons = Array.from(railNav!.querySelectorAll<HTMLButtonElement>("button[data-rail]"));
  expect(railButtons.map(b => b.dataset.rail)).toEqual(["cases", "drive", "settings"]);
  expect(railButtons[0].getAttribute("aria-current")).toBe("page");

  const peek = sidebar.querySelector<HTMLElement>("[data-peek='cases']")!;
  expect(peek).not.toBeNull();
  expect(peek.getAttribute("data-expanded")).toBe("true");
  const input = peek.querySelector("input")!;
  input.value = "slim中も保持";

  // 選択中の cases Rail をクリックすると peek が畳まれる（slim 48px 列のみ）が DOM は残る
  railButtons[0].click(); (win as any).flush();
  expect(peek.getAttribute("data-expanded")).toBe("false");
  expect(peek.hidden).toBe(true);
  expect(peek.querySelector("input")).toBe(input);
  expect(input.value).toBe("slim中も保持");

  // もう一度クリックすると peek が開く
  railButtons[0].click(); (win as any).flush();
  expect(peek.getAttribute("data-expanded")).toBe("true");
  expect(peek.hidden).toBe(false);
  expect(input.value).toBe("slim中も保持");
});
