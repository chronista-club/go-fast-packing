import { describe, expect, test } from "bun:test";
import {
  acceptDisclaimer,
  DISCLAIMER_STORAGE_KEY,
  isDisclaimerAccepted,
  type StorageLike,
} from "./disclaimer";

function memoryStorage(): StorageLike {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
  };
}

describe("実務利用に関する免責確認の状態保持", () => {
  test("初期状態は未確認であり、確認操作で保存・復元される", () => {
    const store = memoryStorage();
    expect(isDisclaimerAccepted(store)).toBe(false);
    acceptDisclaimer(store);
    expect(store.getItem(DISCLAIMER_STORAGE_KEY)).toBe("1");
    expect(isDisclaimerAccepted(store)).toBe(true);
  });

  test("ストレージ非対応環境でも例外を投げない", () => {
    expect(isDisclaimerAccepted(null)).toBe(false);
    expect(() => acceptDisclaimer(null)).not.toThrow();
  });
});
