/**
 * 積算 Screen（S3、docs/PANE-MECHANISM.md §7）— 純関数。
 *
 * native は明細の全量（`gfp:estimate`）と図面ページ（`gfp:page`）を配るだけで、束ね・発光・出典の照合はここ。
 */
import { describe, expect, test } from "bun:test";
import type { SheetEntry, Snapshot } from "../../workspace/sources";
import {
  drawingDocsOf,
  drawingNoTokens,
  mergeEstimateEvent,
  formatQty,
  formatYen,
  glowIdsOf,
  normalizeDrawingNo,
  pageTargetOf,
  pendingCount,
  declaredButUnresolved,
  pickDrawingFile,
  refsOf,
  structuredRefsOf,
  targetOf,
  sectionsOf,
  sheetRefsOf,
  totalOf,
  withPageCapped,
  type PageEvent,
  type DocumentView,
  type ItemView,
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
      size: 1,
      mtime_ms: 0,
      status: "cloud_placeholder",
    },
  ],
  sheets,
  ...over,
});

describe("sectionsOf / totalOf / pendingCount", () => {
  test("工事種別で束ね、出現順を保ち、小計と合計は amount の整数和", () => {
    const items = [
      item({ id: "a", category: "直接仮設工事", amount: 100 }),
      item({ id: "b", category: "土工事", amount: 250 }),
      item({ id: "c", category: "直接仮設工事", amount: 50 }),
    ];
    const s = sectionsOf(items);
    expect(s.map((x) => x.category)).toEqual(["直接仮設工事", "土工事"]);
    expect(s[0].items.map((i) => i.id)).toEqual(["a", "c"]);
    expect(s.map((x) => x.subtotal)).toEqual([150, 250]);
    expect(totalOf(s)).toBe(400);
    expect(sectionsOf([])).toEqual([]);
    expect(totalOf([])).toBe(0);
  });

  test("要確定 = confirmed でない行（未知の確度も要確定側）", () => {
    expect(
      pendingCount([
        item({ confidence: "confirmed" }),
        item({ confidence: "assumed" }),
        item({ confidence: "placeholder" }),
        item({ confidence: "" }),
      ]),
    ).toBe(3);
  });
});

describe("glowIdsOf（SessionChanged の発光）", () => {
  test("同じセッションの更新で、追加された行と変わった行だけ光る", () => {
    const prev = session();
    const next = session({
      revision: 4,
      items: [
        item(), // 不変
        item({
          id: "i2",
          name: "型板墨出し",
          unit_price: 240,
          amount: 334006,
          confidence: "assumed",
        }), // 単価が変わった
        item({ id: "i3", name: "追加行" }), // 追加
      ],
    });
    expect([...glowIdsOf(prev, next)].sort()).toEqual(["i2", "i3"]);
  });

  test("確度・根拠・基本料の変化も光る（金額だけの違いは見ない = 他から導かれる）", () => {
    const base = session({ items: [item()] });
    const conf = session({ items: [item({ confidence: "assumed" })] });
    const note = session({ items: [item({ note: "S-201 より" })] });
    const bp = session({ items: [item({ base_price: 1000 })] });
    const amt = session({ items: [item({ amount: 1 })] });
    expect(glowIdsOf(base, conf).has("i1")).toBe(true);
    expect(glowIdsOf(base, note).has("i1")).toBe(true);
    expect(glowIdsOf(base, bp).has("i1")).toBe(true);
    expect(glowIdsOf(base, amt).size).toBe(0);
    // 出典（v3）だけ付け直した行も光る（region の中身の違いも見る）
    const ref = { document_id: "d1", page: 10, drawing_no: "A-07", region: { x0: 0.1, y0: 0.2, x1: 0.5, y1: 0.6 }, note: null };
    const src = session({ items: [item({ sources: [ref] })] });
    const src2 = session({ items: [item({ sources: [{ ...ref, region: { ...ref.region, x1: 0.55 } }] })] });
    const same = session({ items: [item({ sources: [{ ...ref }] })] });
    expect(glowIdsOf(base, src).has("i1")).toBe(true);
    expect(glowIdsOf(src, src2).has("i1")).toBe(true);
    expect(glowIdsOf(src, same).size).toBe(0);
  });

  test("初回表示・セッション無し・別セッションへの切替は光らない", () => {
    expect(glowIdsOf(null, session()).size).toBe(0);
    expect(glowIdsOf(session(), null).size).toBe(0);
    expect(glowIdsOf(session({ id: "old" }), session({ id: "new" })).size).toBe(
      0,
    );
    expect(glowIdsOf(session(), session()).size).toBe(0);
  });
});

describe("normalizeDrawingNo / drawingNoTokens", () => {
  test("A-01 / A01 / Ａ－０１ / a-1 / A - 01 は同じ図番", () => {
    for (const s of [
      "A-01",
      "A01",
      "Ａ－０１",
      "a-1",
      "A - 01",
      "A－1",
      "Aー01",
    ]) {
      expect(normalizeDrawingNo(s)).toBe("A1");
    }
    expect(normalizeDrawingNo("S-201")).toBe("S201");
    expect(normalizeDrawingNo("AS-12")).toBe("AS12");
  });

  test("図番として読めないものは空（照合に使わない）", () => {
    for (const s of ["", "配置図", "2026", "A-", "-01", "ABCD-1", "A-12345"]) {
      expect(normalizeDrawingNo(s)).toBe("");
    }
  });

  test("文中の図番トークンを出現順に拾う。ページ参照（p5 / P.3）は拾わない", () => {
    expect(
      drawingNoTokens("特記仕様書 A-01 面積表、S-201 基礎伏図より"),
    ).toEqual(["A-01", "S-201"]);
    expect(drawingNoTokens("Ｍ－００３ 面積表より")).toEqual(["Ｍ－００３"]);
    expect(drawingNoTokens("p5 内訳書 表より")).toEqual([]);
    expect(drawingNoTokens("仕上表 P.3")).toEqual([]);
    expect(drawingNoTokens("A01 の寸法")).toEqual(["A01"]);
    expect(drawingNoTokens("2026年関東圏の相場 8,000〜9,000円/㎡")).toEqual([]);
    expect(drawingNoTokens("")).toEqual([]);
  });
});

describe("sheetRefsOf / pageTargetOf（明細 → 図面）", () => {
  test("note の図番を台帳の図面に結ぶ。note → spec → name の順、重複なし", () => {
    const refs = sheetRefsOf(
      { note: "S-201 基礎伏図より（A-01 も参照）", spec: "A-01", name: "基礎" },
      sheets,
    );
    expect(refs).toEqual([
      { file: "20260715/S-201 基礎伏図.pdf", page: 1, drawingNo: "S-201" },
      { file: "01_意匠図/A-01 配置図.pdf", page: 1, drawingNo: "A-01" },
    ]);
    expect(
      pageTargetOf({ note: "S-201 より", spec: "", name: "" }, sheets),
    ).toEqual({
      file: "20260715/S-201 基礎伏図.pdf",
      page: 1,
      drawingNo: "S-201",
    });
  });

  test("表記ゆれ（全角 / 先頭 0 / 区切り無し）でも結ぶ。台帳に無い図番・図番の無い行は結ばない", () => {
    expect(
      pageTargetOf({ note: "Ａ－１ より", spec: "", name: "" }, sheets)
        ?.drawingNo,
    ).toBe("A-01");
    expect(
      pageTargetOf({ note: "A01 より", spec: "", name: "" }, sheets)?.drawingNo,
    ).toBe("A-01");
    expect(
      pageTargetOf({ note: "E-1 より", spec: "", name: "" }, sheets),
    ).toBeNull();
    expect(
      pageTargetOf({ note: "2026年関東圏の相場", spec: "", name: "" }, sheets),
    ).toBeNull();
    expect(pageTargetOf({ note: "A-01", spec: "", name: "" }, [])).toBeNull();
  });

  test("同じ図番が複数ページ（重複綴じ）なら全部返す（ファイル → ページ順）", () => {
    const dup: SheetEntry[] = [
      {
        file: "b.pdf",
        page: 3,
        drawing_no: "A-01",
        name: "配置図",
        discipline: "意匠",
      },
      {
        file: "a.pdf",
        page: 2,
        drawing_no: "A-01",
        name: "配置図",
        discipline: "意匠",
      },
    ];
    expect(
      sheetRefsOf({ note: "A-01", spec: "", name: "" }, dup).map(
        (r) => `${r.file}#${r.page}`,
      ),
    ).toEqual(["a.pdf#2", "b.pdf#3"]);
  });
});

describe("structuredRefsOf / refsOf / targetOf（構造化された出典、v3）", () => {
  const docs = [
    doc(), // d1 → 01_意匠図/A-01 配置図.pdf
    doc({ id: "d2", filename: "S-201 基礎伏図.pdf", is_primary: false, sha256: "b".repeat(64), source_path: "20260715/S-201 基礎伏図.pdf" }),
    doc({ id: "unl", filename: "旧データ.pdf", source_path: null }),
  ];
  const region = { x0: 0.6, y0: 0.65, x1: 1, y1: 1 };

  test("document_id → source_path で図面が決まり、領域と note を運ぶ。図番は出典 → 台帳 → 資料名 pN", () => {
    const refs = structuredRefsOf(
      {
        sources: [
          { document_id: "d1", page: 1, drawing_no: "A-01", region, note: "面積表" },
          { document_id: "d2", page: 1, drawing_no: null, region: null, note: null }, // 台帳から S-201
          { document_id: "d2", page: 2, drawing_no: null, region: null, note: null }, // 台帳の図番も null
        ],
      },
      docs,
      sheets,
    );
    expect(refs).toEqual([
      { file: "01_意匠図/A-01 配置図.pdf", page: 1, drawingNo: "A-01", structured: true, region, note: "面積表" },
      { file: "20260715/S-201 基礎伏図.pdf", page: 1, drawingNo: "S-201", structured: true, region: null, note: null },
      { file: "20260715/S-201 基礎伏図.pdf", page: 2, drawingNo: "S-201 基礎伏図 p2", structured: true, region: null, note: null },
    ]);
  });

  test("案件外の資料 / 無い資料 / page 0 は落とす。同じ file#page でも領域が違えば別、丸ごと同じなら 1 つ", () => {
    const refs = structuredRefsOf(
      {
        sources: [
          { document_id: "unl", page: 1, drawing_no: "X-1", region: null, note: null },
          { document_id: "nope", page: 1, drawing_no: null, region: null, note: null },
          { document_id: "d1", page: 0, drawing_no: null, region: null, note: null },
          { document_id: "d1", page: 1, drawing_no: "A-01", region: null, note: null },
          { document_id: "d1", page: 1, drawing_no: "A-01", region, note: "求積表" },
          { document_id: "d1", page: 1, drawing_no: "A-01", region, note: "丸ごと同じ" },
        ],
      },
      docs,
      sheets,
    );
    expect(refs.map((r) => [`${r.file}#${r.page}`, r.region])).toEqual([
      ["01_意匠図/A-01 配置図.pdf#1", null],
      ["01_意匠図/A-01 配置図.pdf#1", region],
    ]);
    expect(structuredRefsOf({ sources: [] }, docs, sheets)).toEqual([]);
  });

  test("構造化があればそれだけ、無ければ note の heuristics に倒す", () => {
    const withSources = item({ note: "S-201 より", sources: [{ document_id: "d1", page: 1, drawing_no: "A-01", region, note: null }] });
    expect(refsOf(withSources, docs, sheets).map((r) => r.drawingNo)).toEqual(["A-01"]);
    expect(targetOf(withSources, docs, sheets)?.region).toEqual(region);
    const noSources = item({ note: "S-201 より", sources: [] });
    expect(refsOf(noSources, docs, sheets).map((r) => r.drawingNo)).toEqual(["S-201"]);
    expect(targetOf(noSources, docs, sheets)?.structured).toBeUndefined();
    expect(targetOf(item({ note: "相場感のみ", sources: [] }), docs, sheets)).toBeNull();
    // 宣言はあるが案件外の資料で解けない → heuristics に倒さない（note の図番から別の図面を出さない）
    const unresolved = item({ note: "S-201 より", sources: [{ document_id: "unl", page: 1, drawing_no: "X-1", region: null, note: null }] });
    expect(refsOf(unresolved, docs, sheets)).toEqual([]);
    expect(targetOf(unresolved, docs, sheets)).toBeNull();
    expect(declaredButUnresolved(unresolved, docs, sheets)).toBe(true);
    expect(declaredButUnresolved(noSources, docs, sheets)).toBe(false);
    expect(declaredButUnresolved(withSources, docs, sheets)).toBe(false);
  });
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

  test("束ねていない台帳の PDF は後ろに並ぶ（bundled: false、出典ジャンプの飛び先になる）", () => {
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
    // 出典が束ねていない図面でも、図面側の一覧にあるので飛べる
    const target = pageTargetOf({ note: "S-201 より", spec: "", name: "" }, sheets);
    expect(docs.some((d) => d.file === target?.file)).toBe(true);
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

describe("pickDrawingFile（図面側の選び直し）", () => {
  test("今の選択が一覧にあれば保つ。無ければ先頭の描ける資料（主図面）、描ける資料が無ければ null", () => {
    const docs = drawingDocsOf(session(), snapshot());
    expect(pickDrawingFile(docs, "20260715/S-201 基礎伏図.pdf")).toBe("20260715/S-201 基礎伏図.pdf");
    expect(pickDrawingFile(docs, null)).toBe("01_意匠図/A-01 配置図.pdf");
    expect(pickDrawingFile(docs, "消えた/x.pdf")).toBe("01_意匠図/A-01 配置図.pdf");
    const unlinked = drawingDocsOf(session({ documents: [doc({ source_path: null })] }), null);
    expect(pickDrawingFile(unlinked, null)).toBeNull();
    expect(pickDrawingFile([], "a.pdf")).toBeNull();
  });

  test("資料 0 のセッション（明細だけ）でも台帳の図面が選べる = 出典ジャンプが効く", () => {
    const docs = drawingDocsOf(session({ documents: [] }), snapshot());
    const target = pageTargetOf({ note: "S-201 より", spec: "", name: "" }, sheets);
    expect(target).not.toBeNull();
    expect(pickDrawingFile(docs, target!.file)).toBe(target!.file);
  });
});

describe("mergeEstimateEvent（gfp:estimate の後着ガード）", () => {
  const view = (rev: number, id = "s1") => ({ session: session({ id, revision: rev }) });
  test("同じセッションで revision が戻る更新は捨てる（並行した読み直しの後着）", () => {
    const prev = view(5);
    expect(mergeEstimateEvent(prev, view(4))).toBe(prev);
    expect(mergeEstimateEvent(prev, view(5)).session?.revision).toBe(5);
    expect(mergeEstimateEvent(prev, view(6)).session?.revision).toBe(6);
  });
  test("初回 / 別セッション / セッション無し / 読めない は置き換える", () => {
    expect(mergeEstimateEvent(undefined, view(1)).session?.revision).toBe(1);
    expect(mergeEstimateEvent(view(5), view(1, "s2")).session?.id).toBe("s2");
    expect(mergeEstimateEvent(view(5), { session: null }).session).toBeNull();
    const err = { session: null, store_error: "版が新しい" };
    expect(mergeEstimateEvent(view(5), err)).toBe(err);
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
    let m = new Map<string, PageEvent | null>();
    m = withPageCapped(m, "a#1", ev("a#1"), 2);
    m = withPageCapped(m, "a#2", null, 2); // 描画中
    m = withPageCapped(m, "a#3", ev("a#3"), 2);
    expect([...m.keys()]).toEqual(["a#1", "a#2", "a#3"]);
    m = withPageCapped(m, "a#1", ev("a#1"), 2); // 触った → 末尾へ
    m = withPageCapped(m, "a#4", ev("a#4"), 2);
    expect([...m.keys()]).toEqual(["a#2", "a#1", "a#4"]);
    m = withPageCapped(m, "a#2", ev("a#2"), 2); // 応答で置き換わる → 上限超え → 古い a#1 が消える
    expect([...m.keys()]).toEqual(["a#4", "a#2"]);
  });
});

describe("表示の語彙", () => {
  test("金額は 3 桁区切り、数量は小数 2 桁まで", () => {
    expect(formatYen(236587)).toBe("236,587");
    expect(formatYen(0)).toBe("0");
    expect(formatYen(-1234)).toBe("-1,234");
    expect(formatYen(6000000)).toBe("6,000,000");
    expect(formatQty(1391.69)).toBe("1,391.69");
    expect(formatQty(300)).toBe("300");
    expect(formatQty(2.5)).toBe("2.5");
    expect(formatQty(0.125)).toBe("0.13");
  });
});
