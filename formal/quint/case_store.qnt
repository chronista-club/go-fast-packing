// -*- mode: Bluespec; -*-
// Go Fast Packing — 案件正本 (gfp-case-store / gfp-estimate-core / gfp-estimate) 状態機械モデル
//
// 検証対象:
// 1. 共有読取ロック / 排他書込ロックの相互排他 (CaseFile::read / try_read_lock / lock)
// 2. 排他取得後の現在値再読取に基づく版照合・遷移検査 (CaseFile::transaction_mode / LockedBefore / LockedCurrentVersion)
// 3. 案件準備バリア (.setup-pending / .kdl-migration) 中の読取・コミット直前遮断 (case_setup::prepare / CaseFile::read_unlocked / save_references)
// 4. expected(revision, head) 楽観ロックと operation_id 冪等再送・再利用拒否 (gfp_estimate_core::update::plan_update)
// 5. Mode (ordinary / costing / review / restore) 権限境界と確認版・復元台帳の追記専用性 (guard::transition)
// 6. 候補 parts / history 準備後の失敗時における索引不変性 — 索引の最終公開 (CaseFile::save_references / Archive::prepare)
// 7. 資料台帳 (sources.kdl) の 1 回読取スナップショットからの pin / latest 整合比較 (LoadedLedger / CaseSources::pin_status)
// 8. File Provider 原本 PDF の open 前後二段検査による TOCTOU 防止 (PrecheckedPath / PostOpenCheckedFd / VerifiedOriginalFd)

module CaseStoreSpec {
  const ENFORCE_LOCK_EXCLUSION: bool
  const REREAD_UNDER_EXCLUSIVE_LOCK: bool
  const ENFORCE_SETUP_BARRIER: bool
  const CHECK_EXPECTED_AND_OP_ID: bool
  const ENFORCE_MODE_PRIVILEGE_GUARD: bool
  const PUBLISH_INDEX_LAST: bool
  const SINGLE_SNAPSHOT_PIN_READ: bool
  const RECHECK_FD_AFTER_OPEN: bool

  type Snapshot = {
    rev: int,
    head: int,
    costing: int,
    reviewCount: int,
    restoreCount: int,
  }

  type HistoryRecord = {
    id: int,
    prevHead: int,
    prevRev: int,
    expectedRev: int,
    expectedHead: int,
    resultRev: int,
    opId: int,
    payload: int,
    mode: str,
    beforeCosting: int,
    afterCosting: int,
    beforeReviewCount: int,
    afterReviewCount: int,
    beforeRestoreCount: int,
    afterRestoreCount: int,
  }

  type ActiveTx = {
    actor: str,
    mode: str,
    expectedRev: int,
    expectedHead: int,
    opId: int,
    payload: int,
    base: Snapshot,
  }

  type PinObservation = {
    valid: bool,
    pin: int,
    latestId: int,
    pinnedFound: bool,
    behind: bool,
  }

  type SplitPinRead = {
    active: bool,
    pin: int,
    pinnedFoundFirstRead: bool,
  }

  type ProbePending = {
    active: bool,
    expectedSha: int,
  }

  type DiskOriginal = {
    dataless: bool,
    oversized: bool,
    sha: int,
  }

  type OpenedOriginalObs = {
    opened: bool,
    fdDataless: bool,
    fdOversized: bool,
    fdSha: int,
    expectedSha: int,
  }

  pure val ACTORS = Set("gui", "mcp")
  pure val OP_IDS = Set(1, 2, 3, 4, 5)
  pure val PAYLOADS = Set(10, 20)
  pure val SHAS = Set(100, 200)

  // ── 状態変数 ──
  var published: Snapshot
  var history: int -> HistoryRecord
  var committedIds: Set[int]
  var nextEntryId: int

  // 共有読取ロック数 / 排他書込トランザクション / 排他外で取得した読取キャッシュ写し
  var sharedReaders: int
  var activeTx: ActiveTx
  var txActive: bool
  var unlockedCache: str -> Snapshot

  // 案件準備 (.setup-pending) バリア状態（case_setup::prepare は CaseFile flock を取らずに開始し得る）
  var setupPending: bool
  var projectFilesConsistent: bool
  var ioObservedIncompleteSetup: bool

  // 資料台帳 (sources.kdl) スナップショットと pin 観測状態
  var sourcesSnapshots: Set[int]
  var sourcesLatest: int
  var splitPinRead: SplitPinRead
  var lastPinObs: PinObservation

  // 原本 PDF の File Provider 状態と二段 probe 状態
  var diskOriginal: DiskOriginal
  var probePending: ProbePending
  var lastOpenedOriginal: OpenedOriginalObs

  pure val EMPTY_SNAP: Snapshot = {
    rev: 1,
    head: 0,
    costing: 0,
    reviewCount: 0,
    restoreCount: 0,
  }

  pure val NO_TX: ActiveTx = {
    actor: "",
    mode: "ordinary",
    expectedRev: 1,
    expectedHead: 0,
    opId: 1,
    payload: 10,
    base: EMPTY_SNAP,
  }

  // 採用済み鎖 (cursorHead から 0 まで) に含まれる entry ID 集合
  pure def reachableIds(h: int -> HistoryRecord, headId: int): Set[int] = {
    Set(0, 1, 2, 3, 4, 5, 6).fold(
      { cursor: headId, acc: Set() },
      (st, _) => {
        if (st.cursor > 0 and h.keys().contains(st.cursor) and not(st.acc.contains(st.cursor))) {
          val rec = h.get(st.cursor)
          { cursor: rec.prevHead, acc: st.acc.union(Set(st.cursor)) }
        } else {
          st
        }
      }
    ).acc
  }

  pure def modeTransitionAllowed(mode: str, before: Snapshot, nextCosting: int, nextReview: int, nextRestore: int): bool = {
    if (mode == "ordinary") {
      nextCosting == before.costing and nextReview == before.reviewCount and nextRestore == before.restoreCount
    } else if (mode == "costing") {
      nextReview == before.reviewCount and nextRestore == before.restoreCount
    } else if (mode == "review") {
      nextCosting == before.costing and nextReview == before.reviewCount + 1 and nextRestore == before.restoreCount
    } else {
      nextReview == before.reviewCount and nextRestore == before.restoreCount + 1
    }
  }

  pure def targetAfter(mode: str, before: Snapshot, payload: int): Snapshot = {
    if (mode == "ordinary") {
      { ...before, rev: before.rev + 1 }
    } else if (mode == "costing") {
      { ...before, rev: before.rev + 1, costing: payload }
    } else if (mode == "review") {
      { ...before, rev: before.rev + 1, reviewCount: before.reviewCount + 1 }
    } else if (mode == "restore") {
      { ...before, rev: before.rev + 1, costing: payload, restoreCount: before.restoreCount + 1 }
    } else {
      {
        rev: before.rev + 1,
        head: before.head,
        costing: payload,
        reviewCount: if (before.reviewCount > 0) before.reviewCount - 1 else 2,
        restoreCount: before.restoreCount,
      }
    }
  }

  action init = all {
    published' = EMPTY_SNAP,
    history' = Map(),
    committedIds' = Set(),
    nextEntryId' = 1,
    sharedReaders' = 0,
    activeTx' = NO_TX,
    txActive' = false,
    unlockedCache' = Map("gui" -> EMPTY_SNAP, "mcp" -> EMPTY_SNAP),
    setupPending' = false,
    projectFilesConsistent' = true,
    ioObservedIncompleteSetup' = false,
    sourcesSnapshots' = Set(1),
    sourcesLatest' = 1,
    splitPinRead' = { active: false, pin: 1, pinnedFoundFirstRead: true },
    lastPinObs' = { valid: false, pin: 1, latestId: 1, pinnedFound: true, behind: false },
    diskOriginal' = { dataless: false, oversized: false, sha: 100 },
    probePending' = { active: false, expectedSha: 100 },
    lastOpenedOriginal' = {
      opened: false,
      fdDataless: false,
      fdOversized: false,
      fdSha: 100,
      expectedSha: 100,
    },
  }

  // ── 1. 排他ロック取得前の読取キャッシュ（共有読取ロック下で読んで即解放した写し） ──
  action cacheUnlockedRead(actor: str): bool = all {
    if (ENFORCE_LOCK_EXCLUSION) not(txActive) else true,
    if (ENFORCE_SETUP_BARRIER) not(setupPending) else true,
    unlockedCache' = unlockedCache.put(actor, published),
    ioObservedIncompleteSetup' = (ioObservedIncompleteSetup or not(projectFilesConsistent)),
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  // ── 2. 共有読取ロックの取得と解放 (CaseFile::read) ──
  action acquireSharedRead: bool = all {
    if (ENFORCE_LOCK_EXCLUSION) not(txActive) else true,
    if (ENFORCE_SETUP_BARRIER) not(setupPending) else true,
    sharedReaders' = sharedReaders + 1,
    ioObservedIncompleteSetup' = (ioObservedIncompleteSetup or not(projectFilesConsistent)),
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  action releaseSharedRead: bool = all {
    sharedReaders > 0,
    sharedReaders' = sharedReaders - 1,
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  // ── 3. 案件準備バリア (.setup-pending: case_setup::prepare は CaseFile flock を取らず非同期に開始し得る) ──
  action beginCaseSetup: bool = all {
    not(setupPending),
    setupPending' = true,
    projectFilesConsistent' = false,
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  action finishCaseSetup: bool = all {
    setupPending,
    setupPending' = false,
    projectFilesConsistent' = true,
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  // ── 4. 排他書込トランザクション開始・中断・コミット (CaseFile::transaction_mode + save_references) ──
  action beginExclusiveTx(actor: str, mode: str, useCachedExpected: bool, opId: int, payload: int): bool = {
    val cached = unlockedCache.get(actor)
    val expRev = if (useCachedExpected) cached.rev else published.rev
    val expHead = if (useCachedExpected) cached.head else published.head
    val base = if (REREAD_UNDER_EXCLUSIVE_LOCK) published else cached
    val prematurePublished = { ...targetAfter(mode, base, payload), head: nextEntryId }
    all {
      not(txActive),
      if (ENFORCE_LOCK_EXCLUSION) (sharedReaders == 0) else true,
      nextEntryId <= 5,
      if (ENFORCE_SETUP_BARRIER) not(setupPending) else true,
      txActive' = true,
      activeTx' = {
        actor: actor,
        mode: mode,
        expectedRev: expRev,
        expectedHead: expHead,
        opId: opId,
        payload: payload,
        base: base,
      },
      // PUBLISH_INDEX_LAST = false の比較モードでは検証・履歴確定前に索引を先行書換してしまう
      published' = if (PUBLISH_INDEX_LAST) published else prematurePublished,
      ioObservedIncompleteSetup' = (ioObservedIncompleteSetup or not(projectFilesConsistent)),
      history' = history,
      committedIds' = committedIds,
      nextEntryId' = nextEntryId,
      sharedReaders' = sharedReaders,
      unlockedCache' = unlockedCache,
      setupPending' = setupPending,
      projectFilesConsistent' = projectFilesConsistent,
      sourcesSnapshots' = sourcesSnapshots,
      sourcesLatest' = sourcesLatest,
      splitPinRead' = splitPinRead,
      lastPinObs' = lastPinObs,
      diskOriginal' = diskOriginal,
      probePending' = probePending,
      lastOpenedOriginal' = lastOpenedOriginal,
    }
  }

  action abortExclusiveTx: bool = all {
    txActive,
    txActive' = false,
    activeTx' = NO_TX,
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  // mutation.rs の実分岐順に一致:
  // 1) archive.decide -> Decision::AlreadyApplied なら遷移ガードや save_references を呼ばず書込なしで完了
  // 2) 新規更新なら expected 照合 -> Mode 遷移ガード -> CaseFile::save_references 内の read_unlocked バリア再検査 -> 索引公開
  action commitExclusiveTx: bool = {
    val tx = activeTx
    val chainIds = reachableIds(history, tx.base.head)
    val matchingOpIds = chainIds.filter(id => history.get(id).opId == tx.opId)
    val hasPriorOp = matchingOpIds.size() > 0
    val exactReplay = matchingOpIds.forall(id => {
      val rec = history.get(id)
      rec.mode == tx.mode
        and rec.payload == tx.payload
        and rec.expectedRev == tx.expectedRev
        and rec.expectedHead == tx.expectedHead
    })
    val isAlreadyApplied = (CHECK_EXPECTED_AND_OP_ID and hasPriorOp and exactReplay)
    val expectedMatches = (tx.expectedRev == tx.base.rev and tx.expectedHead == tx.base.head)

    val effectiveMode = if (tx.mode == "ordinary_tamper") "ordinary" else tx.mode
    val candidate = targetAfter(tx.mode, tx.base, tx.payload)
    val guardAllowed =
      if (ENFORCE_MODE_PRIVILEGE_GUARD)
        modeTransitionAllowed(effectiveMode, tx.base, candidate.costing, candidate.reviewCount, candidate.restoreCount)
      else
        true

    all {
      txActive,
      if (isAlreadyApplied) all {
        txActive' = false,
        activeTx' = NO_TX,
        published' = if (PUBLISH_INDEX_LAST) published else tx.base,
        history' = history,
        committedIds' = committedIds,
        nextEntryId' = nextEntryId,
        ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
      } else {
        val newId = nextEntryId
        val nextSnap = { ...candidate, head: newId }
        val rec: HistoryRecord = {
          id: newId,
          prevHead: tx.base.head,
          prevRev: tx.base.rev,
          expectedRev: tx.expectedRev,
          expectedHead: tx.expectedHead,
          resultRev: nextSnap.rev,
          opId: tx.opId,
          payload: tx.payload,
          mode: effectiveMode,
          beforeCosting: tx.base.costing,
          afterCosting: nextSnap.costing,
          beforeReviewCount: tx.base.reviewCount,
          afterReviewCount: nextSnap.reviewCount,
          beforeRestoreCount: tx.base.restoreCount,
          afterRestoreCount: nextSnap.restoreCount,
        }
        all {
          if (CHECK_EXPECTED_AND_OP_ID) (not(hasPriorOp) and expectedMatches) else true,
          guardAllowed,
          // CaseFile::save_references の atomic 書換直前における read_unlocked バリア再検査
          if (ENFORCE_SETUP_BARRIER) not(setupPending) else true,
          txActive' = false,
          activeTx' = NO_TX,
          published' = nextSnap,
          history' = history.put(newId, rec),
          committedIds' = committedIds.union(Set(newId)),
          nextEntryId' = nextEntryId + 1,
          ioObservedIncompleteSetup' = (ioObservedIncompleteSetup or not(projectFilesConsistent)),
        }
      },
      sharedReaders' = sharedReaders,
      unlockedCache' = unlockedCache,
      setupPending' = setupPending,
      projectFilesConsistent' = projectFilesConsistent,
      sourcesSnapshots' = sourcesSnapshots,
      sourcesLatest' = sourcesLatest,
      splitPinRead' = splitPinRead,
      lastPinObs' = lastPinObs,
      diskOriginal' = diskOriginal,
      probePending' = probePending,
      lastOpenedOriginal' = lastOpenedOriginal,
    }
  }

  // ── 5. 資料台帳 (sources.kdl) の再スキャンと pin / latest 照合 ──
  action rescanSources: bool = all {
    sourcesLatest < 4,
    val nextId = sourcesLatest + 1
    all {
      sourcesSnapshots' = sourcesSnapshots.union(Set(nextId)),
      sourcesLatest' = nextId,
    },
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  action checkPinAtomic(pin: int): bool = {
    val found = sourcesSnapshots.contains(pin)
    val latest = sourcesLatest
    all {
      SINGLE_SNAPSHOT_PIN_READ,
      lastPinObs' = {
        valid: true,
        pin: pin,
        latestId: latest,
        pinnedFound: found,
        behind: (not(found) or pin != latest),
      },
      splitPinRead' = splitPinRead,
      published' = published,
      history' = history,
      committedIds' = committedIds,
      nextEntryId' = nextEntryId,
      sharedReaders' = sharedReaders,
      activeTx' = activeTx,
      txActive' = txActive,
      unlockedCache' = unlockedCache,
      setupPending' = setupPending,
      projectFilesConsistent' = projectFilesConsistent,
      ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
      sourcesSnapshots' = sourcesSnapshots,
      sourcesLatest' = sourcesLatest,
      diskOriginal' = diskOriginal,
      probePending' = probePending,
      lastOpenedOriginal' = lastOpenedOriginal,
    }
  }

  action beginSplitPinRead(pin: int): bool = all {
    not(SINGLE_SNAPSHOT_PIN_READ),
    not(splitPinRead.active),
    splitPinRead' = {
      active: true,
      pin: pin,
      pinnedFoundFirstRead: sourcesSnapshots.contains(pin),
    },
    lastPinObs' = lastPinObs,
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    diskOriginal' = diskOriginal,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  action finishSplitPinRead: bool = {
    val found = splitPinRead.pinnedFoundFirstRead
    val latest = sourcesLatest
    val pin = splitPinRead.pin
    all {
      not(SINGLE_SNAPSHOT_PIN_READ),
      splitPinRead.active,
      splitPinRead' = { active: false, pin: 1, pinnedFoundFirstRead: true },
      lastPinObs' = {
        valid: true,
        pin: pin,
        latestId: latest,
        pinnedFound: found,
        behind: (not(found) or pin != latest),
      },
      published' = published,
      history' = history,
      committedIds' = committedIds,
      nextEntryId' = nextEntryId,
      sharedReaders' = sharedReaders,
      activeTx' = activeTx,
      txActive' = txActive,
      unlockedCache' = unlockedCache,
      setupPending' = setupPending,
      projectFilesConsistent' = projectFilesConsistent,
      ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
      sourcesSnapshots' = sourcesSnapshots,
      sourcesLatest' = sourcesLatest,
      diskOriginal' = diskOriginal,
      probePending' = probePending,
      lastOpenedOriginal' = lastOpenedOriginal,
    }
  }

  // ── 6. File Provider 原本 PDF の二段検査 (open 前 symlink_metadata + open 後 fd metadata 再検査 + 独立した SHA 検証) ──
  action mutateDiskOriginal(dataless: bool, oversized: bool, sha: int): bool = all {
    diskOriginal' = { dataless: dataless, oversized: oversized, sha: sha },
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    probePending' = probePending,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  action beginOriginalProbe(expectedSha: int): bool = all {
    not(probePending.active),
    not(diskOriginal.dataless),
    not(diskOriginal.oversized),
    probePending' = { active: true, expectedSha: expectedSha },
    published' = published,
    history' = history,
    committedIds' = committedIds,
    nextEntryId' = nextEntryId,
    sharedReaders' = sharedReaders,
    activeTx' = activeTx,
    txActive' = txActive,
    unlockedCache' = unlockedCache,
    setupPending' = setupPending,
    projectFilesConsistent' = projectFilesConsistent,
    ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
    sourcesSnapshots' = sourcesSnapshots,
    sourcesLatest' = sourcesLatest,
    splitPinRead' = splitPinRead,
    lastPinObs' = lastPinObs,
    diskOriginal' = diskOriginal,
    lastOpenedOriginal' = lastOpenedOriginal,
  }

  // open_and_recheck_fd (fd metadata の dataless 再検査) と verify_content_and_stamp (hash_original の上限サイズ検査 + SHA 一致検査) を分離。
  // RECHECK_FD_AFTER_OPEN = false でも hash_original 側のサイズ上限超過遮断と SHA 一致検査は維持されるため、
  // beginOriginalProbe と finishOriginalProbe の間の TOCTOU 窓で dataless 退避が起きた場合のみ反例となる。
  action finishOriginalProbe: bool = {
    val fdDatalessOk =
      if (RECHECK_FD_AFTER_OPEN)
        not(diskOriginal.dataless)
      else
        true
    val hashAndSizeOk = (not(diskOriginal.oversized) and diskOriginal.sha == probePending.expectedSha)
    val fdOk = (fdDatalessOk and hashAndSizeOk)
    all {
      probePending.active,
      probePending' = { active: false, expectedSha: 100 },
      if (fdOk) {
        lastOpenedOriginal' = {
          opened: true,
          fdDataless: diskOriginal.dataless,
          fdOversized: diskOriginal.oversized,
          fdSha: diskOriginal.sha,
          expectedSha: probePending.expectedSha,
        }
      } else {
        lastOpenedOriginal' = lastOpenedOriginal
      },
      published' = published,
      history' = history,
      committedIds' = committedIds,
      nextEntryId' = nextEntryId,
      sharedReaders' = sharedReaders,
      activeTx' = activeTx,
      txActive' = txActive,
      unlockedCache' = unlockedCache,
      setupPending' = setupPending,
      projectFilesConsistent' = projectFilesConsistent,
      ioObservedIncompleteSetup' = ioObservedIncompleteSetup,
      sourcesSnapshots' = sourcesSnapshots,
      sourcesLatest' = sourcesLatest,
      splitPinRead' = splitPinRead,
      lastPinObs' = lastPinObs,
      diskOriginal' = diskOriginal,
    }
  }

  action step = any {
    nondet actor = ACTORS.oneOf()
    cacheUnlockedRead(actor),

    acquireSharedRead,
    releaseSharedRead,
    beginCaseSetup,
    finishCaseSetup,

    nondet actor = ACTORS.oneOf()
    nondet mode = Set("ordinary", "costing", "review", "restore", "ordinary_tamper").oneOf()
    nondet useCached = Set(true, false).oneOf()
    nondet opId = OP_IDS.oneOf()
    nondet payload = PAYLOADS.oneOf()
    beginExclusiveTx(actor, mode, useCached, opId, payload),

    abortExclusiveTx,
    commitExclusiveTx,

    rescanSources,

    nondet pin = Set(1, 2, 3, 4).oneOf()
    checkPinAtomic(pin),

    nondet pin = Set(1, 2, 3, 4).oneOf()
    beginSplitPinRead(pin),

    finishSplitPinRead,

    nondet dl = Set(true, false).oneOf()
    nondet os = Set(true, false).oneOf()
    nondet sha = SHAS.oneOf()
    mutateDiskOriginal(dl, os, sha),

    nondet expected = SHAS.oneOf()
    beginOriginalProbe(expected),

    finishOriginalProbe,
  }

  // ── 不変条件（すべて純粋に状態変数のみを参照し、const フラグを一切参照しない） ──

  // I1: 共有読取ロックと排他書込ロックの相互排他
  val inv_lock_mutual_exclusion: bool =
    not(sharedReaders > 0 and txActive)

  // I2: 公開索引は常にコミット済み履歴記録（または初期版）のみを指し、中断候補を露出しない
  val inv_index_points_to_committed_state: bool =
    if (published.head == 0) {
      published == EMPTY_SNAP
    } else {
      committedIds.contains(published.head)
        and published.rev == history.get(published.head).resultRev
    }

  // I3: コミット済み更新の消失ゼロと履歴鎖の単調連結（孤立コミットゼロ）
  val inv_no_lost_update_or_broken_chain: bool = {
    val activeChain = reachableIds(history, published.head)
    inv_index_points_to_committed_state
      and committedIds == activeChain
      and published.rev == committedIds.size() + 1
  }

  // I4: 案件準備バリア (.setup-pending) 中の未完了状態を通常読取・索引コミットが踏まない
  val inv_no_io_during_setup_barrier: bool =
    not(ioObservedIncompleteSetup)

  // I5: operation_id の一意性（再送二重適用・別内容流用なし）と expected 版の一致
  val inv_operation_idempotency_and_conflict: bool = {
    val activeChain = reachableIds(history, published.head)
    activeChain.forall(id => {
      val rec = history.get(id)
      rec.expectedRev == rec.prevRev
        and rec.expectedHead == rec.prevHead
        and rec.resultRev == rec.prevRev + 1
        and activeChain.forall(otherId =>
          (otherId == id) or (history.get(otherId).opId != rec.opId)
        )
    })
  }

  // I6: Mode 権限境界と確認版・復元台帳の追記専用性
  val inv_protected_ledger_privilege: bool = {
    committedIds.forall(id => {
      val rec = history.get(id)
      rec.afterReviewCount >= rec.beforeReviewCount
        and rec.afterRestoreCount >= rec.beforeRestoreCount
        and ((rec.afterCosting != rec.beforeCosting) implies (rec.mode == "costing" or rec.mode == "restore"))
        and ((rec.afterReviewCount != rec.beforeReviewCount) implies (rec.mode == "review" and rec.afterReviewCount == rec.beforeReviewCount + 1))
        and ((rec.afterRestoreCount != rec.beforeRestoreCount) implies (rec.mode == "restore" and rec.afterRestoreCount == rec.beforeRestoreCount + 1))
    })
  }

  // I7: 資料台帳の pin_status 観測結果が単一スナップショットとして無矛盾（pin == latest なら必ず発見され behind にならない）
  val inv_pin_status_consistent_snapshot: bool =
    lastPinObs.valid implies (
      (lastPinObs.pin == lastPinObs.latestId) implies (lastPinObs.pinnedFound and not(lastPinObs.behind))
    )

  // I8: 開かれた原本 PDF fd は dataless でも上限超過でも sha 不一致でもない
  val inv_opened_original_fd_verified: bool =
    lastOpenedOriginal.opened implies (
      not(lastOpenedOriginal.fdDataless)
        and not(lastOpenedOriginal.fdOversized)
        and (lastOpenedOriginal.fdSha == lastOpenedOriginal.expectedSha)
    )

  // 総合安全不変条件
  val inv_all_safety: bool = all {
    inv_lock_mutual_exclusion,
    inv_index_points_to_committed_state,
    inv_no_lost_update_or_broken_chain,
    inv_no_io_during_setup_barrier,
    inv_operation_idempotency_and_conflict,
    inv_protected_ledger_privilege,
    inv_pin_status_consistent_snapshot,
    inv_opened_original_fd_verified,
  }

  // 到達性証跡: 現行設計の既定サンプリングで深さ 3 以上のコミット鎖へ実際に到達することを ng (Invariant violated) で確認する
  val reach_depth_3_witness: bool =
    committedIds.size() < 3
}

// 現行設計（全 8 ガード有効）
module caseStoreCurrent {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 1: 共有読取ロックと排他書込ロックの競合検査を外した場合
module noLockExclusion {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = false,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 2: 排他ロック取得後に現在値を読み直さず、ロック外の写しで更新計画を立てた場合
module noRereadUnderLock {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = false,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 3: .setup-pending バリア検査（読取・コミット直前再検査）を外した場合
module noSetupBarrier {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = false,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 4: expected(revision, head) と operation_id 照合を外した場合
module noExpectedAndOpIdCheck {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = false,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 5: Mode (ordinary / costing / review / restore) 権限ガードを外した場合
module noModePrivilegeGuard {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = false,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 6: 候補検証・履歴記録の前に索引を先行更新してしまった場合
module noPublishIndexLast {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = false,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 7: sources.kdl の pin と latest を 2 回の別読取に分割した場合
module noSingleLedgerPinRead {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = false,
    RECHECK_FD_AFTER_OPEN = true
  ).*
}

// 比較モード 8: File Provider 原本 open 後の fd metadata 再検査を外した場合（SHA 照合は維持）
module noPostOpenRecheck {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = true,
    REREAD_UNDER_EXCLUSIVE_LOCK = true,
    ENFORCE_SETUP_BARRIER = true,
    CHECK_EXPECTED_AND_OP_ID = true,
    ENFORCE_MODE_PRIVILEGE_GUARD = true,
    PUBLISH_INDEX_LAST = true,
    SINGLE_SNAPSHOT_PIN_READ = true,
    RECHECK_FD_AFTER_OPEN = false
  ).*
}

// 比較モード 9: 全設計ガードを外した naive 実装
module caseStoreNaive {
  import CaseStoreSpec(
    ENFORCE_LOCK_EXCLUSION = false,
    REREAD_UNDER_EXCLUSIVE_LOCK = false,
    ENFORCE_SETUP_BARRIER = false,
    CHECK_EXPECTED_AND_OP_ID = false,
    ENFORCE_MODE_PRIVILEGE_GUARD = false,
    PUBLISH_INDEX_LAST = false,
    SINGLE_SNAPSHOT_PIN_READ = false,
    RECHECK_FD_AFTER_OPEN = false
  ).*
}
