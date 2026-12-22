import { describe, expect, test } from "bun:test";
import {
  DEFAULT_DARK_PALETTE,
  PAPER_ORBIT_BACKGROUND,
  orbitBackgroundFor,
  resolveToHex,
  themeSvgForCanvas,
  type PlanThemePalette,
} from "./plan-theme";

const SAMPLE_FLOOR_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
<rect width="100%" height="100%" fill="white"/>
<g data-layer="rooms"><polygon fill="#f6f3e8"/><text fill="#222">LDK</text></g>
<g data-layer="walls"><polygon fill="#3a3a3a"/><polygon fill="#8a8a8a"/></g>
<g data-layer="openings"><polygon fill="white"/><line stroke="#222"/></g>
</svg>`;

describe("図面キャンバスのテーマ連動（Pure Core）", () => {
  test("白紙モードでは元 SVG を一切変更しない（出力・印刷プレビューを保つ）", () => {
    expect(themeSvgForCanvas(SAMPLE_FLOOR_SVG, "paper")).toBe(SAMPLE_FLOOR_SVG);
    expect(orbitBackgroundFor("paper")).toBe(PAPER_ORBIT_BACKGROUND);
  });

  test("テーマモードでは <svg> 直後に配色 <style> を注入し、背景・壁・部屋・開口・文字をテーマ色へ写像する", () => {
    const palette: PlanThemePalette = {
      ...DEFAULT_DARK_PALETTE,
      background: "#12161c",
      roomFill: "#1c222b",
      exteriorWall: "#f0f4f8",
      partitionWall: "#8b98a8",
    };
    const out = themeSvgForCanvas(SAMPLE_FLOOR_SVG, "theme", palette);
    expect(out).toContain('<style data-gfp-canvas-theme="1">');
    expect(out).toContain('svg>rect[fill="white"],svg>rect[fill="#fff"],svg>rect[fill="#ffffff"]{fill:#12161c!important}');
    expect(out).toContain('[data-layer="rooms"] polygon{fill:#1c222b!important}');
    expect(out).toContain('[data-layer="walls"] polygon[fill="#3a3a3a"]{fill:#f0f4f8!important}');
    expect(out).toContain('[data-layer="walls"] polygon[fill="#8a8a8a"]{fill:#8b98a8!important}');
    expect(out).toContain('[data-layer="openings"] polygon[fill="white"]{fill:#12161c!important}');
    expect(orbitBackgroundFor("theme", palette)).toBe("#12161c");
  });

  test("oklch / rgb を sRGB #rrggbb へ解決し、未解決の var(...) や不正値はフォールバックする", () => {
    expect(resolveToHex("rgb(18, 22, 28)", "#181814")).toBe("#12161c");
    expect(resolveToHex("oklch(0.15 0.02 260)", "#181814", () => [20, 24, 34])).toBe("#141822");
    expect(resolveToHex("oklch(0.15 0.02 260)", "#181814", () => null)).toBe("#181814");
    expect(resolveToHex("var(--color-surface-bg-base)", "#181814", () => null)).toBe("#181814");
    expect(orbitBackgroundFor("theme", { ...DEFAULT_DARK_PALETTE, background: "oklch(0.15 0.02 260)" })).toMatch(/^#[0-9a-f]{6}$/i);
  });

  test("自己閉じ <svg/>・再適用・不正 CSS・非 SVG を安全に扱う", () => {
    const unsafe: PlanThemePalette = {
      ...DEFAULT_DARK_PALETTE,
      background: "red;}</style><script>alert(1)</script>",
    };
    const out = themeSvgForCanvas(SAMPLE_FLOOR_SVG, "theme", unsafe);
    expect(out).not.toContain("<script>");
    expect(out).toContain(`fill:${DEFAULT_DARK_PALETTE.background}!important`);
    expect(themeSvgForCanvas('<svg viewBox="0 0 10 10"/>', "theme")).toBe('<svg viewBox="0 0 10 10"/>');
    const once = themeSvgForCanvas(SAMPLE_FLOOR_SVG, "theme", { ...DEFAULT_DARK_PALETTE, background: "#111111" });
    const twice = themeSvgForCanvas(once, "theme", { ...DEFAULT_DARK_PALETTE, background: "#222222" });
    expect(twice.match(/data-gfp-canvas-theme="1"/g)?.length).toBe(1);
    expect(twice).toContain("fill:#222222!important");
    expect(themeSvgForCanvas("plain text", "theme")).toBe("plain text");
    expect(themeSvgForCanvas("", "theme")).toBe("");
  });
});
