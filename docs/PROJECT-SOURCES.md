# 資料参照モデル — 設計 SPEC（受領スナップショットと見積条件書）

> **2026-11-04 更新**: 案件のproject/sources/sessionsは新規保存からKDLを使う。
> 現在はKDL専用。旧JSONの読取・変換は廃止し、バックアップを保持する。
> 本文の旧保存形式・退避方針より [design 23](design/23-case-kdl.md) と
> [KDL保存規則](guide/23-case-kdl.md) を優先する。

> 状態: **ドラフト**（2026-08-30、dev hearing で骨格確定: root = 案件フォルダ /
> 受領セット = スナップショット型 / 作成フローは folder → name → init の 3 段 /
> **規約を要求しない**を設計原則に置く）。
> 前提: [`ECHOES-PROJECTS.md`](./ECHOES-PROJECTS.md) 凍結済（Project 軸 P1 = `13cc408`）。
> 本 SPEC はその §3.4「実データの扱い」を**具体化**するものであり、identity の決定
> （cwd を主キーにしない）は**変更しない**。
> 関連: [`PANE-MECHANISM.md`](./PANE-MECHANISM.md) §7 S2 / §8 Open Questions、
> 関連: [`LOCAL-FIRST.md`](./LOCAL-FIRST.md)（ローカル stdio 注入と受領スナップショット pin）。

> ✅ **2026-08-31: 置き場は [`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) で決着**。
> 本 SPEC の資料モデル（受領スナップショット / 規約を要求しない / pin / 見積条件書 / CDE 対応）は
> **そのまま有効**だが、**ファイルの置き場は下記に読み替える**:
>
> | 本 SPEC の記述 | 実際の置き場（PROJECT-LAYOUT） |
> |---|---|
> | `projects/<uuid>/app.json` | **`<案件フォルダ>/GFP/sources.json`**（可視・案件に属する） |
> | cwd = `projects/<uuid>/` | **cwd = `<案件フォルダ>/GFP/`**（§4.1） |
> | `~/CreoApps/GFP/` | **廃止**。マシン側は `~/Library/Application Support/works.gfp.app/` |
> | §2.1 の `roots` → `data_dirs` → `--add-dir` 投影 | **廃止**。`--add-dir` は渡さない（PROJECT-LAYOUT §1.5 の実測 — 渡すと図面原本が承認レイヤを素通りする）。図面は `can_use_tool` のパスポリシーで読ませる（同 §4.5） |
>
> あわせて `references`（過去案件 / 標準仕様書 / 単価表 = **参照のみ**）を `roots`（案件フォルダ =
> 読み書き）と別概念として新設した（PROJECT-LAYOUT §4.4）。§3.1 の作成フローは維持。
> **R1 は PROJECT-LAYOUT の L2 に統合**（WIP は tag `wip/r1-add-dir` に退避、再利用可）。
>
> ✅ **2026-09-02: R2（再帰スキャン + `IndexSheets` 台帳化 → スナップショット）を実装**。
> 実装は `crates/gfp-app/src/sources/`（台帳 = `mod.rs`、走査 = `scan.rs`）と
> `web-bundle/src/components/SourcesScreen.tsx`。§2.2 の JSON は**実装した形に更新済み**
> （`files[]` / `sheets[]` の 2 層、置き場は `<案件>/GFP/sources.json`）。§6-2 の Open Question は
> 実機で決着した（下記）。
>
> ✅ **2026-09-03: R3（pin + 台帳参照 + 受領日等の確定、[`LOCAL-FIRST.md`](./LOCAL-FIRST.md) L-3）と
> R4（スナップショット差分 + 図番重複、L-4）を実装**。R4 は `crates/gfp-app/src/sources/diff.rs`
> （純関数、台帳には書かない）+ `gfp:sources` の `diff` + 資料 Screen の見出し / バッジ、および
> gfp-estimate `GetSession` の `pin_behind`（pin が台帳の最新より古い = 改訂図が届いている）。§2.6。

## 0. TL;DR

gfp-app の Project に「**どの図面を前提に積算したか**」を持たせる。

具体的には (1) 案件フォルダを参照し、(2) その配下を見に行って中身から台帳化した
**受領スナップショット**を作り、(3) 積算セッションをそのスナップショットに **pin** する。
あわせて GFP が既に実装していた `category_checklist` / `confidence` を、公的標準の
**見積条件書**という業務語彙に接続する。

**貫く原則は「規約を要求しない」**（§2.0）。ユーザーは GFP のためにフォルダを整理し直さない。
フォルダ構成・操作・入力・ファイル種別のいずれについても、既存の運用に GFP が寄る。

**Why — 積算の前提が消えると、積算そのものが無効になる**

建築積算の実務は「**◯月◯日受領図による**」で見積の前提を同定する。図面が改訂されたとき、
旧図を差し替えて消すと**過去の見積の根拠が消滅**する。施工管理（現場は常に最新図を見るべき）
とは要求が逆向きであり、ここを取り違えると積算アプリとして成立しない。

現在の gfp-app は Project にローカルフォルダを紐付ける口が `echoes.json.data_dirs` しか無く、
しかもそこに値を入れる GUI が存在しない（`ECHOES-PROJECTS.md` §5 が「未了」と自認）。
結果、**図面をプロジェクトに入れる導線が事実上ゼロ**である。

## 1. 実測・調査（本 SPEC の根拠、2026-08-30）

### 1.1 コードの現状

| 事実 | 場所 |
|---|---|
| プロジェクト作成は `name` + `engine` のみ。folder picker は出さない | `web-bundle/src/components/Sidebar.tsx:74-105` / `crates/gfp-app/src/app.rs:672-712` |
| `add_data_dir`（rfd picker → `--add-dir`）は backend 完成、**GUI トリガ 0 件** | `crates/gfp-app/src/app.rs:374-399` ／ `web-bundle/src` に `add_data_dir` の grep ヒット無し |
| `drawings/`（取り込み方式）は doc のツリーにあるが**コードに 0 箇所** | `ECHOES-PROJECTS.md` §3.1 vs 実装 |
| app → 積算 MCP は HTTP（`https://mcp.gfp.works/mcp`）。**`CreateSession` は HTTP では拒否**される | `crates/gfp-app/src/echoes/mcp_auth.rs:66` ／ `crates/gfp-estimate/src/estimate_session/mcp.rs:345-352` |

### 1.2 業界の実測

- **Box は日本の建設業で事実上の標準**。清水建設等が施主・設計事務所・職人との共有基盤として採用。
  Box 公式の remote MCP（`mcp.box.com`）が 2025-08 から GA、OAuth 接続で既存の Box 権限を強制する。
  ただし **Box 管理者による有効化が必要**。ツール一覧と write 制約は §6-3（2026-08-31 確認）。
- **Box の使われ方は人それぞれ**（dev インタビュー、2026-08）。案件フォルダ配下の構成に規約を
  仮定できない — 日付フォルダ / 分野フォルダ / ベタ置き / 人力バージョニングが混在する。
- **公的標準に「見積条件書」がある**（`公共建築工事見積標準書式（建築工事編）` 国営計第196号）。
  見積依頼時の書類構成が `① 見積依頼書 / ② 見積条件書 / ③ 設計図書、仕様書等（見積りに必要な部分を
  発行する）/ ④ 見積書表紙 / ⑤ 参考数量`、見積書側にも `③ 見積条件書 / ④ (1)で発行された設計図書、
  仕様書等（必要に応じて返却）`。見積条件書の定義は「**工事範囲に含める事項、含めない事項を明確にし**
  …**作成者に見積条件が正しく伝わったことを確認するためのチェックリスト**」。
- **ISO 19650 の CDE は 4 状態**（WIP → Shared → Published → Archived）。遷移にはそれぞれ
  approval / authorisation / verification を要する。WIP は唯一編集可能な状態。
- **競合は図面単位の版管理**（ANDPAD 図面 = 版を比較でき、最新図に差し替える）。積算とは要求が逆向き。

### 1.3 調査から得た 2 つの接続

1. **受領セットは造語ではない** — 標準の `③ 設計図書、仕様書等（見積りに必要な部分を発行する）` と
   `④ 必要に応じて返却` が指す「**発行・返却の単位**」がそれである。
2. **GFP は既に見積条件書を実装していた** — round2 の `category_checklist`（工事種別の未計上）は
   「含める / 含めない事項の明確化」、`confidence` / 要確定リストは「条件が正しく伝わったかの
   チェックリスト」に対応する。名前が付いていなかっただけ。

## 2. モデル

### 2.0 設計原則 — 規約を要求しない

**ユーザーは GFP のためにフォルダを整理し直さない。** 既存の業務フローと管理方法に GFP が寄る。
Box の使われ方が人それぞれである以上（§1.2）、規約を課した瞬間に使われなくなる。

この原則を、以下の 4 つの禁止として具体化する。

| 禁止 | 意味 |
|---|---|
| **フォルダ構成に規約を仮定しない** | 日付フォルダ / 分野フォルダ / ベタ置き / 人力バージョニング、どれでも同じように動く |
| **新しい操作を覚えさせない** | 「取り込む」「スナップショットを取る」等の明示操作を要求しない。GFP が勝手に見る |
| **入力を必須にしない** | 受領日も発行元も**空のまま積算できる**。埋めたい人が埋める |
| **ファイル種別を決め打ちしない** | PDF 以外（DXF / 内訳書 Excel / 特記仕様書 / 写真）が混ざっていても壊れない |

**判断に迷ったら「ユーザーの運用を変えさせる案」を捨てる。** 精度が落ちても、規約を課すより良い。
足りない情報は round2 と同じく `confidence: assumed` として持ち、必要になった人だけが確定させる。

### 2.1 3 層（業務概念 → 台帳 → engine への投影）

```
roots[]（案件フォルダへの参照）      ← 人が選ぶ。Box / NAS / ローカルどこでもよい
  └ snapshots[]（受領スナップショット） ← 見に行った時点の図面台帳。積算はここに pin
       └ sheets[]（図面 1 枚 = IndexSheets の 1 行）
                                    ↓ 導出
     data_dirs（engine に渡すパス集合） ← `--add-dir`。SSOT ではなく投影
```

`roots` を配列にするのは複数フォルダ運用のためではなく、**「案件フォルダが 1 個にまとまっている」
という規約を仮定しない**ため。R1 の UI は 1 つ選ばせるだけでよい。

**`sources` と `data_dirs` の関係を確定する**（`PANE-MECHANISM.md` §8-2 と
`ECHOES-PROJECTS.md` §3.4 で 2 系統に分かれていた論点）:

- `roots` / `snapshots` が **業務概念の SSOT**
- `data_dirs` は **そこから導出される engine 向けの投影**。人が直接編集する対象ではない

### 2.2 受領スナップショット = フォルダではなく台帳

**1 セット = 1 フォルダ**という当初案（2026-08-27 検討）は棄却する。Box の使われ方が人それぞれで、
フォルダ構成に規約を仮定できないため。

代わりに **root 配下を再帰的に見て、読めたものを `IndexSheets` で台帳化した時点**を
スナップショットとする。フォルダがどう切られていても成立する。

- **PDF 以外が混ざっていても壊れない**。読めないファイルは `sheets` に載らないだけで、
  スキャン自体は成功する（DXF / Excel / Word / 写真 / `.DS_Store` が同居する前提）
- **スナップショットは明示操作ではない**。プロジェクトを開いたときに GFP が自動で見る。
  前回と差分が無ければ新しいスナップショットは作らない（同じものを積み上げない）
- ユーザーに「スナップショット」という語彙は見せない。UI 上は業務語彙（「◯月◯日受領図」）に寄せる

```jsonc
// <案件>/GFP/sources.json（R2 実装形、2026-09-02。絶対パスは書かない — roots[0] は GFP/ の親として導出）
{
  "version": 1,
  "extra_roots": [],                      // 追加 root（案件が複数フォルダに分かれる場合）。R2 では空
  "snapshots": [                          // 古い順。末尾が最新。**消さない**
    {
      "id": "01a061c0-…",                 // uuid v7（プロジェクトと同じ流儀。草稿の snp_ prefix は付けない）
      "taken_at": "2026-09-02T10:52:50Z",   // GFP がスキャンした時刻（機械的事実。常に埋まる）
      // ここから下は **すべて任意**。空のままで積算できる（§2.0「入力を必須にしない」）
      "received_at": "2026-05-08",          // 受領日（最も新しい mtime の日付から推定）
      "issuer": null,                       // 発行元（推定できない。埋めたい人だけ埋める）
      "label": null,                        // 表示名（無ければ UI は「5月8日受領図（推定）」）
      "confidence": "assumed",              // 上記 3 つの確度。人が確定すると confirmed
      // files = root 配下の**全ファイル**（PDF 以外も）。sheets はここから導出される
      "files": [
        { "path": "03_機械設備/M-003 衛生平面図.pdf", "kind": "pdf", "size": 812345,
          "mtime_ms": 1746662400000, "sha256": "…", "status": "indexed" },
        { "path": "内訳書.xlsx", "kind": "office", "size": 40960, "mtime_ms": …, "status": "listed" },
        { "path": "20260715_構造図差替/S-201.pdf", "kind": "pdf", "size": 0, "mtime_ms": …,
          "status": "cloud_placeholder" }   // 未ダウンロード。中身を読んでいない（§6-2）
      ],
      // sheets = PDF の 1 ページ = 1 行（IndexSheets）。図番・図面名が取れなければ null + needs_vision
      "sheets": [
        { "file": "03_機械設備/M-003 衛生平面図.pdf", "page": 1, "drawing_no": "M-003",
          "name": "衛生設備 平面図", "discipline": "機械設備", "needs_vision": false }
      ]
    }
  ]
}
```

`files[].status` は `indexed`（目次化できた）/ `listed`（PDF 以外 = 中身は読まない）/
`index_failed`（poppler 不在・壊れた PDF）/ `cloud_placeholder`（未ダウンロード）/ `unreadable`。
読めないファイルは `sheets` に載らないだけで、スキャンは成功する。走査は root 直下の `GFP/`・
dotfile・`~$` ロックファイル・symlink を除く（案件フォルダの外へ出ない）。

**「同じ中身」の判定は mtime を含めない**（path / kind / size / sha256 / status と sheets）。
Box / Dropbox / Drive の再同期は内容を変えずに mtime を更新するため、含めるとスナップショットが
単調に積み上がる。**台帳の書き込みは temp + rename でアトミック**。壊れた台帳・版が新しい台帳は
読取エラーを表示し、元の場所に残す。読取時の自動退避/再生成は行わない。スキャンと人による
確定の更新は同一プロセス内で直列化し、保存失敗を成功として通知しない
（[design 04](design/04-app-view-errors.md)、2026-09-14）。

**`confidence` は round2 の `ItemConfidence` と同じ語彙**（`confirmed` / `assumed` / `placeholder`）
を使う。受領日も発行元もフォルダ名やファイル更新日時から**推定はできるが確定はできない**。
GFP が推定し、人が確定する — 明細と同じ型を資料にも適用する。

### 2.3 pin — 積算セッションはスナップショットに属する

積算セッションは `snapshot_id` を持つ。これが「◯月◯日受領図による」の機械可読版である。

- スナップショットは**消さない**（旧セットを消すと過去の積算の根拠が消える）
- 改訂図は**新しいスナップショットとして追加**する
- スナップショット間の `sheets` 差分が **Rev 改訂作業の自動化ポイント** —
  「20260715 に新しい図面が 2 枚。S-201 / S-202 は図番が同じで内容が違う」を提示できる
- **pin の実装（R3、2026-09-03）**: `EstimateSession.snapshot_id` は**最後に案件フォルダの PDF を
  束ねたとき**の最新スナップショット（`CreateSession` で案件内 PDF を渡せば付き、`AddDocument(pdf_path)`
  で最新へ進む。空案件 / 案件外の PDF だけでは付かない — 案件の図面を 1 枚も読まずに「◯月◯日受領図
  による」とは言わない）。資料は
  `documents[].source_path`（root からの相対パス、`files[].path` と同じ形）+ sha256 で台帳を指し、
  原本はマシン側に複製されない。ページ単位ツールが読むたびに `<案件>/<source_path>` を
  **照合**する（同じプロセスで一度 sha256 を確かめたファイルは、自分で測った size / mtime が変わらない
  限り再計算しない。台帳の値は中身の証明に使わない — 他人が書ける可視ファイルなので）。
  改訂で中身が変わっていれば台帳を sha256 で探して旧版を掴む（無ければエラーで「再スキャンして
  束ね直せ」と案内）。未ダウンロードの placeholder は読まずに「Finder でダウンロードして」と案内する。
  **pin の妥当性**: 台帳の最新スナップショットに載っていない PDF（受領後に再スキャンされていない）を
  束ねても pin は進めず、応答に `pin_stale: true` と再スキャンを促す `hint` が付く — 「その図面を含まない
  受領図による」という嘘を作らない。台帳の schema は gfp-estimate `case_sources.rs` が部分集合で
  読み、`sample/fixtures/gfp-sources/sources.json` を両 crate のテストが読んで形を固定する

### 2.4 見積条件書 — round2 の実装に業務名を与える

| 見積条件書の要素（標準の定義） | GFP の実装 | 状態 |
|---|---|---|
| 工事範囲に**含める / 含めない**事項の明確化 | `check=category_checklist`（標準工事種別との差集合。B-4 で 防水・シーリング / 左官 / 塗装 を追加、建具と硝子を分離）+ `check=use_preset`（用途別「必ず問う」明細: 全用途の設計・申請費、工場のクレーン・動力・高天井照明 …。B-4、2026-09-04 答え合わせ #1）+ `check=ancillary`（本体を計上した工種の付帯・役物: 鉄骨の胴縁・柱脚・検査費、折板の役物 …。B-2） | 実装済（round2 ① / B-4 / B-2） |
| 条件が正しく伝わったかの**チェックリスト** | `check=confidence` + CSV 末尾の要確定リスト | 実装済（round2 ③） |
| 見積の前提となる**設計図書の同定** | `snapshot_id` による pin | **本 SPEC で新設** |
| 見積の前提となる**単価の根拠** | `check=unit_price`（実勢単価レンジ。B-1、出典は 1 案件なので広めの 0.6〜1.8 倍）+ 明細の `note`（単価の出典・相場感） | 実装済（B-1） |
| 建物概要（用途・構造・階数・**建築面積・延床面積**） | `BuildingUse` / `StructureType`（案件名から推定、`CreateSession` / `UpdateSession` で明示。sessions.json v4）/ `floor_area_m2`（面積表 SSOT） | 実装済（round1 / round2 ① / B-4） |
| 与条件（支給品の有無・施工条件等） | — | 未対応（本 SPEC の非目標） |

### 2.5 CDE 状態 — 既にあるものに名前を与える

| CDE 状態 | 遷移に要する行為 | GFP の対応 | 状態 |
|---|---|---|---|
| WIP | — | 積算セッションの編集（`UpdateItem` 等） | 実装済 |
| Shared | approval | — | 未実装 |
| Published | **authorisation** | **Gate A**（CSV export = 課金 + 納品台帳に artifact sha256 記録） | **実装済**（名前が無いだけ） |
| Archived | verification | — | 未実装（建築士法 15 年保存） |

`delivery.rs` が納品物の sha256 を台帳に記録しているのは、CDE 的には **authorisation の証跡**である。
「持ち出し = 有料」という課金設計と、「施主の許諾を経て正式な成果物になる」という Published は
同じ瞬間を指していた。本 SPEC はこの対応を**明示するに留め**、Shared / Archived の実装は行わない。

### 2.6 差分と図番重複（R4、2026-09-03）

「改訂図の差分が分かる」（LOCAL-FIRST の欲しいもの ③）を、台帳の**最新**と **1 つ前**の受領
スナップショットから導く。**台帳には書かない** — 差分は 2 つのスナップショットから毎回同じ答えが出る
派生物で、`sources.json` の schema（両 crate の契約 fixture）はこの段で変えない。
実装は `crates/gfp-app/src/sources/diff.rs`（`SnapshotDiff::between` / `duplicates_in`、純関数）、
配信は `gfp:sources` の `diff`（§3.2）、表示は資料 Screen の見出し 1 行 + 行のバッジ。

| 語彙（UI） | 判定 |
|---|---|
| **新**（`new_sheets`） | 前回はそのファイルの図面目次が**無かった**（ファイルが増えた / 未ダウンロードだった / 目次を読めなかった） |
| **差替**（`revised_sheets`） | 前回も目次があり、ファイルの中身（`SourceFile::identity` = sha256 等、**mtime は含めない**）が変わった。同じ図番で内容が違う改訂図 |
| **消えた図面**（`removed_sheets`） | 前回にあったファイルが今回は**無い** |
| **重複**（`duplicates`） | 最新の中で同じ図番が 2 枚以上。同じファイルの別頁（A-06 配置図が 7 頁と 8 頁、§6-2 の実例）でも、日付フォルダの別ファイル（`S-201.pdf` と `20260715/S-201.pdf` = 人力バージョニング）でも 1 組。改訂図の混在の疑いとして所在を並べる |
| その他の資料（`other_files`） | 図面目次に出ないファイル（内訳書 / 未ダウンロード / 読めない PDF）の増減。**図面は載せない**（新しい PDF を「新しい図面 n 枚」と「ファイル +1」で二重に数えない） |

- 初回スキャン（比較相手なし）は図面の増減を出さない（「図面 17 枚」と「新しい図面 17 枚」を並べても
  情報が無い）。**比較相手が空**（空フォルダをスキャンした初回の台帳）も同じ扱い。図番重複は初回から出す
- 図番の照合は前後の空白を落とし **NFKC + 大文字化**（`Ｓ－２０１` / ` s-201 ` は `S-201`）。cad-pdf の
  `index_sheets` は表記を変えずに返す（正規化は照合側の責務）ので、ここで揃える。表示も照合キー
- 同じ中身のファイルをフォルダ整理で動かしただけでも「消えた図面 1 / 新しい図面 1」になる（語彙どおり。
  「移動」に畳むのは未対応、現挙動をテストで固定）。差し替えファイル内で頁数が減った場合も「消えた図面」には
  出ない（消えたのはファイル単位で見る）
- 伝えることが無ければ見出しは出ない（「増減なし」と書くと「では何が新しい受領図なのか」と迷わせる）
- 見出しの例: **「6月30日受領図（推定）から: 新しい図面 2 枚 / 差し替え 1 枚 / 図番重複 1 組」**。
  前回の呼び名は §2.2 の業務語彙（`label` があればそれ、無ければ受領日から）
- 読めていた PDF が未ダウンロードに戻った（Box の「オンラインのみ」）場合は「消えた図面」ではなく
  「その他の資料 変更」— ファイルは残っていて、一覧に「未ダウンロード」で並ぶ
- 前回と identity が同じで目次だけ違う（cad-pdf の改良で図面名が読めるようになった）場合は差分に出さない
- **積算士側**（gfp-estimate、L-4）: `GetSession` はセッションの `snapshot_id` が台帳の最新より古い
  （台帳に無い pin も含む）とき `pin_behind: true` + `latest_snapshot` + **`pdf_changed`** + `hint` を返す。
  `pdf_changed` は pin と最新で**図面 PDF の集合（sha256）が違うか**（台帳に無い pin は true）。事実（pin が
  最新でない）と行動（改訂図を束ねる）を分ける — 内訳書の差し替えや目次の読み直しでもスナップショットは
  増えるが、束ねる図面は無い（資料 Screen が見出しを出さないケースと積算士の言葉を揃える）。
  `pdf_changed: true` なら「新しい受領図があります」と伝え、新しい / 差し替えられた図面を
  `AddDocument(pdf_path)` で束ねると pin が進む（§2.3。既に束ねた PDF を再度束ねると資料が二重になる）。
  false なら「pin はそのままでよい」。図番単位の差分は積算士には渡さない（gfp-estimate に diff の
  2 実装目を持ち込まない。人は資料 Screen で見る）

## 3. インターフェース

### 3.1 プロジェクト作成フロー（IPC は分解のまま、UI で融合）

`ECHOES-PROJECTS.md` §4.1 の「`open_project` を `create_project` + `add_data_dir` に分解して廃止」
という決定は**維持する**。選んだフォルダは cwd にはならず、`roots` の 1 件になる。

```
[フォルダを選ぶ]  →  [プロジェクト名]  →  [作成]
  rfd::pick_folder      フォルダ名から導出        create_project(name, engine)
  → roots[0]             して placeholder         + add_root(path)
                         人が編集可能              + 初回スキャン（自動）
```

- **cwd は従来どおり `projects/<uuid>/`**（設定継承のための位置）
- ユーザーの心的モデル（フォルダを指定して案件を作る）を、identity の決定を壊さずに取り戻す
- `add_data_dir` の GUI は独立ボタンではなく**作成フローの一部**として載る

### 3.2 IPC 追加

```jsonc
{"kind":"echoes","cmd":{"type":"add_root","project_id":"…"}}         // picker → roots に追加（未実装。L2 の set_case_dir が roots[0] を担う）
{"kind":"echoes","cmd":{"type":"rescan","project_id":"…"}}           // 明示再スキャン（任意。通常は自動）✅ R2
{"kind":"echoes","cmd":{"type":"update_snapshot","project_id":"…","snapshot_id":"…","patch":{"received_at":"2026-07-15","issuer":"…","label":"…"}}} // 受領日/発行元/表示名の確定 ✅ R3（キーが無い = 触らない、"" = 消す。人が触ると confidence: confirmed）
```

Rust → WebView は `CustomEvent("gfp:sources", {detail:{project_id, snapshot|null, diff|null, scanning, error|null}})`。
`diff` は最新と 1 つ前の差分 + 図番重複（§2.6、R4）で、台帳から毎回導く（`SourcesLedger::latest_diff`）。
attach 時に手元の台帳を**即**返し（`scanning: true`）、裏のスキャン完了で改めて返す
（`scanning: false`）。`error` は `update_snapshot` の失敗（= **保存されていない**。案件フォルダ未検出 /
不正な日付 / 保存失敗）で、次のイベントで消える。UI は失敗イベントで表示中の台帳を消さない
（`mergeSourcesEvent`）。スキャンは `spawn_blocking` で走り、同じ **project × 案件フォルダ**の二重起動は
`EchoesRuntime::scanning` で弾く（フォルダが違えば走らせ、付け替え前のフォルダの結果は完了時に捨てる）。

- `create_project` は `name` + `engine` のまま変えない（互換維持）
- **スキャンは自動が既定**。`rescan` は「今すぐ見に行って」の手動トリガに過ぎず、これを叩かないと
  資料が入らない、という設計にはしない（§2.0「新しい操作を覚えさせない」）
- `add_root` は**追加**であって設定ではない。R1 では 1 つしか足さない想定だが、
  「案件フォルダが 1 個にまとまっている」という規約を仮定しないため、**構造は複数を許す**

## 4. 段階

| 段階 | 内容 | 完了条件 |
|---|---|---|
| **R1** | `root` の選択 + 作成フロー融合。`app.json` 新設 | フォルダを選んで案件が作れ、`--add-dir` が効く |
| **R2** ✅ | 再帰スキャン + `IndexSheets` 台帳化 → スナップショット（2026-09-02） | 資料 Screen に図面が並ぶ（図番・図面名・分野）。ヘッダの「会話 / 資料」タブは S2 の PhaseStrip までの暫定 |
| **R3** ✅ | 積算セッションの `snapshot_id` pin + 資料の台帳参照（`source_path` + sha256 照合）+ `update_snapshot`（2026-09-03、[`LOCAL-FIRST.md`](./LOCAL-FIRST.md) L-3） | 積算が「どの受領図によるか」を持つ。`GetSession` の `snapshot_id` / `documents[].source_path`、`CreateSession` / `AddDocument` の応答 `pinned` |
| **R4** ✅ | スナップショット差分の提示 + 図番重複（2026-09-03、§2.6、[`LOCAL-FIRST.md`](./LOCAL-FIRST.md) L-4） | 資料 Screen に「◯月◯日受領図から: 新しい図面 n 枚 / 差し替え k 枚 / 図番重複 m 組」と行のバッジ（新 / 差替 / 重複）。`GetSession` の `pin_behind` |

## 5. 検収条件

1. Box 同期フォルダ（`~/Library/CloudStorage/Box-Box/…`）を root にして案件が作れる
2. root 配下の構成が日付フォルダ / 分野フォルダ / ベタ置きのいずれでも、台帳が同じ形で作れる
2b. root 配下に PDF 以外（DXF / Excel / Word / 画像 / `.DS_Store`）が混在してもスキャンが成功する
2c. **受領日も発行元も入力しないまま**、積算まで通せる
3. スナップショットを 2 回取り、間に図面を 1 枚足すと差分が検出される（✅ R4: `scan.rs` の
   `diff_between_two_scans_reports_added_then_revised_drawing` — 1 枚足すと「新しい図面 1 枚」、同じ図番の
   中身を変えると「差し替え 1 枚」）
4. 旧スナップショットが消えず、そこに pin された積算が引き続き参照できる
5. `received_at` / `issuer` が未確定なら `confidence: assumed` として表示され、確定すると `confirmed` になる

## 6. Open Questions（本 SPEC では決めない）

1. ~~**app からの積算投入経路**~~ → **決着（[`LOCAL-FIRST.md`](./LOCAL-FIRST.md)、2026-09-02）: (c) ハイブリッド
   のうち「手元で積算」を先に取り、雲は凍結**。gfp-app は手元の `gfp-estimate --mcp-stdio` を注入し、
   積算士は案件フォルダの図面を `CreateSession(pdf_paths)` で直接読む。R3 の pin と sha256 照合は
   手元で完結する。以下は決着前の記述:
   現状 `CreateSession(pdf_paths)` は HTTP で拒否され、`AddDocument` は
   base64 のみ。選択肢は (a) 積算エンジンのローカル化（stdio、図面がマシンから出ない）(b) live のまま
   base64 送信 (c) ハイブリッド（ローカルで積算 → 納品時のみ publish = CDE の WIP→Shared に対応）。
   **判断材料**: local-first 原則 / Gate A と Stripe が live 側にある / web/app とのデータ共有 /
   本 SPEC の資料モデルは参照であって転送ではないため、**この決定を待たずに R1〜R2 は実装できる**。
2. ~~**Box Drive のオンデマンド同期**~~ → **決着（R2、2026-09-02 実機）**。File Provider の
   placeholder は `stat` の `st_flags` に `SF_DATALESS`（0x40000000）が立つ（Dropbox 配下の PDF で
   `ls -lO` に `compressed,dataless`）。`stat` は同期を起こさないので、GFP はこれを見て
   **中身を読まず** `status: cloud_placeholder` で台帳に載せる。スキャン後も `dataless` のまま
   = 暗黙ダウンロードは走らない。ユーザーが開く / オフライン利用にすると次のスキャンで読める。
   Google Drive の検証環境（0 バイトのダミー PDF）は `index_failed`、txt / jpg は `listed` で
   スキャン成功（§5-2b）。

   **R2 の実機で cad-pdf 側の 3 つの欠陥が顕在化した（架空精機工場棟増築の実図面 4 分冊、2026-09-02）。**
   最初のスキャンは 51 枚全部が `needs_vision` だった。原因と対処:

   | 欠陥 | 実測 | 対処 |
   |---|---|---|
   | **回転ページの寸法** | `pdftotext -bbox` の `<page>` は /Rotate 非適用の MediaBox（842×1191）だが word 座標は回転後（1191×842）。CAD 出力の A3 横図面は「MediaBox 縦 + /Rotate 90」が普通で、右下タイトル欄が x 上限で全落ち | `table.rs` の寸法を `render.rs` と同じ pdfinfo の実効寸法に揃えた。`/Rotate 90` の最小 PDF を生成する回帰テスト |
   | **極小ラベル + セル中央寄せの値** | ラベル「図面名」が高さ 2.8pt。横ギャップ上限（ラベル寸法比例 16.8pt）が値セルに届かず図面名が全 None。値はセル中央寄せなので短い名前ほど遠い（「特記仕様書（１）」51pt、「配置図」67pt） | 上限に 120pt（≈ 42mm）の下限。広げても隣セルを盗まないよう、ラベル行の**次のラベル語**を境界にして候補と連結を切る。判定順を「同じ行の右 → 真下 → 右下」に整理（HEAD で落ちていた 2 段組テストも緑に）。ラベル語に「設計完了日 / JOB / TEL / 承認 / 検図」を追加 |
   | **分野の誤判定** | 「E-02 構内配置 平面図」が「平面図」で意匠に | 図面種別語（平面図等）は図番プレフィックスより後ろに。分野固有語（電気 / 機械 / 構造 / 外構）は従来どおり先 |

   結果（架空精機 4 分冊）: 意匠 17 頁中 図番 16 / 図面名 16（残り 1 = 図面目次ページ）、機械 5/5、電気 11/11。
   ラスタスキャンの分冊（構造図、フォント無し）は正しく `needs_vision` のまま — そこは vision の領分。
   副産物として **同じ図番が 2 枚ある**（A-06 配置図が 7 頁と 8 頁）ことが台帳に現れた — R4 の
   「図番重複 m 枚」で人に知らせる対象そのもの。
3. **`kind: "box_folder"`** — Box 公式 MCP（`mcp.box.com`）経由でローカル同期に依存せず参照する道。
   R1 では `local_folder` のみ。**2026-08-31 に公式ツール一覧を確認し、位置づけが確定した** —
   これは**代替路ではなく read 専用の補完路**である。

   | 用途 | ツール | 可否 |
   |---|---|---|
   | 案件フォルダの発見 | `search_folders_by_name` | ○ |
   | 受領スナップショット台帳（§2.2）の作成 | `list_folder_content_by_folder_id` | ○ |
   | 図面の実体取得（cad-pdf へ） | `get_download_url` / `get_file_content` | ○ |
   | 共有相手の把握（Axis C の人縁） | `list_item_collaborations` | ○ |
   | **成果物（見積 CSV）の書き戻し** | `upload_file` 等 | **✕（下記）** |

   **書き込みが GFP の想定ケースでほぼ全部ブロックされる。** 公式ドキュメントの制約:
   「write 操作は、対象および**根まで遡った親フォルダ**に外部コラボレータ・共有リンクが
   無いことを要する」。建築の案件フォルダは施主・設計事務所・職人と共有されているのが
   普通なので、この条件をまず満たさない。

   **ローカル同期（現行設計）はこの制約を受けない** — 書き込みは Box Drive が通常の Box 権限で
   処理するため。したがって分担は「**Box MCP = 見つける・台帳化する / ローカル同期 = 成果物を返す**」
   になる。[`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) が案件フォルダを SSOT に据えた判断は、
   この制約の下でも成立する。

   なお **Box AI が積算と領域的に隣接する**（`ai_extract_structured_from_fields` /
   `ai_qa_multi_file` = 図面からの構造化抽出）。汎用であり GFP の②抽出（建築ドメイン +
   決定論クロスチェック）とは深さが違うが、重なりは認識しておく。`ai_qa_single_file` は
   1MB 制限があり図面 PDF は超える。

   導入 UX には Box 管理者の有効化が要る点が効く（変わらず）。
   出典: <https://developer.box.com/guides/box-mcp/tools/>
4. **`issuer` の実務上の重み** — 積算の前提として「どこから来た図面か」をどこまで厳密に残すべきか未確認。

## 7. 非目標（over-scope 防止）

- CDE の Shared / Archived の実装（§2.5 は**対応の明示のみ**）
- 建築士法 15 年保存のアーカイブ設計
- 与条件（支給品の有無・施工条件）のモデル化
- 図面 1 枚単位の版管理（ANDPAD 型）— 積算はスナップショット単位で pin するため不要
- 複数 root の UI（構造は配列で持つが、R1 で選ばせるのは 1 つ）
- ユーザーへの「スナップショット」語彙の露出（内部概念に留める）
