import { parseOrbitScene } from "./orbit";
import { sheetKind, type PlanDocument, type PlanExport, type PlanFloorReport, type PlanSheet, type PlanView, type SheetKind } from "./plan";
import type { SourceFile } from "../../workspace/sources";

export const CAD_STEPS = [
  { id: "underlay", label: "手書き・下図", handoff: "手書き図面を取り込んで CAD の階を起こし、撮り直しや下図で整える", sheets: ["floor"] },
  { id: "plan", label: "平面", handoff: "通り芯・壁・開口・部屋の整合と面積を確かめる", sheets: ["floor"] },
  { id: "axo", label: "立体", handoff: "階を積んだ建物を見回し、高さ・張り出し・吹抜を確かめる", sheets: ["3d"] },
  { id: "elevation", label: "展開図", handoff: "部屋ごとの面と開口、仮置きの値を確かめる", sheets: ["elev"] },
  { id: "quantities", label: "数量", handoff: "仕上の範囲と建具の扱いを決め、積算の明細行へ渡す数量を出す", sheets: [] },
  { id: "export", label: "清書", handoff: "平面図と展開図を A3 の PDF に、必要なら DXF / GLB を書き出す", sheets: [] },
] as const satisfies readonly { id: string; label: string; handoff: string; sheets: readonly SheetKind[] }[];

export type CadStep = typeof CAD_STEPS[number]["id"];
export const isCadStep = (value: unknown): value is CadStep => CAD_STEPS.some(s => s.id === value);

/**
 * Viewport-First CAD の主ビュー定義（宣言的レジストリ）。
 * 中央の図面エリアは常にこのいずれかのビューを表示し、補助パネルを開閉しても消さない。
 */
export const CAD_VIEWS = [
  { id: "plan", label: "平面", sheets: ["floor"] },
  { id: "axo", label: "立体", sheets: ["3d"] },
  { id: "elevation", label: "展開図", sheets: ["elev"] },
] as const satisfies readonly { id: CadStep; label: string; sheets: readonly SheetKind[] }[];

export type CadViewMode = typeof CAD_VIEWS[number]["id"];

/**
 * 下端折りたたみボトムドロワーの補助パネル定義（宣言的レジストリ）。
 * 将来、住宅メーカー別ワークフロー等のプリセットに合わせて順序・表示を差し替えられるよう
 * UI 骨格から分離して保持する。
 */
export const CAD_PANELS = [
  { id: "underlay", label: "下図・取込", step: "underlay" },
  { id: "validation", label: "検証・面積", step: "plan" },
  { id: "quantities", label: "数量", step: "quantities" },
  { id: "export", label: "清書", step: "export" },
  { id: "history", label: "履歴", step: "plan" },
  { id: "tasks", label: "タスク", step: "plan" },
] as const satisfies readonly { id: string; label: string; step: CadStep }[];

export type CadPanelId = typeof CAD_PANELS[number]["id"];

/** 保存済み `PaneState.cad_step`（後方互換）を主ビュー＋既定ボトムパネルへ写す。 */
export function layoutForCadStep(step: CadStep): { view: CadViewMode; panel: CadPanelId | null } {
  switch (step) {
    case "plan": return { view: "plan", panel: null };
    case "axo": return { view: "axo", panel: null };
    case "elevation": return { view: "elevation", panel: null };
    case "underlay": return { view: "plan", panel: "underlay" };
    case "quantities": return { view: "plan", panel: "quantities" };
    case "export": return { view: "plan", panel: "export" };
  }
}

/** 主ビュー＋開いているボトムパネルから永続化用 `CadStep` を導出する。 */
export function cadStepForLayout(view: CadViewMode, panel: CadPanelId | null): CadStep {
  if (panel === "underlay") return "underlay";
  if (panel === "quantities") return "quantities";
  if (panel === "export") return "export";
  return view;
}

export function viewForStep(view: PlanView, step: CadStep): PlanView {
  const kinds: readonly SheetKind[] = CAD_STEPS.find(s => s.id === step)!.sheets;
  return {
    ...view,
    documents: view.documents.map(d => {
      const stem = d.path.replace(/\.gfp$/, "");
      let sheets = d.sheets.filter(s => kinds.includes(sheetKind(s.floor)));
      if (step === "axo" && !sheets.length && d.orbit && parseOrbitScene(d.orbit)) sheets.push({ floor: "3D", path: `${stem}-3D.svg`, mtime_ms: d.mtime_ms, svg: "" });
      if ((step === "plan" || step === "underlay") && d.floors?.length) {
        const saved = sheets;
        const drawn = d.floors.flatMap((f): PlanSheet[] => {
          const sheet = saved.find(s => s.floor === f.floor);
          const key = step === "plan" ? f.scene_key : undefined;
          if (f.svg != null && !(step === "underlay" && sheet)) return [{ floor: f.floor, path: sheet?.path ?? `${stem}-${f.floor}.svg`, mtime_ms: d.mtime_ms, svg: f.svg, geometry: f.geometry, derived: true, ...(key ? { scene_key: key } : {}) }];
          if (sheet && key && sheet.geometry && !sheet.svg.includes("<image")) return [{ ...sheet, scene_key: key }];
          return sheet ? [sheet] : [];
        });
        sheets = [...drawn, ...saved.filter(s => !d.floors!.some(f => f.floor === s.floor))];
      }
      return { ...d, sheets };
    }),
  };
}

const GUIDES: Record<CadStep, { empty: string; prompt: string }> = {
  underlay: {
    empty: "まだ CAD の平面図がありません。下の手書き図面（写真・PDF）を取り込んで、CAD の平面図を起こせます。",
    prompt: "この案件の手書き図面（写真・PDF）を確認し、通り芯（grid）・壁（wall）・開口（door / window）・部屋（room）を plan_write または plan_patch で起こして plan_render で描いてください。読み取れない寸法は推測で埋めず、確認したい箇所を報告してください。",
  },
  plan: {
    empty: "平面図がまだありません。",
    prompt: "図面文書を plan_read で読み、検証の違反・注意と、部屋ごとの芯面積・床面積、Σ部屋と外壁輪の差を整理してください。",
  },
  axo: {
    empty: "立体（3D）がまだありません。",
    prompt: "plan_render view=\"axo\" で一番上の階までを積んだ立体を描き、壁の高さ・張り出し・吹抜の扱いで気になる点を報告してください。",
  },
  elevation: {
    empty: "展開図がまだありません。",
    prompt: "部屋を選んで plan_unfold で展開図を起こすか、実測メモがあれば面ごとに書き起こして plan_render view=\"elev\" で描いてください。仮置きの値は仮のまま残してください。",
  },
  quantities: {
    empty: "数量は図ではなく、積算の明細行へ渡す数値です。結果は積算パッケージの数量拾いで確認します。",
    prompt: "展開図から plan_quantities で数量を出してください。finish（仕上の範囲）と keep（残す建具）が書かれていない面は行にせず、問いとして返してください。",
  },
  export: {
    empty: "清書はこの案件の GFP フォルダへ書き出します。書き出したファイルは成果品・納品からも辿れるようにします。",
    prompt: "plan_export format=\"pdf\" で平面図と展開図を A3 の PDF に清書し、必要なら dxf / glb も書き出して、書き出したファイルのパスを報告してください。",
  },
};
export const stepPrompt = (step: CadStep): string => GUIDES[step].prompt;
export const stepEmptyText = (step: CadStep): string => GUIDES[step].empty;

export const hasViewingHeader = (text: string): boolean => /^\[[^\]\n]+の閲覧対象\]\n/.test(text);

export function cadMessage(text: string, projectId: string, documentPath: string | null, step: CadStep): string {
  if (hasViewingHeader(text)) return text;
  const label = CAD_STEPS.find(s => s.id === step)!.label;
  const document = documentPath ?? "未作成（plan_write で作ってから作業する）";
  return `[CADの閲覧対象]\n案件ID: ${projectId}\n図面文書: ${document}\nSTEP: ${label}\n図面文書は上記のパスで確認し、その写しへ切り替えないでください。画面移動は図面の確定・完了を意味しません。\n\n${text}`;
}

export function appendMention(previous: string, line: (elsewhere: boolean) => string, document: string | null, standalone: string, current: string | null): string {
  if (!previous.trim()) return `${standalone}\n`;
  const viewing = hasViewingHeader(previous) ? previous.match(/^図面文書: (.*)$/m)?.[1] ?? null : current;
  const reference = line(document !== viewing);
  if (previous.split("\n").includes(reference)) return previous;
  return `${previous.replace(/\n+$/, "")}\n${reference}\n`;
}


export function roomsWithoutElevation(floor: PlanFloorReport): string[] {
  const linked = new Set((floor.elevations ?? []).map(e => e.room).filter((r): r is string => r != null));
  return floor.rooms.filter(r => !linked.has(r.name)).map(r => r.name);
}

export type UnlinkedElevation = { name: string; reason: "room なし" | "平面に無い部屋" };
export function unlinkedElevations(floor: PlanFloorReport): UnlinkedElevation[] {
  const rooms = new Set(floor.rooms.map(r => r.name));
  return (floor.elevations ?? []).flatMap((e): UnlinkedElevation[] =>
    e.room == null ? [{ name: e.name, reason: "room なし" }]
    : !rooms.has(e.room) ? [{ name: e.name, reason: "平面に無い部屋" }] : []);
}

export function roomLinkLabel(floor: PlanFloorReport, room: string | null): string {
  if (room == null) return "平面と紐付かない";
  return floor.rooms.some(r => r.name === room) ? `部屋: ${room}` : `部屋: ${room}（平面に無い部屋）`;
}

export function keepLabel(keep: boolean | null): string {
  return keep == null ? "keep 未記入" : keep ? "残す" : "交換";
}

export function areaGap(floor: PlanFloorReport): number | null {
  return floor.floor_area_m2 == null ? null : floor.floor_area_m2 - floor.rooms_area_m2;
}

export const formatM2 = (value: number): string => `${value.toFixed(2)} ㎡`;
export const formatMm = (value: number): string => `${Math.round(value).toLocaleString("ja-JP")} mm`;

export const EXPORT_FORMATS = [
  { kind: "pdf", label: "清書 PDF（A3）" },
  { kind: "dxf", label: "DXF（AutoCAD / Jw_cad）" },
  { kind: "glb", label: "GLB（3D）" },
] as const;
export type ExportFormat = typeof EXPORT_FORMATS[number]["kind"];
export const exportLabel = (kind: PlanExport["kind"]): string =>
  EXPORT_FORMATS.find(f => f.kind === kind)?.label ?? (kind === "json" ? "JSON（cad-core）" : kind.toUpperCase());

/** 下図: 資料の PDF の頁を階に敷く。縮尺は検出に任せる。依頼文は、候補を `grid` / `wall` として自動で確定しないよう Agent に頼む。 */
export function tracePrompt(pdf: string, page: number, floor: string): string {
  return `資料 "${pdf}" の ${page} 頁を plan_trace pdf="${pdf}" page=${page} floor="${floor}" で下図にしてください。検出した縮尺、壁候補の本数、寸法の列から出た通り芯の候補を報告してください。縮尺が検出できなければ、図面の表記（S=1:xx）を読むか私に聞いてから scale を渡してください（推測で入れない）。候補を文書に自動で確定しないでください。`;
}

export function unfoldPrompt(floor: string, room: string): string {
  return `${floor} の部屋 "${room}" の展開図を plan_unfold floor="${floor}" room="${room}" で起こしてください。天井高（height）は矩計図・仕上表に書いてあればその値、無ければ私に聞いてください（推測で入れない）。`;
}

export function quantitiesPrompt(floor: string, elevation: string): string {
  return `${floor} の展開図 "${elevation}" から plan_quantities で数量を出してください。finish（仕上の範囲）と keep（残す建具）が書かれていない面・建具は行にせず、何を決めれば行になるかを問いとして返してください。`;
}

export function quantitiesHandoffPrompt(floor?: string, elevation?: string): string {
  const target = floor && elevation ? `${floor} の展開図 "${elevation}"` : "この図面文書の展開図";
  return `${target} から plan_quantities で出した数量候補を、積算案の明細へ引き継いでください。GetSession で対象の積算案と保存版を照合し、basis（数量の式）と assumptions（推定の理由）は note に原文で残してください。数量の assumed を確認回答なしに昇格せず、単価未定の行は 0 円で埋めずに私に聞くか仮置き（price_basis.confidence=placeholder）と明示してください。`;
}

export function exportPrompt(kind: ExportFormat): string {
  const what = kind === "pdf" ? "平面図と展開図を A3 の PDF に清書" : kind === "dxf" ? "DXF（AutoCAD / Jw_cad 向け）に書き出" : "GLB（3D）に書き出";
  return `plan_export format="${kind}" で${what}し、書き出したファイルのパスを報告してください。`;
}


export function sketchFiles(files: readonly SourceFile[] | null | undefined): SourceFile[] {
  if (!files?.length) return [];
  return files
    .filter(f => f.kind === "image" || f.kind === "pdf")
    .slice()
    .sort((a, b) => (b.mtime_ms - a.mtime_ms) || ((a.kind === "image" ? 0 : 1) - (b.kind === "image" ? 0 : 1)) || a.path.localeCompare(b.path, "ja-JP"));
}

export function nextSketchFilename(
  existingPaths: readonly string[],
  currentPath?: string | null,
  floor = "1F",
  extOverride?: string | null,
): string {
  const stripExt = (p: string) => {
    const slash = p.lastIndexOf("/");
    const dot = p.lastIndexOf(".");
    return dot > slash + 1 ? p.slice(0, dot) : p;
  };
  const normKey = (p: string) => p.toLowerCase();
  const taken = new Set(existingPaths.map(normKey));
  const takenStems = new Set(existingPaths.map(p => normKey(stripExt(p))));
  const isTaken = (candidate: string) => taken.has(normKey(candidate)) || takenStems.has(normKey(stripExt(candidate)));
  const pickedExt = (raw: string): string => {
    const t = raw.trim();
    const slash = Math.max(t.lastIndexOf("/"), t.lastIndexOf("\\"));
    const base = slash >= 0 ? t.slice(slash + 1) : t;
    const dot = base.lastIndexOf(".");
    if (dot <= 0) return "";
    const e = base.slice(dot).toLowerCase();
    return e === ".heic" || e === ".heif" ? ".jpg" : e;
  };
  const safeFloor = floor.trim() || "1F";
  if (!currentPath?.trim()) {
    const ext = extOverride != null ? pickedExt(extOverride) : ".jpg";
    for (let n = 1; n < 10_000; n++) {
      const candidate = `sketch-${safeFloor}-${String(n).padStart(3, "0")}${ext}`;
      if (!isTaken(candidate)) return candidate;
    }
    return `sketch-${safeFloor}-001${ext}`;
  }
  const trimmed = currentPath.trim();
  const slash = trimmed.lastIndexOf("/");
  const dir = slash >= 0 ? trimmed.slice(0, slash + 1) : "";
  const base = slash >= 0 ? trimmed.slice(slash + 1) : trimmed;
  const dot = base.lastIndexOf(".");
  const stem = dot > 0 ? base.slice(0, dot) : base;
  const rawDefaultExt = dot > 0 ? base.slice(dot) : ".jpg";
  const defaultExt = /^\.(heic|heif)$/i.test(rawDefaultExt) ? ".jpg" : rawDefaultExt;
  const ext = extOverride != null ? pickedExt(extOverride) : defaultExt;

  const numbered = stem.match(/^(.*?)([-_ (]?)(\d+)(\)?)$/);
  if (numbered) {
    const [, prefix, sep, digits, close] = numbered;
    const width = digits.length;
    let num = Number.parseInt(digits, 10) + 1;
    for (let i = 0; i < 10_000; i++, num++) {
      const candidate = `${dir}${prefix}${sep}${String(num).padStart(width, "0")}${close}${ext}`;
      if (!isTaken(candidate)) return candidate;
    }
  }
  for (let num = 2; num < 10_000; num++) {
    const candidate = `${dir}${stem}-${String(num).padStart(3, "0")}${ext}`;
    if (!isTaken(candidate)) return candidate;
  }
  return `${dir}${stem}-002${ext}`;
}

export function importedSketchPath(
  existingPaths: readonly string[],
  currentPath: string | null | undefined,
  floor = "1F",
  pickedFileName = "sketch.jpg",
): string {
  return nextSketchFilename(existingPaths, currentPath, floor, pickedFileName);
}

export type GridModuleMm = 910 | 1000 | null;

export function sketchRetakePrompt(
  file: string,
  floor: string,
  hasExistingFloor: boolean,
  gridModuleMm: GridModuleMm = null,
): string {
  const targetFloor = floor.trim() || "1F";
  const isPdf = /\.pdf$/i.test(file);
  const readHow = isPdf
    ? `資料 "${file}" を確認し（必要なら plan_trace pdf="${file}" page=1 floor="${targetFloor}" または視覚で確認）`
    : `手書き図面の資料 "${file}" を視覚で確認し`;
  const gridClause = gridModuleMm === 910
    ? "通り芯の基準グリッドは 910 mm（尺モジュール）を前提にしてください。"
    : gridModuleMm === 1000
    ? "通り芯の基準グリッドは 1000 mm（メーターモジュール）を前提にしてください。"
    : "";
  if (!hasExistingFloor) {
    return `${readHow}、階 "${targetFloor}" の通り芯（grid）・壁（wall）・開口（door / window）・部屋（room）を plan_write または plan_patch で起こして plan_render floor="${targetFloor}" で描いてください。${gridClause ? `${gridClause}` : ""}読み取れない寸法は推測で埋めず、確認したい箇所を報告してください。`;
  }
  return `${readHow}、現在の図面文書（plan_read）の階 "${targetFloor}" と見比べて、手書きで追記・修正された差分だけを plan_patch で反映し、plan_render floor="${targetFloor}" で描き直してください。${gridClause ? `${gridClause}` : ""}変えていない壁や部屋はそのまま保ち、読み取れない寸法は推測で埋めずに確認したい箇所を報告してください。`;
}

export function elevationSketchPrompt(file: string, floor: string, room?: string | null): string {
  const targetFloor = floor.trim() || "1F";
  const roomTarget = room?.trim() ? `部屋 "${room.trim()}"（room="${room.trim()}"）` : "書かれている室名";
  return `実測メモの資料 "${file}" を視覚で確認し、${targetFloor} の${roomTarget}の展開図（elevation）に source="${file}" を添えて plan_patch で反映し、plan_render floor="${targetFloor}" view="elev" で描いてください。すでに同じ室の展開図があれば撮り直しの差分だけを更新し、書いていない区間は #null、仮置きの値は guess、判読できない注記は check=#true のまま残して、要確認（to_confirm）を報告してください（推測で埋めない）。`;
}

export type CadDocumentSummary = {
  floorCount: number;
  roomCount: number;
  elevationCount: number;
  toConfirmCount: number;
  errorCount: number;
  warningCount: number;
  exportCount: number;
  historySteps: number | null;
};

export function cadDocumentSummary(doc: PlanDocument | null): CadDocumentSummary | null {
  if (!doc) return null;
  const floors = doc.report?.floors ?? [];
  const elevations = floors.flatMap(f => f.elevations ?? []);
  return {
    floorCount: floors.length,
    roomCount: floors.reduce((sum, f) => sum + f.rooms.length, 0),
    elevationCount: elevations.length,
    toConfirmCount: elevations.reduce((sum, e) => sum + e.to_confirm.length + (e.quantity_scope?.to_confirm.length ?? 0), 0),
    errorCount: doc.report?.errors.length ?? 0,
    warningCount: doc.report?.warnings.length ?? 0,
    exportCount: doc.exports?.length ?? 0,
    historySteps: doc.history ? doc.history.total : null,
  };
}

export function sketchActionLabel(hasExistingFloor: boolean): string {
  return hasExistingFloor ? "手書き・撮り直しを反映（チャットで頼む）" : "手書き図面からCADを起こす（チャットで頼む）";
}

export function cadQuickAction(
  files: readonly SourceFile[] | null | undefined,
  doc: PlanDocument | null,
  floor = "1F",
): { label: string; step: CadStep; prompt: string } {
  const floors = doc?.report?.floors ?? [];
  if (floors.length > 0) {
    return {
      label: "図面の検証・要確認を整理する（チャットで頼む）",
      step: "plan",
      prompt: stepPrompt("plan"),
    };
  }
  const latest = sketchFiles(files)[0];
  return {
    label: "手書き図面・資料からCADを起こす（チャットで頼む）",
    step: "underlay",
    prompt: latest ? sketchRetakePrompt(latest.path, floor, false) : stepPrompt("underlay"),
  };
}
