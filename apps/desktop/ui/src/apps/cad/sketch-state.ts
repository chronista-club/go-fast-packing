/**
 * 手書き図面の取り込み・CAD 反映状態（SketchState）の純関数ロジック。
 *
 * KDL に永続化された `<案件>/GFP/sketch-state.kdl` (`SketchStateView`) と
 * 資料台帳 (`sources.snapshot.files`) を突き合わせ、階ごとの最新手書き (`latest`)・
 * 前回反映済み (`applied`)・同期ステータス (`empty` / `pending` / `diff` / `synced`) を決定論で導出する。
 */
import type { FloorSketchState, SketchStateView } from "./plan";
import type { SourceFile } from "../../workspace/sources";
import { sketchFiles, sketchRetakePrompt, type GridModuleMm } from "./workspace";

export type SketchSyncStatus = "empty" | "pending" | "diff" | "synced";

export interface ResolvedSketchRef {
  path: string;
  mtime_ms: number | null;
}

export interface ResolvedFloorSketch {
  floor: string;
  latest: ResolvedSketchRef | null;
  applied: ResolvedSketchRef | null;
  applied_at_ms: number | null;
  applied_plan_version: string | null;
  grid_module_mm: GridModuleMm;
  status: SketchSyncStatus;
}

function normalizeGridModule(value: number | null | undefined): GridModuleMm {
  return value === 910 || value === 1000 ? value : null;
}

function fileMtimeMs(file: SourceFile | undefined): number | null {
  return typeof file?.mtime_ms === "number" && Number.isFinite(file.mtime_ms) ? file.mtime_ms : null;
}

/** ファイル名（例: `手書き/sketch-2F-003.jpg`）から階名を推測する。 */
export function inferFloorFromSketchPath(path: string): string | null {
  const base = path.split("/").pop() ?? path;
  const stem = base.replace(/\.[^.]+$/, "");
  const m = /^sketch-([^-]+)(?:-|$)/i.exec(stem);
  if (!m) return null;
  const candidate = m[1].trim();
  if (!candidate || /^\d+$/.test(candidate)) return null;
  return candidate;
}

/**
 * 階ごとの手書き状態を、KDL の永続状態と最新の資料台帳から導出する。
 * - 同じ階名に該当する新しいファイルが資料台帳（Box Drive 等）に追加されていれば `latest` を自動追従する。
 * - `applied` と `latest` のパスまたは更新時刻が異なれば `diff` として検知する。
 */
export function resolveFloorSketch(
  floor: string,
  state: SketchStateView | null | undefined,
  sourceFiles: readonly SourceFile[] | null | undefined,
  explicitSelectedPath?: string | null,
): ResolvedFloorSketch {
  const saved: FloorSketchState | undefined = state?.floors.find(f => f.floor === floor);
  const candidates = sketchFiles(sourceFiles);
  const byPath = new Map(candidates.map(f => [f.path, f]));

  // この階に紐付く資料台帳上の最新ファイル（先頭が最新）
  const floorMatched = candidates.find(f => inferFloorFromSketchPath(f.path)?.toLowerCase() === floor.toLowerCase());
  const savedLatestFile = saved?.latest_path ? byPath.get(saved.latest_path) : undefined;
  const explicitFile = explicitSelectedPath ? byPath.get(explicitSelectedPath) : undefined;

  let latest: ResolvedSketchRef | null = null;
  if (explicitFile) {
    latest = { path: explicitFile.path, mtime_ms: fileMtimeMs(explicitFile) };
  } else if (floorMatched) {
    const floorMtime = fileMtimeMs(floorMatched);
    const savedMtime = savedLatestFile ? fileMtimeMs(savedLatestFile) : (saved?.latest_mtime_ms ?? null);
    if (!saved?.latest_path || (floorMtime != null && (savedMtime == null || floorMtime >= savedMtime))) {
      latest = { path: floorMatched.path, mtime_ms: floorMtime };
    } else {
      latest = { path: saved.latest_path, mtime_ms: savedMtime };
    }
  } else if (saved?.latest_path) {
    latest = {
      path: saved.latest_path,
      mtime_ms: savedLatestFile ? fileMtimeMs(savedLatestFile) : (saved.latest_mtime_ms ?? null),
    };
  } else {
    // 階名付きのファイルがまだ無い場合は、別階に紐付いていない資料台帳ファイルだけを候補にする
    const assignedElsewhere = new Set(
      (state?.floors ?? [])
        .filter(f => f.floor !== floor)
        .flatMap(f => [f.latest_path, f.applied_path].filter((p): p is string => !!p)),
    );
    const untagged = candidates.find(
      f => inferFloorFromSketchPath(f.path) == null && !assignedElsewhere.has(f.path),
    );
    if (untagged) {
      latest = { path: untagged.path, mtime_ms: fileMtimeMs(untagged) };
    }
  }

  const applied: ResolvedSketchRef | null = saved?.applied_path
    ? { path: saved.applied_path, mtime_ms: saved.applied_mtime_ms ?? null }
    : null;

  let status: SketchSyncStatus;
  if (!latest) {
    status = "empty";
  } else if (!applied) {
    status = "pending";
  } else if (
    latest.path !== applied.path ||
    (latest.mtime_ms != null && applied.mtime_ms != null && latest.mtime_ms > applied.mtime_ms)
  ) {
    status = "diff";
  } else {
    status = "synced";
  }

  return {
    floor,
    latest,
    applied,
    applied_at_ms: saved?.applied_at_ms ?? null,
    applied_plan_version: saved?.applied_plan_version ?? null,
    grid_module_mm: normalizeGridModule(saved?.grid_module_mm),
    status,
  };
}

/** 案件全体で未反映（pending / diff）の手書き階数を数える。 */
export function sketchPendingCount(
  floors: readonly string[],
  state: SketchStateView | null | undefined,
  sourceFiles: readonly SourceFile[] | null | undefined,
): number {
  const targetFloors = new Set<string>(floors);
  for (const f of state?.floors ?? []) targetFloors.add(f.floor);
  for (const f of sketchFiles(sourceFiles)) {
    const inferred = inferFloorFromSketchPath(f.path);
    if (inferred) targetFloors.add(inferred);
  }
  if (targetFloors.size === 0 && sketchFiles(sourceFiles).length > 0) {
    targetFloors.add("1F");
  }
  let count = 0;
  for (const floor of targetFloors) {
    const r = resolveFloorSketch(floor, state, sourceFiles);
    if (r.status === "pending" || r.status === "diff") count += 1;
  }
  return count;
}

export function sketchStatusLabel(status: SketchSyncStatus): string {
  switch (status) {
    case "empty": return "未取込";
    case "pending": return "未反映";
    case "diff": return "差分あり";
    case "synced": return "反映済み";
  }
}

/**
 * 現在の手書き状態に応じた CAD 反映依頼文を生成する。
 * - `diff`（前回反映済みから新しい手書きあり）のときは、前回と直近の両パスを明示して差分反映を依頼する。
 * - それ以外は既存の `sketchRetakePrompt` に委譲する。
 */
export function sketchReflectPrompt(
  resolved: ResolvedFloorSketch,
  gridModule: GridModuleMm,
  hasExistingPlan: boolean,
): string | null {
  if (!resolved.latest) return null;
  if (resolved.status === "diff" && resolved.applied && hasExistingPlan) {
    const grid = gridModule != null ? `${gridModule} mm モジュール` : "図面の表記に従う";
    const diffLine = resolved.applied.path === resolved.latest.path
      ? `前回反映した手書き「${resolved.applied.path}」が更新されています。最新の画像を見直し、`
      : `前回反映した手書き「${resolved.applied.path}」から直近の手書き「${resolved.latest.path}」への追記・修正差分だけを抽出し、`;
    return `${diffLine}階「${resolved.floor}」（基準グリッド: ${grid}）へ plan_patch で差分反映し、plan_render で描き直してください。既存の整合している要素は維持し、読み取れない寸法は推測で埋めずに確認事項として報告してください。`;
  }
  return sketchRetakePrompt(resolved.latest.path, resolved.floor, hasExistingPlan, gridModule);
}
