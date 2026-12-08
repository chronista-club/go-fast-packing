import type { EditCommand, PlanEditEvent, PlanPreview, PlanPreviewEvent } from "./edit";

export interface Attempt {
  kind: "preview" | "adopt" | "undo" | "redo";
  request_id: string;
  project_id: string;
  document: string;
  command?: EditCommand;
  added?: string | null;
}
export interface EditStatus { text: string; error: boolean }

export interface EditSession {
  attempt: Attempt | null;
  late: Attempt | null;
  preview: PlanPreview | null;
  status: EditStatus | null;
}

export const IDLE: EditSession = { attempt: null, late: null, preview: null, status: null };

const ACTION: Record<Exclude<Attempt["kind"], "preview">, string> = { adopt: "採用", undo: "取り消し", redo: "やり直し" };
const DONE: Record<Exclude<Attempt["kind"], "preview">, string> = {
  adopt: "採用しました。図面文書に書き、履歴に 1 段足しました。",
  undo: "取り消しました。一つ前の版に戻しています。",
  redo: "やり直しました。一つ先の版に進めています。",
};
export const DOCUMENT_CHANGED = "図面文書が変わったので、プレビューを取り消しました。今の形を確かめてから、もう一度プレビューしてください。";

export function begin(session: EditSession, attempt: Attempt): EditSession {
  return { ...session, attempt, status: null };
}

export function timedOut(session: EditSession, requestId: string): EditSession {
  const a = session.attempt;
  if (a?.request_id !== requestId) return session;
  return {
    ...session,
    attempt: null,
    late: a.kind === "preview" ? session.late : a,
    status: { text: a.kind === "preview" ? "プレビューの応答がありませんでした。もう一度プレビューしてください。" : "応答がありませんでした。図面文書に書けたかは、履歴と図で確かめてください。", error: true },
  };
}

const mine = (a: Attempt | null, reply: { project_id: string; request_id: string } | null | undefined, kinds: Attempt["kind"][]) =>
  a && reply && kinds.includes(a.kind) && a.request_id === reply.request_id && a.project_id === reply.project_id ? a : null;

export function previewReply(session: EditSession, reply: PlanPreviewEvent | null | undefined): { session: EditSession; accepted: PlanPreview | null } {
  const a = mine(session.attempt, reply, ["preview"]);
  if (!a || !reply) return { session, accepted: null };
  const idle = { ...session, attempt: null };
  if (reply.error || !reply.preview) return { session: { ...idle, status: { text: `プレビューできませんでした: ${reply.error ?? "応答が空でした"}`, error: true } }, accepted: null };
  if (reply.preview.document !== a.document) return { session: { ...idle, status: { text: "プレビューの対象が依頼と違いました。もう一度プレビューしてください。", error: true } }, accepted: null };
  const accepted = { ...reply.preview, command: a.command! };
  return { session: { ...idle, preview: accepted }, accepted };
}

export function editReply(session: EditSession, reply: PlanEditEvent | null | undefined): { session: EditSession; done: { attempt: Attempt; ok: boolean } | null } {
  const current = mine(session.attempt, reply, ["adopt", "undo", "redo"]);
  const delayed = !current && session.late && reply && session.late.request_id === reply.request_id && session.late.project_id === reply.project_id ? session.late : null;
  const a = current ?? delayed;
  if (!a || !reply || a.kind === "preview") return { session, done: null };
  const base = { ...session, attempt: current ? null : session.attempt, late: null, preview: null };
  if (reply.error) {
    const conflict = a.kind === "adopt"
      ? "図面文書が先に書き換えられていたので、書いていません。今の形を確かめてから、もう一度プレビューしてください"
      : `図面文書が先に書き換えられていたので、${a.kind === "undo" ? "取り消して" : "やり直して"}いません。今の形と履歴を確かめてから、もう一度押してください`;
    const text = reply.conflict ? `${conflict}（${reply.error}）。` : `${ACTION[a.kind]}できませんでした: ${reply.error}`;
    return { session: { ...base, status: { text, error: true } }, done: { attempt: a, ok: false } };
  }
  return { session: { ...base, status: { text: DONE[a.kind], error: false } }, done: { attempt: a, ok: true } };
}

export function documentChanged(session: EditSession): EditSession {
  if (!session.preview) return session;
  const writing = session.attempt?.kind === "adopt" || session.late?.kind === "adopt";
  return { ...session, preview: null, status: writing ? session.status : { text: DOCUMENT_CHANGED, error: true } };
}
