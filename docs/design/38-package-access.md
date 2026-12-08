# 38. パッケージ別の利用権限と共通の成果品出力

> **Status**: Retired — OSS ローカルファースト化に伴い CreoID・Stripe / Apple パッケージ課金構想と旧 HTTP 課金層を廃止。`shell/packages.ts` の 10 画面区分と `DeliveryScreen`（`screen: "delivery"`）の契約は [design 22](22-package-workspace.md)・[design 39](39-cad-workspace.md) で維持
> **Related**: [spec 38](../spec/38-package-access.md)、[spec 39](../spec/39-cad-workspace.md)、[design 22](22-package-workspace.md)
> **対象（当時の記録）**: `apps/desktop/ui/src/shell/`、`apps/desktop/ui/src/workspace/{delivery.ts,components/DeliveryScreen.tsx}`、`apps/desktop/native/src/auth/`

## 現状との違い

nightly `f1ab8a1`では案件ホーム・資料は共通画面で、図面レビュー・成果品と納品は8業務パッケージ内の準備中画面である。
`shell/packages.ts`は入口の登録であり、利用権限の判定器ではない。

現行の`subscriptions/model.rs`は一律契約を`Full / ReadOnly`へ写す。
Webの積算CSVとSTL生成にはStripe設定に応じた有料条件がある。
ローカルstdioの積算CSV出力には課金条件がない。
この提供方針を、共通4機能・専門6パッケージの利用権限へ置き換える。

## 構成

- 共通の画面定義: `project`、`sources`、`drawing-review`、`delivery`。
- 専門パッケージの識別子案: `estimate`、`cad`、`bim-cim`、`model`、`survey`、`site`。
  画面ID（例えば`estimate-v2`）と販売するパッケージの識別子は分ける。
- 操作の定義: 認証が必要な共通操作か、どの専門パッケージが必要かを明示する。
  成果品生成・出力は共通に分類し、画面の分類から操作権限を推測しない。
- 購入経路: StripeとAppleの検証結果を、共通のパッケージ利用権限へ変換する。

CreoIDを利用者の識別子とし、購入元、購入元の取引識別子、対象パッケージ、月額/年額、
有効期間、取消・返金等の状態を区別する。商品IDから対象パッケージへの対応は管理するカタログで決め、
クライアントが申告したパッケージ名だけでは付与しない。
同じ通知の再送や順序逆転で権限を重複付与・復活させない。

Creo MemoriesのOAuth接続やAtlas紐づけは利用権限の条件にしない。

## 変更する単位

### 1. 画面の区分

画面一覧を共通4項目と専門6項目に整理する。画面IDと保存済み画面の復元を維持する。
準備中表示を残し、単なる分類変更で未実装の操作を利用可能と表示しない。
案件ホーム・資料・図面レビュー・成果品と納品の提供区分は一か所で定義する。

実装（2026-11-07）: `shell/packages.ts` の `SCREENS` が10項目の画面ID・名称・説明・`tier`
（`common` / `specialized`）・`ready` を持つ唯一の定義。見出しの順と名前は `TIERS`。
`screenEntry` は現在画面から選択中の項目を導き、旧積算入口と5工程を `estimate-v2` に対応づける。
`ScreenPicker` は `TIERS` ごとに `role="group"`（見出しで `aria-labelledby`）を描き、
初期フォーカスと上下・Home・End の移動は表示順で数える。`PackageEntry` は区分を表示し、
共通の準備中画面に「専用の作業機能」や専門パッケージの案内を出さない。
`tier` は提供区分の表示であり、利用権限の判定には使わない（単位3で操作ごとに判定する）。

### 2. 共通の生成・出力

既存のCSV/STL生成経路から有料契約への依存を外し、CreoIDの認証と案件へのアクセス判定を維持する。
課金未設定かどうかを、認証不要の理由として流用しない。
CSVの内容、確度表示、納品台帳、ハッシュ、出力元revisionを維持する。
共通画面から実装済みの生成・出力操作に到達できる入口を用意する。

ローカルstdio・desktop IPC・HTTPの各経路で認証情報の渡し方は異なるため、
HTTPの有料条件を外しただけで全経路の認証が揃ったと判断しない。
現在のローカル運用とオフライン権限の扱いは、永続データを失わない形で設計する。

実装（2026-11-24、デスクトップの共通「成果品・納品」画面）:
`shell/packages.ts` の `delivery` を `ready: true` にし、`workspace/delivery.ts`（純関数）と `workspace/components/DeliveryScreen.tsx` を追加した。
1. **CAD の清書物（spec 39 単位4）**: `activePlan().documents` ごとに `exports`（`GFP/<文書名>.pdf` / `.dxf` / `.glb` / `.json`）を更新時刻・サイズつきで一覧表示し、この画面から直接 `PDF` / `DXF` / `GLB` の `plan_export` 依頼文をチャット入力欄へ差し込めるほか、CAD 作業場の STEP 6「清書」へ移動できる。
2. **積算の確認版 CSV 出力と納品台帳**: `activeFacts().sessions` から出力対象の積算案を選び、`review_read`（`{ kind: "current" }`）で記録済みの条件付き確認版を表示して、`review_export` IPC により Agent を介さず直接版対応 CSV を `GFP/` へ出力できる（元保存版・ハッシュ・サイズを維持）。あわせて現在の積算案の CSV 出力をチャットで頼むボタン、積算の見積確認 STEP への移動ボタン、および `activeFacts().deliveries`（`GFP/estimate/deliveries.jsonl`）の納品台帳一覧（その後に保存版が進んでいれば現在の保存版を注記）を備えた。
3. **閲覧対象と不変条件**: ファイルや出力履歴の存在を検収済み・承認済みとは扱わない。相談文の差し込みと `screen: "delivery"` からの通常送信には `deliveryMessage` で `[成果品・納品の閲覧対象]`（案件 ID・図面文書・積算案 ID）を添え、`hasViewingHeader` で他画面の見出しと二重包装しない。

### 3. 専門パッケージの利用権限

一律の`Full`をそのまま6パッケージの権限とみなさない。
操作ごとの必要パッケージを実行側で確認し、UIは同じ判定結果を使って購入・復元・期限等を案内する。
一つの購入元で失効しても、別購入元の有効な同パッケージ契約まで消さない。
アカウント切替時に前のCreoIDの権限を使い回さない。

### 4. 購入接続と移行

6パッケージ×月額/年額の商品対応を用意し、Stripe・Appleの購入検証、更新、取消、復元を接続する。
料金・商品ID・既存一律契約の扱いが決まるまでは、本番の商品登録や契約の書換えを行わない。
Appleの配布形態と購入導線は、実装時点の公式仕様を確認して決める。
本書では外部サービスのAPI仕様や審査条件を確認済みとは扱わない。

## 検証

- 画面操作: 共通4項目・専門6項目、準備中表示、選択・復元・キーボード操作、チャット状態の保持。
- 共通出力: 認証済み未契約者の生成成功、未認証拒否、案件アクセス境界、CSV/STL内容、台帳の継続。
- 専門利用: 6種の権限の独立性、月額/年額の同等性、Stripe/Appleの同等性、アカウント切替。
- 購入連携: 検証失敗、通知重複・順序逆転、期限終了、返金・復元、既存契約の移行。
- 実サービス接続、sandbox購入、署名済みアプリ、常用環境への配布はそれぞれ別の証拠を残す。

## やってはいけない

- 出力を無料にする変更と、認証・案件アクセス判定を外す変更を混ぜない。
- 準備中の機能を、購入しただけで利用できると案内しない。
- 購入画面の成功応答だけで権限を確定しない。
- 既存契約の解釈や料金を、実装の都合で自動決定しない。

## Status log

- 2026-11-07: 提供区分と月額/年額の裁定を反映。画面分類、共通出力、専門利用権限、購入接続の4単位へ分割した。現在は文書のみで、アプリ・HTTP・課金の振る舞いは変更していない。
- 2026-11-07: 単位1を実装。Bunの区分・グループ・準備中画面のテストをRED→GREEN、`test-package-switcher.mjs` の実WKWebView（1280×900 / 800×600）に区分グループと準備中画面の区分の確認を追加。HTTP・課金・native・保存形式は変更していない。
- 2026-11-24: デスクトップの共通「成果品・納品」画面（`screen: "delivery"`）を実装。`workspace/delivery.test.ts` で純関数と実 App DOM（CAD 清書物・清書依頼・積算の確認版 CSV 出力・納品台帳・閲覧対象見出しの単一付与）を検証し、`test-package-switcher.mjs` の `delivery` 検査を共通画面に更新した。
