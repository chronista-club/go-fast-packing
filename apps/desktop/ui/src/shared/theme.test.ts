/** テーマ（creo-ui の 4 系統）の選択と data-theme への変換。既定は OldSchool（dev 2026-10-04「Mint がきつい」）。 */
import { describe, expect, test } from "bun:test";
import { DEFAULT_THEME, THEMES, themeAttribute } from "./theme";

describe("テーマ", () => {
  test("creo-ui の 4 系統を選べ、既定は OldSchool", () => {
    expect(THEMES.map((t) => t.id)).toEqual(["oldschool", "mint", "sora", "contrast"]);
    expect(DEFAULT_THEME).toBe("oldschool");
  });

  test("GFP の画面は暗い背景が前提なので dark 版を使う", () => {
    expect(themeAttribute("oldschool")).toBe("oldschool-dark");
    expect(themeAttribute("contrast")).toBe("contrast-dark");
  });

  test("知らない値は既定に倒す（壊れた設定で画面を崩さない）", () => {
    expect(themeAttribute("neon")).toBe("oldschool-dark");
    expect(themeAttribute(null)).toBe("oldschool-dark");
  });
});
