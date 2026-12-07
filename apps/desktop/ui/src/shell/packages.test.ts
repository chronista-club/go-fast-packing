import { beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement } from "happy-dom";
import { SCREENS, screenEntry } from "./packages";

const screensOf = (tier: string) => SCREENS.filter(entry => entry.tier === tier).map(entry => entry.screen);

// 設計記録 / spec 38: 提供区分は一か所で定義し、保存済みの画面IDは変えない。
test("共通4機能と専門6パッケージを一か所で区分し、画面IDを保つ", () => {
  expect(screensOf("common")).toEqual(["project", "sources", "drawing-review", "delivery"]);
  expect(screensOf("specialized")).toEqual(["estimate-v2", "cad", "bim-cim", "model", "survey", "site"]);
  expect(SCREENS).toHaveLength(10);
  // 分類を変えただけで未実装の画面を利用可能にしない。
  expect(SCREENS.filter(entry => !entry.ready).map(entry => entry.screen))
    .toEqual(["drawing-review", "bim-cim", "model", "survey", "site"]);
});

test("旧積算入口と5工程の画面は積算パッケージの選択として示す", () => {
  for (const screen of ["estimate-tool", "extract", "estimate", "refine", "deliver"] as const) {
    expect(screenEntry(screen)?.screen).toBe("estimate-v2");
  }
  expect(screenEntry("sources")?.tier).toBe("common");
  expect(screenEntry("delivery")?.tier).toBe("common");
  expect(screenEntry("site")?.tier).toBe("specialized");
});

let bundle: string;
beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { render } from '@solidjs/web'; import { createComponent, flush } from 'solid-js';
        import PackageEntry from './components/PackageEntry';
        import { screenEntry } from './packages';
        window.navigated = [];
        window.renderEntry = (screen) => {
          document.body.innerHTML = "";
          render(() => createComponent(PackageEntry, {entry: screenEntry(screen), projectName: "案件",
            onNavigate(next) { window.navigated.push(next); }}), document.body);
          flush();
        };`,
      resolveDir: import.meta.dir, loader: "tsx", sourcefile: "package-entry-fixture.tsx",
    },
    bundle: true, write: false, format: "iife", platform: "browser",
    preserveSymlinks: true, plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});

test("準備中の画面は提供区分を示し、共通機能を専門パッケージとして案内しない", () => {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  win.eval(bundle);
  const doc = win.document;

  (win as any).renderEntry("drawing-review");
  const common = doc.querySelector('section.package-entry')!;
  expect(common.getAttribute("aria-label")).toBe("図面レビュー");
  expect(common.querySelector('.package-entry-tier')!.textContent).toBe("共通");
  expect(common.textContent).toContain("準備中");
  expect(common.textContent).toContain("まだ利用できません");
  expect(common.textContent).not.toContain("専門パッケージ");
  expect(common.textContent).not.toContain("専用の作業機能");

  (win as any).renderEntry("site");
  const specialized = doc.querySelector('section.package-entry')!;
  expect(specialized.querySelector('.package-entry-tier')!.textContent).toBe("専門パッケージ");
  expect(specialized.textContent).toContain("専用の作業機能はまだ利用できません");

  for (const button of Array.from(specialized.querySelectorAll<HTMLButtonElement>('nav button'))) button.click();
  expect((win as any).navigated).toEqual(["project", "sources"]);
});
