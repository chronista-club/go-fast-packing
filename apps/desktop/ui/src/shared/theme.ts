export type ThemeId = "oldschool" | "mint" | "sora" | "contrast";

export const THEMES: ReadonlyArray<{ id: ThemeId; label: string; hint: string }> = [
  { id: "oldschool", label: "OldSchool", hint: "暖かみのある暗い背景に、落ち着いた緑とオレンジ" },
  { id: "mint", label: "Mint", hint: "紺の背景に、ミントグリーンと紫" },
  { id: "sora", label: "Sora", hint: "深い青の背景に、空色とオレンジ" },
  { id: "contrast", label: "Contrast", hint: "紫がかった背景に、すみれ色とマゼンタ" },
];

export const DEFAULT_THEME: ThemeId = "oldschool";

export function themeAttribute(id: string | null | undefined): string {
  const theme = THEMES.some((t) => t.id === id) ? (id as ThemeId) : DEFAULT_THEME;
  return `${theme}-dark`;
}

export function applyTheme(id: string | null | undefined): void {
  document.documentElement.dataset.theme = themeAttribute(id);
}
