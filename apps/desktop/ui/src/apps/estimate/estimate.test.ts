import { describe, expect, test } from "bun:test";
import type { SheetEntry, Snapshot } from "../../workspace/sources";
import {
  confidenceLabel,
  drawingDocHint,
  drawingDocsOf,
  formatQty,
  formatYen,
  pageKey,
  withPageCapped,
  type DocumentView,
  type ItemView,
  type PageEvent,
  type SessionView,
} from "./estimate";

const item = (over: Partial<ItemView> = {}): ItemView => ({
  id: "i1",
  category: "直接仮設工事",
  name: "水盛遣り方",
  spec: "",
  quantity: 1391.69,
  unit: "㎡",
  unit_price: 170,
  base_price: null,
  note: "A-01 配置図より",
  confidence: "confirmed",
  source: "unit_price_db",
  amount: 236587,
  sources: [],
  ...over,
});
const doc = (over: Partial<DocumentView> = {}): DocumentView => ({
  id: "d1",
  filename: "A-01 配置図.pdf",
  is_primary: true,
  sha256: "a".repeat(64),
  source_path: "01_意匠図/A-01 配置図.pdf",
  ...over,
});
const session = (over: Partial<SessionView> = {}): SessionView => ({
  id: "s1",
  project_name: "架空製作所第1工場",
  revision: 3,
  updated_at: "2026-09-04T01:00:00Z",
  snapshot_id: "snap",
  documents: [doc()],
  items: [
    item(),
    item({
      id: "i2",
      name: "型板墨出し",
      unit_price: 230,
      amount: 320089,
      confidence: "assumed",
    }),
  ],
  flags: [],
  ...over,
});
const sheets: SheetEntry[] = [
  {
    file: "01_意匠図/A-01 配置図.pdf",
    page: 1,
    drawing_no: "A-01",
    name: "配置図",
    discipline: "意匠",
  },
  {
    file: "20260715/S-201 基礎伏図.pdf",
    page: 1,
    drawing_no: "S-201",
    name: "基礎伏図",
    discipline: "構造",
  },
  {
    file: "20260715/S-201 基礎伏図.pdf",
    page: 2,
    drawing_no: null,
    name: null,
    discipline: "構造",
    needs_vision: true,
  },
  {
    file: "03_設備/P-5 給排水.pdf",
    page: 1,
    drawing_no: "P-5",
    name: "給排水設備図",
    discipline: "機械設備",
  },
];
const snapshot = (over: Partial<Snapshot> = {}): Snapshot => ({
  id: "snap",
  taken_at: "2026-07-15T10:00:00Z",
  confidence: "confirmed",
  files: [
    {
      path: "01_意匠図/A-01 配置図.pdf",
      kind: "pdf",
      size: 1,
      mtime_ms: 0,
      sha256: "a".repeat(64),
      status: "indexed",
    },
    {
      path: "20260715/S-201 基礎伏図.pdf",
      kind: "pdf",
      size: 1,
      mtime_ms: 0,
      sha256: "b".repeat(64),
      status: "indexed",
    },
    {
      path: "Box/未DL.pdf",
      kind: "pdf",
      size: 0,
      mtime_ms: 0,
      status: "cloud_placeholder",
    },
    {
      path: "参考.xlsx",
      kind: "office",
      size: 1,
      mtime_ms: 0,
      sha256: "x".repeat(64),
      status: "indexed",
    },
  ],
  sheets,
  ...over,
});

describe("drawingDocsOf（図面側の資料 × 台帳）", () => {
  test("主図面が先頭。台帳と同じ sha256 は ok、ページ数は台帳の枚数", () => {
    const s = session({
      documents: [
        doc({
          id: "d2",
          filename: "S-201 基礎伏図.pdf",
          is_primary: false,
          sha256: "b".repeat(64),
          source_path: "20260715/S-201 基礎伏図.pdf",
        }),
        doc(),
      ],
    });
    const docs = drawingDocsOf(s, snapshot());
    expect(docs.map((d) => d.id)).toEqual(["d1", "d2", "ledger:Box/未DL.pdf"]);
    expect(docs[0]).toEqual({
      id: "d1",
      label: "A-01 配置図.pdf",
      file: "01_意匠図/A-01 配置図.pdf",
      pages: 1,
      status: "ok",
      primary: true,
      bundled: true,
    });
    expect(docs[1].pages).toBe(2);
    expect(docs[1].status).toBe("ok");
  });

  test("束ねていない台帳の PDF は後ろに並ぶ（bundled: false）", () => {
    const docs = drawingDocsOf(session(), snapshot());
    expect(docs.map((d) => [d.id, d.bundled])).toEqual([
      ["d1", true],
      ["ledger:20260715/S-201 基礎伏図.pdf", false],
      ["ledger:Box/未DL.pdf", false],
    ]);
    expect(docs[1]).toEqual({
      id: "ledger:20260715/S-201 基礎伏図.pdf",
      label: "S-201 基礎伏図.pdf",
      file: "20260715/S-201 基礎伏図.pdf",
      pages: 2,
      status: "ok",
      primary: false,
      bundled: false,
    });
    expect(docs[2].status).toBe("placeholder");
  });

  test("差替後（sha256 違い）/ 未ダウンロード / 台帳に無い / 案件外を区別する", () => {
    const s = session({
      documents: [
        doc({ id: "rev", sha256: "c".repeat(64) }),
        doc({ id: "ph", source_path: "Box/未DL.pdf", sha256: null }),
        doc({ id: "mis", source_path: "消えた/x.pdf" }),
        doc({ id: "unl", source_path: null, filename: "旧データ.pdf" }),
      ],
    });
    const by = new Map(drawingDocsOf(s, snapshot()).map((d) => [d.id, d]));
    expect(by.get("rev")?.status).toBe("revised");
    expect(by.get("ph")?.status).toBe("placeholder");
    expect(by.get("mis")?.status).toBe("missing");
    expect(by.get("mis")?.pages).toBeNull();
    expect(by.get("unl")?.status).toBe("unlinked");
    expect(by.get("unl")?.file).toBeNull();
    expect(by.get("unl")?.label).toBe("旧データ.pdf");
    expect(drawingDocHint("ok")).toBe("");
    expect(drawingDocHint("revised")).toContain("差し替え後");
  });

  test("台帳が無ければ束ねた資料は missing。セッションが無くても台帳の PDF は並ぶ（PDF 以外は並ばない）", () => {
    expect(drawingDocsOf(session(), null).map((d) => d.status)).toEqual([
      "missing",
    ]);
    const only = drawingDocsOf(null, snapshot());
    expect(only.map((d) => [d.file, d.bundled, d.status])).toEqual([
      ["01_意匠図/A-01 配置図.pdf", false, "ok"],
      ["20260715/S-201 基礎伏図.pdf", false, "ok"],
      ["Box/未DL.pdf", false, "placeholder"],
    ]);
    expect(drawingDocsOf(null, null)).toEqual([]);
  });
});

describe("withPageCapped（GUI のページキャッシュ上限）", () => {
  const ev = (k: string): PageEvent => ({
    project_id: "p",
    file: k.split("#")[0],
    page: Number(k.split("#")[1]),
    pages: null,
    dpi: 150,
    png: "data:x",
    error: null,
  });
  test("上限を超えたら古く入れたものから捨てる。描画中（null）は数えず捨てない。更新は最近扱い", () => {
    expect(pageKey("a.pdf", 1)).toBe("a.pdf#1");
    let m = new Map<string, PageEvent | null>();
    m = withPageCapped(m, "a#1", ev("a#1"), 2);
    m = withPageCapped(m, "a#2", null, 2);
    m = withPageCapped(m, "a#3", ev("a#3"), 2);
    expect([...m.keys()]).toEqual(["a#1", "a#2", "a#3"]);
    m = withPageCapped(m, "a#1", ev("a#1"), 2);
    m = withPageCapped(m, "a#4", ev("a#4"), 2);
    expect([...m.keys()]).toEqual(["a#2", "a#1", "a#4"]);
    m = withPageCapped(m, "a#2", ev("a#2"), 2);
    expect([...m.keys()]).toEqual(["a#4", "a#2"]);
  });
});

describe("表示の語彙", () => {
  test("金額は 3 桁区切り、数量は小数 2 桁まで、確度ラベル", () => {
    expect(formatYen(236587)).toBe("236,587");
    expect(formatYen(0)).toBe("0");
    expect(formatYen(-1234)).toBe("-1,234");
    expect(formatYen(6000000)).toBe("6,000,000");
    expect(formatQty(1391.69)).toBe("1,391.69");
    expect(formatQty(300)).toBe("300");
    expect(formatQty(2.5)).toBe("2.5");
    expect(formatQty(0.125)).toBe("0.13");
    expect(confidenceLabel("confirmed")).toBe("確定");
    expect(confidenceLabel("placeholder")).toBe("仮置き");
    expect(confidenceLabel("assumed")).toBe("推定");
  });
});
