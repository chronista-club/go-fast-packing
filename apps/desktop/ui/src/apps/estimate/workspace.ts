/** 積算v2の閲覧契約。STEPは業務成果の完了状態と分ける。design 24。 */
import type { ItemView, SessionView } from "./estimate";
import { hasViewingHeader } from "../cad/workspace";

export const ESTIMATE_STEPS = [
  {id:"documents",label:"資料確認",handoff:"使う資料と、読めた範囲・不足をそろえる"},
  {id:"assumptions",label:"前提整理",handoff:"対象範囲・仮条件・確認待ちを整理する"},
  {id:"strategy",label:"方針まとめ",handoff:"採用する条件と、拾う順序を共有する"},
  {id:"quantities",label:"数量拾い",handoff:"対象ごとの数量と出典・検算をたどる"},
  {id:"pricing",label:"金額算定",handoff:"数量に対する単価・包含範囲・金額を確認する"},
  {id:"review",label:"見積確認",handoff:"未確定の条件と、確認できた範囲をまとめる"},
] as const;
export type EstimateStep = typeof ESTIMATE_STEPS[number]["id"];
export const isEstimateStep = (value: unknown): value is EstimateStep => ESTIMATE_STEPS.some(s => s.id === value);
export interface DocumentRequest {project_id:string; session_id:string; revision:number; document_id:string; original:"adopted"|"current"; page:number; request_id:string}
export interface DocumentState {document_id:string; adopted:"available"|"unavailable"|"unrecorded"; current:"matching"|"changed"|"unknown"|"unavailable"; adopted_error:string|null; current_error:string|null}
export interface WorkspaceView {
  document_states?: DocumentState[];
  confirmation_state?: import("./confirmations").ConfirmationState | null;
  confirmation_error?: string | null;
  sessions: {id:string;project_name:string;revision:number}[];
  session: SessionView | null;
  error: string | null;
  versions?: {revision:number;updated_at:string;project_name:string}[];
  comparison?: SessionView | null;
  archived?: boolean;
  historical?: boolean;
}
export interface WorkspaceRequest {project_id:string;session_id:string|null;request_id:string;revision?:number|null;compare_revision?:number|null}
export interface WorkspaceEvent extends WorkspaceRequest {view:WorkspaceView}

export function matchesWorkspace(request: WorkspaceRequest | null, event: WorkspaceEvent): boolean {
  return request != null && request.project_id === event.project_id && request.session_id === event.session_id && request.request_id === event.request_id && (request.revision ?? null) === (event.revision ?? null) && (request.compare_revision ?? null) === (event.compare_revision ?? null);
}

/** 送信時点の閲覧対象。会話文から保存済み判定や画面操作を推測しない。 */
export function estimateMessage(text: string, projectId: string, sessionId: string | null, step: EstimateStep, historicalRevision?: number | null): string {
  // 画面から作った下書きは相談元を本文で示している。送信時の表示案で包み直さない（CAD の見出しも同じ、design 39）。
  if (hasViewingHeader(text)) return text;
  const guard = historicalRevision == null ? "" : `\n過去版 ${historicalRevision} を閲覧中です。この相談は読取専用です。現在の積算案を更新・採用・削除しないでください。`;
  const label = ESTIMATE_STEPS.find(s => s.id === step)!.label;
  return `[積算v2の閲覧対象]\n案件ID: ${projectId}\n積算案ID: ${sessionId ?? "未選択（案を確認してから作業する）"}\nSTEP: ${label}${guard}\n対象案は上記IDで確認し、更新日時が新しい別案へ切り替えないでください。画面移動は成果の採用・完了を意味しません。\n\n${text}`;
}

/** 同じ明細IDで比較する。名称が同じ別明細を合併しない。 */
export function compareVersions(before: SessionView, after: SessionView): {id:string;before?:ItemView;after?:ItemView}[] {
  const previous = new Map(before.items.map(item => [item.id,item]));
  const current = new Map(after.items.map(item => [item.id,item]));
  return [...new Set([...previous.keys(),...current.keys()])].flatMap(id => {
    const a = previous.get(id), b = current.get(id);
    return JSON.stringify(a) === JSON.stringify(b) ? [] : [{id,before:a,after:b}];
  });
}

/** 積算案が未作成または未選択のときに、資料から初版を作る相談文。 */
export function estimateInitialPrompt(projectName: string, fileCount: number): string {
  return `案件「${projectName || "現在の案件"}」の受領資料（${fileCount} ファイル）を確認し、積算案を作成して対象範囲・前提条件・明細の初版を整理してください。`;
}

/** 6STEP ごとの次の一手をチャットで頼む相談ボタン定義。 */
export function estimateStepQuickAction(step: EstimateStep): { label: string; prompt: string } {
  switch (step) {
    case "documents":
      return {
        label: "案件の資料を積算案へ束ねる（チャットで頼む）",
        prompt: "案件フォルダの受領資料と図面を確認し、この積算案に紐づける資料・読めた範囲・不足資料を整理して。",
      };
    case "assumptions":
      return {
        label: "前提条件と確認待ちを整理する（チャットで頼む）",
        prompt: "保存されている明細メモと確認事項から、対象範囲・仮条件・設計回答待ちの前提条件を整理して。",
      };
    case "strategy":
      return {
        label: "拾う順序と積算方針をまとめる（チャットで頼む）",
        prompt: "採用する前提条件にもとづき、工種ごとの拾う順序と積算方針をまとめて。",
      };
    case "quantities":
      return {
        label: "数量の出典と未確定項目を検算する（チャットで頼む）",
        prompt: "明細ごとの数量・単位・出典ページと数量の確度を確認し、未確定または出典未記録の項目を整理して。",
      };
    case "pricing":
      return {
        label: "単価と単価根拠・包含範囲を整理する（チャットで頼む）",
        prompt: "明細ごとの単価・基本料・単価根拠・包含範囲を確認し、未記録または0円の項目を整理して。",
      };
    case "review":
      return {
        label: "見積提出前の未解決事項を点検する（チャットで頼む）",
        prompt: "未回答の確認事項・仮条件・出典や単価根拠の未記録項目を点検し、確認版の記録に向けた要約をまとめて。",
      };
  }
}

// ---------------------------------------------------------------------------
// 積算案の状況サマリ・CAD 数量との照合相談文・要確認明細フィルター（純関数）
// ---------------------------------------------------------------------------

export type EstimateContextSummary = {
  totalAmount: number;
  documentCount: number;
  itemCount: number;
  confirmedCount: number;
  pendingItemCount: number;
  unresolvedConfirmationCount: number;
  flagCount: number;
};

/** 積算作業場の上部コンテキストバー（`.estimate-workspace-context`）に出す要約（純関数）。 */
export function estimateContextSummary(session: SessionView | null): EstimateContextSummary | null {
  if (!session) return null;
  const totalAmount = session.items.reduce((sum, item) => sum + item.amount, 0);
  const confirmedCount = session.items.filter(item => item.confidence === "confirmed").length;
  const pendingItemCount = session.items.length - confirmedCount;
  const unresolvedConfirmationCount = (session.confirmations ?? []).filter(
    c => !c.answer || c.answer.status !== "recorded",
  ).length;
  return {
    totalAmount,
    documentCount: session.documents.length,
    itemCount: session.items.length,
    confirmedCount,
    pendingItemCount,
    unresolvedConfirmationCount,
    flagCount: session.flags.length,
  };
}

/**
 * 数量拾い・金額算定 STEP で「要確認・未確定」として絞り込む明細か（純関数）。
 * - 確度が `confirmed` でない（旧共通確度・数量確度・単価根拠の確度のいずれか）
 * - 出典（`sources`）または単価根拠（`price_basis`）が未記録
 * - 保存金額（`amount`）が 0 円
 * - 前提の採用・訂正による要確認（`premiseTargetIds`）に含まれる
 */
export function itemNeedsAttention(item: ItemView, premiseTargetIds?: ReadonlySet<string>): boolean {
  if (premiseTargetIds?.has(item.id)) return true;
  if (item.confidence !== "confirmed") return true;
  if (item.quantity_confidence !== "confirmed") return true;
  if (!item.price_basis || item.price_basis.confidence !== "confirmed") return true;
  if (!item.sources.length) return true;
  if (item.amount === 0) return true;
  return false;
}

/** 数量拾い STEP から、CAD 図面文書（`plan.gfp`）の展開図数量（`plan_quantities`）を取り込む／照合する相談文。 */
export function cadQuantitiesImportPrompt(): string {
  return "この案件の図面文書（GFP/plan.gfp）の展開図から plan_quantities で数量候補を取得し、現在選択している積算案の明細と照合して反映してください。GetSession で対象の積算案と保存版を確認し、basis（数量の式）と assumptions（推定の理由）は note に原文で残してください。数量の assumed を確認回答なしに昇格せず、単価未定の行は 0 円で埋めずに私に聞くか仮置き（price_basis.confidence=placeholder）と明示してください。";
}
