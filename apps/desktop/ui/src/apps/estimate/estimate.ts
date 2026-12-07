/**
 * 積算 Screen（S3、docs/PANE-MECHANISM.md §7）— 純関数。
 *
 * native は現在の積算セッションの全量（`gfp:estimate`）と図面ページの画像（`gfp:page`）を配るだけ。
 * 工事種別で束ねる・小計を取る・変わった行を見つける（発光）・明細の出典の図番を台帳の図面に結ぶ、
 * はここで決める（UI 語彙に近く、bun で安く回帰できる）。金額は native が `amount` で付ける
 * （gfp-estimate `SessionItem::amount()` と同じ規則。ここでは整数の和しか取らない）。
 */
import { type SheetEntry, type Snapshot } from "../../workspace/sources";
import { basename } from "../../shared/path";

// ---------------------------------------------------------------------------
// 事実（Rust `estimate::EstimateView` の serde 表現）
// ---------------------------------------------------------------------------

export type ItemConfidence = "confirmed" | "assumed" | "placeholder";
export type FlagSeverity = "info" | "warn" | "critical";

export interface ItemView {
  quantity_evidence?: {value:number|null;unit:string|null;confidence:string|null;legacy_confidence:string|null}|null;
  id: string;
  /** 工事種別（= section） */
  category: string;
  name: string;
  spec: string;
  quantity: number;
  quantity_decimal?: string | null;
  unit: string;
  /** 単価（円） */
  unit_price: number;
  /** 基本料（円）。null = 無し */
  base_price: number | null;
  /** 根拠メモ（出典の図番はここから拾う） */
  note: string;
  /** confirmed | assumed | placeholder（未知は assumed 扱い） */
  confidence: string;
  quantity_confidence?: string | null;
  price_basis?: { confidence: string; source: string; version: string; region: string; scope: string } | null;
  /** unit_price_db | claude | manual */
  source: string;
  /** 金額（円）。native が付ける */
  amount: number;
  /** 出典（sessions.json v3）。空 = 未記録（note の図番 heuristics に倒す） */
  sources: SourceRefView[];
}

/** 出典の領域（ページ比率 0–1、左上原点 = RenderRegion と同じ）。 */
export interface SourceRegionView {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** 明細の出典（gfp-estimate `SourceRef`）。`document_id` → `documents[].source_path` で図面が決まる。 */
export interface SourceRefView {
  document_id: string;
  /** 1 始まり */
  page: number;
  drawing_no: string | null;
  region: SourceRegionView | null;
  note: string | null;
}

export interface DocumentView {
  id: string;
  filename: string;
  is_primary: boolean;
  /** 積算時の原本の sha256。台帳の現在値と違えば「差替後の図面」 */
  sha256: string | null;
  /** 案件フォルダからの相対パス。null = 案件外 / 旧データ（描けない） */
  source_path: string | null;
}

export interface FlagView {
  check: string;
  /** info | warn | critical */
  severity: string;
  message: string;
  field: string | null;
  suggest_confidence: string | null;
}

export interface SessionView {
  costing?: import("./costing").Costing | null;
  costing_review?: import("./costing").CostReview | null;
  quantity_calculations?: import("./calculation").Calculation[];
  quantity_calculation_reviews?: import("./calculation").CalculationReview[];
  strategy?: import("./strategy").SavedStrategy | null;
  strategy_review?: import("./strategy").StrategyReview | null;
  premises?: import("./premises").Premise[];
  premise_reviews?: import("./premises").PremiseReview[];
  confirmations?: import("./confirmations").Confirmation[];
  id: string;
  project_name: string;
  revision: number;
  updated_at: string;
  snapshot_id: string | null;
  documents: DocumentView[];
  items: ItemView[];
  flags: FlagView[];
}

export interface EstimateView {
  /** 現在のセッション（更新が最新のもの）。null = 無い */
  session: SessionView | null;
  /** sessions.json を読めなかった理由（版が新しい等） */
  store_error?: string;
}

/** `gfp:estimate` の detail。 */
export interface EstimateEvent {
  project_id: string;
  view: EstimateView;
  /** 集め始めた順の番号（native、増えるだけ）。古い配信を捨てるのに使う */
  seq?: number;
}

/** `gfp:page` の detail。`png` は data URL、失敗なら null + `error`。 */
export interface PageEvent {
  /** 描画要求との照合用。古い応答で再要求や案件切替を巻き戻さない。 */
  request_id?: string | null;
  project_id: string;
  file: string;
  page: number;
  /** PDF の総ページ数（pdfinfo）。取れなければ null */
  pages: number | null;
  dpi: number | null;
  png: string | null;
  error: string | null;
  /** ディスクキャッシュ hit だったか（Q6）。観測用 */
  cached?: boolean;
}

/**
 * GUI が **active な project** に持つページ画像の上限。ディスクにあるので溢れた分の再要求は安い（Q6）。
 * project を切り替えたら離れる側の分は捨てる（`App.tsx` `switchTo`）ので、メモリの上限は
 * これ × 1 ページ（150dpi の A3 で 0.3〜1.3 MB × base64 1.33）≈ 最大 30 MB 弱。
 */
export const PAGE_MEMORY_CAP = 16;

/**
 * ページキャッシュへの追加（純関数）: 上限を超えたら**最も古く入れた**ものから捨てる（Map の挿入順 = FIFO。
 * 表示しただけでは順序を動かさない — 見直したページは再要求になるが、ディスクにあるので安い）。
 * 描画中の印（null）は数えない（応答で置き換わる）。既存キーの更新は末尾に入れ直す。
 */
export function withPageCapped(
  pages: Map<string, PageEvent | null>,
  key: string,
  value: PageEvent | null,
  cap = PAGE_MEMORY_CAP,
): Map<string, PageEvent | null> {
  const next = new Map(pages);
  next.delete(key);
  next.set(key, value);
  let loaded = [...next.values()].filter((v) => v != null).length;
  for (const [k, v] of next) {
    if (loaded <= cap) break;
    if (k === key || v == null) continue;
    next.delete(k);
    loaded--;
  }
  return next;
}

export const EMPTY_ESTIMATE: EstimateView = { session: null };

/**
 * `gfp:estimate` を受けたときの状態更新（純関数）。同じセッションで **revision が戻る**更新は捨てる —
 * native は変更系 tool ごとに読み直しを並行して投げるので、古い読み取りが後着しうる（レビュー指摘）。
 * 別セッション / 無し / 読めない（store_error）はそのまま置き換える。
 */
export function mergeEstimateEvent(
  prev: EstimateView | undefined,
  next: EstimateView,
): EstimateView {
  const p = prev?.session;
  const n = next.session;
  if (prev && p && n && p.id === n.id && n.revision < p.revision) return prev;
  return next;
}

// ---------------------------------------------------------------------------
// 明細の束ね（工事種別 = section）
// ---------------------------------------------------------------------------

export interface Section {
  category: string;
  items: ItemView[];
  /** 小計（円）= Σ amount */
  subtotal: number;
}

/** 工事種別で束ねる（純関数）。順序は明細の出現順（積算士が並べた順を保つ。並べ替えない）。 */
export function sectionsOf(items: ItemView[]): Section[] {
  const out: Section[] = [];
  const byCat = new Map<string, Section>();
  for (const it of items) {
    let s = byCat.get(it.category);
    if (!s) {
      s = { category: it.category, items: [], subtotal: 0 };
      byCat.set(it.category, s);
      out.push(s);
    }
    s.items.push(it);
    s.subtotal += it.amount;
  }
  return out;
}

/** 合計（円）= Σ 小計。真コスト（値引き前）。 */
export function totalOf(sections: Section[]): number {
  return sections.reduce((acc, s) => acc + s.subtotal, 0);
}

/** 要確定（confirmed でない行）の数。gfp-app `phases.rs` の pending_confirmations と同じ規則。 */
export function pendingCount(items: ItemView[]): number {
  return items.filter((i) => i.confidence !== "confirmed").length;
}

// ---------------------------------------------------------------------------
// 発光（SessionChanged で変わった行）
// ---------------------------------------------------------------------------

/** 行の中身が変わったか（id 以外の表示に効くキーで比較。amount は他から導かれるので見ない）。 */
function sameItem(a: ItemView, b: ItemView): boolean {
  return (
    a.category === b.category &&
    a.name === b.name &&
    a.spec === b.spec &&
    a.quantity === b.quantity &&
    a.unit === b.unit &&
    a.unit_price === b.unit_price &&
    a.base_price === b.base_price &&
    a.note === b.note &&
    a.confidence === b.confidence &&
    a.source === b.source &&
    sameSources(a.sources ?? [], b.sources ?? [])
  );
}

/** 出典（v3）が同じか。出典だけ付け直した行も光らせる（レビュー指摘）。 */
function sameSources(a: SourceRefView[], b: SourceRefView[]): boolean {
  if (a.length !== b.length) return false;
  return a.every((x, i) => {
    const y = b[i];
    const rx = x.region;
    const ry = y.region;
    const sameRegion =
      rx == null || ry == null
        ? rx == ry
        : rx.x0 === ry.x0 && rx.y0 === ry.y0 && rx.x1 === ry.x1 && rx.y1 === ry.y1;
    return (
      x.document_id === y.document_id &&
      x.page === y.page &&
      (x.drawing_no ?? null) === (y.drawing_no ?? null) &&
      (x.note ?? null) === (y.note ?? null) &&
      sameRegion
    );
  });
}

/**
 * 発光させる行（純関数）: 前回と**同じセッション**の更新で、追加された / 変わった行の id。
 * 初回表示・別セッションへの切替（別案件 / 作り直し）では光らせない — 全行が光るのは通知ではなく雑音。
 */
export function glowIdsOf(
  prev: SessionView | null,
  next: SessionView | null,
): Set<string> {
  const out = new Set<string>();
  if (!prev || !next || prev.id !== next.id) return out;
  const before = new Map(prev.items.map((i) => [i.id, i]));
  for (const it of next.items) {
    const was = before.get(it.id);
    if (!was || !sameItem(was, it)) out.add(it.id);
  }
  return out;
}

// ---------------------------------------------------------------------------
// 明細 → 図面（出典の図番）
// ---------------------------------------------------------------------------

/** 全角英数・全角ハイフンを半角へ（図番の照合用）。 */
function toHalfWidth(s: string): string {
  return s
    .replace(/[Ａ-Ｚａ-ｚ０-９]/g, (c) =>
      String.fromCharCode(c.charCodeAt(0) - 0xfee0),
    )
    .replace(/[－‐‑–—ー]/g, "-");
}

/**
 * 図番の正規化（純関数）: 全角 → 半角、大文字、区切り（`-` / 空白）を捨て、数字の先頭 0 を落とす。
 * `A-01` / `A01` / `Ａ－０１` / `a-1` は全部 `A1`。図番として読めない文字列は "" （照合に使わない）。
 */
export function normalizeDrawingNo(raw: string): string {
  const s = toHalfWidth(raw)
    .toUpperCase()
    .replace(/[\s-]+/g, "");
  const m = s.match(/^([A-Z]{1,3})(\d{1,4})$/);
  if (!m) return "";
  return `${m[1]}${Number(m[2])}`;
}

/**
 * 文中の図番らしいトークン（純関数）。`A-01` `S-201` `Ｍ－００３` `A01` を拾う。
 * 区切り無し + 小文字（`p5` / `p.3` = ページ参照）は図番ではないので拾わない。
 */
export function drawingNoTokens(text: string): string[] {
  const out: string[] = [];
  const re =
    /([A-Za-zＡ-Ｚａ-ｚ]{1,3})(\s*[-－‐‑–—ー]\s*)?([0-9０-９]{1,4})(?![0-9０-９A-Za-zＡ-Ｚａ-ｚ])/g;
  for (const m of text.matchAll(re)) {
    const letters = m[1];
    const sep = m[2];
    if (
      !sep &&
      letters !== letters.toUpperCase() &&
      toHalfWidth(letters) !== toHalfWidth(letters).toUpperCase()
    ) {
      continue;
    }
    out.push(`${letters}${sep ?? ""}${m[3]}`);
  }
  return out;
}

export interface SheetRef {
  file: string;
  page: number;
  drawingNo: string;
  /** 構造化された出典（v3）由来。無ければ note の図番 heuristics */
  structured?: boolean;
  /** 出典の領域（構造化のときだけ）。null = ページ全体 */
  region?: SourceRegionView | null;
  /** 何を読んだか（構造化のときだけ） */
  note?: string | null;
}

/**
 * 明細の出典の図面（純関数）: note → spec → name の順に図番トークンを拾い、台帳の `sheets[].drawing_no` と
 * 正規化して突き合わせる。同じ図番が複数ページにある（重複綴じ）ならファイル → ページ順で全部返す。
 * 出現順・重複なし。見つからなければ空（図面側は動かさない）。
 */
export function sheetRefsOf(
  item: Pick<ItemView, "note" | "spec" | "name">,
  sheets: SheetEntry[],
): SheetRef[] {
  const byNo = new Map<string, SheetRef[]>();
  for (const s of sheets) {
    if (!s.drawing_no) continue;
    const key = normalizeDrawingNo(s.drawing_no);
    if (key === "") continue;
    const list = byNo.get(key) ?? [];
    list.push({ file: s.file, page: s.page, drawingNo: s.drawing_no });
    byNo.set(key, list);
  }
  for (const list of byNo.values()) {
    list.sort((a, b) =>
      a.file === b.file ? a.page - b.page : a.file < b.file ? -1 : 1,
    );
  }
  const out: SheetRef[] = [];
  const seen = new Set<string>();
  for (const text of [item.note, item.spec, item.name]) {
    for (const tok of drawingNoTokens(text)) {
      for (const ref of byNo.get(normalizeDrawingNo(tok)) ?? []) {
        const k = pageKey(ref.file, ref.page);
        if (seen.has(k)) continue;
        seen.add(k);
        out.push(ref);
      }
    }
  }
  return out;
}

/**
 * 行選択で図面側に出すページ（先頭の出典）。無ければ null = 図面側は動かさない。
 * **note の図番 heuristics 専用**（構造化された出典を見ない）。画面は `targetOf` を使う。
 */
export function pageTargetOf(
  item: Pick<ItemView, "note" | "spec" | "name">,
  sheets: SheetEntry[],
): SheetRef | null {
  return sheetRefsOf(item, sheets)[0] ?? null;
}

/**
 * 構造化された出典（`sources`、v3）を図面側の参照に解く（純関数）: `document_id` → 資料の `source_path`。
 * 案件外の資料（`source_path` 無し）は描けないので落とす。図番は出典に無ければ台帳（file + page）から補い、
 * それも無ければ「資料名 pN」。順序は出典のまま（先頭が主出典）、同じ file#page は 1 つに。
 */
export function structuredRefsOf(
  item: Pick<ItemView, "sources">,
  documents: DocumentView[],
  sheets: SheetEntry[],
): SheetRef[] {
  const fileOf = new Map(documents.map((d) => [d.id, d.source_path]));
  const out: SheetRef[] = [];
  const seen = new Set<string>();
  for (const r of item.sources ?? []) {
    const file = fileOf.get(r.document_id);
    if (file == null || r.page < 1) continue;
    // 同じページでも領域が違えば別の出典（求積表と仕上表など）。丸ごと同じものだけ 1 つに
    const g = r.region;
    const k = `${pageKey(file, r.page)}#${g ? `${g.x0},${g.y0},${g.x1},${g.y1}` : "page"}`;
    if (seen.has(k)) continue;
    seen.add(k);
    const ledger = sheets.find((s) => s.file === file && s.page === r.page)?.drawing_no ?? null;
    const drawingNo =
      r.drawing_no?.trim() || ledger || `${basename(file).replace(/\.pdf$/i, "")} p${r.page}`;
    out.push({
      file,
      page: r.page,
      drawingNo,
      structured: true,
      region: r.region ?? null,
      note: r.note ?? null,
    });
  }
  return out;
}

/**
 * 明細の出典（純関数）: 積算士が出典を**宣言していれば**（`sources` が空でない）構造化された出典だけ —
 * 案件外の資料で 1 つも解けなくても heuristics に倒さない（宣言した出典を捨てて note の図番から別の図面を
 * 出すのは嘘になる。レビュー指摘）。宣言が無い行だけ note の図番 heuristics（`sheetRefsOf`）。
 */
export function refsOf(
  item: Pick<ItemView, "note" | "spec" | "name" | "sources">,
  documents: DocumentView[],
  sheets: SheetEntry[],
): SheetRef[] {
  if ((item.sources ?? []).length > 0) return structuredRefsOf(item, documents, sheets);
  return sheetRefsOf(item, sheets);
}

/** 宣言された出典があるのに図面側で 1 つも解けない（案件外の資料 / 旧データ）。根拠パネルの案内に使う。 */
export function declaredButUnresolved(
  item: Pick<ItemView, "sources">,
  documents: DocumentView[],
  sheets: SheetEntry[],
): boolean {
  return (item.sources ?? []).length > 0 && structuredRefsOf(item, documents, sheets).length === 0;
}

/** 行選択の飛び先（構造化 → heuristics の順の先頭）。無ければ null。 */
export function targetOf(
  item: Pick<ItemView, "note" | "spec" | "name" | "sources">,
  documents: DocumentView[],
  sheets: SheetEntry[],
): SheetRef | null {
  return refsOf(item, documents, sheets)[0] ?? null;
}

/** ページ画像のキャッシュキー。 */
export function pageKey(file: string, page: number): string {
  return `${file}#${page}`;
}

// ---------------------------------------------------------------------------
// 図面側の資料（セッションが束ねた PDF × 台帳の現在値）
// ---------------------------------------------------------------------------

/**
 * 図面側の 1 資料の状態:
 * - `ok`: 案件フォルダにあり、積算時と同じ中身
 * - `revised`: 案件フォルダにあるが sha256 が積算時と違う（差替後の図面 = L-4 の pdf_changed）
 * - `placeholder`: 未ダウンロード（読むと暗黙 DL が走るので描かない）
 * - `missing`: 台帳に無い（移動 / 削除 / 未スキャン）
 * - `unlinked`: 案件フォルダ外 / 旧データ（`source_path` 無し）。描けない
 */
export type DrawingDocStatus =
  | "ok"
  | "revised"
  | "placeholder"
  | "missing"
  | "unlinked";

export interface DrawingDoc {
  id: string;
  /** タブに出す名前（ファイル名） */
  label: string;
  /** 描くファイル（案件フォルダからの相対パス）。null = 描けない */
  file: string | null;
  /** 台帳が知るページ数（sheets の行数）。0 なら null（描画結果の pages で埋まる） */
  pages: number | null;
  status: DrawingDocStatus;
  primary: boolean;
  /** 積算セッションが束ねた資料か。false = 台帳にあるだけの受領図（参照のみ、出典ジャンプの飛び先） */
  bundled: boolean;
}

/**
 * 図面側に並べる資料（純関数）: **セッションが束ねた資料**（主図面を先頭、あとはセッションの順）に続けて、
 * **台帳にあって束ねていない PDF**（受領図の残り、`bundled: false`）を並べる。明細の出典（`sheetRefsOf`）は
 * 台帳の全 PDF を指しうるので、図面側も台帳の全 PDF を描けないと出典へ飛べない（レビュー指摘）。
 * 束ねた資料は台帳（現在の受領図）と突き合わせて状態を付ける。台帳が無ければ束ねた資料は全部 `missing`
 * （描けるかは描いてみるまで分からないが、案内は出せる）。セッションが無くても台帳の PDF は並ぶ
 * （Agent に頼む前から図面は見られる）。
 */
export function drawingDocsOf(
  session: SessionView | null,
  snapshot: Snapshot | null,
): DrawingDoc[] {
  const files = new Map((snapshot?.files ?? []).map((f) => [f.path, f]));
  const pageCount = new Map<string, number>();
  for (const s of snapshot?.sheets ?? [])
    pageCount.set(s.file, (pageCount.get(s.file) ?? 0) + 1);
  const pagesOf = (file: string | null): number | null => {
    const n = file == null ? 0 : (pageCount.get(file) ?? 0);
    return n > 0 ? n : null;
  };
  const bundled = (session?.documents ?? []).map((d): DrawingDoc => {
    const file = d.source_path;
    let status: DrawingDocStatus;
    if (file == null) status = "unlinked";
    else {
      const f = files.get(file);
      if (!f) status = "missing";
      else if (f.status === "cloud_placeholder") status = "placeholder";
      else if (d.sha256 != null && f.sha256 != null && d.sha256 !== f.sha256)
        status = "revised";
      else status = "ok";
    }
    return {
      id: d.id,
      label: file ? basename(file) : d.filename,
      file,
      pages: pagesOf(file),
      status,
      primary: d.is_primary,
      bundled: true,
    };
  });
  const covered = new Set(bundled.map((d) => d.file));
  const rest = (snapshot?.files ?? [])
    .filter((f) => f.kind === "pdf" && !covered.has(f.path))
    .map(
      (f): DrawingDoc => ({
        id: `ledger:${f.path}`,
        label: basename(f.path),
        file: f.path,
        pages: pagesOf(f.path),
        status: f.status === "cloud_placeholder" ? "placeholder" : "ok",
        primary: false,
        bundled: false,
      }),
    );
  return [
    ...bundled.filter((d) => d.primary),
    ...bundled.filter((d) => !d.primary),
    ...rest,
  ];
}

/**
 * 図面側で表示する資料の選び直し（純関数）: 今の選択が一覧にあればそのまま、無ければ先頭の描ける資料
 * （主図面）、描ける資料が無ければ null。一覧（`drawingDocsOf`）が変わったときだけ呼ぶ — 出典ジャンプ
 * （`showRef`）で選んだ file をこの規則で上書きしない（レビュー指摘）。
 */
export function pickDrawingFile(docs: DrawingDoc[], current: string | null): string | null {
  if (current != null && docs.some((d) => d.file === current)) return current;
  return docs.find((d) => d.file != null)?.file ?? null;
}

/** 資料の状態の短い説明（図面側に出す）。ok は空。 */
export function drawingDocHint(status: DrawingDocStatus): string {
  switch (status) {
    case "ok":
      return "";
    case "revised":
      return "積算したときと中身が違う図面です（差し替え後）。表示は今の図面です";
    case "placeholder":
      return "未ダウンロードの図面です。Finder で開く（ダウンロード）と表示できます";
    case "missing":
      return "案件フォルダにこの図面が見つかりません（移動 / 削除 / 未スキャン）";
    case "unlinked":
      return "案件フォルダ外の図面（または古い積算）なので、ここには表示できません";
  }
}

// ---------------------------------------------------------------------------
// 表示の語彙
// ---------------------------------------------------------------------------

export function confidenceLabel(c: string): string {
  switch (c) {
    case "confirmed":
      return "確定";
    case "placeholder":
      return "仮置き";
    default:
      return "推定";
  }
}

export function severityLabel(s: string): string {
  switch (s) {
    case "critical":
      return "重大";
    case "warn":
      return "警告";
    default:
      return "情報";
  }
}

export function sourceLabel(s: string): string {
  switch (s) {
    case "unit_price_db":
      return "単価DB";
    case "claude":
      return "積算士";
    case "manual":
      return "手入力";
    default:
      return s;
  }
}

/** 金額（円）の表示: 3 桁区切り。負も同じ。 */
export function formatYen(n: number): string {
  const sign = n < 0 ? "-" : "";
  return `${sign}${Math.abs(Math.trunc(n))
    .toString()
    .replace(/\B(?=(\d{3})+(?!\d))/g, ",")}`;
}

/** 数量の表示: 小数 2 桁まで、末尾 0 は落とす、3 桁区切り。 */
export function formatQty(q: number): string {
  const fixed = Math.round(q * 100) / 100;
  const [int, frac] = fixed.toString().split(".");
  const sign = fixed < 0 ? "-" : "";
  const grouped = Math.abs(Number(int))
    .toString()
    .replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return frac ? `${sign}${grouped}.${frac}` : `${sign}${grouped}`;
}
