import { expect, test } from "bun:test";
import { estimateMessage } from "./workspace";
// 過去版の相談元は、別案・別版へ移動しても書き換えない。
test("過去版からの下書きは別案で送っても案件・積算案・版が変わらない", () => {
  const draft = estimateMessage("包含範囲を確認", "project-a", "session-a", "pricing", 244);
  expect(draft.startsWith("[積算v2の閲覧対象]\n")).toBe(true);
  expect(draft).toContain("過去版 244");
  expect(draft).toContain("読取専用");
  expect(estimateMessage(draft,"project-b","session-b","documents",null)).toBe(draft);
  expect(estimateMessage(draft,"project-b","session-b","documents",1)).toBe(draft);
  expect(estimateMessage(draft,"project-a","session-a","pricing",244)).toBe(draft);
});
