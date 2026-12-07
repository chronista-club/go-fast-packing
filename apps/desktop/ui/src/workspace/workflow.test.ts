import { expect, test } from "bun:test";
import { applyPaneState, DEFAULT_SHELL, EMPTY_FACTS, isScreenKind } from "../apps/estimate/phases";

test("案件ホーム・CadTool・EstimateTool を同じ案件で復元できる", () => {
  for (const screen of ["project", "cad", "estimate-tool"] as const) {
    expect(isScreenKind(screen)).toBe(true);
    expect(applyPaneState(DEFAULT_SHELL, {project_id:"a",pane:{last_screen:screen}}, "a", EMPTY_FACTS).screen).toBe(screen);
  }
});

test("初めて開く案件はツールを選ぶホームから始める", () => {
  expect(applyPaneState(DEFAULT_SHELL, {project_id:"a",pane:null}, "a", EMPTY_FACTS).screen).toBe("project");
});

import { emptyWorkflow, projectFlowOverview, receiveWorkflow, sourcesQuickPrompt, taskPrompt, type WorkTask } from "./workflow";
import { EMPTY_PLAN } from "../apps/cad/plan";
const task: WorkTask = {id:"t1",tool:"cad",title:"平面図を確認",instructions:"壁芯寸法を確認する",status:"todo",source:{file:"意匠/平面.pdf",page:2,snapshot_id:"s1",sha256:"abc"},origin_task_id:null,created_at:"today",updated_at:"today"};
test("別案件と古い要求の応答を捨て、保存失敗でも読込済みデータを保つ", () => {
  const data = {ledger:{version:1,revision:2,tasks:[task]},gfp_dir:"/case/GFP",box_source:null};
  const state = {...emptyWorkflow(),data,pending:"r2"};
  const event = {project_id:"a",request_id:"r2",data:null,error:"競合しました"};
  expect(receiveWorkflow(state,"b",event)).toBe(state);
  expect(receiveWorkflow(state,"a",{...event,request_id:"r1"})).toBe(state);
  const failed = receiveWorkflow(state,"a",event);
  expect(failed.data).toBe(data);
  expect(failed.pending).toBeNull();
  expect(failed.error).toBe("競合しました");
  expect(receiveWorkflow(state,"a",{...event,error:null,data:{...data,ledger:{...data.ledger,revision:3}}}).data?.ledger.revision).toBe(3);
});
test("Agent への依頼は保存済みタスクの資料・版・成果物の置き場を引き継ぐ", () => {
  const prompt = taskPrompt(task);
  expect(prompt).toContain("平面図を確認");
  expect(prompt).toContain("意匠/平面.pdf");
  expect(prompt).toContain("2");
  expect(prompt).toContain("s1");
  expect(prompt).toContain("cad/");
  const handoff = taskPrompt({...task,tool:"estimate",origin_task_id:"t0"});
  expect(handoff).toContain("t0");
  expect(handoff).toContain("tasks.kdl");
  expect(handoff).toContain("KDLが読めない場合は停止して報告する");
});

test("案件ホームの一貫フロー集計が資料・CAD・積算・成果品の4段階を返す", () => {
  const overview = projectFlowOverview(
    {
      project_id: "case-a",
      snapshot: {
        id: "snap-1",
        taken_at: "2026-11-24T00:00:00Z",
        received_at: "2026-11-24T00:00:00Z",
        label: "初回受領",
        confidence: "confirmed",
        files: [
          { path: "意匠/平面.pdf", kind: "pdf", size: 100, mtime_ms: 1, sha256: "a", status: "indexed" },
          { path: "GFP/plan.pdf", kind: "pdf", size: 200, mtime_ms: 1, sha256: "b", status: "indexed" },
        ],
        sheets: [{ file: "意匠/平面.pdf", page: 1, drawing_no: "A-01", name: "平面図", discipline: null }],
      },
      diff: null,
      scanning: false,
      error: null,
    },
    {
      ...EMPTY_PLAN,
      documents: [{
        path: "GFP/plan.gfp",
        mtime_ms: 1,
        sheets: [],
        exports: [{ path: "GFP/plan.pdf", kind: "pdf", size: 200, mtime_ms: 1 }],
        report: {
          errors: [],
          warnings: [],
          floors: [{
            name: "1F",
            floor_area_m2: 50,
            rooms_area_m2: 40,
            rooms: [{ name: "LDK", use: null, area_m2: 40, floor_area: true }],
            spans_x: [],
            spans_y: [],
            underlay: null,
            sketch_lines: 0,
            elevations: [{ name: "LDK北", room: "LDK", height_mm: 2400, faces: [], wall_gross_m2: 10, openings_m2: 0, wall_net_m2: 10, to_confirm: [] }],
          }],
        },
      }],
    },
    {
      sources: { snapshots: 1, files: 2, sheets: 1, received_at: "2026-11-24T00:00:00Z", label: "初回受領", confidence: "confirmed" },
      sessions: [{ id: "s1", project_name: "基本積算案", revision: 4, item_count: 18, pending_confirmations: 2, document_count: 1, snapshot_id: "snap-1", updated_at: "2026-11-24T01:00:00Z" }],
      deliveries: [{ session_id: "s1", path: "GFP/estimate/out.csv", revision: 4, snapshot_id: "snap-1", delivered_at: "2026-11-24T02:00:00Z", size: 512 }],
    },
    [
      task,
      { ...task, id: "t2", tool: "estimate", status: "doing" },
      { ...task, id: "t3", tool: "cad", status: "done" },
    ],
  );
  expect(overview.sources).toEqual({ fileCount: 2, sheetCount: 1, label: "初回受領" });
  expect(overview.cad).toEqual({ documentCount: 1, floorCount: 1, roomCount: 1, elevationCount: 1, activeTaskCount: 1 });
  expect(overview.estimate).toEqual({
    sessionCount: 1,
    primarySession: { id: "s1", projectName: "基本積算案", revision: 4, itemCount: 18, pendingConfirmations: 2 },
    activeTaskCount: 1,
  });
  expect(overview.delivery).toEqual({ cadExportCount: 1, deliveryCount: 1 });
  expect(sourcesQuickPrompt("案件A", 2, 1)).toContain("案件A");
  expect(sourcesQuickPrompt("案件A", 2, 1)).toContain("2 件");
});
