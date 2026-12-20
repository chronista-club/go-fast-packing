// -*- mode: Bluespec; -*-
// Go Fast Packing — 図面履歴ストア (cad-plan/src/store.rs) & PDF ジョブ寿命 (gfp-estimate/src/pdf_jobs.rs) 状態機械モデル
//
// 検証対象:
//   P1. cad-plan/src/store.rs の共有読取ロックと排他書込ロックの相互排他
//   P2. update_with_change における「編集クロージャ f の成功後のみ baseline snapshot 保存」順序不変条件（失敗時孤立 snapshot ゼロ）
//   P3. expected 版照合による旧版上書き拒否と undo/redo・外部変更取り込みの履歴整合
//   J1. gfp-estimate/src/pdf_jobs.rs の応答 future キャンセル/タイムアウト drop 後も child 回収・一時ファイル解放まで Semaphore 枠を保持する寿命不変条件
//   J2. blocking pool 待機中にタイムアウト/取消済みとなったジョブの開始拒否（control.check()）

module PlanStoreAndPdfJobs {
  // ── 設計規則フラグ（比較モードで 1 つずつ false にして反例検出を検証する）──
  const ENFORCE_PLAN_LOCK_EXCLUSION: bool
  const CAPTURE_BASELINE_AFTER_EDIT_OK: bool
  const CHECK_PLAN_EXPECTED_VERSION: bool
  const HOLD_PERMIT_UNTIL_WORKER_CLEANUP: bool
  const RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK: bool

  // ── 定数 ──
  pure val PLAN_ACTORS = Set("gui", "agent")
  pure val PDF_REQS = Set("r1", "r2", "r3")
  pure val MAX_PDF_SLOTS = 2
  pure val MAX_COMMITS = 5
  pure val MAX_TICKS = 6

  // ── 型定義 ──
  type PlanEntry = {
    version: int,
    actor: str,
  }

  type PlanTx = {
    active: bool,
    actor: str,
    observedVersion: int,
    lockedDocVersion: int,
  }

  type PdfJob = {
    // "Idle" | "Queued" | "Cleaning" | "Running" | "ResultReady"
    phase: str,
    holdsPermit: bool,
    callerActive: bool,
    cancelled: bool,
    deadlineTick: int,
    childAlive: bool,
    tempAlive: bool,
    startedAfterCancelOrExpiry: bool,
  }

  // ── 状態変数（Part 1: cad-plan/src/store.rs）──
  var planReaders: int
  var planWriter: str // "" | "gui" | "agent"
  var planDocExists: bool
  var planDocVersion: int // 0 = empty/missing, 1.. = content version id
  var planNextVersion: int
  var planEntries: List[PlanEntry]
  var planHead: int // -1 when planEntries is empty, else 0..length-1
  var planDiskSnapshots: Set[int] // snapshots/*.gfp に書かれた版集合
  var planCommittedSnapshots: Set[int] // 正常コミット・外部取り込み済みの版集合
  var planCachedVersion: str -> int
  var planTx: PlanTx
  var planStaleOverwriteOccurred: bool
  var planUndoCount: int
  var planRedoCount: int

  // ── 状態変数（Part 2: gfp-estimate/src/pdf_jobs.rs）──
  var tick: int
  var pdfPermitsAvailable: int
  var pdfJobs: str -> PdfJob
  var pdfCompletedAfterDetach: int

  // ── 純粋ヘルパ ──
  pure def headEntryVersion(entries: List[PlanEntry], headIdx: int): int =
    if (entries.length() == 0 or headIdx < 0 or headIdx >= entries.length()) 0
    else entries[headIdx].version

  pure def planDiffers(entries: List[PlanEntry], headIdx: int, docExists: bool, docVer: int): bool =
    if (entries.length() == 0 and not(docExists)) false
    else if (entries.length() > 0 and docExists and headIdx >= 0 and headIdx < entries.length())
      entries[headIdx].version != docVer
    else true

  pure def truncateToHead(entries: List[PlanEntry], headIdx: int): List[PlanEntry] =
    if (entries.length() == 0) List()
    else entries.slice(0, headIdx + 1)

  pure def entryVersions(entries: List[PlanEntry]): Set[int] =
    entries.foldl(Set(), (acc, e) => acc.union(Set(e.version)))

  pure def activePdfWorkersCount(jobs: str -> PdfJob): int =
    PDF_REQS.filter(r =>
      jobs.get(r).phase == "Running" or jobs.get(r).childAlive or jobs.get(r).tempAlive
    ).size()

  pure def heldPermitsCount(jobs: str -> PdfJob): int =
    PDF_REQS.filter(r => jobs.get(r).holdsPermit).size()

  pure val IDLE_PLAN_TX: PlanTx = {
    active: false,
    actor: "",
    observedVersion: 0,
    lockedDocVersion: 0,
  }

  pure val IDLE_PDF_JOB: PdfJob = {
    phase: "Idle",
    holdsPermit: false,
    callerActive: false,
    cancelled: false,
    deadlineTick: 0,
    childAlive: false,
    tempAlive: false,
    startedAfterCancelOrExpiry: false,
  }

  // ── 初期化（初期状態: plan.gfp 既存・履歴未作成の baseline シナリオから開始可能）──
  action init = all {
    planReaders' = 0,
    planWriter' = "",
    planDocExists' = true,
    planDocVersion' = 1,
    planNextVersion' = 2,
    planEntries' = List(),
    planHead' = -1,
    planDiskSnapshots' = Set(),
    planCommittedSnapshots' = Set(),
    planCachedVersion' = PLAN_ACTORS.mapBy(_ => 1),
    planTx' = IDLE_PLAN_TX,
    planStaleOverwriteOccurred' = false,
    planUndoCount' = 0,
    planRedoCount' = 0,

    tick' = 0,
    pdfPermitsAvailable' = MAX_PDF_SLOTS,
    pdfJobs' = PDF_REQS.mapBy(_ => IDLE_PDF_JOB),
    pdfCompletedAfterDetach' = 0,
  }

  // ── フレーム条件ヘルパ ──
  action unchangedPlan = all {
    planReaders' = planReaders,
    planWriter' = planWriter,
    planDocExists' = planDocExists,
    planDocVersion' = planDocVersion,
    planNextVersion' = planNextVersion,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planCachedVersion' = planCachedVersion,
    planTx' = planTx,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
  }

  action unchangedPdf = all {
    tick' = tick,
    pdfPermitsAvailable' = pdfPermitsAvailable,
    pdfJobs' = pdfJobs,
    pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
  }

  // ════════════════════════════════════════════════════════════════
  // Part 1: cad-plan/src/store.rs の状態遷移
  // ════════════════════════════════════════════════════════════════

  // 1a. 共有読取ロック取得 (store::history)
  action planAcquireSharedRead = all {
    planReaders < 2,
    ENFORCE_PLAN_LOCK_EXCLUSION implies (planWriter == ""),
    planReaders' = planReaders + 1,
    planWriter' = planWriter,
    planDocExists' = planDocExists,
    planDocVersion' = planDocVersion,
    planNextVersion' = planNextVersion,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planCachedVersion' = planCachedVersion,
    planTx' = planTx,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
    unchangedPdf,
  }

  // 1b. 共有読取ロック解放
  action planReleaseSharedRead = all {
    planReaders > 0,
    planReaders' = planReaders - 1,
    planWriter' = planWriter,
    planDocExists' = planDocExists,
    planDocVersion' = planDocVersion,
    planNextVersion' = planNextVersion,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planCachedVersion' = planCachedVersion,
    planTx' = planTx,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
    unchangedPdf,
  }

  // 1c. 呼出元がロック外で現在の版を観測（expected 候補）
  action planObserveVersion(a: str): bool = all {
    planCachedVersion' = planCachedVersion.set(a, planDocVersion),
    planReaders' = planReaders,
    planWriter' = planWriter,
    planDocExists' = planDocExists,
    planDocVersion' = planDocVersion,
    planNextVersion' = planNextVersion,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planTx' = planTx,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
    unchangedPdf,
  }

  // 1d. 外部エディタによる plan.gfp 直接編集（advisory flock 非参加の外部書換はトランザクション間に発生する運用前提）
  action planExternalEdit = all {
    not(planTx.active),
    planWriter == "",
    planNextVersion <= MAX_COMMITS,
    planDocVersion' = planNextVersion,
    planNextVersion' = planNextVersion + 1,
    planDocExists' = true,
    planReaders' = planReaders,
    planWriter' = planWriter,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planCachedVersion' = planCachedVersion,
    planTx' = planTx,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
    unchangedPdf,
  }

  // 1e. update_with_change 開始: write_lock 取得 → current 読取 → expected 照合
  // CAPTURE_BASELINE_AFTER_EDIT_OK = false の場合は、旧バグ通り f 実行前に baseline snapshot を先行書込する
  action planBeginUpdate(a: str): bool = {
    val expected = planCachedVersion.get(a)
    val expectedOk = not(CHECK_PLAN_EXPECTED_VERSION) or (expected == planDocVersion)
    val needsCapture = planDocExists and planDiffers(planEntries, planHead, planDocExists, planDocVersion)
    val earlyCapture = not(CAPTURE_BASELINE_AFTER_EDIT_OK) and needsCapture
    all {
      not(planTx.active),
      planNextVersion <= MAX_COMMITS,
      ENFORCE_PLAN_LOCK_EXCLUSION implies (planReaders == 0 and planWriter == ""),
      expectedOk,
      planWriter' = a,
      planDiskSnapshots' =
        if (earlyCapture) planDiskSnapshots.union(Set(planDocVersion))
        else planDiskSnapshots,
      planTx' = {
        active: true,
        actor: a,
        observedVersion: expected,
        lockedDocVersion: planDocVersion,
      },
      planReaders' = planReaders,
      planDocExists' = planDocExists,
      planDocVersion' = planDocVersion,
      planNextVersion' = planNextVersion,
      planEntries' = planEntries,
      planHead' = planHead,
      planCommittedSnapshots' = planCommittedSnapshots,
      planCachedVersion' = planCachedVersion,
      planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
      planUndoCount' = planUndoCount,
      planRedoCount' = planRedoCount,
      unchangedPdf,
    }
  }

  // 1f. update_with_change の編集クロージャ f が失敗（UpdateError::Edit）→ ロック解放して終了
  action planFailUpdate = all {
    planTx.active,
    planWriter' = "",
    planTx' = IDLE_PLAN_TX,
    planReaders' = planReaders,
    planDocExists' = planDocExists,
    planDocVersion' = planDocVersion,
    planNextVersion' = planNextVersion,
    planEntries' = planEntries,
    planHead' = planHead,
    planDiskSnapshots' = planDiskSnapshots,
    planCommittedSnapshots' = planCommittedSnapshots,
    planCachedVersion' = planCachedVersion,
    planStaleOverwriteOccurred' = planStaleOverwriteOccurred,
    planUndoCount' = planUndoCount,
    planRedoCount' = planRedoCount,
    unchangedPdf,
  }

  // 1g. update_with_change の編集クロージャ f が成功 → capture_current → append → publish
  action planCommitUpdate = {
    val newVer = planNextVersion
    val baseEntries = truncateToHead(planEntries, planHead)
    val needsCapture = planDocExists and planDiffers(planEntries, planHead, planDocExists, planTx.lockedDocVersion)
    val afterCapture =
      if (needsCapture)
        baseEntries.append({ version: planTx.lockedDocVersion, actor: "external" })
      else
        baseEntries
    val nextEntries = afterCapture.append({ version: newVer, actor: planTx.actor })
    val addedSnaps =
      if (needsCapture) Set(planTx.lockedDocVersion, newVer)
      else Set(newVer)
    val isStale = planTx.observedVersion != planTx.lockedDocVersion
    all {
      planTx.active,
      planNextVersion <= MAX_COMMITS,
      planDocExists' = true,
      planDocVersion' = newVer,
      planNextVersion' = planNextVersion + 1,
      planEntries' = nextEntries,
      planHead' = nextEntries.length() - 1,
      planDiskSnapshots' = planDiskSnapshots.union(addedSnaps),
      planCommittedSnapshots' = planCommittedSnapshots.union(addedSnaps),
      planCachedVersion' = planCachedVersion.set(planTx.actor, newVer),
      planWriter' = "",
      planTx' = IDLE_PLAN_TX,
      planStaleOverwriteOccurred' = (planStaleOverwriteOccurred or isStale),
      planReaders' = planReaders,
      planUndoCount' = planUndoCount,
      planRedoCount' = planRedoCount,
      unchangedPdf,
    }
  }

  // 1h. undo / redo (move_head): 排他ロック下で外部変更を取り込み、移動可能なら head を前後へ移動、
  // 移動不能（NoUndo / NoRedo）でも外部変更を取り込んだ場合は index と snapshot を保存して終了する
  action planMoveHead(a: str, forward: bool): bool = {
    val expected = planCachedVersion.get(a)
    val expectedOk = not(CHECK_PLAN_EXPECTED_VERSION) or (expected == planDocVersion)
    val needsCapture = planDocExists and planDiffers(planEntries, planHead, planDocExists, planDocVersion)
    val capturedEntries =
      if (needsCapture)
        truncateToHead(planEntries, planHead).append({ version: planDocVersion, actor: "external" })
      else
        planEntries
    val capturedHead =
      if (needsCapture) capturedEntries.length() - 1
      else planHead
    val canMove =
      if (forward) capturedEntries.length() > 0 and capturedHead + 1 < capturedEntries.length()
      else capturedEntries.length() > 0 and capturedHead > 0
    val nextHead =
      if (canMove) (if (forward) capturedHead + 1 else capturedHead - 1)
      else capturedHead
    val targetVer = if (canMove) capturedEntries[nextHead].version else planDocVersion
    val addedSnaps = if (needsCapture) Set(planDocVersion) else Set()
    val isStale = expected != planDocVersion
    all {
      not(planTx.active),
      ENFORCE_PLAN_LOCK_EXCLUSION implies (planReaders == 0 and planWriter == ""),
      expectedOk,
      canMove or (needsCapture and capturedEntries.length() > 0),
      planDocVersion' = targetVer,
      planEntries' = capturedEntries,
      planHead' = nextHead,
      planDiskSnapshots' = planDiskSnapshots.union(addedSnaps),
      planCommittedSnapshots' = planCommittedSnapshots.union(addedSnaps),
      planCachedVersion' = planCachedVersion.set(a, targetVer),
      planStaleOverwriteOccurred' = (planStaleOverwriteOccurred or isStale),
      planUndoCount' = if (canMove and not(forward)) planUndoCount + 1 else planUndoCount,
      planRedoCount' = if (canMove and forward) planRedoCount + 1 else planRedoCount,
      planReaders' = planReaders,
      planWriter' = planWriter,
      planDocExists' = planDocExists,
      planNextVersion' = planNextVersion,
      planTx' = planTx,
      unchangedPdf,
    }
  }

  // ════════════════════════════════════════════════════════════════
  // Part 2: gfp-estimate/src/pdf_jobs.rs の状態遷移
  // ════════════════════════════════════════════════════════════════

  // 2a. 時刻を進める（タイムアウト発生用）
  action pdfAdvanceTick = all {
    tick < MAX_TICKS,
    tick' = tick + 1,
    pdfPermitsAvailable' = pdfPermitsAvailable,
    pdfJobs' = pdfJobs,
    pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
    unchangedPlan,
  }

  // 2b. Semaphore permit 取得 → spawn_blocking キュー投入 (Queued)
  action pdfAcquireAndEnqueue(r: str): bool = {
    val j = pdfJobs.get(r)
    all {
      j.phase == "Idle",
      not(j.holdsPermit),
      pdfPermitsAvailable > 0,
      tick < MAX_TICKS,
      pdfPermitsAvailable' = pdfPermitsAvailable - 1,
      pdfJobs' = pdfJobs.set(r, {
        phase: "Queued",
        holdsPermit: true,
        callerActive: true,
        cancelled: false,
        deadlineTick: tick + 2,
        childAlive: false,
        tempAlive: true, // 入力/作業用一時ファイルを保持した状態で投入
        startedAfterCancelOrExpiry: false,
      }),
      tick' = tick,
      pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      unchangedPlan,
    }
  }

  // 2c. 応答 future のキャンセルまたはタイムアウト（CancelOnDrop 発火・callerActive = false）
  // HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false の場合、async future 側に残した permit がここで早期解放される
  action pdfCallerCancelOrTimeout(r: str): bool = {
    val j = pdfJobs.get(r)
    val earlyDropPermit = not(HOLD_PERMIT_UNTIL_WORKER_CLEANUP) and j.holdsPermit
    all {
      j.phase != "Idle",
      j.callerActive,
      pdfPermitsAvailable' =
        if (earlyDropPermit) pdfPermitsAvailable + 1
        else pdfPermitsAvailable,
      pdfJobs' = pdfJobs.set(r, {
        ...j,
        callerActive: false,
        cancelled: true,
        holdsPermit: if (earlyDropPermit) false else j.holdsPermit,
      }),
      tick' = tick,
      pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      unchangedPlan,
    }
  }

  // 2d. blocking pool でタスク開始: control.check() で取消・期限切れを検査
  // 失敗時はまず work のキャプチャ資源（一時ファイル等）を解放する Cleaning 段階へ遷移し、
  // その後 pdfFinishCleanup で permit を返却する（HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false なら早期返却を許す）
  action pdfStartWorker(r: str): bool = {
    val j = pdfJobs.get(r)
    val expiredOrCancelled = j.cancelled or (tick >= j.deadlineTick)
    val earlyReleaseOnAbort = not(HOLD_PERMIT_UNTIL_WORKER_CLEANUP) and j.holdsPermit
    all {
      j.phase == "Queued",
      if (RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK and expiredOrCancelled) all {
        pdfPermitsAvailable' =
          if (earlyReleaseOnAbort) pdfPermitsAvailable + 1
          else pdfPermitsAvailable,
        pdfJobs' = pdfJobs.set(r, {
          ...j,
          phase: "Cleaning",
          holdsPermit: if (earlyReleaseOnAbort) false else j.holdsPermit,
        }),
        pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      } else all {
        // worker / child プロセスを起動
        pdfPermitsAvailable' = pdfPermitsAvailable,
        pdfJobs' = pdfJobs.set(r, {
          ...j,
          phase: "Running",
          childAlive: true,
          startedAfterCancelOrExpiry: expiredOrCancelled,
        }),
        pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      },
      tick' = tick,
      unchangedPlan,
    }
  }

  // 2d'. 開始前検査失敗時の後始末完了: work のキャプチャ資源（tempAlive）を解放した後に permit を返却
  action pdfFinishPreStartCleanup(r: str): bool = {
    val j = pdfJobs.get(r)
    all {
      j.phase == "Cleaning",
      pdfPermitsAvailable' =
        if (j.holdsPermit) pdfPermitsAvailable + 1
        else pdfPermitsAvailable,
      pdfJobs' = pdfJobs.set(r, IDLE_PDF_JOB),
      pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      tick' = tick,
      unchangedPlan,
    }
  }

  // 2e. blocking worker 完了: child 回収完了後に戻り値（PermittedOutput）を ResultReady へ移す
  // HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false の場合は戻り値破棄前にここで permit が早期解放される
  action pdfFinishWorkerToResult(r: str): bool = {
    val j = pdfJobs.get(r)
    val earlyReleaseBeforeResultDrop = not(HOLD_PERMIT_UNTIL_WORKER_CLEANUP) and j.holdsPermit
    all {
      j.phase == "Running",
      pdfPermitsAvailable' =
        if (earlyReleaseBeforeResultDrop) pdfPermitsAvailable + 1
        else pdfPermitsAvailable,
      pdfJobs' = pdfJobs.set(r, {
        ...j,
        phase: "ResultReady",
        childAlive: false,
        tempAlive: true,
        holdsPermit: if (earlyReleaseBeforeResultDrop) false else j.holdsPermit,
      }),
      pdfCompletedAfterDetach' = pdfCompletedAfterDetach,
      tick' = tick,
      unchangedPlan,
    }
  }

  // 2f. 結果の受領または未受領破棄（PermittedOutput のフィールド順 drop: value 解放 → _permit 返却）
  action pdfDeliverOrDropResult(r: str): bool = {
    val j = pdfJobs.get(r)
    val wasDetached = not(j.callerActive)
    all {
      j.phase == "ResultReady",
      pdfPermitsAvailable' =
        if (j.holdsPermit) pdfPermitsAvailable + 1
        else pdfPermitsAvailable,
      pdfJobs' = pdfJobs.set(r, IDLE_PDF_JOB),
      pdfCompletedAfterDetach' =
        if (wasDetached) pdfCompletedAfterDetach + 1
        else pdfCompletedAfterDetach,
      tick' = tick,
      unchangedPlan,
    }
  }

  // ── 総合ステップ ──
  action step = any {
    planAcquireSharedRead,
    planReleaseSharedRead,
    nondet a = PLAN_ACTORS.oneOf()
    planObserveVersion(a),
    planExternalEdit,
    nondet a = PLAN_ACTORS.oneOf()
    planBeginUpdate(a),
    planFailUpdate,
    planCommitUpdate,
    nondet a = PLAN_ACTORS.oneOf()
    nondet forward = Set(true, false).oneOf()
    planMoveHead(a, forward),

    pdfAdvanceTick,
    nondet r = PDF_REQS.oneOf()
    pdfAcquireAndEnqueue(r),
    nondet r = PDF_REQS.oneOf()
    pdfCallerCancelOrTimeout(r),
    nondet r = PDF_REQS.oneOf()
    pdfStartWorker(r),
    nondet r = PDF_REQS.oneOf()
    pdfFinishPreStartCleanup(r),
    nondet r = PDF_REQS.oneOf()
    pdfFinishWorkerToResult(r),
    nondet r = PDF_REQS.oneOf()
    pdfDeliverOrDropResult(r),
  }

  // ════════════════════════════════════════════════════════════════
  // 純粋状態不変条件（const フラグを一切参照しない）
  // ════════════════════════════════════════════════════════════════

  // P1: 共有読取ロックと排他書込ロックは同時に成立しない
  val inv_plan_lock_mutual_exclusion: bool =
    not(planReaders > 0 and planWriter != "")

  // P2: 編集失敗時に孤立した baseline snapshot をディスクへ残さない
  //     （アクティブな編集 tx 外では、ディスク上の全 snapshot は正常コミット済み集合の部分集合であり、
  //      かつ index 内の全エントリはディスク上に存在する）
  val inv_no_orphan_baseline_on_edit_error: bool =
    and {
      not(planTx.active) implies planDiskSnapshots.subseteq(planCommittedSnapshots),
      entryVersions(planEntries).subseteq(planDiskSnapshots),
      planEntries.length() == 0 implies planHead == -1,
      planEntries.length() > 0 implies (planHead >= 0 and planHead < planEntries.length()),
    }

  // P3: expected 版照合により旧版に基づく上書きは起きない
  val inv_no_stale_plan_overwrite: bool =
    not(planStaleOverwriteOccurred)

  // J1: 応答 future のキャンセル/タイムアウト後も child 回収・一時ファイル解放まで
  //     Semaphore 枠を保持し、同時稼働 worker 数が MAX_PDF_SLOTS を超えない
  val inv_pdf_concurrency_and_cleanup_bounded: bool =
    and {
      activePdfWorkersCount(pdfJobs) <= MAX_PDF_SLOTS,
      pdfPermitsAvailable >= 0,
      pdfPermitsAvailable + heldPermitsCount(pdfJobs) == MAX_PDF_SLOTS,
      PDF_REQS.forall(r =>
        (pdfJobs.get(r).childAlive or pdfJobs.get(r).tempAlive) implies pdfJobs.get(r).holdsPermit
      ),
    }

  // J2: 待機中に取消または期限切れとなったジョブは worker / child を開始しない
  val inv_no_expired_or_cancelled_work_start: bool =
    PDF_REQS.forall(r => not(pdfJobs.get(r).startedAfterCancelOrExpiry))

  // 総合安全不変条件
  val inv_all_safety: bool =
    and {
      inv_plan_lock_mutual_exclusion,
      inv_no_orphan_baseline_on_edit_error,
      inv_no_stale_plan_overwrite,
      inv_pdf_concurrency_and_cleanup_bounded,
      inv_no_expired_or_cancelled_work_start,
    }

  // ── 到達性証跡（期待値: ng — 現行設計が自明な空振りで ok になっていないことの証明）──
  // R1: plan_store で複数版コミット＋undo＋redo まで到達できる
  val reach_plan_undo_redo_witness: bool =
    not(planEntries.length() >= 3 and planUndoCount >= 1 and planRedoCount >= 1)

  // R2: pdf_jobs で応答 detach 後の worker 回収・枠返却まで到達できる
  val reach_pdf_cancel_reap_witness: bool =
    not(pdfCompletedAfterDetach >= 1)
}

// ── 1. 現行設計 (全 5 規則有効) ──
module planJobsCurrent {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = true,
    CAPTURE_BASELINE_AFTER_EDIT_OK = true,
    CHECK_PLAN_EXPECTED_VERSION = true,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = true,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = true,
  ).*
}

// ── 2. 比較モード: 図面ロック相互排他なし ──
module noPlanLockExclusion {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = false,
    CAPTURE_BASELINE_AFTER_EDIT_OK = true,
    CHECK_PLAN_EXPECTED_VERSION = true,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = true,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = true,
  ).*
}

// ── 3. 比較モード: 編集クロージャ実行前に baseline snapshot を先行書込 ──
module captureBaselineBeforeEdit {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = true,
    CAPTURE_BASELINE_AFTER_EDIT_OK = false,
    CHECK_PLAN_EXPECTED_VERSION = true,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = true,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = true,
  ).*
}

// ── 4. 比較モード: expected 版照合なし ──
module noPlanExpectedCheck {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = true,
    CAPTURE_BASELINE_AFTER_EDIT_OK = true,
    CHECK_PLAN_EXPECTED_VERSION = false,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = true,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = true,
  ).*
}

// ── 5. 比較モード: async future キャンセル時に permit を早期解放 ──
module dropPermitOnAsyncCancel {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = true,
    CAPTURE_BASELINE_AFTER_EDIT_OK = true,
    CHECK_PLAN_EXPECTED_VERSION = true,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = true,
  ).*
}

// ── 6. 比較モード: blocking worker 開始前の control.check() なし ──
module noDeadlineRecheckBeforeWork {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = true,
    CAPTURE_BASELINE_AFTER_EDIT_OK = true,
    CHECK_PLAN_EXPECTED_VERSION = true,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = true,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = false,
  ).*
}

// ── 7. 全規則無効 (naive) ──
module planJobsNaive {
  import PlanStoreAndPdfJobs(
    ENFORCE_PLAN_LOCK_EXCLUSION = false,
    CAPTURE_BASELINE_AFTER_EDIT_OK = false,
    CHECK_PLAN_EXPECTED_VERSION = false,
    HOLD_PERMIT_UNTIL_WORKER_CLEANUP = false,
    RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK = false,
  ).*
}
