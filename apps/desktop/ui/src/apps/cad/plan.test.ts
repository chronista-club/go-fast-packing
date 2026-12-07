/** 図面パネルの純関数（docs/design/16-cad-plan.md）。 */
import { describe, expect, test } from "bun:test";
import { formatUpdated, keepSheet, pickSheet, planSheets, sheetAlt, sheetDocument, sheetLabel, svgDataUrl, tabLabel, type PlanSheet, type PlanView } from "./plan";
import { emptyProjectView, forgetProject, receivePlan } from "../../workspace/project-view";
import { gfpPlanMcpStatus, planDotClass, planRowLabel } from "../../integrations/agent-chat/echoes";

const sheet = (floor: string, path = `GFP/plan-${floor}.svg`): PlanSheet => ({ floor, path, mtime_ms: 1, svg: `<svg>${floor}</svg>` });
const view: PlanView = {
  documents: [
    { path: "GFP/plan.gfp", mtime_ms: 1, sheets: [sheet("1F"), sheet("2F")] },
    { path: "GFP/annex.gfp", mtime_ms: 1, sheets: [sheet("1F", "GFP/annex-1F.svg")] },
  ],
};

describe("plan sheets", () => {
  test("文書順・階順に並ぶ", () => {
    expect(planSheets(view).map((s) => s.path)).toEqual(["GFP/plan-1F.svg", "GFP/plan-2F.svg", "GFP/annex-1F.svg"]);
  });
  test("選んでいた図が残っていればそれ、無ければ最初", () => {
    expect(pickSheet(view, "GFP/plan-2F.svg")?.path).toBe("GFP/plan-2F.svg");
    expect(pickSheet(view, "GFP/annex-1F.svg")?.path).toBe("GFP/annex-1F.svg");
    expect(pickSheet(view, "GFP/plan-3F.svg")?.path).toBe("GFP/plan-1F.svg");
    expect(pickSheet(view, null)?.path).toBe("GFP/plan-1F.svg");
    expect(pickSheet({ documents: [] }, "GFP/plan-1F.svg")).toBeNull();
  });
  test("最初に見せるのは一番新しく更新した文書の図（名前順で先に来る写しではない）", () => {
    // 青葉邸（実機確認 2026-10-26）: Agent がパラペットを足す前に取った写し plan-before-parapet.gfp が名前順で先頭
    const backup = { path: "GFP/plan-before-parapet.gfp", mtime_ms: 1, sheets: [sheet("1F", "GFP/plan-before-parapet-1F.svg")] };
    const current = { path: "GFP/plan.gfp", mtime_ms: 2, sheets: [sheet("1F"), sheet("2F")] };
    expect(pickSheet({ documents: [backup, current] }, null)?.path).toBe("GFP/plan-1F.svg");
  });
});

describe("sheetDocument", () => {
  test("見出しは今見ている図の文書", () => {
    const backup = { path: "GFP/plan-before-parapet.gfp", mtime_ms: 1, sheets: [] };
    const current = { path: "GFP/plan.gfp", mtime_ms: 2, sheets: [sheet("1F")] };
    const v: PlanView = { documents: [backup, current] };
    expect(sheetDocument(v, pickSheet(v, null))?.path).toBe("GFP/plan.gfp");
    expect(sheetDocument(view, pickSheet(view, "GFP/annex-1F.svg"))?.path).toBe("GFP/annex.gfp");
  });
  test("図が無ければ一番新しく更新した文書、文書も無ければ null", () => {
    const v: PlanView = {
      documents: [
        { path: "GFP/a.gfp", mtime_ms: 1, sheets: [] },
        { path: "GFP/plan.gfp", mtime_ms: 3, sheets: [] },
        { path: "GFP/z.gfp", mtime_ms: 2, sheets: [] },
      ],
    };
    expect(sheetDocument(v, null)?.path).toBe("GFP/plan.gfp");
    expect(sheetDocument({ documents: [] }, null)).toBeNull();
  });
});

describe("tabLabel", () => {
  test("同じ階の図が別の文書にもあれば文書名を添える", () => {
    const [p1, p2, a1] = planSheets(view);
    expect(tabLabel(view, p1)).toBe("1F（plan）");
    expect(tabLabel(view, p2)).toBe("2F");
    expect(tabLabel(view, a1)).toBe("1F（annex）");
    const one: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [sheet("展開-和室")] }] };
    expect(tabLabel(one, planSheets(one)[0])).toBe("和室 展開図");
  });
});

describe("sheetAlt", () => {
  test("階は平面図、3D は建物の立体", () => {
    expect(sheetAlt("1F")).toBe("1F の平面図");
    expect(sheetAlt("3D")).toBe("建物の立体（アクソメ）");
    expect(sheetAlt("展開-和室")).toBe("和室 の展開図");
  });
});

describe("sheetLabel", () => {
  test("展開図は室名で、階と 3D はそのまま", () => {
    expect(sheetLabel("展開-和室")).toBe("和室 展開図");
    expect(sheetLabel("1F")).toBe("1F");
    expect(sheetLabel("3D")).toBe("3D");
    expect(sheetLabel("展開-")).toBe("展開-");
  });
});

describe("svgDataUrl", () => {
  test("UTF-8 の室名を base64 で往復できる", () => {
    const svg = '<svg xmlns="http://www.w3.org/2000/svg"><text>和室 9.94 ㎡</text></svg>';
    const url = svgDataUrl(svg);
    expect(url.startsWith("data:image/svg+xml;base64,")).toBe(true);
    const bin = atob(url.slice("data:image/svg+xml;base64,".length));
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    expect(new TextDecoder().decode(bytes)).toBe(svg);
  });
  test("更新時刻は HH:MM:SS", () => {
    expect(formatUpdated(Date.now())).toMatch(/^\d{2}:\d{2}:\d{2}$/);
  });
});

describe("project view", () => {
  test("gfp:plan を案件ごとに持ち、削除で捨てる", () => {
    let state = emptyProjectView();
    state = receivePlan(state, { project_id: "p1", view });
    expect(state.plans.get("p1")?.documents.length).toBe(2);
    state = receivePlan(state, { project_id: "p1", view: { documents: [] } });
    expect(state.plans.get("p1")?.documents.length).toBe(0);
    state = forgetProject(state, "p1");
    expect(state.plans.has("p1")).toBe(false);
  });

  test("集め始めた順の番号より古い配信は捨てる（後から届いた古い版で、新しい版を上書きしない）", () => {
    const v = (version: string): PlanView => ({ documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, version, sheets: [] }] });
    let state = emptyProjectView();
    state = receivePlan(state, { project_id: "p1", view: v("v2"), seq: 7 });
    // 番号 5 で集め始めた配信（v1 を読んだ）が、番号 7 の後に届いた。
    state = receivePlan(state, { project_id: "p1", view: v("v1"), seq: 5 });
    expect(state.plans.get("p1")?.documents[0].version).toBe("v2");
    // 新しい番号は受け取る。案件ごとに数える。
    state = receivePlan(state, { project_id: "p1", view: v("v3"), seq: 8 });
    expect(state.plans.get("p1")?.documents[0].version).toBe("v3");
    state = receivePlan(state, { project_id: "p2", view: v("w1"), seq: 1 });
    expect(state.plans.get("p2")?.documents[0].version).toBe("w1");
    // 番号の無い配信（番号を付ける前の native）は、今までどおり受け取る。
    state = receivePlan(state, { project_id: "p1", view: v("v0") });
    expect(state.plans.get("p1")?.documents[0].version).toBe("v0");
    // 案件を消したら、番号も忘れる（次に付け直した案件の小さい番号を捨てない）。
    state = forgetProject(state, "p1");
    state = receivePlan(state, { project_id: "p1", view: v("x1"), seq: 1 });
    expect(state.plans.get("p1")?.documents[0].version).toBe("x1");
  });
});

describe("図面 MCP 行", () => {
  test("header から gfp-plan の状態を引く", () => {
    expect(gfpPlanMcpStatus({ mcp: [{ name: "gfp-estimate", status: "connected" }, { name: "gfp-plan", status: "connected" }] } as never)).toBe("connected");
    expect(gfpPlanMcpStatus({ mcp: [{ name: "gfp-estimate", status: "connected" }] } as never)).toBeNull();
    expect(gfpPlanMcpStatus(null)).toBeNull();
  });
  test("バイナリの有無と生きた接続だけ言う", () => {
    expect(planRowLabel(null, null)).toBe("状態を確認中…");
    expect(planRowLabel({ credentialed: false, mode: "local", local_plan_binary: null }, null)).toContain("gfp-plan が見つかりません");
    expect(planDotClass({ credentialed: false, mode: "local", local_plan_binary: null }, null)).toBe("ng");
    const ok = { credentialed: false, mode: "local" as const, local_plan_binary: "/app/gfp-plan" };
    expect(planRowLabel(ok, "connected")).toBe("ローカル・接続中");
    expect(planDotClass(ok, "connected")).toBe("ok");
    expect(planRowLabel(ok, null)).toContain("案件フォルダ");
    expect(planDotClass(ok, null)).toBe("");
    expect(planDotClass(ok, "failed")).toBe("ng");
    expect(planRowLabel({ credentialed: true, mode: "live" }, null)).toContain("ローカル注入");
  });
});

// design 39 単位 3b: 見せる図を保つ。Agent が直す前に取った写し（届いた時点で一番新しい）へ移らない。
test("見せる図: 選んだ図 > いま見えている図 > 一番新しい文書。前からある文書が更新されて一番新しくなったら移る", () => {
  const sheet = (path: string) => ({ floor: "1F", path, mtime_ms: 1, svg: "<svg/>" });
  const mine = { path: "GFP/plan.gfp", mtime_ms: 5, sheets: [sheet("GFP/plan-1F.svg")] };
  const copy = { path: "GFP/plan-before-x.gfp", mtime_ms: 9, sheets: [sheet("GFP/plan-before-x-1F.svg")] };
  const both: PlanView = { documents: [copy, mine] };
  const seen = (...docs: { path: string; mtime_ms: number }[]) => new Map(docs.map(d => [d.path, d.mtime_ms]));
  // 見ていた図の文書は、図のパスから引く（この検査の図はどちらかの文書のもの）。
  const owner = (kept: string | null) => (kept == null ? null : kept.includes("before-x") ? copy.path : mine.path);
  const path = (view: PlanView, chosen: string | null, kept: string | null, before = seen()) => keepSheet(view, chosen, { sheet: kept, document: owner(kept) }, before)?.path ?? null;
  // 何も見ていなければ一番新しい文書の最初の図。
  expect(path(both, null, null)).toBe("GFP/plan-before-x-1F.svg");
  // 見えている図を保つ: 写しが新しく届いた（前の一覧に無い）だけでは移らない。
  expect(path(both, null, "GFP/plan-1F.svg", seen(mine))).toBe("GFP/plan-1F.svg");
  // 同じ内容の再配信（写しの時刻は変わらない）でも移らない。
  expect(path(both, null, "GFP/plan-1F.svg", seen(mine, copy))).toBe("GFP/plan-1F.svg");
  // 利用者が選んだ図は、一覧にあれば勝つ。一覧に無い（別の STEP で選んだ）なら、いま見えている図を保つ。
  expect(path(both, "GFP/plan-before-x-1F.svg", "GFP/plan-1F.svg", seen(mine, copy))).toBe("GFP/plan-before-x-1F.svg");
  expect(path(both, "GFP/plan-2F.svg", "GFP/plan-1F.svg", seen(mine))).toBe("GFP/plan-1F.svg");
  // 見えていた図が無くなれば、一番新しい文書へ。
  expect(path({ documents: [mine] }, null, "GFP/plan-before-x-1F.svg", seen(mine, copy))).toBe("GFP/plan-1F.svg");
  // 写しを見ているうちに、前からある文書が更新されて一番新しくなったら移る（選んでいないとき）。選んだ図なら留まる。
  const edited: PlanView = { documents: [copy, { ...mine, mtime_ms: 12 }] };
  expect(path(edited, null, "GFP/plan-before-x-1F.svg", seen(mine, copy))).toBe("GFP/plan-1F.svg");
  expect(path(edited, "GFP/plan-before-x-1F.svg", "GFP/plan-before-x-1F.svg", seen(mine, copy))).toBe("GFP/plan-before-x-1F.svg");
  expect(path({ documents: [] }, null, "GFP/plan-1F.svg")).toBeNull();
  // STEP を移ると、見ていた図は今の一覧に無い。一番新しい文書（写し）へ落とさず、見ていた文書の図を見せる。
  const solid = (doc: typeof mine, name: string) => ({ ...doc, sheets: [{ ...sheet(name), floor: "3D" }] });
  const axo: PlanView = { documents: [solid(copy, "GFP/plan-before-x-3D.svg"), solid(mine, "GFP/plan-3D.svg")] };
  expect(path(axo, "GFP/plan-1F.svg", "GFP/plan-1F.svg", seen(mine, copy))).toBe("GFP/plan-3D.svg");
  expect(path(axo, null, "GFP/plan-before-x-1F.svg", seen(mine, copy))).toBe("GFP/plan-before-x-3D.svg");
  // 見ていた文書に今の STEP の図が無ければ、一番新しい文書へ。
  expect(path({ documents: [solid(copy, "GFP/plan-before-x-3D.svg"), { ...mine, sheets: [] }] }, null, "GFP/plan-1F.svg", seen(mine, copy))).toBe("GFP/plan-before-x-3D.svg");
});
