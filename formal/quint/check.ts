#!/usr/bin/env bun
/**
 * Quint 状態機械モデル検査ランナー (`@informalsystems/quint@0.33.1` 固定)
 *
 * - 現行設計 (`caseStoreCurrent`) が全不変条件で `ok` になること
 * - 設計規則フラグを 1 つずつ外した比較モードが、対応する不変条件で期待通り
 *   `ng` (`Invariant violated` かつ exit 1) になり、かつ無関係な不変条件では `ok` を保つこと
 *   を機械検証する（構文/型/実行時エラーやプロセスハングのタイムアウトは `error` として即 FAIL 扱い）。
 */
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const QUINT_PKG = "@informalsystems/quint@0.33.1";
const HERE = dirname(fileURLToPath(import.meta.url));
const SPEC_FILE = join(HERE, "case_store.qnt");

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
  moduleName: string;
  invariant: string;
  expected: Verdict;
  rationale: string;
}

const EXPECTATION_MATRIX: CheckCase[] = [
  // 1. 現行設計: 全不変条件が成立 (ok)
  {
    moduleName: "caseStoreCurrent",
    invariant: "inv_all_safety",
    expected: "ok",
    rationale: "全 8 規則有効時は全 8 安全不変条件を満たす",
  },
  {
    moduleName: "caseStoreCurrent",
    invariant: "inv_lock_mutual_exclusion",
    expected: "ok",
    rationale: "共有読取ロックと排他書込ロックは同時に成立しない",
  },
  {
    moduleName: "caseStoreCurrent",
    invariant: "reach_depth_3_witness",
    expected: "ng",
    rationale: "到達性証跡: 現行設計の既定サンプリングで深さ 3 以上のコミット履歴鎖へ実際に到達する（空虚な ok の防止）",
  },

  // 2. ENFORCE_LOCK_EXCLUSION = false: 共有読取ロックと排他書込ロックの相互排他なし
  {
    moduleName: "noLockExclusion",
    invariant: "inv_lock_mutual_exclusion",
    expected: "ng",
    rationale: "flock の共有/排他競合検査を外すと読取中に排他書込トランザクションが同時進行する",
  },
  {
    moduleName: "noLockExclusion",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ok",
    rationale: "CaseFile ロック競合のみを外しても資料台帳の単一読取整合性は破られない",
  },

  // 3. REREAD_UNDER_EXCLUSIVE_LOCK = false: 排他取得前のキャッシュ写しから計画
  {
    moduleName: "noRereadUnderLock",
    invariant: "inv_no_lost_update_or_broken_chain",
    expected: "ng",
    rationale: "ロック外で読んだ旧版を基に更新すると並行コミットを上書きし履歴鎖が切断される",
  },
  {
    moduleName: "noRereadUnderLock",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ok",
    rationale: "ロック再読取のみを外しても setup バリア自体は破られない",
  },

  // 4. ENFORCE_SETUP_BARRIER = false: .setup-pending バリア（読取・コミット直前再検査）無視
  {
    moduleName: "noSetupBarrier",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ng",
    rationale: ".setup-pending 検査を外すと準備途中の不整合状態を通常読取やコミットが踏む",
  },
  {
    moduleName: "noSetupBarrier",
    invariant: "inv_protected_ledger_privilege",
    expected: "ok",
    rationale: "setup バリアのみを外しても Mode 権限境界自体は破られない",
  },

  // 5. CHECK_EXPECTED_AND_OP_ID = false: expected 版照合・operation_id 冪等検査なし
  {
    moduleName: "noExpectedAndOpIdCheck",
    invariant: "inv_operation_idempotency_and_conflict",
    expected: "ng",
    rationale: "expected 照合と operation_id 検査を外すと再送二重適用や旧版期待の強制上書きが起きる",
  },
  {
    moduleName: "noExpectedAndOpIdCheck",
    invariant: "inv_opened_original_fd_verified",
    expected: "ok",
    rationale: "expected/opId 検査のみを外しても原本 fd 検証自体は破られない",
  },

  // 6. ENFORCE_MODE_PRIVILEGE_GUARD = false: Mode 権限ガードなし
  {
    moduleName: "noModePrivilegeGuard",
    invariant: "inv_protected_ledger_privilege",
    expected: "ng",
    rationale: "Mode 権限ガードを外すと通常経路から金額モデルや確認版台帳を改ざん・削除できる",
  },
  {
    moduleName: "noModePrivilegeGuard",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ok",
    rationale: "Mode 権限ガードのみを外しても資料台帳の単一読取整合性は破られない",
  },

  // 7. PUBLISH_INDEX_LAST = false: 候補検証・コミット完了前に索引を先行書換
  {
    moduleName: "noPublishIndexLast",
    invariant: "inv_index_points_to_committed_state",
    expected: "ng",
    rationale: "検証完了前に索引を先行公開すると中断時に未コミット候補が現在版として露出する",
  },
  {
    moduleName: "noPublishIndexLast",
    invariant: "inv_no_io_during_setup_barrier",
    expected: "ok",
    rationale: "索引公開順序のみを外しても setup バリア自体は破られない",
  },

  // 8. SINGLE_SNAPSHOT_PIN_READ = false: sources.kdl の pin / latest を 2 回読取に分割
  {
    moduleName: "noSingleLedgerPinRead",
    invariant: "inv_pin_status_consistent_snapshot",
    expected: "ng",
    rationale: "pin と latest を別々の読取で取得すると再スキャンを跨いで pin == latest なのに未発見と誤判定する",
  },
  {
    moduleName: "noSingleLedgerPinRead",
    invariant: "inv_no_lost_update_or_broken_chain",
    expected: "ok",
    rationale: "台帳読取分割のみを外しても積算履歴鎖自体は破られない",
  },

  // 9. RECHECK_FD_AFTER_OPEN = false: open 後の fd dataless 再検査なし（hash_original のサイズ上限と SHA 照合は維持）
  {
    moduleName: "noPostOpenRecheck",
    invariant: "inv_opened_original_fd_verified",
    expected: "ng",
    rationale: "open 後の fd dataless 再検査を外すと TOCTOU 窓でのクラウド未ダウンロード退避がすり抜ける",
  },
  {
    moduleName: "noPostOpenRecheck",
    invariant: "inv_operation_idempotency_and_conflict",
    expected: "ok",
    rationale: "原本 fd 再検査のみを外しても積算版照合・冪等性自体は破られない",
  },

  // 10. 全ガード無効 (naive)
  {
    moduleName: "caseStoreNaive",
    invariant: "inv_all_safety",
    expected: "ng",
    rationale: "全設計規則を外した naive モードは総合安全不変条件に違反する",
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
  console.log(`🔬 Quint typecheck: ${SPEC_FILE}`);
  const tc = await runCmd(["typecheck", SPEC_FILE]);
  if (tc.timedOut || tc.code !== 0) {
    console.error("❌ Quint typecheck failed:");
    console.error(tc.stdout);
    console.error(tc.stderr);
    process.exit(1);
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
      SPEC_FILE,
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
