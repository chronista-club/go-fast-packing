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
