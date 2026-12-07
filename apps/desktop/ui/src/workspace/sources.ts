import { basename } from "../shared/path";

// ---------------------------------------------------------------------------
// 資料台帳（R2、docs/PROJECT-SOURCES.md §2.2）— Rust `sources::Snapshot` の serde 表現
// ---------------------------------------------------------------------------

/** ファイル種別（Rust `FileKind`、拡張子から機械的に決まる）。 */
export type FileKind = "pdf" | "cad" | "image" | "office" | "other";

/**
 * スキャン時にどこまで読めたか（Rust `FileStatus`）。
 * `cloud_placeholder` = Box / Dropbox / Drive の未ダウンロード。GFP は暗黙ダウンロードを
 * 起こさないので中身を読んでいない（ユーザーが開けば次のスキャンで読める）。
 */
export type FileStatus = "indexed" | "listed" | "index_failed" | "cloud_placeholder" | "unreadable";

/** root（案件フォルダ）配下の 1 ファイル。path は root からの相対（`/` 区切り）。 */
export interface SourceFile {
  path: string;
  kind: FileKind;
  size: number;
  mtime_ms: number;
  sha256?: string;
  status: FileStatus;
}

/** 図面 1 枚（= PDF の 1 ページ）。図番・図面名は決定論で拾えなければ null。 */
export interface SheetEntry {
  file: string;
  page: number;
  drawing_no: string | null;
  name: string | null;
  discipline: string | null;
  /** 図番または図面名が取れなかった（vision / 目視で補読すべきページ）。 */
  needs_vision?: boolean;
}

/** 受領日 / 発行元 / 表示名の確度（round2 の ItemConfidence と同じ語彙）。 */
export type SourceConfidence = "confirmed" | "assumed" | "placeholder";

/** 受領スナップショット（ある時点の資料台帳）。UI にはこの語彙を見せない（§7）。 */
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

/** 比較相手（1 つ前の受領図）の見出し。`files` / `sheets` は運ばない（Rust `diff::SnapshotHead`）。 */
export interface SnapshotHead {
  id: string;
  received_at?: string | null;
  label?: string | null;
  confidence: SourceConfidence;
}

/** 図面 1 枚の参照（Rust `diff::SheetRef`）。表の行 `file#page` と突き合わせる鍵。 */
export interface SheetRef {
  file: string;
  page: number;
  drawing_no: string | null;
  name: string | null;
}

/** 同じ図番を持つ図面の組（最新の中。同じファイルの別頁でも日付フォルダの別ファイルでも）。 */
export interface DuplicateDrawingNo {
  drawing_no: string;
  sheets: SheetRef[];
}

/** 図面目次に出ないファイル（内訳書 / 未ダウンロード / 読めない PDF）の増減。相対パス。 */
export interface OtherFilesDelta {
  added: string[];
  changed: string[];
  removed: string[];
}

/**
 * 最新の受領図と 1 つ前の差分 + 図番重複（R4、Rust `diff::SnapshotDiff`、docs/PROJECT-SOURCES.md §2.6）。
 * `prev` が null（初回）のときは図面の増減が無く、図番重複だけ入りうる。
 */
export interface SnapshotDiff {
  prev: SnapshotHead | null;
  /** 前回はそのファイルの図面目次が無かった（増えた / 未ダウンロードだった / 読めなかった） */
  new_sheets: SheetRef[];
  /** 同じパスで中身が変わった（同じ図番で内容が違う改訂図） */
  revised_sheets: SheetRef[];
  /** 前回にあったファイルが今回は無い */
  removed_sheets: SheetRef[];
  duplicates: DuplicateDrawingNo[];
  other_files: OtherFilesDelta;
}

/** `gfp:sources` の detail。scanning=true は「手元の台帳を返した。裏で見に行っている」。 */
export interface SourcesEvent {
  project_id: string;
  snapshot: Snapshot | null;
  /** R4: 最新と 1 つ前の差分 + 図番重複。台帳が無ければ null。 */
  diff?: SnapshotDiff | null;
  scanning: boolean;
  /** R3: `update_snapshot` の失敗（**保存されていない**）。次のイベントで消える。 */
  error?: string | null;
}

/**
 * `gfp:sources` を受けたときの状態更新（純関数）。失敗イベント（`snapshot: null` + `error`）で
 * **表示中の台帳（snapshot と diff）を消さない** — 案件フォルダが見つからない等の失敗で画面が空に
 * なる / 差分の見出しとバッジだけ蒸発するのを防ぐ（R3 / R4 レビュー指摘）。それ以外はそのまま置き換える。
 */
export function mergeSourcesEvent(prev: SourcesEvent | undefined, next: SourcesEvent): SourcesEvent {
  if (next.snapshot == null && next.error != null && prev?.snapshot != null) {
    return { ...next, snapshot: prev.snapshot, diff: prev.diff ?? null };
  }
  return next;
}

/** 行に付く変化のバッジ（R4）。`new` = 新しい図面、`revised` = 差し替え。 */
export type SheetChange = "new" | "revised";

/** 資料 Screen の 1 行（図面 1 枚）。null は表示用に "—" へ潰してある。 */
export interface SheetRow {
  key: string;
  file: string;
  fileName: string;
  page: number;
  drawingNo: string;
  name: string;
  discipline: string;
  needsVision: boolean;
  /** R4: 前回からの変化（無ければ undefined）。 */
  change?: SheetChange;
  /** R4: 同じ図番の図面が他にもある。 */
  duplicate: boolean;
}

/**
 * 受領セットの見出し（純関数）。業務語彙「◯月◯日受領図」に寄せる（§2.2）。
 *
 * label があればそれ。無ければ received_at から「5月8日受領図」。推定（confidence が
 * confirmed 以外）なら「（推定）」を添える — 人が確定していないことを隠さない。
 * 受領日が無いときは「受領日 未設定」— 空のままで積算できる（§2.0）。
 */
export function receivedLabel(s: SnapshotHead | null): string {
  if (!s) return "受領図";
  if (s.label && s.label.trim() !== "") return s.label;
  const est = s.confidence === "confirmed" ? "" : "（推定）";
  const m = s.received_at?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!m) return "受領図（受領日 未設定）";
  return `${Number(m[2])}月${Number(m[3])}日受領図${est}`;
}

const sheetKey = (r: { file: string; page: number }): string => `${r.file}#${r.page}`;

/**
 * 図面の行（純関数）。ファイル → ページ順。null は "—"。
 * `diff` を渡すと前回からの変化（新 / 差替）と図番重複を行に付ける（R4）。無くても壊れない。
 */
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

/**
 * 差分の見出し（純関数、R4）:「6月30日受領図（推定）から: 新しい図面 2 枚 / 差し替え 1 枚 / 図番重複 1 組」。
 *
 * 非ゼロの項目だけ並べる。前回が無い（初回）ときは図番重複だけ。伝えることが無ければ null（行を出さない —
 * 「増減なし」と書くと「では何が新しい受領図なのか」と迷わせる）。
 */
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

/** 図番重複の一覧（純関数、R4）: 図番と所在（「意匠図.pdf 7頁 / 意匠図.pdf 8頁」）。 */
export function duplicateRows(diff: SnapshotDiff | null | undefined): { drawingNo: string; where: string }[] {
  return (diff?.duplicates ?? []).map((d) => ({
    drawingNo: d.drawing_no,
    where: d.sheets.map((r) => `${basename(r.file)} ${r.page}頁`).join(" / "),
  }));
}

/** 前回にあって今回は無い図面（純関数、R4）。表の行と同じ形で null は "—"。 */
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

/**
 * `update_snapshot` の patch（R3、Rust `sources::SnapshotPatch`）。
 * キーが**無い** = 触らない、`""` = 消す。人が触った時点で Rust 側が confidence を confirmed にする。
 */
export interface SnapshotPatch {
  received_at?: string;
  issuer?: string;
  label?: string;
  confidence?: SourceConfidence;
}

/** 受領セットの確定フォームの値（受領日 / 発行元 / 表示名）。undefined は "" に潰す。 */
export interface SnapshotForm {
  received_at: string;
  issuer: string;
  label: string;
}

/** スナップショットの現在値をフォームに写す（純関数）。null なら空。 */
export function snapshotFormOf(s: Snapshot | null): SnapshotForm {
  return {
    received_at: s?.received_at ?? "",
    issuer: s?.issuer ?? "",
    label: s?.label ?? "",
  };
}

/**
 * フォーム → patch（純関数）。**変わったキーだけ**載せる（無いキーは触らない = 他所で確定した値を
 * 古い画面が潰さない）。前後の空白は落とし、消したものは `""` で送る。何も変わらなければ null。
 */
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

/**
 * 「確定」で送る patch（純関数）。変わったキー + `confidence: "confirmed"`。
 *
 * 何も変えずに押す = 「GFP の推定で合っている」の確定（§5-5: 確定すると「（推定）」が消える）なので、
 * まだ confirmed でなければ confidence だけの patch を返す。確定済みで変化も無ければ null（押すものが
 * 無い）。
 */
export function confirmPatch(s: Snapshot, form: SnapshotForm): SnapshotPatch | null {
  const changed = snapshotPatchFrom(s, form);
  if (changed == null && s.confidence === "confirmed") return null;
  return { ...(changed ?? {}), confidence: "confirmed" };
}

/** 確度のラベル（round2 の ItemConfidence と同じ語彙）。 */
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

/** 目次化されなかったファイル（PDF 以外 / 未ダウンロード / 読めない）。純関数。 */
export function otherFiles(s: Snapshot): SourceFile[] {
  return s.files.filter((f) => f.status !== "indexed");
}

/** ファイル状態のラベル（純関数）。未ダウンロードは「読んでいない」ことを明示する。 */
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

/** 種別ラベル（純関数）。 */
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
