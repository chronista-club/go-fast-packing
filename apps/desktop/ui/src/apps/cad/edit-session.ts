/**
 * 画面のコマンドの依頼と応答（design 39 単位 3c・3d）。すべて純関数の状態遷移。
 *
 * CAD の作業場は、プレビュー・採用・取り消し・やり直しを native に頼み、応答を依頼と照合して受け取る。その照合と、時間切れ、
 * 遅れて届いた結果、プレビューの寿命、知らせる文言をここに集める。IPC の送受信・timer・選択の書き換えは呼ぶ側（`CadWorkspace`）が持つ。
 */
import type { EditCommand, PlanEditEvent, PlanPreview, PlanPreviewEvent } from "./edit";

/** 頼んだ依頼。応答は種類・依頼の ID・案件で照合する */
export interface Attempt {
  kind: "preview" | "adopt" | "undo" | "redo";
  request_id: string;
  project_id: string;
  document: string;
  command?: EditCommand;
  /** 採用するプレビューが足す開口の名前（native の `added`）。採用が書けたら、この開口を選ぶ */
  added?: string | null;
}
/** 画面に出す知らせ。error なら role="alert" */
export interface EditStatus { text: string; error: boolean }

export interface EditSession {
  /** 応答を待っている依頼。あれば、ほかの依頼は出せない */
  attempt: Attempt | null;
  /** 時間切れにした書く依頼（採用・取り消し・やり直し）。native は書けていることがあり、後から結果が届いたら受け取る */
  late: Attempt | null;
  /** 見せているプレビュー（まだ図面文書に書いていない形） */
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

/** 依頼を始めた。前の知らせは消す */
export function begin(session: EditSession, attempt: Attempt): EditSession {
  return { ...session, attempt, status: null };
}

/**
 * 応答が来ないまま時間切れになった。待っている依頼でなければ何もしない。
 * プレビューは書かないので取り直しを促す。書く依頼は、書けたか分からないと伝え、遅れて届いたときのために控える。
 */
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

/**
 * プレビューの応答。待っているプレビューの依頼のものだけを使う。依頼した文書のプレビューだけを見せ、コマンドは依頼したもの（画面が作った値）を持つ。
 * `accepted` は見せることにしたプレビュー（呼ぶ側が、足した開口の名前を控えるのに使う）。
 */
export function previewReply(session: EditSession, reply: PlanPreviewEvent | null | undefined): { session: EditSession; accepted: PlanPreview | null } {
  const a = mine(session.attempt, reply, ["preview"]);
  if (!a || !reply) return { session, accepted: null };
  const idle = { ...session, attempt: null };
  if (reply.error || !reply.preview) return { session: { ...idle, status: { text: `プレビューできませんでした: ${reply.error ?? "応答が空でした"}`, error: true } }, accepted: null };
  if (reply.preview.document !== a.document) return { session: { ...idle, status: { text: "プレビューの対象が依頼と違いました。もう一度プレビューしてください。", error: true } }, accepted: null };
  const accepted = { ...reply.preview, command: a.command! };
  return { session: { ...idle, preview: accepted }, accepted };
}

/**
 * 採用・取り消し・やり直しの結果。待っている依頼のものか、時間切れにして控えた依頼のもの（遅れて届いた）を受け取る。
 * 遅れて届いた結果は、今の依頼の印には触らない。`done` は受け取った結果（成功なら ok）。ほかの依頼や案件の結果なら null。
 */
export function editReply(session: EditSession, reply: PlanEditEvent | null | undefined): { session: EditSession; done: { attempt: Attempt; ok: boolean } | null } {
  const current = mine(session.attempt, reply, ["adopt", "undo", "redo"]);
  const delayed = !current && session.late && reply && session.late.request_id === reply.request_id && session.late.project_id === reply.project_id ? session.late : null;
  const a = current ?? delayed;
  if (!a || !reply || a.kind === "preview") return { session, done: null };
  const base = { ...session, attempt: current ? null : session.attempt, late: null, preview: null };
  if (reply.error) {
    // 版の違い: 画面が見ていた版と、今の図面文書が違った。何も書いていない。今の形は、先に配り直されている。
    const conflict = a.kind === "adopt"
      ? "図面文書が先に書き換えられていたので、書いていません。今の形を確かめてから、もう一度プレビューしてください"
      : `図面文書が先に書き換えられていたので、${a.kind === "undo" ? "取り消して" : "やり直して"}いません。今の形と履歴を確かめてから、もう一度押してください`;
    const text = reply.conflict ? `${conflict}（${reply.error}）。` : `${ACTION[a.kind]}できませんでした: ${reply.error}`;
    return { session: { ...base, status: { text, error: true } }, done: { attempt: a, ok: false } };
  }
  return { session: { ...base, status: { text: DONE[a.kind], error: false } }, done: { attempt: a, ok: true } };
}

/**
 * 図面文書の版が、プレビューを作ったときと変わった。プレビューを外す。
 * 採用の結果を待っている間（時間切れで控えている間も）の版の変化は、その採用が書いたものなので知らせない。
 */
export function documentChanged(session: EditSession): EditSession {
  if (!session.preview) return session;
  const writing = session.attempt?.kind === "adopt" || session.late?.kind === "adopt";
  return { ...session, preview: null, status: writing ? session.status : { text: DOCUMENT_CHANGED, error: true } };
}
