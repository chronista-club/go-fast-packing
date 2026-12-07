// design 39: 画面のコマンドの依頼と応答。照合・時間切れ・遅れて届いた結果・プレビューの寿命を、DOM 無しで確かめる。
import { describe, expect, test } from "bun:test";
import type { EditCommand, PlanPreview } from "./edit";
import { begin, documentChanged, DOCUMENT_CHANGED, editReply, IDLE, previewReply, timedOut, type Attempt, type EditSession } from "./edit-session";

const command: EditCommand = { op: "set_wall", floor: "1F", name: "W1", thickness: 180, kind: null };
const ask = (kind: Attempt["kind"], request_id = "r1", project_id = "p1"): Attempt => ({ kind, request_id, project_id, document: "GFP/plan.gfp", ...(kind === "preview" || kind === "adopt" ? { command } : {}) });
const preview = (document = "GFP/plan.gfp"): PlanPreview => ({
  document, base_version: "v1", command: { op: "set_wall", floor: "1F", name: "W1", thickness: 999, kind: null }, summary: "s",
  report: { errors: [], warnings: [], floors: [] }, floors: [], orbit: null,
});
const showing: EditSession = { ...IDLE, preview: preview() };

describe("依頼を始める・時間切れ", () => {
  test("始めると待つ印が付き、前の知らせは消える", () => {
    const s = begin({ ...IDLE, status: { text: "前", error: true } }, ask("preview"));
    expect(s.attempt?.request_id).toBe("r1");
    expect(s.status).toBeNull();
  });

  test("プレビューの時間切れは取り直しを促し、控えない", () => {
    const s = timedOut(begin(IDLE, ask("preview")), "r1");
    expect(s.attempt).toBeNull();
    expect(s.late).toBeNull();
    expect(s.status).toEqual({ text: "プレビューの応答がありませんでした。もう一度プレビューしてください。", error: true });
  });

  test("書く依頼の時間切れは、書けたか分からないと伝え、遅れて届いたときのために控える", () => {
    for (const kind of ["adopt", "undo", "redo"] as const) {
      const s = timedOut(begin(IDLE, ask(kind)), "r1");
      expect(s.attempt).toBeNull();
      expect(s.late?.kind).toBe(kind);
      expect(s.status?.text).toContain("書けたか");
    }
  });

  test("待っていない依頼の時間切れは何もしない", () => {
    const s = begin(IDLE, ask("preview", "r2"));
    expect(timedOut(s, "r1")).toBe(s);
  });
});

describe("プレビューの応答", () => {
  test("待っている依頼の応答だけを使い、コマンドは依頼したものにする", () => {
    const { session, accepted } = previewReply(begin(IDLE, ask("preview")), { project_id: "p1", request_id: "r1", error: null, preview: preview() });
    expect(session.attempt).toBeNull();
    expect(accepted?.command).toEqual(command);
    expect(session.preview).toBe(accepted);
  });

  test("別の依頼・別の案件・プレビューでない依頼の応答は使わない", () => {
    const s = begin(IDLE, ask("preview"));
    for (const reply of [
      { project_id: "p1", request_id: "other", error: null, preview: preview() },
      { project_id: "p2", request_id: "r1", error: null, preview: preview() },
    ]) expect(previewReply(s, reply)).toEqual({ session: s, accepted: null });
    const adopting = begin(IDLE, ask("adopt"));
    expect(previewReply(adopting, { project_id: "p1", request_id: "r1", error: null, preview: preview() }).accepted).toBeNull();
    expect(previewReply(IDLE, null).session).toBe(IDLE);
  });

  test("失敗・空・別の文書のプレビューは見せず、理由を出す", () => {
    const s = begin(IDLE, ask("preview"));
    expect(previewReply(s, { project_id: "p1", request_id: "r1", error: "対象が無い", preview: null }).session.status?.text).toBe("プレビューできませんでした: 対象が無い");
    expect(previewReply(s, { project_id: "p1", request_id: "r1", error: null, preview: null }).session.status?.text).toBe("プレビューできませんでした: 応答が空でした");
    const other = previewReply(s, { project_id: "p1", request_id: "r1", error: null, preview: preview("GFP/other.gfp") });
    expect(other.accepted).toBeNull();
    expect(other.session.status?.text).toContain("対象が依頼と違いました");
    expect(other.session.attempt).toBeNull();
  });
});

describe("採用・取り消し・やり直しの結果", () => {
  test("成功は種類ごとの知らせを出し、プレビューを外す", () => {
    for (const [kind, text] of [["adopt", "採用しました"], ["undo", "取り消しました"], ["redo", "やり直しました"]] as const) {
      const { session, done } = editReply(begin(showing, ask(kind)), { project_id: "p1", request_id: "r1", error: null });
      expect(done).toEqual({ attempt: ask(kind), ok: true });
      expect(session.attempt).toBeNull();
      expect(session.preview).toBeNull();
      expect(session.status).toEqual({ text: expect.stringContaining(text), error: false });
    }
  });

  test("版の違いは種類ごとに言い分ける。ほかの失敗は理由をそのまま", () => {
    const adopt = editReply(begin(IDLE, ask("adopt")), { project_id: "p1", request_id: "r1", error: "版が違う", conflict: true });
    expect(adopt.done?.ok).toBe(false);
    expect(adopt.session.status?.text).toBe("図面文書が先に書き換えられていたので、書いていません。今の形を確かめてから、もう一度プレビューしてください（版が違う）。");
    const undo = editReply(begin(IDLE, ask("undo")), { project_id: "p1", request_id: "r1", error: "版が違う", conflict: true });
    expect(undo.session.status?.text).toContain("取り消していません");
    const redo = editReply(begin(IDLE, ask("redo")), { project_id: "p1", request_id: "r1", error: "版が違う", conflict: true });
    expect(redo.session.status?.text).toContain("やり直していません");
    const other = editReply(begin(IDLE, ask("adopt")), { project_id: "p1", request_id: "r1", error: "検証に通らない" });
    expect(other.session.status).toEqual({ text: "採用できませんでした: 検証に通らない", error: true });
  });

  test("別の依頼・別の案件・プレビューの依頼の結果は使わない", () => {
    const s = begin(IDLE, ask("adopt"));
    expect(editReply(s, { project_id: "p1", request_id: "other", error: null })).toEqual({ session: s, done: null });
    expect(editReply(s, { project_id: "p2", request_id: "r1", error: null })).toEqual({ session: s, done: null });
    const previewing = begin(IDLE, ask("preview"));
    expect(editReply(previewing, { project_id: "p1", request_id: "r1", error: null }).done).toBeNull();
  });

  test("時間切れの後に届いた結果も受け取る。今の依頼の印には触らない", () => {
    let s = timedOut(begin(showing, ask("adopt", "r1")), "r1");
    // その後、別のプレビューを頼んでいる。
    s = begin(s, ask("preview", "r2"));
    const { session, done } = editReply(s, { project_id: "p1", request_id: "r1", error: null });
    expect(done?.ok).toBe(true);
    expect(session.attempt?.request_id).toBe("r2");
    expect(session.late).toBeNull();
    expect(session.status?.text).toContain("採用しました");
    // 別の案件の遅れた結果は使わない。
    const other = timedOut(begin(IDLE, ask("adopt", "r1", "p1")), "r1");
    expect(editReply(other, { project_id: "p2", request_id: "r1", error: null }).done).toBeNull();
  });

  test("遅れて届いた採用の結果は、その間に見せていたプレビューを外す（書いた後の版とずれるため）", () => {
    let s = timedOut(begin(showing, ask("adopt", "r1")), "r1");
    s = { ...s, preview: preview() };
    expect(editReply(s, { project_id: "p1", request_id: "r1", error: null }).session.preview).toBeNull();
  });

  test("採用を控えたまま次のプレビューが時間切れになっても、採用の控えは残る", () => {
    let s = timedOut(begin(showing, ask("adopt", "r1")), "r1");
    s = timedOut(begin(s, ask("preview", "r2")), "r2");
    expect(s.late?.request_id).toBe("r1");
    expect(editReply(s, { project_id: "p1", request_id: "r1", error: null }).done?.ok).toBe(true);
  });
});

describe("図面文書の版が変わったとき", () => {
  test("プレビューを外し、そう知らせる", () => {
    const s = documentChanged(showing);
    expect(s.preview).toBeNull();
    expect(s.status).toEqual({ text: DOCUMENT_CHANGED, error: true });
  });

  test("採用の結果を待っている間（時間切れで控えている間も）は、自分の採用が書いたので知らせない", () => {
    const waiting = documentChanged(begin(showing, ask("adopt")));
    expect(waiting.preview).toBeNull();
    expect(waiting.status).toBeNull();
    const late = timedOut(begin(showing, ask("adopt")), "r1");
    const after = documentChanged(late);
    expect(after.preview).toBeNull();
    expect(after.status).toBe(late.status);
    // 取り消しを待っている間は知らせる（プレビューを出したまま取り消すことは無いが、決まりとして）。
    expect(documentChanged(begin(showing, ask("undo"))).status?.text).toBe(DOCUMENT_CHANGED);
  });

  test("プレビューが無ければ何もしない", () => {
    expect(documentChanged(IDLE)).toBe(IDLE);
  });
});
