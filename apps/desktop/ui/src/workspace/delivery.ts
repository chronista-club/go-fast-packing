/**
 * 共通パッケージ「成果品・納品」（screen: "delivery"、spec/design 38・39 単位 4）の純関数。
 *
 * CAD の清書物（`GFP/<文書名>.pdf` / `.dxf` / `.glb` / `.json`）と、積算の条件付き確認版 CSV 出力・
 * 納品台帳（`GFP/estimate/deliveries.jsonl`）を一つの共通画面に束ねる。
 * 一覧にあることや出力操作は、検収済み・承認済みを意味しない。
 */
import { exportPrompt, hasViewingHeader, type ExportFormat } from "../apps/cad/workspace";
import type { SessionFacts } from "../apps/estimate/phases";

export const formatSize = (bytes: number): string =>
  `${Math.max(1, Math.round(bytes / 1024)).toLocaleString("ja-JP")} KB`;

/**
 * 出力・閲覧対象の積算案 ID を解決する（純関数）。
 * 明示選択された sessionId が案件の sessions に存在すればそれを保ち、無ければ先頭（最新更新）の案へ倒す。
 */
export function resolveDeliverySessionId(
  sessions: readonly SessionFacts[],
  selectedId: string | null | undefined,
): string | null {
  if (selectedId && sessions.some(s => s.id === selectedId)) return selectedId;
  return sessions[0]?.id ?? null;
}

/**
 * 相談文・通常送信文の先頭に `[成果品・納品の閲覧対象]` を添える（純関数）。
 * 既に `[…の閲覧対象]` 見出しがある文は二重包装しない。
 */
export function deliveryMessage(
  text: string,
  projectId: string,
  target?: { documentPath?: string | null; sessionId?: string | null },
): string {
  if (hasViewingHeader(text)) return text;
  const docLine = target?.documentPath !== undefined
    ? `\n図面文書: ${target.documentPath ?? "未作成（plan_write で作ってから作業する）"}`
    : "";
  const sessionLine = target?.sessionId !== undefined
    ? `\n積算案ID: ${target.sessionId ?? "未選択（案を確認してから作業する）"}`
    : "";
  return `[成果品・納品の閲覧対象]\n案件ID: ${projectId}${docLine}${sessionLine}\n画面移動やファイル一覧の表示は、検収済み・承認済みを意味しません。\n\n${text}`;
}

/** 図面文書を指定して `plan_export` を Agent に頼む相談文（純関数）。 */
export function deliveryExportPrompt(documentPath: string, kind: ExportFormat): string {
  return `図面文書 "${documentPath}" について、${exportPrompt(kind)}`;
}

/** 積算案を指定して現在の保存版の納品 CSV 出力を Agent に頼む相談文（純関数）。 */
export function estimateCsvPrompt(session: Pick<SessionFacts, "id" | "project_name" | "revision">): string {
  const name = session.project_name || session.id;
  return `積算案「${name}」（積算案ID: ${session.id}、保存版: ${session.revision}）の明細と要確定項目を確認し、現在の保存版の納品 CSV を案件フォルダの GFP/ へ出力してください。`;
}
