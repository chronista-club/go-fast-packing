/**
 * 積算・図面ワークスペース共通の表示型・ページキャッシュ・資料一覧・書式ユーティリティ（純関数）。
 */
import { type Snapshot } from "../../workspace/sources";
import { basename } from "../../shared/path";

// ---------------------------------------------------------------------------
// 事実（Rust `estimate::SessionView` 等の serde 表現）
// ---------------------------------------------------------------------------

export type ItemConfidence = "confirmed" | "assumed" | "placeholder";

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
const PAGE_MEMORY_CAP = 16;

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
