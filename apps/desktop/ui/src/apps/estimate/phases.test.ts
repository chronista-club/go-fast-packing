/**
 * 工程の判定（S2、docs/PANE-MECHANISM.md §6）— 純関数。
 *
 * native は事実（`gfp:phases`）を配るだけで、現在地・完了・未着手はここで決める。
 */
import { describe, expect, test } from "bun:test";
import {
  applyPaneState,
  applyPhases,
  currentPhase,
  DEFAULT_SHELL,
  defaultScreen,
  EMPTY_FACTS,
  nextStepHint,
  nextStepPrompt,
  normalizePaneState,
  paneStateOf,
  PHASES,
  phaseStates,
  phaseSummary,
  type DeliveryFacts,
  type PhaseFacts,
  type SessionFacts,
  type ShellState,
} from "./phases";

// 設計記録: 新しいパッケージも案件別の画面設定として往復する。spec 38 の区分変更でも画面IDは変えない。
test("共通・専門パッケージの画面を復元しても積算案・STEPとチャットの配置を保持する", () => {
  for (const screen of ["estimate-v2", "cad", "bim-cim", "model", "survey", "drawing-review", "site", "delivery"] as const) {
    const restored = applyPaneState(DEFAULT_SHELL, {project_id:"a",pane:{last_screen:screen,
      estimate_session_id:"plan-a",estimate_step:"quantities",companion_open:true,companion_side:"left"}}, "a", EMPTY_FACTS);
    expect(restored.screen).toBe(screen);
    expect(paneStateOf(restored)).toEqual({screen,estimate_session_id:"plan-a",estimate_step:"quantities",companion_open:true,companion_side:"left"});
    expect(applyPaneState(restored,{project_id:"b",pane:{last_screen:"cad"}},"a",EMPTY_FACTS)).toBe(restored);
  }
});

// design 39: CAD の閲覧中 STEP も案件別の画面設定。未知の値は捨てて先頭 STEP に倒す（画面側の既定）。
test("CADのSTEPを案件別の画面設定として往復し、未知のSTEPは捨てる", () => {
  const restored = applyPaneState(DEFAULT_SHELL, {project_id:"a",pane:{last_screen:"cad",cad_step:"elevation",
    estimate_step:"quantities",companion_open:true,companion_side:"right"}}, "a", EMPTY_FACTS);
  expect(restored.screen).toBe("cad");
  expect(restored.cadStep).toBe("elevation");
  expect(restored.estimateStep).toBe("quantities");
  expect(paneStateOf(restored)).toEqual({screen:"cad",cad_step:"elevation",estimate_step:"quantities",companion_open:true,companion_side:"right"});
  const unknown = applyPaneState(DEFAULT_SHELL, {project_id:"a",pane:{last_screen:"cad",cad_step:"sketch",companion_open:true,companion_side:"right"}}, "a", EMPTY_FACTS);
  expect(unknown.cadStep).toBeUndefined();
  expect(paneStateOf(unknown)).toEqual({screen:"cad",companion_open:true,companion_side:"right"});
});

const session = (over: Partial<SessionFacts> = {}): SessionFacts => ({
  id: "s1",
  project_name: "架空製作所第1工場",
  revision: 1,
  item_count: 2,
  pending_confirmations: 1,
  document_count: 1,
  snapshot_id: "snap",
  updated_at: "2026-09-04T01:00:00Z",
  ...over,
});
const delivery = (over: Partial<DeliveryFacts> = {}): DeliveryFacts => ({
  session_id: "s1",
  path: "GFP/見積_20260904.csv",
  revision: 1,
  snapshot_id: "snap",
  delivered_at: "2026-09-04T00:46:31Z",
  size: 5085,
  ...over,
});
const facts = (over: Partial<PhaseFacts> = {}): PhaseFacts => ({ ...EMPTY_FACTS, ...over });
const sources = (sheets: number, files = sheets) => ({
  snapshots: 1,
  files,
  sheets,
  received_at: "2026-07-15",
  label: null,
  confidence: "assumed" as const,
});

describe("PHASES（工程の並び）", () => {
  test("資料 → 抽出 → 積算 → 精緻化 → 納品（承認は v1 で出さない）", () => {
    expect(PHASES.map((p) => p.label)).toEqual(["資料", "抽出", "積算", "精緻化", "納品"]);
  });
});

describe("phaseStates（現在地・完了・未着手）", () => {
  test("何も無ければ全部未着手", () => {
    const s = phaseStates(facts());
    expect(Object.values(s)).toEqual(["todo", "todo", "todo", "todo", "todo"]);
  });
  test("資料: 図面の目次があれば完了、ファイルはあるが読めていなければ進行中", () => {
    expect(phaseStates(facts({ sources: sources(3) })).sources).toBe("done");
    expect(phaseStates(facts({ sources: sources(0, 4) })).sources).toBe("doing");
    expect(phaseStates(facts({ sources: sources(0, 0) })).sources).toBe("todo");
  });
  test("抽出 / 積算: 資料を束ねたセッションがあれば抽出完了、明細があれば積算完了", () => {
    const s = phaseStates(facts({ sessions: [session()] }));
    expect(s.extract).toBe("done");
    expect(s.estimate).toBe("done");
    const empty = phaseStates(facts({ sessions: [session({ document_count: 0, item_count: 0, pending_confirmations: 0 })] }));
    expect(empty.extract).toBe("doing");
    expect(empty.estimate).toBe("doing");
  });
  test("精緻化: 全行が要確定（初期積算のまま）は未着手、確定行があれば進行中、全確定で完了。revision は見ない", () => {
    expect(phaseStates(facts({ sessions: [session({ revision: 9, pending_confirmations: 2 })] })).refine).toBe("todo");
    expect(phaseStates(facts({ sessions: [session({ revision: 1 })] })).refine).toBe("doing");
    expect(phaseStates(facts({ sessions: [session({ pending_confirmations: 0 })] })).refine).toBe("done");
    expect(phaseStates(facts({ sessions: [session({ item_count: 0, pending_confirmations: 0 })] })).refine).toBe("todo");
  });
  test("納品: 最新の revision で納品済みなら完了、納品後にセッションが進んでいれば進行中、無ければ未着手。版不明の旧記録は済み扱い", () => {
    expect(phaseStates(facts({ sessions: [session({ revision: 2 })], deliveries: [delivery({ revision: 2 })] })).deliver).toBe("done");
    expect(phaseStates(facts({ sessions: [session({ revision: 3 })], deliveries: [delivery({ revision: 2 })] })).deliver).toBe("doing");
    expect(phaseStates(facts({ sessions: [session({ revision: 3 })], deliveries: [delivery({ revision: null })] })).deliver).toBe("done");
    expect(phaseStates(facts({ sessions: [session()] })).deliver).toBe("todo");
  });
  test("納品は最新セッションの納品だけを見る（他セッションの納品は数えない）", () => {
    const s = phaseStates(facts({ sessions: [session({ id: "new" })], deliveries: [delivery({ session_id: "old" })] }));
    expect(s.deliver).toBe("todo");
  });
});

describe("currentPhase / defaultScreen（工程の現在地）", () => {
  test("左から最初の未完了が現在地。全部完了なら納品", () => {
    expect(currentPhase(phaseStates(facts()))).toBe("sources");
    expect(currentPhase(phaseStates(facts({ sources: sources(3) })))).toBe("extract");
    const all = facts({ sources: sources(3), sessions: [session({ pending_confirmations: 0 })], deliveries: [delivery()] });
    expect(currentPhase(phaseStates(all))).toBe("deliver");
  });
  test("state が無い project は現在地の Screen（データ未紐付けは資料。台帳が無ければセッションがあっても資料）", () => {
    expect(defaultScreen(facts())).toBe("sources");
    expect(defaultScreen(facts({ sources: sources(3) }))).toBe("extract");
    expect(defaultScreen(facts({ sessions: [session()] }))).toBe("sources");
  });
});

describe("normalizePaneState（復元の検証）", () => {
  test("既知の Screen だけ受け、未知（旧 chat 含む）は last_screen だけ null = 現在地に倒す（チャットの設定は保つ）。side の不正は right", () => {
    expect(normalizePaneState({ last_screen: "estimate", companion_open: true, companion_side: "left" })).toEqual({
      last_screen: "estimate",
      companion_open: true,
      companion_side: "left",
    });
    expect(normalizePaneState({ last_screen: "chat", companion_open: true, companion_side: "left" })).toEqual({
      last_screen: null,
      companion_open: true,
      companion_side: "left",
    });
    expect(normalizePaneState({ last_screen: "sources", companion_side: "middle" })).toEqual({
      last_screen: "sources",
      companion_open: false,
      companion_side: "right",
    });
    // 型の不正（文字列 "true"）は false
    expect(normalizePaneState({ last_screen: "sources", companion_open: "true" as unknown as boolean })?.companion_open).toBe(false);
    expect(normalizePaneState(null)).toBeNull();
    expect(normalizePaneState(undefined)).toBeNull();
  });
});

describe("applyPaneState / applyPhases / paneStateOf（器の遷移）", () => {
  const shell = (over: Partial<ShellState> = {}): ShellState => ({ ...DEFAULT_SHELL, ...over });
  test("active でない project の pane-state は無視する", () => {
    const prev = shell({ screen: "deliver", pinned: true });
    expect(applyPaneState(prev, { project_id: "other", pane: { last_screen: "sources" } }, "me", EMPTY_FACTS)).toBe(prev);
  });
  test("未記録なら案件ホーム（チャットは開く、左右は引き継ぐ）", () => {
    const prev = shell({ screen: "deliver", pinned: true, companionOpen: false, companionSide: "left" });
    expect(applyPaneState(prev, { project_id: "me", pane: null }, "me", facts({ sources: sources(3) }))).toEqual({
      screen: "project",
      pinned: true,
      companionOpen: true,
      companionSide: "left",
    });
  });
  test("記録があれば pin。last_screen が null の記録（追従中にチャットだけ畳んだ）は追従のまま", () => {
    expect(applyPaneState(shell(), { project_id: "me", pane: { last_screen: "refine", companion_open: false, companion_side: "right" } }, "me", EMPTY_FACTS)).toEqual({
      screen: "refine",
      pinned: true,
      companionOpen: false,
      companionSide: "right",
    });
    expect(applyPaneState(shell(), { project_id: "me", pane: { last_screen: undefined, companion_open: false } }, "me", facts({ sources: sources(3) }))).toEqual({
      screen: "extract",
      pinned: false,
      companionOpen: false,
      companionSide: "right",
    });
  });
  test("phases: 追従中の active project だけ Screen が動く。pin 済み / 他 project は動かない。同じなら同一参照", () => {
    const following = shell({ screen: "sources", pinned: false });
    expect(applyPhases(following, { project_id: "me", facts: facts({ sources: sources(3) }) }, "me").screen).toBe("extract");
    expect(applyPhases(following, { project_id: "me", facts: facts() }, "me")).toBe(following);
    const pinned = shell({ screen: "sources", pinned: true });
    expect(applyPhases(pinned, { project_id: "me", facts: facts({ sources: sources(3) }) }, "me")).toBe(pinned);
    expect(applyPhases(following, { project_id: "other", facts: facts({ sources: sources(3) }) }, "me")).toBe(following);
  });
  test("paneStateOf: 追従中は screen を null で送る（チャットの開閉だけ記録しても pin にならない）", () => {
    expect(paneStateOf(shell({ screen: "estimate", pinned: false, companionOpen: false }))).toEqual({
      screen: null,
      companion_open: false,
      companion_side: "right",
    });
    expect(paneStateOf(shell({ screen: "estimate", pinned: true, companionSide: "left" }))).toEqual({
      screen: "estimate",
      companion_open: true,
      companion_side: "left",
    });
  });
});

describe("phaseSummary / nextStepHint（工程ビューの文）", () => {
  test("資料: 受領図の見出しと枚数", () => {
    expect(phaseSummary("sources", facts({ sources: sources(3, 4) }))).toEqual([
      "7月15日受領図（推定）",
      "図面 3 枚 / ファイル 4 / 受領図 1 セット",
    ]);
    expect(phaseSummary("sources", facts())).toEqual(["案件フォルダの図面がまだ台帳にありません"]);
  });
  test("納品: 最新の納品と、セッションが進んでいれば再納品の注意", () => {
    expect(phaseSummary("deliver", facts({ sessions: [session({ revision: 3 })], deliveries: [delivery({ revision: 2 })] }))).toEqual([
      "最新の納品: GFP/見積_20260904.csv（revision 2、2026-09-04）",
      "セッションはその後 revision 3 に進んでいます（明細が変わっていれば再納品が要ります）",
    ]);
    expect(phaseSummary("deliver", facts())).toEqual(["まだ納品していません"]);
  });
  test("抽出 / 積算: セッションの有無・資料・pin・明細の分岐", () => {
    expect(phaseSummary("extract", facts())).toEqual(["図面を読んだ積算セッションがまだありません"]);
    expect(phaseSummary("extract", facts({ sessions: [session({ document_count: 0, snapshot_id: null })] }))).toEqual([
      "積算セッション「架空製作所第1工場」（revision 1）",
      "資料をまだ束ねていません（空案件）",
      "受領図に pin されていません（案件フォルダの図面を束ねると付きます）",
    ]);
    expect(phaseSummary("estimate", facts({ sessions: [session({ item_count: 0, pending_confirmations: 0 })] }))).toEqual(["明細がまだありません"]);
    expect(nextStepHint("sources", "doing")).toContain("再スキャン");
  });
  test("精緻化: 要確定と確定の内訳。store_error は事実の代わりに出す", () => {
    expect(phaseSummary("refine", facts({ sessions: [session()] }))).toEqual(["要確定 1 行 / 確定 1 行（明細 2 行）"]);
    expect(phaseSummary("estimate", facts({ store_error: "sessions.json の版が新しい" }))).toEqual([
      "積算セッションを読めません: sessions.json の版が新しい",
    ]);
  });
  test("次の一手は工程と状態で決まり、完了なら空", () => {
    expect(nextStepHint("deliver", "todo")).toContain("納品して");
    expect(nextStepHint("extract", "todo")).toContain("積算セッション");
    expect(nextStepHint("refine", "done")).toBe("");
  });
  test("「チャットに依頼文を入れる」の依頼文: そのまま送れる文。資料（人の作業）と完了は空", () => {
    expect(nextStepPrompt("deliver", "todo")).toBe("納品して");
    expect(nextStepPrompt("refine", "doing")).toContain("確定に上げて");
    expect(nextStepPrompt("sources", "todo")).toBe("");
    expect(nextStepPrompt("estimate", "done")).toBe("");
  });
});
