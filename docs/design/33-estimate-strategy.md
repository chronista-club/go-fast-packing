# 33. 保存時の上流状態と方針を固定する

> Status: Implemented（実App・CI検証中）
> Related: spec 33、design 25・27・32、設計記録

## 保存型

`EstimateSession.strategy: Option<Strategy>` を追加し、Noneはserializeを省略する。
sessions schemaは10。空の新キーを旧snapshotへ追加せず、旧履歴hashを保つ。

`Strategy` は保存済み `draft` と `confirmed` を持つ。
`Draft` は `content`（方針本文・順序つき作業一覧・保留の扱い）、保存元revision・保存版revision、`Basis` を持つ。
`Confirmed` は保存済みDraftと確定revisionを持つ。過去版は既存履歴を通して保持する。

`Basis` はcoreが同じsessionから生成する。資料のID/表示名/参照path/hash/size、読取履歴未記録、
前提records、確認事項records、前提の影響表示、明細ID/名称を保持する。
採用時回答と現在の回答、採用内容と未採用下書きは区別したまま残す。
数量・金額・更新時刻・strategy自身を含めない。集合の順序はIDで正規化し、作業順は利用者の順序を保持する。

## 操作

- `strategy.save`: Contentを検証し、現在の上流からBasisを作って下書きと同時保存する。
- `strategy.confirm`: 保存済み下書きがあり、現在Basisとの相違がないことを確認して確定する。
  上流変更があれば拒否し、利用者の再確認・再保存を必要とする。
- `inspect`: 下書き/確定基準のそれぞれと現在Basisを比べ、変更区分を返す。
  全session revisionの違いだけを要見直しとしない。基準に含まれない数値更新は対象外。

I/Oは `gfp-case-store::mutation` を再利用し、期待版/head・操作ID・排他・履歴/PDF強検証を維持する。
GUIとMCPは同じ操作へ接続し、UIが保存済みの上流内容を組み直さない。
nativeは `auth/mod.rs` と `app/case_view.rs` に最小IPCを接続し、共有shellには触れない。

## 試験

型往復・旧同一性、保存と確定の分離、固定基準不変、上流訂正・追加・削除・欠落、
数量更新の非影響、同一版の要約、競合・再送・応答不明・案/過去版切替・入力保持を試験する。
架空案件の実Appと旧writer実バイナリの拒否は単体試験と分けて記録する。

## やってはいけない

- 確定操作の際に、表示していなかった最新上流へ勝手に置き換える。
- 未記録・不明を読取済み・一致・解決済みと表示する。
- 保存元revisionだけで全変更を要見直し扱いする。
- 方針確定で前提の要確認を消す、数値や検算を書き換える。

## Status log

- 2026-11-06: nightly 6834109から調査・草案・保存往復REDを準備。具体案承認後にREDから実装。schema10・共通mutation・最小IPCへ接続。

## 版番号と出典閲覧

`source_revision` は保存操作が読み取った上流の版 N、`saved_revision` は下書きと
Basis が履歴へ保存された版 N+1。`confirmed.revision` は明示確定を書いた版である。
資料の閲覧は `draft.saved_revision` の検証済み採用PDFへ固定する。保存元の版や
確定版・現在版へ差し替えず、欠落・不一致は閲覧エラーとして扱う。

## UIと後続の契約

native の SessionView、MCP の GetStrategy / get_session、画面の要約は同じ保存済み
Strategy と core の inspect を投影する。未保存の入力から確定基準を組み直さない。
入力は案件・案ごとに保持し、遅延応答で別案を再読込しない。同じ操作の照合は
operation_id / intent / expected を固定し、transport request_id のみ変える。
失敗後は現在版を読み直してから、同一revisionでも新しい操作へ入力を引き継げる。

下書きと確定基準を別々に比較する。差分のない同じ本文でも、利用者が上流を確認して
再保存する操作を許可する。未知のPDF hash/sizeは差分の有無と別に未取得と表示する。
