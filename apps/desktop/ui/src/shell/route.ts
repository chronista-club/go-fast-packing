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
