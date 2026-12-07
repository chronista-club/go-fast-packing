/** 案件ごとのタスクと IPC 応答。永続化の正本は GFP/tasks.kdl。 */
import { currentDocument, type PlanView } from "../apps/cad/plan";
import type { PhaseFacts } from "../apps/estimate/phases";
import type { SourcesEvent } from "./sources";

export type ToolKind = "cad" | "estimate";
export type TaskStatus = "todo" | "doing" | "done";
export interface TaskSource { file: string; page: number; snapshot_id: string; sha256: string | null }
export interface TaskDraft {
  tool: ToolKind; title: string; instructions: string; status: TaskStatus;
  source: TaskSource | null; origin_task_id: string | null;
}
export interface WorkTask extends TaskDraft { id: string; created_at: string; updated_at: string }
export interface WorkflowData {
  ledger: { version: number; revision: number; tasks: WorkTask[] };
  gfp_dir: string;
  box_source: { folder_id: string; name: string; received_at: string } | null;
}
export interface WorkflowState { data: WorkflowData | null; pending: string | null; error: string | null }
export interface WorkflowEvent { project_id: string; request_id: string; data: WorkflowData | null; error: string | null }
export const emptyWorkflow = (): WorkflowState => ({data:null,pending:null,error:null});
export function receiveWorkflow(state: WorkflowState, projectId: string, event: WorkflowEvent): WorkflowState {
  if (event.project_id !== projectId || event.request_id !== state.pending) return state;
  return {data: event.error ? state.data : event.data, pending:null, error:event.error};
}
export function taskPrompt(task: WorkTask): string {
  const source = task.source;
  return [
    `この案件の${task.tool === "cad" ? "図面" : "積算"}タスク「${task.title}」を進めてください。`,
    `タスク ID: ${task.id}`, task.instructions,
    source ? `参照資料（案件フォルダからの相対パス）: ${source.file} / ${source.page} ページ。受領 ID: ${source.snapshot_id}、SHA-256: ${source.sha256 ?? "未取得"}。現在の資料と一致するか確認してください。` : "参照資料は未指定です。必要な資料を確認してください。",
    task.origin_task_id ? `引継ぎ元の図面タスク ID: ${task.origin_task_id}（作業ディレクトリ内の tasks.kdl 参照。KDLが読めない場合は停止して報告する）。` : "",
    task.tool === "cad" ? "成果物は案件の GFP/cad/（作業ディレクトリからは cad/）に保存し、作業内容と保存先を報告してください。利用できる図面ツールを確認し、実行できない操作は明示してください。" : "案件の積算 MCP を使って積算し、成果物は GFP/estimate/ と既存の納品規約に従って保存してください。図面から数量が確認できないものは要確認として残してください。",
    "資料原本を変更しないでください。成果物は指定された案件フォルダ内に保存してください。タスクの完了変更はこの依頼に含みません。",
  ].filter(Boolean).join("\n");
}

export interface ProjectFlowOverview {
  sources: { fileCount: number; sheetCount: number; label: string | null };
  cad: { documentCount: number; floorCount: number; roomCount: number; elevationCount: number; activeTaskCount: number };
  estimate: {
    sessionCount: number;
    primarySession: { id: string; projectName: string; revision: number; itemCount: number; pendingConfirmations: number } | null;
    activeTaskCount: number;
  };
  delivery: { cadExportCount: number; deliveryCount: number };
}

/** 案件ホームの4段階（資料 → CAD → 積算 → 成果品・納品）ダッシュボード集計。 */
export function projectFlowOverview(
  sources: SourcesEvent | null,
  plan: PlanView,
  facts: PhaseFacts | undefined,
  tasks: WorkTask[],
): ProjectFlowOverview {
  const snapshot = sources?.snapshot ?? null;
  const doc = currentDocument(plan);
  const reportFloors = doc?.report?.floors ?? [];
  const primary = facts?.sessions[0] ?? null;
  return {
    sources: {
      fileCount: snapshot?.files.length ?? facts?.sources?.files ?? 0,
      sheetCount: snapshot?.sheets.length ?? facts?.sources?.sheets ?? 0,
      label: snapshot?.label ?? facts?.sources?.label ?? null,
    },
    cad: {
      documentCount: plan.documents.length,
      floorCount: reportFloors.length || (doc?.sheets.length ?? 0),
      roomCount: reportFloors.reduce((n, f) => n + (f.rooms?.length ?? 0), 0),
      elevationCount: reportFloors.reduce((n, f) => n + (f.elevations?.length ?? 0), 0),
      activeTaskCount: tasks.filter(t => t.tool === "cad" && t.status !== "done").length,
    },
    estimate: {
      sessionCount: facts?.sessions.length ?? 0,
      primarySession: primary
        ? {
            id: primary.id,
            projectName: primary.project_name || "名称未設定",
            revision: primary.revision,
            itemCount: primary.item_count,
            pendingConfirmations: primary.pending_confirmations,
          }
        : null,
      activeTaskCount: tasks.filter(t => t.tool === "estimate" && t.status !== "done").length,
    },
    delivery: {
      cadExportCount: plan.documents.reduce((n, d) => n + (d.exports?.length ?? 0), 0),
      deliveryCount: facts?.deliveries.length ?? 0,
    },
  };
}

/** 案件ホームから資料の構成確認を頼む初手プロンプト。 */
export function sourcesQuickPrompt(projectName: string | null, fileCount: number, sheetCount: number): string {
  return `案件「${projectName || "現在の案件"}」の受領資料（ファイル ${fileCount} 件・図面シート ${sheetCount} 枚）を確認し、図面と見積資料の一覧・不足・次に進める作業を整理してください。`;
}
