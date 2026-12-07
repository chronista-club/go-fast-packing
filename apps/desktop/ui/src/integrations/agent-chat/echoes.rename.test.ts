/**
 * renameIntent — サイドバーの名前編集を確定するかの判定。
 *
 * 削除して同じ案件フォルダを追加し直すと、`<案件>/GFP/project.json` の名前が採用される
 * （移動した案件を開き直すための仕様）。付け間違えた名前を直す手段が無かったので、
 * 一覧から編集できるようにした。空・無変更は送らない（native の rename も空は無視する）。
 */
import { describe, expect, test } from "bun:test";
import { renameIntent } from "./echoes";

describe("renameIntent（名前編集の確定）", () => {
  test("変更があれば前後の空白を落として送る", () => {
    expect(renameIntent("  （仮称）中央町複合施設新築工事 ", "あ")).toBe("（仮称）中央町複合施設新築工事");
  });

  test("空・空白だけは送らない（名前を消せない）", () => {
    expect(renameIntent("", "あ")).toBeNull();
    expect(renameIntent("   ", "あ")).toBeNull();
  });

  test("元と同じなら送らない（無駄な書き込みで project.json の mtime を汚さない）", () => {
    expect(renameIntent("あ", "あ")).toBeNull();
    expect(renameIntent(" あ ", "あ")).toBeNull();
  });
});
