# 01. 積算の共通基盤

> **Status**: Implemented（2026-10-28、現行責務を照合。末尾の検証記録は各実施時点のもの）
> **Related**: 設計記録、[ARCHITECTURE](../ARCHITECTURE.md)、[LOCAL-FIRST](../LOCAL-FIRST.md)
> **対象**: `crates/estimate/gfp-estimate-core/`, `crates/estimate/gfp-estimate/src/estimate_session/`, `apps/desktop/native/src/estimate.rs`, `apps/desktop/native/src/phases.rs`, `apps/desktop/ui/src/`

## 目的と範囲

Claude / Codex 対応に先立ち、積算の計算とファイル契約をサーバ・GUIから独立させる。
当初の共通整理（2026-09-13）はREST/MCPの接続方法、案件フォルダ、当時のsessions.json v4、
CSV、単価・チェック規則を維持して行った。現在の保存版はcoreの `storage::SESSIONS_VERSION`
（v6）を参照し、版の経緯は [LOCAL-FIRST](../LOCAL-FIRST.md) に記す。
後続のCodex/Claude Chatは [共有チャット基盤](11-shared-agent-chat.md) で扱う。

## 構成

- `gfp-estimate-core`: 数量・金額計算、単価とチェック、積算モデル、CSV、sessionsの読取契約。
  `estimate/model` は建築モデル契約、`estimate/checks` は検査規則、`estimate/mod` は数量・積算生成。
  `cad-core` の図面分類とschema/serde等の契約ライブラリにだけ依存し、GUI・HTTP・DB・PDFライブラリに依存しない。保存先を選んだりファイルを書いたりしない。
- `cad-core::drawing`: 図面名称・図番から分野を分類する共通規則。PDF側の既存公開パスも再exportで維持する。
- `gfp-estimate`: PDFと永続化のI/O、共通の初期積算準備、REST/MCP/Unison adapter。
  計算ヘルパーをRESTから借りず、各入口が同じ共通処理を使う。
- `gfp-app`: 1回読んだsessionsから工程と明細の表示用部分型を導く。
  `session_snapshot` が読取結果を保持し、各画面が部分型へ投影する。
  表示用型をサーバの全量型へ無理に統合しない。金額と保存版はcoreを参照する。
- `apps/desktop/ui`: 資料台帳の型・純関数をsourcesへ置き、会話foldから分離する。ファイル名表示は `path.ts` に置く。

## 契約

ファイル不在は未作成として空を返す。I/O失敗・未知版・不正形式は理由を返し、空案件と区別する。
表示用部分型の未知キー許容を保つ。ファイルの同時更新時も、工程と明細は1つの読取結果から導く。
サーバ固有の破損JSON退避・旧版移行はstoreに残し、保存版の定数をcoreから参照する。
保存トランザクション、PDF実行上限、Chat lifecycle、永続化方式の移行は別の実装単位とする。

工種チェックの硝子工事は、住宅では建具への包含確認を案内する（A2 / B-15、
設計記録）。用途は `EstimateSession::resolved_use()` の明示値優先・
案件名からの推定を共用し、構造だけで住宅扱いしない。建具カテゴリの存在だけでは確認を消さず、
硝子を別計上したカテゴリや「建具・硝子工事」の明示で従来どおり充足する。
非住宅と他工種の未計上案内、Info の重要度、カテゴリ名だけでの同定を維持する。
包含の根拠は建具明細の note に残す案内とし、確認状態の新設・note の自動判定・保存版変更は行わない。
MCP の initialize・GetSession・積算士 prompt と skill・KDL の説明も、この案内に揃える。

## 検証

既存の積算・CSV・共有fixtureテストをcoreへ移し、サーバ側には保存・API契約の検証を残す。
読取不能の回帰を先に確認する。core/backend、apps/web-legacy、apps/desktop/uiのテストをCI必須にする。
native起動・検証の前にapps/desktop/uiを生成し、古いUIの埋込を防ぐ。

## やってはいけない

- 共通crateへHTTP、GUI、認証、PDF実行の依存を持ち込まない。
- 構造移動と単価・業務ルールの変更を混ぜない。
- 純粋な型・関数移動だけを理由にファイル版を上げない。
- 住宅の建具が計上されているだけで、硝子を確認済みとみなさない。

## Status log

- 2026-09-13: 共通整理を先行し、Codex対応はVP参照で後続とする方針で着手。
- 2026-09-13: core分離・prepare・共通読取・sources分離・CI/mise整備を実装。
  core 152件、backend 133件（9 ignored）、native 240件（2 ignored）、図面分類15件、
  apps/desktop/ui 93件、apps/web-legacy 26件が通過。`mise run check`（native Clippy / TS型検査を含む）と両Web buildも通過。
  native実機UI・署名起動とGitHub CIは別途確認。
- 2026-10-27: A2 / B-15。工種チェックへ解決済みの用途を渡し、住宅の硝子を建具への包含確認として案内する。

- 2026-10-28: C3-1。現在のcore所有・GUI投影と保存版の参照先を入口文書へ反映。当時のv4と検証記録を現在の状態から区別した。実装変更・試験の再実施は含まない。
