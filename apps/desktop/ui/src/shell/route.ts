/**
 * GFP 3x3 Shell（Principal Layout、spec/design 43・VP doc 87）の pseudo-route と主要画面ナビ定義。
 *
 * 層の分離:
 * - このモジュールは純関数（DOM / signal 依存なし）。
 * - Rail の導出は `@chronista-club/creo-ui/shells` の `selectRailId`（PL-4）と同じ最長 segment prefix 一致規則で計算する。
 */
import type { RailAnchor } from "@chronista-club/creo-ui/shells";
import type { ScreenKind } from "../apps/estimate/phases";
import { SCREENS, screenEntry, type EntryScreen } from "./packages";

export type ShellRailId = "cases" | "drive" | "settings";
export type EdgeToolId = "chat";
export type ShellScene = "workspace" | "drive" | "settings";
export type AppearanceRegion = "global" | "upEdge" | "leftEdge" | "center";

export interface MainWorkflowScreen {
  screen: EntryScreen;
  shortLabel: string;
}

const workflowOrderOf = (s: { workflowOrder?: number }): number => s.workflowOrder ?? 99;
const shortLabelOf = (s: { label: string; shortLabel?: string }): string => s.shortLabel ?? s.label;

/**
 * `upEdge`（AppHeader）に常設する主要画面の1クリック直結ナビ。
 * `packages.ts` の `SCREENS`（`ready: true`）を唯一の SSOT として `workflowOrder` 順に自動導出する。
 */
export const MAIN_WORKFLOW_SCREENS: readonly MainWorkflowScreen[] = [...SCREENS]
  .filter(s => s.ready)
  .sort((a, b) => workflowOrderOf(a) - workflowOrderOf(b))
  .map(s => ({
    screen: s.screen,
    shortLabel: shortLabelOf(s),
  }));

export interface ShellRailSpec {
  id: ShellRailId;
  route: string;
  order: number;
  label: string;
  anchor: RailAnchor;
}

export interface EdgeToolSpec {
  id: EdgeToolId;
  order: number;
  label: string;
  anchor: RailAnchor;
}

export const SHELL_RAILS: readonly ShellRailSpec[] = [
  { id: "cases", route: "/cases", order: 0, label: "案件", anchor: "top" },
  { id: "drive", route: "/drive", order: 1, label: "Box Drive", anchor: "top" },
  { id: "settings", route: "/settings", order: 2, label: "設定", anchor: "bottom" },
] as const;

export const EDGE_TOOL_RAILS: readonly EdgeToolSpec[] = [
  { id: "chat", order: 0, label: "チャット", anchor: "top" },
] as const;

/** GFP エディタの外観フィールド ID から 3x3 Edge Ring の対象 region を導出する（純関数）。 */
export function appearanceRegionOf(fieldId: string): AppearanceRegion {
  if (fieldId === "color.header.background") return "upEdge";
  if (fieldId === "color.sidebar.background") return "leftEdge";
  if (fieldId === "color.surface.surface" || fieldId === "color.surface.border" || fieldId === "color.surface.border.subtle") {
    return "center";
  }
  return "global";
}

export function shellRouteOf(input: {
  projectId: string | null;
  screen: ScreenKind;
  boxOpen?: boolean;
  settingsOpen?: boolean;
}): string {
  if (input.settingsOpen) return "/settings";
  if (input.boxOpen) return "/drive";
  if (!input.projectId) return "/cases";
  return `/cases/${input.projectId}/${screenEntry(input.screen)?.screen ?? "project"}`;
}

/** creo-ui Principal Layout の selectRailId と同じ最長 segment prefix 一致（SSR/Bun 単体テストでも DOM 不要で動く純関数）。 */
export function railOf(route: string): ShellRailId {
  let best: ShellRailSpec | undefined;
  for (const r of SHELL_RAILS) {
    if (route === r.route || route.startsWith(`${r.route}/`)) {
      if (!best || r.route.length > best.route.length) best = r;
    }
  }
  return best?.id ?? "cases";
}

export function sceneOf(route: string): ShellScene {
  const rail = railOf(route);
  if (rail === "settings") return "settings";
  if (rail === "drive") return "drive";
  return "workspace";
}

/**
 * 左 Rail アイコンのクリック遷移規則（純関数）。
 * - 既に `cases` にいるときに `cases` を再クリックしたら peek（案件一覧）だけを開閉（slim ⇄ full）する。
 * - `drive` や `settings` から `cases` をクリックしたら `cases` に戻り peek を開く。
 * - `drive` / `settings` をクリックしたらその Rail へ切り替え、peek の開閉状態は維持する。
 */
export function clickLeftRail(
  currentRail: ShellRailId,
  clickedRail: ShellRailId,
  peekOpen: boolean,
): { nextRail: ShellRailId; peekOpen: boolean } {
  if (clickedRail === "cases") {
    return {
      nextRail: "cases",
      peekOpen: currentRail === "cases" ? !peekOpen : true,
    };
  }
  return { nextRail: clickedRail, peekOpen };
}
