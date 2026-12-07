/**
 * 資料台帳の純関数（R2、docs/PROJECT-SOURCES.md §2.2）。
 *
 * 見出しは業務語彙「◯月◯日受領図」。推定なら「（推定）」を添え、受領日が無くても壊れない
 * （入力を必須にしない）。
 */
import { describe, expect, test } from "bun:test";
import {
  confidenceLabel,
  confirmPatch,
  diffSummary,
  duplicateRows,
  fileStatusLabel,
  mergeSourcesEvent,
  otherFiles,
  receivedLabel,
  removedRows,
  sheetRows,
  snapshotFormOf,
  snapshotPatchFrom,
  type SheetRef,
  type Snapshot,
  type SnapshotDiff,
  type SourceFile,
} from "./sources";

const file = (path: string, status: SourceFile["status"], kind: SourceFile["kind"] = "pdf"): SourceFile => ({
  path,
  kind,
  size: 1,
  mtime_ms: 0,
  status,
});

const snap = (over: Partial<Snapshot> = {}): Snapshot => ({
  id: "01",
  taken_at: "2026-09-02T00:00:00Z",
  confidence: "assumed",
  files: [],
  sheets: [],
  ...over,
});

describe("receivedLabel（◯月◯日受領図）", () => {
  test("received_at から月日を出し、推定なら（推定）を添える", () => {
    expect(receivedLabel(snap({ received_at: "2026-05-08" }))).toBe("5月8日受領図（推定）");
  });
  test("人が確定すると（推定）が消える", () => {
    expect(receivedLabel(snap({ received_at: "2026-11-30", confidence: "confirmed" }))).toBe(
      "11月30日受領図",
    );
  });
  test("label があればそれを優先する", () => {
    expect(receivedLabel(snap({ received_at: "2026-05-08", label: "機械設備図面（最新）" }))).toBe(
      "機械設備図面（最新）",
    );
  });
  test("受領日が無くても壊れない（入力を必須にしない）", () => {
    expect(receivedLabel(snap())).toBe("受領図（受領日 未設定）");
    expect(receivedLabel(null)).toBe("受領図");
  });
});

describe("sheetRows（図面の行）", () => {
  test("ファイル → ページ順に並び、null は — になる", () => {
    const rows = sheetRows(
      snap({
        sheets: [
          { file: "02_構造図/S.pdf", page: 2, drawing_no: "S-02", name: "基礎伏図", discipline: "構造" },
          { file: "01_意匠図/A.pdf", page: 1, drawing_no: null, name: null, discipline: null, needs_vision: true },
          { file: "02_構造図/S.pdf", page: 1, drawing_no: "S-01", name: "構造図", discipline: "構造" },
        ],
      }),
    );
    expect(rows.map((r) => r.key)).toEqual(["01_意匠図/A.pdf#1", "02_構造図/S.pdf#1", "02_構造図/S.pdf#2"]);
    expect(rows[0]).toMatchObject({ drawingNo: "—", name: "—", discipline: "—", needsVision: true, fileName: "A.pdf" });
    expect(rows[1].needsVision).toBe(false);
  });
});

describe("otherFiles / fileStatusLabel", () => {
  test("目次化された PDF は除き、それ以外（書類・未ダウンロード・読めない）が残る", () => {
    const s = snap({
      files: [
        file("A.pdf", "indexed"),
        file("内訳書.xlsx", "listed", "office"),
        file("B.pdf", "cloud_placeholder"),
        file("C.pdf", "index_failed"),
      ],
    });
    expect(otherFiles(s).map((f) => f.path)).toEqual(["内訳書.xlsx", "B.pdf", "C.pdf"]);
    expect(fileStatusLabel(file("B.pdf", "cloud_placeholder"))).toBe("未ダウンロード");
    expect(fileStatusLabel(file("x.xlsx", "listed", "office"))).toBe("");
  });
});

describe("snapshotPatchFrom（受領セットの確定、R3）", () => {
  const base = snap({ received_at: "2026-05-08", issuer: "○○設計事務所" });
  test("変わったキーだけ載せ、前後の空白は落とす", () => {
    const form = { ...snapshotFormOf(base), label: "  7月15日受領図 " };
    expect(snapshotPatchFrom(base, form)).toEqual({ label: "7月15日受領図" });
  });
  test("何も変わらなければ null（送らない）", () => {
    expect(snapshotPatchFrom(base, snapshotFormOf(base))).toBeNull();
    expect(snapshotPatchFrom(base, { ...snapshotFormOf(base), issuer: " ○○設計事務所 " })).toBeNull();
  });
  test("消したものは \"\" で送る（無いキーと区別する）", () => {
    const form = { ...snapshotFormOf(base), received_at: "" };
    expect(snapshotPatchFrom(base, form)).toEqual({ received_at: "" });
  });
  test("フォームの初期値は undefined を \"\" に潰す", () => {
    expect(snapshotFormOf(snap())).toEqual({ received_at: "", issuer: "", label: "" });
    expect(snapshotFormOf(null)).toEqual({ received_at: "", issuer: "", label: "" });
  });
  test("確定ボタン: 何も変えなくても『推定で合っている』を確定できる（confirmed なら押すものが無い）", () => {
    expect(confirmPatch(base, snapshotFormOf(base))).toEqual({ confidence: "confirmed" });
    const done = snap({ ...base, confidence: "confirmed" });
    expect(confirmPatch(done, snapshotFormOf(done))).toBeNull();
    // 変更があれば変わったキー + confirmed
    expect(confirmPatch(done, { ...snapshotFormOf(done), issuer: "△△建設" })).toEqual({
      issuer: "△△建設",
      confidence: "confirmed",
    });
  });
  test("確度のラベル", () => {
    expect(confidenceLabel("assumed")).toBe("推定");
    expect(confidenceLabel("confirmed")).toBe("確定");
    expect(confidenceLabel("placeholder")).toBe("仮置き");
  });
});

describe("mergeSourcesEvent（失敗イベントで台帳表示を消さない）", () => {
  const shown = { project_id: "p", snapshot: snap({ received_at: "2026-07-15" }), scanning: false };
  test("snapshot 無し + error は前回の台帳を保ち、error を載せる", () => {
    const merged = mergeSourcesEvent(shown, { project_id: "p", snapshot: null, scanning: false, error: "保存できません" });
    expect(merged.snapshot).toBe(shown.snapshot);
    expect(merged.error).toBe("保存できません");
  });
  test("snapshot 付き / error: null の null（未紐付け）はそのまま置き換える（Rust は error を常に載せる）", () => {
    const next = { project_id: "p", snapshot: snap({ id: "02" }), scanning: true, error: null };
    expect(mergeSourcesEvent(shown, next)).toBe(next);
    const unlinked = { project_id: "p", snapshot: null, scanning: false, error: null };
    expect(mergeSourcesEvent(shown, unlinked)).toBe(unlinked);
  });
  test("前回も失敗していたら error は置き換わり、台帳は保たれる", () => {
    const failed = { ...shown, error: "古い失敗" };
    const merged = mergeSourcesEvent(failed, { project_id: "p", snapshot: null, scanning: false, error: "新しい失敗" });
    expect(merged.snapshot).toBe(shown.snapshot);
    expect(merged.error).toBe("新しい失敗");
  });
  test("前回が無ければそのまま", () => {
    const next = { project_id: "p", snapshot: null, scanning: false, error: "x" };
    expect(mergeSourcesEvent(undefined, next)).toBe(next);
  });
});

// ---------------------------------------------------------------------------
// R4: スナップショット差分と図番重複（docs/PROJECT-SOURCES.md §2.6）
// ---------------------------------------------------------------------------

const ref = (file: string, page: number, no: string | null = null): SheetRef => ({
  file,
  page,
  drawing_no: no,
  name: no ? `${no} 図` : null,
});

const diff = (over: Partial<SnapshotDiff> = {}): SnapshotDiff => ({
  prev: { id: "00", received_at: "2026-06-30", label: null, confidence: "assumed" },
  new_sheets: [],
  revised_sheets: [],
  removed_sheets: [],
  duplicates: [],
  other_files: { added: [], changed: [], removed: [] },
  ...over,
});

const dupA06 = { drawing_no: "A-06", sheets: [ref("01_意匠図/意匠図.pdf", 7, "A-06"), ref("01_意匠図/意匠図.pdf", 8, "A-06")] };

describe("diffSummary（前回の受領図から: 新しい図面 n 枚 / 図番重複 m 組）", () => {
  test("非ゼロの項目だけを / で並べる。前回の見出しは受領図の語彙", () => {
    expect(
      diffSummary(diff({ new_sheets: [ref("a.pdf", 1, "A-01"), ref("a.pdf", 2, "A-02")], duplicates: [dupA06] })),
    ).toBe("6月30日受領図（推定）から: 新しい図面 2 枚 / 図番重複 1 組");
    expect(
      diffSummary(
        diff({
          prev: { id: "00", received_at: "2026-06-30", label: "初回受領図", confidence: "confirmed" },
          revised_sheets: [ref("s.pdf", 1, "S-201")],
          removed_sheets: [ref("x.pdf", 1, "X-1")],
          other_files: { added: ["内訳書.xlsx"], changed: ["特記.docx"], removed: ["写真.jpg"] },
        }),
      ),
    ).toBe("初回受領図から: 差し替え 1 枚 / 消えた図面 1 枚 / その他の資料 +1, 変更 1, −1");
  });
  test("前回はあるが増減なし / 初回で重複なし / diff 無し → 出さない（null）", () => {
    expect(diffSummary(diff())).toBeNull();
    expect(diffSummary(diff({ prev: null }))).toBeNull();
    expect(diffSummary(null)).toBeNull();
    expect(diffSummary(undefined)).toBeNull();
  });
  test("初回（prev 無し）でも図番重複は出す", () => {
    expect(diffSummary(diff({ prev: null, duplicates: [dupA06] }))).toBe("図番重複 1 組");
  });
});

describe("sheetRows × diff（行のバッジ）", () => {
  const s = snap({
    sheets: [
      { file: "a.pdf", page: 1, drawing_no: "A-06", name: "配置図", discipline: "意匠" },
      { file: "b.pdf", page: 1, drawing_no: "A-06", name: "配置図", discipline: "意匠" },
      { file: "s.pdf", page: 1, drawing_no: "S-201", name: "基礎伏図", discipline: "構造" },
    ],
  });
  test("新 / 差替 は change、重複は duplicate。diff 無しでも壊れない", () => {
    const rows = sheetRows(
      s,
      diff({
        new_sheets: [ref("b.pdf", 1, "A-06")],
        revised_sheets: [ref("s.pdf", 1, "S-201")],
        duplicates: [{ drawing_no: "A-06", sheets: [ref("a.pdf", 1, "A-06"), ref("b.pdf", 1, "A-06")] }],
      }),
    );
    expect(rows.map((r) => [r.key, r.change, r.duplicate])).toEqual([
      ["a.pdf#1", undefined, true],
      ["b.pdf#1", "new", true],
      ["s.pdf#1", "revised", false],
    ]);
    expect(sheetRows(s).every((r) => r.change === undefined && r.duplicate === false)).toBe(true);
    expect(sheetRows(s, null).every((r) => r.change === undefined && r.duplicate === false)).toBe(true);
  });
});

describe("duplicateRows / removedRows", () => {
  test("図番重複: 図番と所在（ファイル名 頁）", () => {
    expect(duplicateRows(diff({ duplicates: [dupA06] }))).toEqual([
      { drawingNo: "A-06", where: "意匠図.pdf 7頁 / 意匠図.pdf 8頁" },
    ]);
    expect(duplicateRows(null)).toEqual([]);
  });
  test("消えた図面: 図番・図面名・ファイル名（null は —）", () => {
    expect(removedRows(diff({ removed_sheets: [ref("旧/S-201.pdf", 1, "S-201"), ref("旧/x.pdf", 3)] }))).toEqual([
      { key: "旧/S-201.pdf#1", drawingNo: "S-201", name: "S-201 図", fileName: "S-201.pdf", file: "旧/S-201.pdf", page: 1 },
      { key: "旧/x.pdf#3", drawingNo: "—", name: "—", fileName: "x.pdf", file: "旧/x.pdf", page: 3 },
    ]);
    expect(removedRows(undefined)).toEqual([]);
  });
});

describe("mergeSourcesEvent × diff（R4）", () => {
  test("失敗イベント（snapshot 無し + error）は表示中の diff も保つ（見出し / バッジだけ消えない）", () => {
    const shown = {
      project_id: "p",
      snapshot: snap({ id: "01" }),
      diff: diff({ new_sheets: [ref("b.pdf", 1, "B-01")] }),
      scanning: false,
    };
    const failed = { project_id: "p", snapshot: null, diff: null, scanning: false, error: "案件フォルダが見つかりません" };
    const merged = mergeSourcesEvent(shown, failed);
    expect(merged.snapshot).toBe(shown.snapshot);
    expect(merged.diff).toBe(shown.diff);
    expect(merged.error).toBe("案件フォルダが見つかりません");
    // 通常イベントはそのまま置き換える（diff が null でも prev を引きずらない）
    const next = { project_id: "p", snapshot: snap({ id: "02" }), diff: null, scanning: false };
    expect(mergeSourcesEvent(shown, next).diff).toBeNull();
  });
});
