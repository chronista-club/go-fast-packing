#!/usr/bin/env bun
/**
 * Quint 状態機械モデル検査ランナー (`@informalsystems/quint@0.33.1` 固定)
 *
 * - 現行設計 (`caseStoreCurrent` / `planJobsCurrent`) が全不変条件で `ok` になること
 * - 設計規則フラグを 1 つずつ外した比較モードが、対応する不変条件で期待通り
 *   `ng` (`Invariant violated` かつ exit 1) になり、かつ無関係な不変条件では `ok` を保つこと
 *   を機械検証する（構文/型/実行時エラーやプロセスハングのタイムアウトは `error` として即 FAIL 扱い）。
 */
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const QUINT_PKG = "@informalsystems/quint@0.33.1";
const HERE = dirname(fileURLToPath(import.meta.url));
const CASE_STORE_SPEC = join(HERE, "case_store.qnt");
const PLAN_AND_JOBS_SPEC = join(HERE, "plan_store_and_pdf_jobs.qnt");
const SPEC_FILES = [CASE_STORE_SPEC, PLAN_AND_JOBS_SPEC];

function parsePositiveInt(name: string, fallback: string): number {
  const raw = process.env[name] ?? fallback;
  const n = Number(raw);
  if (!Number.isInteger(n) || n <= 0) {
    console.error(`❌ Invalid ${name}=${JSON.stringify(raw)} (expected positive integer)`);
    process.exit(1);
  }
  return n;
}

const SEED = process.env.SEED ?? "0x5eedcafe";
const SAMPLES = parsePositiveInt("SAMPLES", "1500");
const STEPS = parsePositiveInt("STEPS", "36");
const CONCURRENCY = parsePositiveInt("QUINT_JOBS", "4");
const TIMEOUT_MS = parsePositiveInt("QUINT_TIMEOUT_MS", "60000");

type Verdict = "ok" | "ng";

interface CheckCase {
  specFile: string;
  moduleName: string;
  invariant: string;
  expected: Verdict;
  rationale: string;
}

const EXPECTATION_MATRIX: CheckCase[] = [
  // ════════════════════════════════════════════════════════════════
  // Suite A: case_store.qnt (案件正本・履歴・資料台帳・原本検証)
  // ════════════════════════════════════════════════════════════════
  // 1. 現行設計: 全不変条件が成立 (ok)
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "caseStoreCurrent",
    invariant: "inv_all_safety",
    expected: "ok",
    rationale: "全 8 規則有効時は全 8 安全不変条件を満たす",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "caseStoreCurrent",
    invariant: "inv_lock_mutual_exclusion",
    expected: "ok",
    rationale: "共有読取ロックと排他書込ロックは同時に成立しない",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "caseStoreCurrent",
    invariant: "reach_depth_3_witness",
    expected: "ng",
    rationale: "到達性証跡: 現行設計の既定サンプリングで深さ 3 以上のコミット履歴鎖へ実際に到達する（空虚な ok の防止）",
  },

  // 2. ENFORCE_LOCK_EXCLUSION = false: 共有読取ロックと排他書込ロックの相互排他なし
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noLockExclusion",
    invariant: "inv_lock_mutual_exclusion",
    expected: "ng",
    rationale: "flock の共有/排他競合検査を外すと読取中に排他書込トランザクションが同時進行する",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noLockExclusion",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ok",
    rationale: "CaseFile ロック競合のみを外しても資料台帳の単一読取整合性は破られない",
  },

  // 3. REREAD_UNDER_EXCLUSIVE_LOCK = false: 排他取得前のキャッシュ写しから計画
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noRereadUnderLock",
    invariant: "inv_no_lost_update_or_broken_chain",
    expected: "ng",
    rationale: "ロック外で読んだ旧版を基に更新すると並行コミットを上書きし履歴鎖が切断される",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noRereadUnderLock",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ok",
    rationale: "ロック再読取のみを外しても setup バリア自体は破られない",
  },

  // 4. ENFORCE_SETUP_BARRIER = false: .setup-pending バリア（読取・コミット直前再検査）無視
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noSetupBarrier",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ng",
    rationale: ".setup-pending 検査を外すと準備途中の不整合状態を通常読取やコミットが踏む",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noSetupBarrier",
    invariant: "inv_protected_ledger_privilege",
    expected: "ok",
    rationale: "setup バリアのみを外しても Mode 権限境界自体は破られない",
  },

  // 5. CHECK_EXPECTED_AND_OP_ID = false: expected 版照合・operation_id 冪等検査なし
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noExpectedAndOpIdCheck",
    invariant: "inv_operation_idempotency_and_conflict",
    expected: "ng",
    rationale: "expected 照合と operation_id 検査を外すと再送二重適用や旧版期待の強制上書きが起きる",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noExpectedAndOpIdCheck",
    invariant: "inv_opened_original_fd_verified",
    expected: "ok",
    rationale: "expected/opId 検査のみを外しても原本 fd 検証自体は破られない",
  },

  // 6. ENFORCE_MODE_PRIVILEGE_GUARD = false: Mode 権限ガードなし
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noModePrivilegeGuard",
    invariant: "inv_protected_ledger_privilege",
    expected: "ng",
    rationale: "Mode 権限ガードを外すと通常経路から金額モデルや確認版台帳を改ざん・削除できる",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noModePrivilegeGuard",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ok",
    rationale: "Mode 権限ガードのみを外しても資料台帳の単一読取整合性は破られない",
  },

  // 7. PUBLISH_INDEX_LAST = false: 候補検証・コミット完了前に索引を先行書換
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noPublishIndexLast",
    invariant: "inv_index_points_to_committed_state",
    expected: "ng",
    rationale: "検証完了前に索引を先行公開すると中断時に未コミット候補が現在版として露出する",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noPublishIndexLast",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ok",
    rationale: "索引公開順序のみを外しても setup バリア自体は破られない",
  },

  // 8. SINGLE_SNAPSHOT_PIN_READ = false: sources.kdl の pin / latest を 2 回読取に分割
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noSingleLedgerPinRead",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ng",
    rationale: "pin と latest を別々の読取で取得すると再スキャンを跨いで pin == latest なのに未発見と誤判定する",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noSingleLedgerPinRead",
    invariant: "inv_no_lost_update_or_broken_chain",
    expected: "ok",
    rationale: "台帳読取分割のみを外しても積算履歴鎖自体は破られない",
  },

  // 9. RECHECK_FD_AFTER_OPEN = false: open 後の fd dataless 再検査なし（hash_original のサイズ上限と SHA 照合は維持）
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noPostOpenRecheck",
    invariant: "inv_opened_original_fd_verified",
    expected: "ng",
    rationale: "open 後の fd dataless 再検査を外すと TOCTOU 窓でのクラウド未ダウンロード退避がすり抜ける",
  },
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "noPostOpenRecheck",
    invariant: "inv_operation_idempotency_and_conflict",
    expected: "ok",
    rationale: "原本 fd 再検査のみを外しても積算版照合・冪等性自体は破られない",
  },

  // 10. 全ガード無効 (naive)
  {
    specFile: CASE_STORE_SPEC,
    moduleName: "caseStoreNaive",
    invariant: "inv_all_safety",
    expected: "ng",
    rationale: "全設計規則を外した naive モードは総合安全不変条件に違反する",
  },

  // ════════════════════════════════════════════════════════════════
  // Suite B: plan_store_and_pdf_jobs.qnt (図面履歴ストア & PDF ジョブ寿命)
  // ════════════════════════════════════════════════════════════════
  // 1. 現行設計 (全 5 規則有効) + 到達性証跡 2 件
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "planJobsCurrent",
    invariant: "inv_all_safety",
    expected: "ok",
    rationale: "全 5 規則有効時は図面履歴ストア・PDF ジョブの全安全不変条件を満たす",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "planJobsCurrent",
    invariant: "reach_plan_undo_redo_witness",
    expected: "ng",
    rationale: "到達性証跡: 図面履歴ストアで複数版コミット＋undo＋redo に到達する（空虚な ok の防止）",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "planJobsCurrent",
    invariant: "reach_pdf_cancel_reap_witness",
    expected: "ng",
    rationale: "到達性証跡: PDF ジョブで応答 detach 後の worker 回収・枠返却に到達する（空虚な ok の防止）",
  },

  // 2. ENFORCE_PLAN_LOCK_EXCLUSION = false
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noPlanLockExclusion",
    invariant: "inv_plan_lock_mutual_exclusion",
    expected: "ng",
    rationale: "図面ロック相互排他を外すと共有読取中に排他更新が同時進行する",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noPlanLockExclusion",
    invariant: "inv_pdf_concurrency_and_cleanup_bounded",
    expected: "ok",
    rationale: "図面ロックのみを外しても PDF ジョブ同時実行上限は破られない",
  },

  // 3. CAPTURE_BASELINE_AFTER_EDIT_OK = false
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "captureBaselineBeforeEdit",
    invariant: "inv_no_orphan_baseline_on_edit_error",
    expected: "ng",
    rationale: "編集クロージャ f 実行前に baseline snapshot を書くと編集失敗時に孤立 snapshot がディスクに残る",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "captureBaselineBeforeEdit",
    invariant: "inv_pdf_concurrency_and_cleanup_bounded",
    expected: "ok",
    rationale: "baseline 順序のみを外しても PDF ジョブ同時実行上限は破られない",
  },

  // 4. CHECK_PLAN_EXPECTED_VERSION = false
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noPlanExpectedCheck",
    invariant: "inv_no_stale_plan_overwrite",
    expected: "ng",
    rationale: "expected 版照合を外すと別アクタ更新後の旧版前提で上書きコミットが通る",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noPlanExpectedCheck",
    invariant: "inv_no_expired_or_cancelled_work_start",
    expected: "ok",
    rationale: "expected 照合のみを外しても PDF 期限切れ不開始は破られない",
  },

  // 5. HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "dropPermitOnAsyncCancel",
    invariant: "inv_pdf_concurrency_and_cleanup_bounded",
    expected: "ng",
    rationale: "応答 future の cancel/timeout で permit を早期解放すると child/temp 稼働中に次ジョブが入って上限超過する",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "dropPermitOnAsyncCancel",
    invariant: "inv_no_orphan_baseline_on_edit_error",
    expected: "ok",
    rationale: "PDF permit 寿命のみを外しても図面履歴の孤立 snapshot 不変条件は破られない",
  },

  // 6. RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = false
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noDeadlineRecheckBeforeWork",
    invariant: "inv_no_expired_or_cancelled_work_start",
    expected: "ng",
    rationale: "blocking pool 開始前の control.check() を外すと期限切れ・取消済みジョブの child が起動する",
  },
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "noDeadlineRecheckBeforeWork",
    invariant: "inv_plan_lock_mutual_exclusion",
    expected: "ok",
    rationale: "PDF 期限再検査のみを外しても図面ロック排他は破られない",
  },

  // 7. 全規則無効 (naive)
  {
    specFile: PLAN_AND_JOBS_SPEC,
    moduleName: "planJobsNaive",
    invariant: "inv_all_safety",
    expected: "ng",
    rationale: "全 5 規則を外した naive モードは総合安全不変条件に違反する",
  },
];

async function runCmd(
  args: string[],
): Promise<{ code: number; stdout: string; stderr: string; timedOut: boolean }> {
  const proc = Bun.spawn(["bunx", QUINT_PKG, ...args], {
    cwd: HERE,
    stdout: "pipe",
    stderr: "pipe",
  });
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    proc.kill();
  }, TIMEOUT_MS);
  try {
    const [stdout, stderr, code] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    return { code, stdout, stderr, timedOut };
  } finally {
    clearTimeout(timer);
  }
}

async function main() {
  const started = performance.now();
  for (const specFile of SPEC_FILES) {
    console.log(`🔬 Quint typecheck: ${specFile}`);
    const tc = await runCmd(["typecheck", specFile]);
    if (tc.timedOut || tc.code !== 0) {
      console.error(`❌ Quint typecheck failed (${specFile}):`);
      console.error(tc.stdout);
      console.error(tc.stderr);
      process.exit(1);
    }
  }

  console.log(
    `🔬 Quint model check (${EXPECTATION_MATRIX.length} cases, seed=${SEED}, samples=${SAMPLES}, steps=${STEPS}, timeout=${TIMEOUT_MS}ms)`,
  );

  const results: Array<{
    item: CheckCase;
    actual: "ok" | "ng" | "error";
    passed: boolean;
    detail: string;
  }> = new Array(EXPECTATION_MATRIX.length);

  let cursor = 0;
  async function runOne(idx: number) {
    const item = EXPECTATION_MATRIX[idx];
    const res = await runCmd([
      "run",
      `--main=${item.moduleName}`,
      `--invariant=${item.invariant}`,
      `--seed=${SEED}`,
      `--max-samples=${SAMPLES}`,
      `--max-steps=${STEPS}`,
      item.specFile,
    ]);
    const combined = `${res.stdout}\n${res.stderr}`;
    const hasInvariantViolated = combined.includes("Invariant violated");
    const hasOk = combined.includes("[ok]") && res.code === 0 && !res.timedOut;

    let actual: "ok" | "ng" | "error";
    if (res.timedOut) {
      actual = "error";
    } else if (hasOk && !hasInvariantViolated) {
      actual = "ok";
    } else if (res.code === 1 && hasInvariantViolated) {
      actual = "ng";
    } else {
      actual = "error";
    }
    const passed = actual === item.expected;
    results[idx] = {
      item,
      actual,
      passed,
      detail: passed
        ? item.rationale
        : res.timedOut
          ? `Process timed out after ${TIMEOUT_MS}ms`
          : combined.trim().slice(-800),
    };
  }

  // 初回実行時の ~/.quint/rust-evaluator 自動展開競合を防ぐため、先頭 1 件を直列実行してから並列展開する。
  if (EXPECTATION_MATRIX.length > 0) {
    cursor = 1;
    await runOne(0);
  }

  async function worker() {
    while (true) {
      const idx = cursor++;
      if (idx >= EXPECTATION_MATRIX.length) return;
      await runOne(idx);
    }
  }

  await Promise.all(
    Array.from({ length: Math.min(CONCURRENCY, Math.max(0, EXPECTATION_MATRIX.length - 1)) }, () =>
      worker(),
    ),
  );

  let failures = 0;
  for (const r of results) {
    const mark = r.passed ? "✅" : "❌";
    console.log(
      `${mark} [${r.item.moduleName}] ${r.item.invariant}: expected=${r.item.expected}, actual=${r.actual} — ${r.item.rationale}`,
    );
    if (!r.passed) {
      failures++;
      console.error(r.detail);
    }
  }

  const elapsed = ((performance.now() - started) / 1000).toFixed(2);
  if (failures > 0) {
    console.error(
      `\n❌ Quint verification FAILED (${failures}/${results.length} cases failed in ${elapsed}s)`,
    );
    process.exit(1);
  }
  console.log(
    `\n✅ Quint verification PASSED (${results.length}/${results.length} cases matched ok/ng expectation matrix in ${elapsed}s)`,
  );
}

await main();
