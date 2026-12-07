import { expect, test } from "bun:test";
import { SCREENS } from "./packages";
import { appearanceRegionOf, clickLeftRail, EDGE_TOOL_RAILS, MAIN_WORKFLOW_SCREENS, railOf, sceneOf, SHELL_RAILS, shellRouteOf } from "./route";

test("主要5画面の直結ナビ定義が SCREENS (ready: true) から自動導出され、二重管理がない", () => {
  expect(MAIN_WORKFLOW_SCREENS.map(s => [s.screen, s.shortLabel])).toEqual([
    ["project", "ホーム"],
    ["sources", "資料"],
    ["cad", "CAD"],
    ["estimate-v2", "積算"],
    ["delivery", "成果品・納品"],
  ]);
  const readyScreens = SCREENS.filter(s => s.ready).map(s => s.screen).sort();
  expect(MAIN_WORKFLOW_SCREENS.map(s => s.screen).sort()).toEqual(readyScreens);
});

test("3つの Registry（leftEdge SHELL_RAILS / rightEdge EDGE_TOOL_RAILS / center SCREENS）の ID と order が一意である", () => {
  expect(new Set(SHELL_RAILS.map(r => r.id)).size).toBe(SHELL_RAILS.length);
  expect(new Set(SHELL_RAILS.map(r => r.order)).size).toBe(SHELL_RAILS.length);
  expect(new Set(EDGE_TOOL_RAILS.map(r => r.id)).size).toBe(EDGE_TOOL_RAILS.length);
  expect(EDGE_TOOL_RAILS.map(r => [r.id, r.anchor])).toEqual([["chat", "top"]]);
  expect(new Set(SCREENS.map(s => s.screen)).size).toBe(SCREENS.length);
});

test("Editor の外観フィールド ID から 3x3 Edge Ring の region を一意に導出する", () => {
  expect(appearanceRegionOf("color.header.background")).toBe("upEdge");
  expect(appearanceRegionOf("color.sidebar.background")).toBe("leftEdge");
  expect(appearanceRegionOf("color.surface.surface")).toBe("center");
  expect(appearanceRegionOf("color.surface.bg.base")).toBe("global");
  expect(appearanceRegionOf("typography.scale")).toBe("global");
});

test("pseudo-route から creo-ui selectRailId で左 Rail と Scene を一意に導出する", () => {
  const unset = shellRouteOf({ projectId: null, screen: "project", boxOpen: false, settingsOpen: false });
  expect(unset).toBe("/cases");
  expect(railOf(unset)).toBe("cases");
  expect(sceneOf(unset)).toBe("workspace");

  const active = shellRouteOf({ projectId: "case-a", screen: "estimate", boxOpen: false, settingsOpen: false });
  expect(active).toBe("/cases/case-a/estimate-v2");
  expect(railOf(active)).toBe("cases");
  expect(sceneOf(active)).toBe("workspace");

  const drive = shellRouteOf({ projectId: "case-a", screen: "project", boxOpen: true, settingsOpen: false });
  expect(drive).toBe("/drive");
  expect(railOf(drive)).toBe("drive");
  expect(sceneOf(drive)).toBe("drive");

  const settings = shellRouteOf({ projectId: "case-a", screen: "project", boxOpen: true, settingsOpen: true });
  expect(settings).toBe("/settings");
  expect(railOf(settings)).toBe("settings");
  expect(sceneOf(settings)).toBe("settings");
});

test("左 Rail のクリック規則: 選択中の cases を再クリックすると peek だけ開閉（slim ⇄ full）し、別 Rail から cases へ戻ると peek を開く", () => {
  expect(clickLeftRail("cases", "cases", true)).toEqual({ nextRail: "cases", peekOpen: false });
  expect(clickLeftRail("cases", "cases", false)).toEqual({ nextRail: "cases", peekOpen: true });
  expect(clickLeftRail("drive", "cases", false)).toEqual({ nextRail: "cases", peekOpen: true });
  expect(clickLeftRail("cases", "drive", true)).toEqual({ nextRail: "drive", peekOpen: true });
  expect(clickLeftRail("cases", "settings", false)).toEqual({ nextRail: "settings", peekOpen: false });
});
