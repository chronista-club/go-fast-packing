/**
 * 図面ビューポート（2D 平面・展開図 SVG / 3D 立体）のテーマ連動リテーマ。
 *
 * - Pure Core: `resolveToHex` / `themeSvgForCanvas` / `orbitBackgroundFor`
 * - DOM 読取ヘルパー（Imperative Shell 境界）: `readPlanThemePalette`
 *
 * 保存・清書・出力用の SVG / PDF / PNG は印刷向けの白紙のまま不変に保ち、
 * デスクトップ画面上の表示時だけ、アクティブなアプリテーマ（OldSchool / Mint / Sora / Contrast）
 * から sRGB `#rrggbb` へ解決した配色 `<style>` を SVG 先頭に注入する。
 */

import { paintColor, parseColor } from "./viewer";

export type CanvasAppearance = "theme" | "paper";

export const PAPER_ORBIT_BACKGROUND = "#f7f5f0";

export interface PlanThemePalette {
  background: string;
  roomFill: string;
  exteriorWall: string;
  partitionWall: string;
  inkPrimary: string;
  inkSecondary: string;
  gridLine: string;
  gridBubbleStroke: string;
  sketchStroke: string;
  elevWarning: string;
}

export const DEFAULT_DARK_PALETTE: PlanThemePalette = {
  background: "#181814",
  roomFill: "#23221c",
  exteriorWall: "#e4e0d5",
  partitionWall: "#948f82",
  inkPrimary: "#ece8dd",
  inkSecondary: "#a8a496",
  gridLine: "#4e4c44",
  gridBubbleStroke: "#6f6c61",
  sketchStroke: "#5ca8ff",
  elevWarning: "#e3a84b",
};

function rgbToHex([r, g, b]: [number, number, number]): string {
  return `#${[r, g, b].map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

/**
 * CSS 色文字列（`#hex` / `rgb(...)` / `color(srgb ...)` / `oklch(...)` 等）を
 * SVG と Three.js `new Color(...)` の両方で確実に解釈できる `#rrggbb` へ解決する。
 */
export function resolveToHex(
  value: string | null | undefined,
  fallback: string,
  paint: (css: string) => [number, number, number] | null = paintColor,
): string {
  const trimmed = value?.trim() ?? "";
  if (!trimmed || /[<>;{}\r\n]/.test(trimmed)) return fallback;
  if (/^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(trimmed)) return trimmed;
  const rgb = parseColor(trimmed) ?? paint(trimmed);
  return rgb ? rgbToHex(rgb) : fallback;
}

/**
 * 現在の DOM テーマ変数（creo-ui の `--color-*`、`oklch(...)` を含む）から
 * sRGB `#rrggbb` の図面表示用パレットを組み立てる。
 * 未設定・SSR / テスト環境では `DEFAULT_DARK_PALETTE` にフォールバックする。
 */
export function readPlanThemePalette(el?: Element | null): PlanThemePalette {
  if (typeof getComputedStyle !== "function") return DEFAULT_DARK_PALETTE;
  const target = el ?? (typeof document !== "undefined" ? document.documentElement : null);
  if (!target) return DEFAULT_DARK_PALETTE;
  const style = getComputedStyle(target);
  const pick = (names: readonly string[], fallback: string): string => {
    for (const name of names) {
      const v = style.getPropertyValue(name)?.trim();
      if (v) {
        const resolved = resolveToHex(v, "");
        if (resolved) return resolved;
      }
    }
    return fallback;
  };
  return {
    background: pick(["--color-surface-bg-base", "--color-surface-base"], DEFAULT_DARK_PALETTE.background),
    roomFill: pick(["--color-surface-bg-subtle", "--color-surface-raised"], DEFAULT_DARK_PALETTE.roomFill),
    exteriorWall: pick(["--color-text-primary"], DEFAULT_DARK_PALETTE.exteriorWall),
    partitionWall: pick(["--color-text-secondary"], DEFAULT_DARK_PALETTE.partitionWall),
    inkPrimary: pick(["--color-text-primary"], DEFAULT_DARK_PALETTE.inkPrimary),
    inkSecondary: pick(["--color-text-secondary", "--color-text-tertiary"], DEFAULT_DARK_PALETTE.inkSecondary),
    gridLine: pick(["--color-surface-border-subtle", "--color-border-subtle", "--color-surface-border"], DEFAULT_DARK_PALETTE.gridLine),
    gridBubbleStroke: pick(["--color-surface-border", "--color-border-subtle"], DEFAULT_DARK_PALETTE.gridBubbleStroke),
    sketchStroke: pick(["--color-brand-primary"], DEFAULT_DARK_PALETTE.sketchStroke),
    elevWarning: pick(["--color-status-warning", "--color-semantic-warning"], DEFAULT_DARK_PALETTE.elevWarning),
  };
}

function buildCanvasThemeCss(raw: PlanThemePalette): string {
  const p: PlanThemePalette = {
    background: resolveToHex(raw.background, DEFAULT_DARK_PALETTE.background),
    roomFill: resolveToHex(raw.roomFill, DEFAULT_DARK_PALETTE.roomFill),
    exteriorWall: resolveToHex(raw.exteriorWall, DEFAULT_DARK_PALETTE.exteriorWall),
    partitionWall: resolveToHex(raw.partitionWall, DEFAULT_DARK_PALETTE.partitionWall),
    inkPrimary: resolveToHex(raw.inkPrimary, DEFAULT_DARK_PALETTE.inkPrimary),
    inkSecondary: resolveToHex(raw.inkSecondary, DEFAULT_DARK_PALETTE.inkSecondary),
    gridLine: resolveToHex(raw.gridLine, DEFAULT_DARK_PALETTE.gridLine),
    gridBubbleStroke: resolveToHex(raw.gridBubbleStroke, DEFAULT_DARK_PALETTE.gridBubbleStroke),
    sketchStroke: resolveToHex(raw.sketchStroke, DEFAULT_DARK_PALETTE.sketchStroke),
    elevWarning: resolveToHex(raw.elevWarning, DEFAULT_DARK_PALETTE.elevWarning),
  };
  return [
    `svg>rect[fill="white"],svg>rect[fill="#fff"],svg>rect[fill="#ffffff"]{fill:${p.background}!important}`,
    `[data-layer="rooms"] polygon{fill:${p.roomFill}!important}`,
    `[data-layer="rooms"] text[fill="#222"]{fill:${p.inkPrimary}!important}`,
    `[data-layer="rooms"] text[fill="#555"]{fill:${p.inkSecondary}!important}`,
    `[data-layer="grid"]{stroke:${p.gridLine}!important}`,
    `[data-layer="grid"] circle{fill:${p.background}!important;stroke:${p.gridBubbleStroke}!important}`,
    `[data-layer="grid"] text{fill:${p.inkSecondary}!important}`,
    `[data-layer="sketch"]{stroke:${p.sketchStroke}!important}`,
    `[data-layer="sketch"] polygon[fill="#1d6fd1"]{fill:${p.sketchStroke}!important}`,
    `[data-layer="walls"] polygon[fill="#3a3a3a"]{fill:${p.exteriorWall}!important}`,
    `[data-layer="walls"] polygon[fill="#8a8a8a"]{fill:${p.partitionWall}!important}`,
    `[data-layer="openings"] polygon[fill="white"]{fill:${p.background}!important}`,
    `[data-layer="openings"] line,[data-layer="openings"] path{stroke:${p.inkPrimary}!important}`,
    `[data-layer="dims"]{stroke:${p.inkSecondary}!important;fill:${p.inkSecondary}!important}`,
    `[data-layer="labels"]{fill:${p.inkPrimary}!important;stroke:${p.background}!important}`,
    `svg>text[fill="#222"],text[fill="#253238"]{fill:${p.inkPrimary}!important}`,
    `svg>text[fill="#666"],text[fill="#68787e"]{fill:${p.inkSecondary}!important}`,
    `text[fill="#9b681d"]{fill:${p.elevWarning}!important}`,
    `line[stroke="#9b681d"],path[stroke="#9b681d"],rect[stroke="#9b681d"]{stroke:${p.elevWarning}!important}`,
    `line[stroke="#253238"],path[stroke="#253238"],rect[stroke="#253238"],polygon[stroke="#253238"]{stroke:${p.inkPrimary}!important}`,
    `line[stroke="#68787e"],path[stroke="#68787e"],rect[stroke="#68787e"]{stroke:${p.inkSecondary}!important}`,
    `line[stroke="#c9d3d6"],path[stroke="#c9d3d6"],rect[stroke="#c9d3d6"]{stroke:${p.gridLine}!important}`,
    `rect[fill="#c9d3d6"],polygon[fill="#c9d3d6"]{fill:${p.roomFill}!important}`,
  ].join("");
}

const EXISTING_STYLE_RE = /<style\b[^>]*data-gfp-canvas-theme="1"[^>]*>[\s\S]*?<\/style>/i;

/**
 * 表示モードに応じて SVG にテーマ配色スタイルを注入する（純関数・冪等）。
 * - `appearance === "paper"` のときは元 SVG を一切変えずに返す。
 * - `appearance === "theme"` のときは `<svg ...>` 開始タグ直後に `<style data-gfp-canvas-theme="1">` を挿入（既存があれば置換）する。
 */
export function themeSvgForCanvas(
  svg: string,
  appearance: CanvasAppearance,
  palette: PlanThemePalette = DEFAULT_DARK_PALETTE,
): string {
  if (appearance !== "theme" || !svg) return svg;
  const styleTag = `<style data-gfp-canvas-theme="1">${buildCanvasThemeCss(palette)}</style>`;
  if (EXISTING_STYLE_RE.test(svg)) {
    return svg.replace(EXISTING_STYLE_RE, styleTag);
  }
  const match = svg.match(/<svg\b[^>]*>/i);
  if (!match || match.index === undefined || match[0].endsWith("/>")) return svg;
  const insertAt = match.index + match[0].length;
  return `${svg.slice(0, insertAt)}${styleTag}${svg.slice(insertAt)}`;
}

export function orbitBackgroundFor(
  appearance: CanvasAppearance,
  palette: PlanThemePalette = DEFAULT_DARK_PALETTE,
): string {
  return appearance === "paper"
    ? PAPER_ORBIT_BACKGROUND
    : resolveToHex(palette.background, DEFAULT_DARK_PALETTE.background);
}
