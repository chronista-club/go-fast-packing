import { exportPrompt, hasViewingHeader, type ExportFormat } from "../apps/cad/workspace";
import type { SessionFacts } from "../apps/estimate/phases";

export const formatSize = (bytes: number): string =>
  `${Math.max(1, Math.round(bytes / 1024)).toLocaleString("ja-JP")} KB`;

export function resolveDeliverySessionId(
  sessions: readonly SessionFacts[],
  selectedId: string | null | undefined,
): string | null {
  if (selectedId && sessions.some(s => s.id === selectedId)) return selectedId;
  return sessions[0]?.id ?? null;
}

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

export function deliveryExportPrompt(documentPath: string, kind: ExportFormat): string {
  return `図面文書 "${documentPath}" について、${exportPrompt(kind)}`;
}

export function estimateCsvPrompt(session: Pick<SessionFacts, "id" | "project_name" | "revision">): string {
  const name = session.project_name || session.id;
  return `積算案「${name}」（積算案ID: ${session.id}、保存版: ${session.revision}）の明細と要確定項目を確認し、現在の保存版の納品 CSV を案件フォルダの GFP/ へ出力してください。`;
}
