import { expect, test } from "bun:test";
import { confirmationId } from "./confirmations";

test("正本と履歴へ保存する確認事項IDは時刻を含むUUID v7", () => {
  const before=Date.now(), id=confirmationId(), after=Date.now();
  expect(id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  const timestamp=Number.parseInt(id.replaceAll("-","").slice(0,12),16);
  expect(timestamp).toBeGreaterThanOrEqual(before);
  expect(timestamp).toBeLessThanOrEqual(after);
  expect(confirmationId()).not.toBe(id);
});
