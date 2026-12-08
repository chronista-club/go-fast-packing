import { basename } from "../shared/path";


export type FileKind = "pdf" | "cad" | "image" | "office" | "other";

export type FileStatus = "indexed" | "listed" | "index_failed" | "cloud_placeholder" | "unreadable";

export interface SourceFile {
  path: string;
  kind: FileKind;
  size: number;
  mtime_ms: number;
  sha256?: string;
  status: FileStatus;
}

export interface SheetEntry {
  file: string;
  page: number;
  drawing_no: string | null;
  name: string | null;
  discipline: string | null;
  needs_vision?: boolean;
}

export type SourceConfidence = "confirmed" | "assumed" | "placeholder";

export interface Snapshot {
  id: string;
  taken_at: string;
  received_at?: string;
  issuer?: string;
  label?: string;
  confidence: SourceConfidence;
  files: SourceFile[];
  sheets: SheetEntry[];
}

export interface SnapshotHead {
  id: string;
  received_at?: string | null;
  label?: string | null;
  confidence: SourceConfidence;
}

export interface SheetRef {
  file: string;
  page: number;
  drawing_no: string | null;
  name: string | null;
}

export interface DuplicateDrawingNo {
  drawing_no: string;
  sheets: SheetRef[];
}

export interface OtherFilesDelta {
  added: string[];
  changed: string[];
  removed: string[];
}

export interface SnapshotDiff {
  prev: SnapshotHead | null;
  new_sheets: SheetRef[];
  revised_sheets: SheetRef[];
  removed_sheets: SheetRef[];
  duplicates: DuplicateDrawingNo[];
  other_files: OtherFilesDelta;
}

export interface SourcesEvent {
  project_id: string;
  snapshot: Snapshot | null;
  diff?: SnapshotDiff | null;
  scanning: boolean;
  error?: string | null;
}

export function mergeSourcesEvent(prev: SourcesEvent | undefined, next: SourcesEvent): SourcesEvent {
  if (next.snapshot == null && next.error != null && prev?.snapshot != null) {
    return { ...next, snapshot: prev.snapshot, diff: prev.diff ?? null };
  }
  return next;
}

export type SheetChange = "new" | "revised";

export interface SheetRow {
  key: string;
  file: string;
  fileName: string;
  page: number;
  drawingNo: string;
  name: string;
  discipline: string;
  needsVision: boolean;
  change?: SheetChange;
  duplicate: boolean;
}

export function receivedLabel(s: SnapshotHead | null): string {
  if (!s) return "受領図";
  if (s.label && s.label.trim() !== "") return s.label;
  const est = s.confidence === "confirmed" ? "" : "（推定）";
  const m = s.received_at?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!m) return "受領図（受領日 未設定）";
  return `${Number(m[2])}月${Number(m[3])}日受領図${est}`;
}

const sheetKey = (r: { file: string; page: number }): string => `${r.file}#${r.page}`;

export function sheetRows(s: Snapshot, diff?: SnapshotDiff | null): SheetRow[] {
  const changes = new Map<string, SheetChange>();
  for (const r of diff?.new_sheets ?? []) changes.set(sheetKey(r), "new");
  for (const r of diff?.revised_sheets ?? []) changes.set(sheetKey(r), "revised");
  const dups = new Set<string>();
  for (const d of diff?.duplicates ?? []) for (const r of d.sheets) dups.add(sheetKey(r));
  return [...s.sheets]
    .sort((a, b) => (a.file === b.file ? a.page - b.page : a.file < b.file ? -1 : 1))
    .map((e) => {
      const key = sheetKey(e);
      return {
        key,
        file: e.file,
        fileName: basename(e.file),
        page: e.page,
        drawingNo: e.drawing_no ?? "—",
        name: e.name ?? "—",
        discipline: e.discipline ?? "—",
        needsVision: e.needs_vision === true,
        change: changes.get(key),
        duplicate: dups.has(key),
      };
    });
}

export function diffSummary(diff: SnapshotDiff | null | undefined): string | null {
  if (!diff) return null;
  const parts: string[] = [];
  if (diff.prev) {
    if (diff.new_sheets.length > 0) parts.push(`新しい図面 ${diff.new_sheets.length} 枚`);
    if (diff.revised_sheets.length > 0) parts.push(`差し替え ${diff.revised_sheets.length} 枚`);
    if (diff.removed_sheets.length > 0) parts.push(`消えた図面 ${diff.removed_sheets.length} 枚`);
  }
  if (diff.duplicates.length > 0) parts.push(`図番重複 ${diff.duplicates.length} 組`);
  if (diff.prev) {
    const o = diff.other_files;
    const fileParts: string[] = [];
    if (o.added.length > 0) fileParts.push(`+${o.added.length}`);
    if (o.changed.length > 0) fileParts.push(`変更 ${o.changed.length}`);
    if (o.removed.length > 0) fileParts.push(`−${o.removed.length}`);
    if (fileParts.length > 0) parts.push(`その他の資料 ${fileParts.join(", ")}`);
  }
  if (parts.length === 0) return null;
  const body = parts.join(" / ");
  return diff.prev ? `${receivedLabel(diff.prev)}から: ${body}` : body;
}

export function duplicateRows(diff: SnapshotDiff | null | undefined): { drawingNo: string; where: string }[] {
  return (diff?.duplicates ?? []).map((d) => ({
    drawingNo: d.drawing_no,
    where: d.sheets.map((r) => `${basename(r.file)} ${r.page}頁`).join(" / "),
  }));
}

export function removedRows(
  diff: SnapshotDiff | null | undefined,
): { key: string; drawingNo: string; name: string; fileName: string; file: string; page: number }[] {
  return (diff?.removed_sheets ?? []).map((r) => ({
    key: sheetKey(r),
    drawingNo: r.drawing_no ?? "—",
    name: r.name ?? "—",
    fileName: basename(r.file),
    file: r.file,
    page: r.page,
  }));
}

export interface SnapshotPatch {
  received_at?: string;
  issuer?: string;
  label?: string;
  confidence?: SourceConfidence;
}

export interface SnapshotForm {
  received_at: string;
  issuer: string;
  label: string;
}

export function snapshotFormOf(s: Snapshot | null): SnapshotForm {
  return {
    received_at: s?.received_at ?? "",
    issuer: s?.issuer ?? "",
    label: s?.label ?? "",
  };
}

export function snapshotPatchFrom(s: Snapshot, form: SnapshotForm): SnapshotPatch | null {
  const cur = snapshotFormOf(s);
  const patch: SnapshotPatch = {};
  let any = false;
  for (const k of ["received_at", "issuer", "label"] as const) {
    const v = form[k].trim();
    if (v !== cur[k]) {
      patch[k] = v;
      any = true;
    }
  }
  return any ? patch : null;
}

export function confirmPatch(s: Snapshot, form: SnapshotForm): SnapshotPatch | null {
  const changed = snapshotPatchFrom(s, form);
  if (changed == null && s.confidence === "confirmed") return null;
  return { ...(changed ?? {}), confidence: "confirmed" };
}

export function confidenceLabel(c: SourceConfidence): string {
  switch (c) {
    case "confirmed":
      return "確定";
    case "assumed":
      return "推定";
    case "placeholder":
      return "仮置き";
  }
}

export function otherFiles(s: Snapshot): SourceFile[] {
  return s.files.filter((f) => f.status !== "indexed");
}

export function fileStatusLabel(f: SourceFile): string {
  switch (f.status) {
    case "indexed":
      return "目次あり";
    case "listed":
      return "";
    case "index_failed":
      return "目次を読めない";
    case "cloud_placeholder":
      return "未ダウンロード";
    case "unreadable":
      return "読めない";
  }
}

export function fileKindLabel(k: FileKind): string {
  switch (k) {
    case "pdf":
      return "PDF";
    case "cad":
      return "CAD";
    case "image":
      return "写真";
    case "office":
      return "書類";
    case "other":
      return "その他";
  }
}
