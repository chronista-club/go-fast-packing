import { expect, test } from "bun:test";
import {
  receiveSources,
  beginPaneSave,
  receivePaneSaved,
  beginPage,
  activateProject,
  emptyProjectView,
  receivePage,
  receivePane,
  receiveFacts,
  forgetProject,
} from "./project-view";
import { DEFAULT_SHELL, EMPTY_FACTS } from "../apps/estimate/phases";
import type { PageEvent } from "../apps/estimate/estimate";
const page = (id: string): PageEvent => ({
  project_id: id,
  file: "a.pdf",
  page: 1,
  pages: 1,
  dpi: 100,
  png: "data:image/png;base64,old",
  error: null,
});
test("案件切替は前案件の画面pinとチャットの開閉を持ち越さない", () => {
  let state = activateProject(emptyProjectView(), "a");
  state = receivePane(state, {
    project_id: "a",
    pane: {
      last_screen: "deliver",
      companion_open: false,
      companion_side: "left",
    },
  });
  state = activateProject(state, "b");
  expect(state.shell).toEqual({
    ...DEFAULT_SHELL,
    companionSide: "left",
  });
});
test("離れた案件の遅い描画応答で画像キャッシュを復活させない", () => {
  const state = activateProject(activateProject(emptyProjectView(), "a"), "b");
  expect(receivePage(state, page("a")).pages.has("a")).toBe(false);
});
test("同じ案件に戻っても以前の描画要求の応答を採用しない", () => {
  const first = beginPage(activateProject(emptyProjectView(), "a"), "a.pdf", 1);
  const current = beginPage(
    activateProject(activateProject(first.state, "b"), "a"),
    "a.pdf",
    1,
  );
  const late = {
    ...page("a"),
    request_id: first.request!.request_id,
  };
  const result = receivePage(current.state, late);
  expect(result.pages.get("a")?.get("a.pdf#1")).toBeNull();
});
test("画面設定の保存失敗を表示し、新しい保存成功でだけ解消する", () => {
  const first = beginPaneSave(receivePane(activateProject(emptyProjectView(), "a"), {project_id:"a",pane:null}));
  let state = receivePaneSaved(first.state, {
    ...first.request!,
    error: "disk full",
  });
  expect(state.paneErrors.get("a")).toBe("disk full");
  const next = beginPaneSave(state);
  state = receivePaneSaved(next.state, {
    ...first.request!,
    error: null,
  });
  expect(state.paneErrors.get("a")).toBe("disk full");
  state = receivePaneSaved(state, {
    ...next.request!,
    error: null,
  });
  expect(state.paneErrors.has("a")).toBe(false);
});
test("現在の描画要求の成功/失敗を反映し、失敗後の再試行を受け付ける", () => {
  const first = beginPage(activateProject(emptyProjectView(), "a"), "a.pdf", 1);
  let state = receivePage(first.state, {
    ...page("a"),
    request_id: first.request!.request_id,
    png: null,
    error: "unreadable",
  });
  expect(state.pages.get("a")?.get("a.pdf#1")?.error).toBe("unreadable");
  const next = beginPage(state, "a.pdf", 1, true);
  state = receivePage(next.state, {
    ...page("a"),
    request_id: next.request!.request_id,
  });
  expect(state.pages.get("a")?.get("a.pdf#1")?.png).toBe(page("a").png);
});
test("WebView再生成前の要求番号を新しい表示へ引き継がない", () => {
  const old = beginPage(activateProject(emptyProjectView(), "a"), "a.pdf", 1);
  const current = beginPage(
    activateProject(emptyProjectView(), "a"),
    "a.pdf",
    1,
  );
  expect(
    receivePage(current.state, {
      ...page("a"),
      request_id: old.request!.request_id,
    })
      .pages.get("a")
      ?.get("a.pdf#1"),
  ).toBeNull();
});
test("受領図が変わったら同じファイル名でも画像と未完了要求を無効にする", () => {
  const source = (id: string) => ({
    project_id: "a",
    scanning: false,
    snapshot: {
      id,
      taken_at: "2026-09-14",
      confidence: "confirmed" as const,
      files: [],
      sheets: [],
    },
  });
  let state = receiveSources(
    activateProject(emptyProjectView(), "a"),
    source("old"),
  );
  const request = beginPage(state, "a.pdf", 1);
  state = receiveSources(request.state, source("new"));
  state = receivePage(state, {
    ...page("a"),
    request_id: request.request!.request_id,
  });
  expect(state.pages.get("a")?.size ?? 0).toBe(0);
  expect(state.pending.size).toBe(0);
});

test("工程の配信も、集め始めた順の番号より古いものは捨てる（案件ごと、消したら忘れる）", () => {
  const facts = (error: string) => ({ ...EMPTY_FACTS, store_error: error });
  let state = emptyProjectView();
  state = receiveFacts(state, { project_id: "p1", facts: facts("新"), seq: 7 });
  state = receiveFacts(state, { project_id: "p1", facts: facts("古"), seq: 5 });
  expect(state.facts.get("p1")?.store_error).toBe("新");
  state = receiveFacts(state, { project_id: "p1", facts: facts("同"), seq: 7 });
  expect(state.facts.get("p1")?.store_error).toBe("同");
  state = receiveFacts(state, { project_id: "p2", facts: facts("別"), seq: 1 });
  expect(state.facts.get("p2")?.store_error).toBe("別");
  state = receiveFacts(state, { project_id: "p1", facts: facts("無") });
  expect(state.facts.get("p1")?.store_error).toBe("無");
  state = forgetProject(state, "p1");
  state = receiveFacts(state, { project_id: "p1", facts: facts("後"), seq: 1 });
  expect(state.facts.get("p1")?.store_error).toBe("後");
});

test("初回復元完了後でも外部 Navigate の pane-state は画面へ即時反映し、遅延した通常復元は無視する", () => {
  let state = activateProject(emptyProjectView(), "a");
  state = receivePane(state, {
    project_id: "a",
    pane: { last_screen: "project", companion_open: true, companion_side: "right" },
  });
  expect(state.paneRestored).toBe(true);
  expect(state.shell.screen).toBe("project");

  // 遅延・重複した通常の初回復元イベントはこれまで通り無視する
  const afterLateRestore = receivePane(state, {
    project_id: "a",
    pane: { last_screen: "sources", companion_open: false, companion_side: "left" },
  });
  expect(afterLateRestore.shell.screen).toBe("project");
  expect(afterLateRestore.shell.companionOpen).toBe(true);

  // Unison control の Navigate（navigate: true）は初回復元後でも反映され、予約保存フラグも降ろす
  const withDeferred = { ...state, paneSaveDeferred: true, paneEdits: { screen: "sources" as const } };
  const navigated = receivePane(withDeferred, {
    project_id: "a",
    navigate: true,
    pane: {
      last_screen: "cad",
      cad_step: "plan",
      companion_open: false,
      companion_side: "right",
    },
  });
  expect(navigated.shell.screen).toBe("cad");
  expect(navigated.shell.cadStep).toBe("plan");
  expect(navigated.shell.companionOpen).toBe(false);
  expect(navigated.paneSaveDeferred).toBe(false);
  expect(navigated.paneEdits).toEqual({});
});
