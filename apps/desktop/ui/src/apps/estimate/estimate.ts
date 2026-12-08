import { type Snapshot } from "../../workspace/sources";
import { basename } from "../../shared/path";


export type ItemConfidence = "confirmed" | "assumed" | "placeholder";

export interface ItemView {
  quantity_evidence?: {value:number|null;unit:string|null;confidence:string|null;legacy_confidence:string|null}|null;
  id: string;
  category: string;
  name: string;
  spec: string;
  quantity: number;
  quantity_decimal?: string | null;
  unit: string;
  unit_price: number;
  base_price: number | null;
  note: string;
  confidence: string;
  quantity_confidence?: string | null;
  price_basis?: { confidence: string; source: string; version: string; region: string; scope: string } | null;
  source: string;
  amount: number;
  sources: SourceRefView[];
}

export interface SourceRegionView {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

export interface SourceRefView {
  document_id: string;
  page: number;
  drawing_no: string | null;
  region: SourceRegionView | null;
  note: string | null;
}

export interface DocumentView {
  id: string;
  filename: string;
  is_primary: boolean;
  sha256: string | null;
  source_path: string | null;
}

export interface FlagView {
  check: string;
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

export interface PageEvent {
  request_id?: string | null;
  project_id: string;
  file: string;
  page: number;
  pages: number | null;
  dpi: number | null;
  png: string | null;
  error: string | null;
  cached?: boolean;
}

const PAGE_MEMORY_CAP = 16;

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

export function pageKey(file: string, page: number): string {
  return `${file}#${page}`;
}


export type DrawingDocStatus =
  | "ok"
  | "revised"
  | "placeholder"
  | "missing"
  | "unlinked";

export interface DrawingDoc {
  id: string;
  label: string;
  file: string | null;
  pages: number | null;
  status: DrawingDocStatus;
  primary: boolean;
  bundled: boolean;
}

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

export function formatYen(n: number): string {
  const sign = n < 0 ? "-" : "";
  return `${sign}${Math.abs(Math.trunc(n))
    .toString()
    .replace(/\B(?=(\d{3})+(?!\d))/g, ",")}`;
}

export function formatQty(q: number): string {
  const fixed = Math.round(q * 100) / 100;
  const [int, frac] = fixed.toString().split(".");
  const sign = fixed < 0 ? "-" : "";
  const grouped = Math.abs(Number(int))
    .toString()
    .replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return frac ? `${sign}${grouped}.${frac}` : `${sign}${grouped}`;
}
