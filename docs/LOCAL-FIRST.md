# local-first — 設計 SPEC（積算は手元で完結する。雲は要らない）

> **OSS 公開に伴う追記**: 凍結していた旧クラウド HTTP MCP・`apps/web-legacy`・課金層は OSS 公開時に撤去済みであり、現在は完全ローカル実行（stdio MCP）に一本化されている。以下の旧 live / JSON に関する記述は設計経緯の記録として保持する。
>
> **2026-11-04 更新**: 案件のproject/sources/sessionsは新規保存からKDLを使う。
> 現在はKDL専用。旧JSONの読取・変換は廃止し、バックアップを保持する。
> 本文の旧保存形式・退避方針より [design 23](design/23-case-kdl.md) と
> [KDL保存規則](guide/23-case-kdl.md) を優先する。

> 状態: **確定**（2026-09-02）。
> 関連: [`PROJECT-SOURCES.md`](./PROJECT-SOURCES.md) §6-1（投入経路 = 本 SPEC で決着）、
> [`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) §8-8（live / local の共存 = 本 SPEC で決着）。

## 0. TL;DR

gfp-app は **手元の `gfp-estimate --mcp-stdio` を積算士に注入する**。図面は案件フォルダにあるまま
読み、積算セッションもマシンの中に残る。ログイン・招待・API キーは gfp-app の導線から消える。
live の HTTP MCP（`mcp.gfp.works`）と apps/web-legacy は**凍結**（新機能を足さない。`GFP_APP_MCP_MODE=live`
の opt-in でだけ使える）。課金（Gate A / Stripe）は**一旦置く**。

**Why — persona が欲しいものに、雲は 1 つも寄与しない。**

一人の建築士事務所（図面は Box で授受）の席に座ると、欲しいものは 8 つに絞れる:
① 図面を受け取ったフォルダでそのまま積算を頼める ② 何を前提に積算したかが残る ③ 改訂図の差分が
分かる ④ 成果物が案件フォルダに落ちて ANDPAD へ持っていける ⑤ 自分の Claude が使え、設定は裏で
済む ⑥ データは手元、案件フォルダごとコピー / 退避できる、客先図面をよそのサーバに置かない
⑦ 速い、オフラインでも動く ⑧ 使い方を覚えない。

live サーバはむしろ引き算だった: ログイン / 招待 / キー鋳造がオンボーディングに乗る、`AddDocument` は
base64 で 10MB 目安（工場図面 4 分冊だけで 12MB）、ネット必須、L1 / L2 の「MCP 未認証」事故は
すべて注入と鍵の層で起きた（PROJECT-LAYOUT §1.6）。

## 1. 実測（2026-09-02）

- **R2 の検収で段差が見えた**: 図面は案件フォルダにあるのに、gfp-app の積算士は live にしか
  セッションを持てない。R3（`snapshot_id` pin + sha256 照合）はこの段差を跨げない
- **sandbox は MCP サーバに掛からない**: claude の sandbox（`host.rs::sandbox_settings_json`、
  書き込みは cwd と一時 dir のみ）を有効にしたまま、claude が spawn した stdio の積算サーバが
  cwd 外の app support dir へ `sessions.json` と原本を書け、案件フォルダの PDF を
  `CreateSession(pdf_paths)` で読めた（`~/gfptest/` で測定 = 事前許可の交絡なし）。
  したがって L-1 はデータ置き場を動かさずに成立する

## 2. 決定

| 論点 | 決定 |
|---|---|
| gfp-app の積算 MCP | **手元の stdio**（`docs/LOCAL-FIRST.md` L-1、`mcp_local.rs`）。live は `GFP_APP_MCP_MODE=live` の opt-in |
| `gfp-estimate` の置き場 | gfp-app が探す: env `GFP_ESTIMATE_BIN` → gfp-app 自身の隣（`current_exe` は canonicalize。symlink farm 経由で古い方を掴まない）→ app support `bin/` → PATH。起動時に無ければ**注入のたびに再探索**（build 後に再起動を強いない）。解決後に `--version` で版を突き合わせ、不一致は warn + GUI に「版が違います」。`mise run app` は両方 build する（個別 2 行） |
| 積算セッションの置き場 | 案件に属するので **`<案件>/GFP/estimate/`**（L-2 ✅）。紐付け済みで案件フォルダが見つからないときは注入しない（分裂を避ける）。原本コピー（`docs/<sha256>.pdf`）は**案件フォルダ外の PDF と旧データのためにだけ**マシン側に残る（L-3 ✅） |
| セッションの資料 | PDF を複製せず、**台帳 `sources.json` と同じ相対パス + sha256 で参照**（`documents[].source_path`、L-3 ✅）。読むたびに sha256 で照合し、動いていれば台帳から sha256 で探す |
| セッションの根拠 | **`snapshot_id`** = 台帳の受領スナップショットに pin（L-3 ✅）。「◯月◯日受領図による」の機械可読版 |
| 納品台帳 | **`<案件>/GFP/estimate/deliveries.jsonl`**（L-5 ✅、`sessions.json` の隣。何を・いつ・どの revision / 受領図で納品したか）。証跡の写しが要るなら後で雲へ |
| apps/web-legacy・live MCP | **凍結**。claude.ai web 版からの導線は主戦場ではない（2026-08-30 裁定「gfp-app がメイン」） |
| 課金 | **一旦置く**。復活させるなら「納品として登録する瞬間」に薄い雲（アカウント・課金・台帳）を呼ぶ |

これで PROJECT-SOURCES §6-1（投入経路 = 手元で積算）と PROJECT-LAYOUT §8-8（gfp-app は local だけ
注入するので共存しない）が同時に閉じる。

## 3. 段階

| 段 | 内容 | 完了条件 |
|---|---|---|
| **L-1** ✅ | 注入を URL + headersHelper から `{"command": gfp-estimate, "args": ["--mcp-stdio"]}` へ。バイナリ探索。積算 MCP 行は「ローカル」表示で Login / Logout を出さない | gfp-app の積算士が案件フォルダの PDF で `CreateSession` できる。鍵の層を通らない |
| **L-2** ✅ | 積算セッション（`sessions.json`）を app support `estimate/` から **`<案件>/GFP/estimate/`** へ（案件ごと。注入時に案件フォルダを渡す）。**原本コピー（`docs/<sha256>.pdf`）はマシン側に残す** — 図面は案件フォルダに既にあり、ハッシュ名の複製が Box に同期されるのは「GFP の都合は隠す」に反する。未紐付けの project と Claude Desktop の `gfp-local` は従来どおり app support。**L-1 期に app support 側へ作った積算セッションは移行しない**（ファイルは残る。必要なら手で移す = PROJECT-LAYOUT §5 の方針） | 案件フォルダをコピーすると積算セッション（明細・flags・資料一覧）が復元する。ページ単位ツールの原本解決は L-3（台帳の sha256 参照）で完成 |
| **L-3 = R3** ✅ | gfp-app が注入時に **`GFP_CASE_DIR`** を渡し、gfp-estimate は案件フォルダ内の PDF を**複製せず**台帳と同じ相対パス + sha256 で参照（`source_path`、`originals::intake_local`）。ページ単位ツールは `resolve_original` で **`<案件>/<source_path>` を sha256 で照合 → 台帳を sha256 で検索 → 原本コピー** の順に解決する（改訂で中身が変わった図面を黙って読まない）。セッションは台帳の最新スナップショットに **`snapshot_id` で pin**（作成時、`AddDocument(pdf_path)` で付け替え）。資料 Screen で**受領日 / 発行元 / 表示名を人が確定**（`update_snapshot`、確定すると `confirmed`）。同時に gfp-estimate の `sessions.json` を**ファイル真値**にした（§4 の 2 件を決着: 壊れた JSON は `sessions.json.corrupt-<時刻>` へ退避して空起動、書き込みは flock + 読み直し + temp/rename で相手のセッションを消さない） | 積算が「どの受領図によるか」を持ち、照合できる。案件フォルダ内の図面はマシン側に複製されない |
| **L-4 = R4** ✅ | スナップショット差分・図番重複の提示（2026-09-03、[`PROJECT-SOURCES.md`](./PROJECT-SOURCES.md) §2.6）。gfp-app が台帳の最新と 1 つ前から差分を**純関数で導き**（`sources/diff.rs`、台帳には書かない）、`gfp:sources` の `diff` で資料 Screen に「◯月◯日受領図から: 新しい図面 n 枚 / 差し替え k 枚 / 消えた図面 j 枚 / 図番重複 m 組」と行のバッジ（新 / 差替 / 重複）を出す。gfp-estimate は `GetSession` で pin が台帳の最新より古いとき **`pin_behind: true` + `latest_snapshot` + `pdf_changed` + `hint`** を返し、図面 PDF が変わっていれば（`pdf_changed`）積算士が「新しい受領図があります」と言える（改訂図を `AddDocument(pdf_path)` で束ねると pin が進む。図面以外の変化だけなら「pin はそのままでよい」）。図番単位の差分は積算士には渡さない（diff の 2 実装目を持ち込まない） | 「新しい図面が n 枚 / 図番重複 m 枚」が出る。積算士が pin 遅れを告げる |
| **L-5** ✅ | 納品 CSV を案件フォルダへ（2026-09-04、persona ④「成果物が案件フォルダに落ちて ANDPAD へ」）。gfp-estimate に **`ExportCsv`**（stdio 専用、課金ゲート無し）を追加。`session_to_csv`（REST の納品と同じ純関数）を **`<案件>/GFP/見積_YYYYMMDD.csv`** に書く（PROJECT-LAYOUT §3.1 の木のとおり。同日 2 回目は `_2` の枝番、`create_new` で**上書きしない** = 納品は不変イベント）。納品台帳 `GFP/estimate/deliveries.jsonl` に sha256・相対パス・revision・`snapshot_id` を追記（`DeliveryRecord` に 3 フィールドを serde default で追加、live の旧行も読める）。応答に `pending_confirmations`（要確定リストの行数）と `pin`（L-4 の `pin_behind` / `pdf_changed`）を載せ、積算士が「要確定 n 行」「古い受領図による納品」を先に言える。**案件フォルダ注入時は `out_dir` を受けない**（`GFP/` 固定。LLM が任意の場所へ書ける経路を作らない = 読み取り側の `resolve_in_case` と同じ規律、レビュー指摘）。未注入（Claude Desktop）は `out_dir` 必須、HTTP は拒否。書き込みは `create_new` + 枝番で、途中で失敗したら残骸を消す。積算士プロンプトに手順 8「納品」、共通積算ルール seed に「CSV は ExportCsv で」 | 積算士に「納品して」と言うと `GFP/見積_YYYYMMDD.csv` が落ち、台帳に残る |
| **B-10** ✅ | 掃除の口（2026-09-05）。`DeleteSession`（**confirm 二段構え** — 省略すると消さずに中身と納品履歴を返す）と `DeleteDocument`（資料を外すが**明細は残す**、出典だけ刈る）を MCP に追加。切り分け用の空セッションが溜まって消せない、という実運用の詰まり（答え合わせ #1 の B-10）への対処 | 失敗したセッションを掃除できる |
| **L-6** ✅ | `sessions.json` の版ガード。現在は共通coreの `storage::SESSIONS_VERSION`（v6）と `decode_sessions` が読取契約を所有し、サーバのstoreがロック・移行・保存を担当。GUIは `session_snapshot` から同じ契約で表示用部分型へ投影する。未知版は `store_error` と書込拒否で伝え、既存ファイルを保つ | 旧版が新しい保存データを上書きしない。キー追加時の版更新を `sessions_key_set_is_pinned` で検知する |

### 保存版の現在地と経緯

現在の版定数は [`gfp-estimate-core/src/storage.rs`](../crates/estimate/gfp-estimate-core/src/storage.rs) の
`SESSIONS_VERSION = 6`。GUI独自の `SESSIONS_VERSION_KNOWN` は使わず、同じcoreでdecodeする。
サーバの破損JSON退避・旧版移行・書込トランザクションは `gfp-estimate::estimate_session::store` に残す。
v5は数量確度と採用単価の根拠、v6は図面・工事範囲・明細の照合記録を追加した
（[単価管理](design/05-estimate-pricing.md)、[照合設計](design/18-estimate-reconciliation.md)）。

<details>
<summary>L-6導入時（2026-09-04、v2〜v4）の記録</summary>

`sessions.json` の版ガード（2026-09-04）。ファイルを **`{"version": 2, "sessions": {id: …}}`** の形にし（`store.rs` `SESSIONS_VERSION`）、自分より新しい版は触らない（読みは空・書きは Err、`sources.json` と同じ規律）。L-5 以前の裸の map（v1）は読め、**lock が取れた起動時に v2 へ移行**する（FS を変える例外は退避と同じ場所に限る。`list` / `get` の読み取りは移行しない）。読めない store は `ListSessions` が `store_error` + hint で伝える（黙って 0 件にしない）。**永続化される型（EstimateSession / SessionDocument / SessionItem / CrossCheckFlag）にキーを足したら版を上げる**規律で、旧版が未知キーを落として書き戻す data-loss を止める — テスト `sessions_key_set_is_pinned` が鍵集合を固定し、足すと落ちて版上げを促す（enum の variant 追加は旧版が読めず拒否するので対象外）。8/31 以前の版は v2 を読めず**起動しない**（`from_str(..)?`、症状は `invalid type: integer 2, expected struct EstimateSession`）= 更新の合図、L-3〜L-5 は「読みは空・書きは拒否」。**起動中の旧プロセス**（メモリの v1 を丸ごと書き戻す）は守れない — Desktop のバイナリを更新して再起動する。**v3（2026-09-04、S3.1）**: `SessionItem.sources`（出典の構造化、`PANE-MECHANISM.md` §7 S3.1）でこの規律を初めて使った — v2 は読め、lock が取れた起動時に v3 へ書き直す。CSV に 11 列目「出典」。**v4（2026-09-04、B-4 = 答え合わせ #1）**: `EstimateSession.use_type` / `structure`（用途・構造の明示。None は省略。`CreateSession(use_type, structure)` / `UpdateSession` で書く）— 用途別プリセット `check=use_preset` と構造別チェックリストの軸。v3 は読め、lock が取れた起動時に v4 へ書き直す。gfp-app は `SESSIONS_VERSION_KNOWN = 4`（読まずに素通り）

上記の版番号とGUI定数は導入当時の実装を指す。現在の所有と版はこの節の冒頭を参照する。

</details>

## 4. 残る本物のユーザー課題（雲ではなくフォルダ共有の問題）

- 同じ案件フォルダを 2 人が同時に開いたときの `GFP/` 書き込み競合（PROJECT-LAYOUT §8-3）
- Box の placeholder を積算士が読むときの暗黙ダウンロード — `CreateSession` / `AddDocument(pdf_path)` は
  「この PDF を読め」という明示操作なので読む（意図どおりのダウンロード）。**照合経路（RenderRegion 等の
  `resolve_original`）は placeholder を読まずに「Finder でダウンロードして」と案内する**（L-3。分単位の
  無言ブロックより対話として正しい）
- ~~**版混在で `source_path` / `snapshot_id` が落ちる**~~ → **決着（L-6）**: `sessions.json` に
  トップレベル `version`（`sources.json` と同じ版ガード）。旧版（app support `bin/` の 8/31 ビルドが
  Claude Desktop で稼働中だった = 実害）は v2 を読めず起動しない、L-3〜L-5 は読みは空・書きは拒否。
  `#[serde(flatten)]` で未知キーを保持する案は、出荷済みの旧版には効かず（旧版を止めるのは wrapper の形）
  構造体リテラル 40 箇所超に触るので採らず、「キーを足したら版を上げる」規律 + 鍵集合を固定するテストで代える。**起動中の旧プロセスは守れない**（メモリの v1 を
  丸ごと書き戻す）ので、Desktop の `gfp-local` は新しいバイナリに差し替えて再起動する
- Claude Desktop の `gfp-local`（手コピーのバイナリ + 手書き設定）は GFP の管理外のまま。gfp-app が
  同梱するバイナリを Desktop にも向けられるかは未決
- **unison channel の KDL（`gfp-estimate.kdl`）の tool description は L-3 以降の pin 語彙（`snapshot_id` /
  `source_path` / `pin_stale` / `pin_behind`）を持たない**。pin は `GFP_CASE_DIR` 注入 = stdio 専用の概念で
  live（凍結）には現れないため、L-3 / L-4 では据え置いた。`mcp.rs` 冒頭の「KDL と両方を触る」規律とは
  ずれているので、live を起こすときに棚卸しする
- ~~**`sessions.json` は案件フォルダに出たことで Box の conflict copy / 部分同期に晒される。**~~ →
  **決着（L-3）**: 壊れた JSON は `sessions.json.corrupt-<時刻>` へ退避して空で起動する
  （`store.rs::quarantine`）。Box の conflict copy 自体（`sessions (1).json` 等）は GFP は拾わない
- ~~**同じ案件を 2 プロセスが開くと `sessions.json` は「相手のセッションが消える」**~~ → **決着（L-3）**:
  store はメモリに持たず、変更のたびに flock（lock ファイルは app support の `locks/`。案件フォルダに
  置かない、`$TMPDIR` にも頼らない）→ 読み直し → temp + rename。同じセッションを 2 プロセスが同時に
  編集した場合は後勝ち（明細のマージはしない）。JSON として正しいが形が違う `sessions.json`（別版の
  gfp-estimate が書いた）は退避せず、読みは空・書きは拒否でファイルを守る。2 台の Mac で同時に開く =
  Box の同期競合はフォルダ共有の問題として残る
- **原本の複製は案件フォルダ外の PDF（`~/Downloads` 等）と旧データにだけ残る**。Claude Desktop の
  `gfp-local`（`GFP_CASE_DIR` 無し）は従来どおり複製する — Desktop に案件フォルダを教える口が無い
- **台帳 / セッション由来の相対パスは案件フォルダに閉じ込めて解く**（`CaseSources::resolve_in_case`:
  絶対パス / `..` / 外向き symlink を拒否）。`sources.json` も `sessions.json` も Box 共有の相手が
  書ける可視ファイルなので、sha256 が合っていても案件フォルダの外は読まない

## 5. 非目標

- live / apps/web-legacy の削除（凍結であって撤去ではない。opt-in を残す）
- 課金モデルの再設計（置くだけ）
- 共有・複数人同時編集（フォルダ共有の問題として別途）

### 単価根拠の保存（2026-09-30、sessions.json v5）

`SessionItem.quantity_confidence` / `price_basis` により数量と単価の確度を分離する。
過去単価・デフォルトは推定として採用し、業者回答で金額と根拠を同時に差し替える。
旧行は従来の確度を保持。v5 を読むには gfp-estimate / gfp-app の両方の更新が必要。
採用値・互換性・MCP 操作は [単価管理設計](design/05-estimate-pricing.md) を参照。


## B7: 積算 MCP のファイル境界

[design 20](design/20-estimate-mcp-file-boundary.md) に、明示 PDF 入力と共有データからの
原本解決、案件側・マシン側の書込先を定義した。案件外 PDF の明示取込は維持する。
Mac のアプリ起動では積算 MCP 自身に OS の書込制限を掛ける。
共有ファイルを fd 相対で開き、原本コピーの SHA 検証と、確認済み fd からの一時コピーで
パスの差替えを防ぐ。Windows の OS 境界と手動 Desktop 設定は別に扱う。
