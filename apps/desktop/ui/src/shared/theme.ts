/**
 * GUI のカラーテーマ。creo-ui の 4 系統（tokens.css の `[data-theme="<id>-dark|light"]`）から選ぶ。
 *
 * 既定は OldSchool（dev 2026-10-04「Mint がきつい」）。GFP の画面は暗い背景を前提に作っているので、
 * まずは各系統の dark 版を使う。初期値は build.mjs の `<html data-theme>` と揃える（起動直後のちらつきを防ぐ）。
 */
export type ThemeId = "oldschool" | "mint" | "sora" | "contrast";

export const THEMES: ReadonlyArray<{ id: ThemeId; label: string; hint: string }> = [
  // hint は tokens.css の dark 版の実際の色（背景の色相・ブランド色）から書く。
  { id: "oldschool", label: "OldSchool", hint: "暖かみのある暗い背景に、落ち着いた緑とオレンジ" },
  { id: "mint", label: "Mint", hint: "紺の背景に、ミントグリーンと紫" },
  { id: "sora", label: "Sora", hint: "深い青の背景に、空色とオレンジ" },
  { id: "contrast", label: "Contrast", hint: "紫がかった背景に、すみれ色とマゼンタ" },
];

export const DEFAULT_THEME: ThemeId = "oldschool";

/** `<html data-theme>` に入れる値。知らない値は既定に倒す。 */
export function themeAttribute(id: string | null | undefined): string {
  const theme = THEMES.some((t) => t.id === id) ? (id as ThemeId) : DEFAULT_THEME;
  return `${theme}-dark`;
}

/** 画面全体へ反映する。 */
export function applyTheme(id: string | null | undefined): void {
  document.documentElement.dataset.theme = themeAttribute(id);
}
