# Project 軸 — 設計 SPEC（gfp-app が Project を持つ）

> **2026-09-14更新:** Agent の選択はアプリ設定へ移り、同じ案件の中で会話を区切って切り替える。現行仕様は[design05](design/05-ai-settings.md)。以下の「1案件1engine固定」「UIは現在の1会話だけ」は旧仕様。

> 状態: **凍結**（2026-07-19、dev 決定: ディレクトリ名 = uuid 裸 / 実データ = 取り込み・参照の両対応 /
> MCP 認証は OAuth に寄せる（Bearer 受理は足さない））。
> **2026-08-22 追記**: 決定③（MCP 認証は OAuth）は後にローカル stdio MCP 自動注入（[`LOCAL-FIRST.md`](./LOCAL-FIRST.md)）へ移行済み。配布（`.mcp.json` の祖先継承）と `.mcp.json` seed は廃止。
> **2026-08-31 改訂**: **§3.1 / §3.2 / §3.4（置き場と傘の規律）は
> [`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) が置き換える** — cwd は `~/CreoApps/GFP/projects/<uuid>/`
> ではなく **`<案件フォルダ>/GFP/`**、傘 `~/CreoApps/` と `.mcp.json` の祖先継承は廃止。
> §2.3（中央 index を持たない）は**維持**するが、レコードは案件フォルダの path を持つ 2 段読みになる
> （PROJECT-LAYOUT §4.2）。**§2.1 / §2.2 の identity と 2 ファイル分離は不変**。
> 前提: E1 出荷済み（`docs/ECHOES-ENGINES.md`）、D3〜D5c 出荷済み（`docs/ECHOES-SESSIONS.md`）。
> 上位構想: gfp-app 統合構想 EPIC（4 層「一つの生きたモデルの工程ビュー」）。
> 開発中フェーズのため **後方互換は取らない** — 既存 store は破棄し、あるべき構造へ直行する。

## 0. TL;DR

gfp-app を「任意フォルダを開く chat シェル」から「**Project を持つアプリ**」にする。

具体的には、Echoes の主キーを **cwd（path）から `ProjectId`（uuid v7）へ反転**し、その id を
**cad-core `Project.id` と同一**にする。あわせて GFP が workspace root（`~/CreoApps/GFP/`）を所有し、
プロジェクトをその配下に置く。

**Why — アプリの完全性**

現在の gfp-app は、ユーザーが選んだ任意のフォルダに headless engine を立てる汎用シェルであり、
GFP のドメイン（Project / 図面 / 積算 / 派生物）を一切持っていない。一方 EPIC の背骨は
cad-core `Project` である。**この 2 つが繋がっていないことが、アプリが未完である理由**。

Project を第一級エンティティにすると、器が定まる。図面はプロジェクトに取り込まれ、派生物は
プロジェクトに出力され、会話はプロジェクトに属する。EPIC の「面（phase が pane を決める:
ingest → estimate → design → deliver）」は、この器の上にしか建たない。

**補強する 2 つの構造的根拠**

1. **cwd を主キーにしている限り E2（1 cwd = N session）が書けない** — `SessionCatalog` は
   `HashMap<String cwd, SessionMeta>` で 1 cwd に 1 session しか入らない。E2 は
   `docs/ECHOES-ENGINES.md` §5 で既に「将来やる」と宣言済み。
2. **path を名前として使ったことが #51 の bug を生んだ** — 日本語プロジェクト名が
   `sanitize()` で同名に縮退し、FNV hash の後置で塞いだ。「identity に location を使っている」
   という設計圧が症状として出たもの。id を主キーにすれば sanitize も hash も消える。

**副次的な果実**: workspace root は設定の伝播機構でもある（§1）。`~/CreoApps/GFP/.mcp.json` と
`~/CreoApps/GFP/CLAUDE.md` が全プロジェクトに継承されるため、**積算 MCP が全プロジェクトで効く**
ようになる。現状は `.mcp.json` を持つ go-fast-packing repo を開いたときだけ載っていた。

## 1. 実測（本 SPEC の根拠、2026-07-19）

設定の継承は topology で決まる。CLAUDE.md と `.mcp.json` の**両方**が祖先ディレクトリから
継承されることを実測した（`claude -p --output-format stream-json --verbose` の
`system/init` イベントの `mcp_servers` を観測）。

| 測定 | cwd | 祖先の `.mcp.json` が載るか |
|---|---|---|
| control | `pt/`（`.mcp.json` 直下） | 載る |
| test | `pt/projects/child`（2 階層下） | **載る** |
| 否定対照 | `scratchpad/outside`（`pt/` の外） | 載らない |
| 境界 | `pt/projects/child` を `git init` 後 | **載る**（git root で探索は止まらない） |

CLAUDE.md も同様に 2 階層上のものが継承された。

**この事実の含意**: MCP 設定の一元化に `--mcp-config` の注入は要らない。**workspace root に
置くだけで届く**。したがって本 SPEC は `host.rs` の spawn に MCP 引数を足さない。

> 2026-08-22: 上は**配布**についての含意。**認証**（`gfp_` API キーの注入）には `--mcp-config` を使う
> （`.mcp.json` 承認ゲートが `claude mcp login` を拒否する / 同名は `.mcp.json` が勝つ、の実測）—
> [`ECHOES-MCP-AUTH.md`](./ECHOES-MCP-AUTH.md) §1。

## 2. モデル

### 2.1 cwd が兼務していた 4 役の分離

| 役割 | 現在 | 新 |
|---|---|---|
| セッション同一性 | cwd（path 文字列） | **`ProjectId` = cad-core `Project.id`（uuid v7）** |
| 設定の解決基点 | cwd（散在のため実質機能せず） | **`~/CreoApps/GFP/`**（CLAUDE.md + `.mcp.json` の継承） |
| 表示名 | `basename(cwd)` から導出 | **cad-core `Project.name`**（人が付ける・自由に変更可） |
| ファイルの置き場所 | cwd = ユーザーが選んだ任意の場所 | cwd = `~/CreoApps/GFP/projects/<uuid>/` + 外部参照（§3.4） |

### 2.2 層で分けた 2 ファイル

**背骨（L2 ドメイン）と UI 状態（L4）を混ぜない。** 同じ `id` で結ぶ。

```
projects/<uuid>/
  project.json   ← cad-core Project（L2 SSOT。id / name / client / designer / sites）
  echoes.json    ← Echoes 固有の状態（L4: engine / model / permission_mode / case_dir / sessions / `pane` = 画面 state（S2、PANE-MECHANISM §3））
```

`project.json` は cad-core `Project` をそのまま serde したもの。**新しいドメイン型を作らない** —
name / client / designer は既に cad-core が持っている。ここで別の Project 型を定義すると、
背骨が二重化して EPIC が破れる。

```rust
/// L4（gfp-app 固有）。cad-core Project とは id で結ぶ。
struct EchoesState {
    project_id: Uuid,            // = cad-core Project.id
    engine: EngineKind,          // 1 プロジェクト 1 エンジン（E1 の法を継承）
    model: Option<String>,       // D5c の選択モデル（claude のみ）
    data_dirs: Vec<PathBuf>,     // 外部参照する実データ（§3.4。空 = 取り込みのみ）
    sessions: Vec<SessionMeta>,  // **N session**（E2 を構造として最初から容れる）
    last_active_ms: u64,
}

struct SessionMeta {
    id: String,                  // engine の会話 id（claude=session_id / codex=thread_id）
    title: Option<String>,
    last_active_ms: u64,
}
```

- **`sessions` は最初から `Vec`** — P1 の UI は先頭 1 件しか使わなくてよいが、**data model は
  最初から N を容れる**。ここを 1 に潰すと E2 で再び構造改修が要る
- **cad-core `Project` は最小生成でよい**（`name` + `id` + タイムスタンプ、`sites` 空）。
  図面取り込みや積算が中身を育てていく。器を先に作ることが目的

### 2.3 SSOT は per-project ファイル（中央 index を持たない）

一覧は `projects/` の走査で作る。**中央 index ファイルは作らない。**

理由は VP doc 40 で実際に踏んだ失敗を繰り返さないため — 中央 registry と実体の 2 つが
あると必ず乖離し（あちらは cc store 51 file vs registry 5 file）、one-shot migration を
書く羽目になる。走査はプロジェクト数十件の規模では十分速く、ディレクトリを消せば
プロジェクトが消えるという素直な意味論も得られる。

将来 cad-db へ一本化する際（Phase 0e）は、`project.json` が SurrealDB のレコードに
置き換わる。`ProjectId` が uuid v7 である限り、その移行は素直に載る。

## 3. 構造

### 3.1 レイアウト

```
~/CreoApps/                          ← Creo アプリ群の傘（§3.2）
  GFP/                               ← workspace root（GFP_WORKSPACE_ROOT で上書き可）
    CLAUDE.md                        ← 全プロジェクト共通の積算ルール（継承・実測✅）
    .mcp.json                        ← GFP の MCP（継承・実測✅）
    projects/
      0198f3a2-...-7c41/             ← ディレクトリ名 = ProjectId 裸（決定①）
        project.json                 ← cad-core Project（背骨）
        echoes.json                  ← Echoes 状態（L4）
        CLAUDE.md                    ← プロジェクト固有の指示（任意）
        sessions/<session-id>.jsonl  ← replay log（codex のみ書く。E1 の原則は不変）
        drawings/                    ← 取り込んだ図面（§3.4）
        artifacts/                   ← 派生物（glb / dxf / csv）
```

**決定①: ディレクトリ名は uuid 裸**（`<slug>-<uuid>` にはしない）。可読性は
`project.json` の `name` と GUI が担う。名前を path に混ぜた瞬間 #51 の sanitize 問題が
戻るため、path には identity だけを置く。

### 3.2 config plane の階層（`~/CreoApps/` の含意）

workspace root を `~/CreoApps/GFP/` に置いたことで、§1 の継承は
**「傘 → アプリ → プロジェクト」の 3 段**になる。他の Creo アプリが `~/CreoApps/<App>/` に
増えたとき、この階層構造がそのまま設定の共有範囲を決める。

| 階層 | 継承範囲 | 置くもの |
|---|---|---|
| `~/CreoApps/` | **Creo アプリ全体** | 全アプリ共通の規約があれば。**現時点では何も置かない** |
| `~/CreoApps/GFP/` | GFP の全プロジェクト | 積算ルール（CLAUDE.md）+ GFP の MCP（`.mcp.json`） |
| `~/CreoApps/GFP/projects/<uuid>/` | そのプロジェクトのみ | プロジェクト固有の指示（任意） |

**規律: GFP 固有のものを `~/CreoApps/` 直下に置いてはならない。** 継承は下方向に無条件で
届くため（§1 の実測: git root でも止まらない）、傘に置いた設定は将来の全 Creo アプリに
漏れる。gfp-app が生成・管理するのは `~/CreoApps/GFP/` 配下だけとする。

### 3.3 消えるもの

| 現在 | 新 |
|---|---|
| `~/.gfp/echoes-sessions.json`（cwd → SessionMeta） | `projects/<uuid>/echoes.json` |
| `~/.gfp/echoes-replay/<sanitize(cwd)>-<hash>.jsonl` | `projects/<uuid>/sessions/<sid>.jsonl` |
| `replay_log::sanitize()` / `replay_log::fnv1a()` | **不要（削除）** — #51 の bug クラスが消滅 |
| `SessionMeta::title_from_cwd()` | **不要（削除）** — 名前は人が付ける |

### 3.4 実データの扱い（決定②: 両対応）

建築の実図面は Dropbox / NAS / 事務所共有にあることが多く、GFP root への移動を強制しない。
一方で新規プロジェクトは GFP 配下で完結した方が単純である。よって両対応とする。

| 方式 | 置き場 | engine への渡し方 |
|---|---|---|
| **取り込み** | `projects/<uuid>/drawings/` | cwd 配下なので追加操作なし |
| **参照** | ユーザーの任意の場所（`echoes.json` の `data_dirs`） | claude = `--add-dir <path>`（複数可） |

**cwd は常に `projects/<uuid>/`**。参照方式でも cwd を外部に向けてはならない — 外に置くと
§1 の継承が効かず、設定が届かなくなる。**cwd は設定を継承するための位置、`--add-dir` は
データに届くための穴**、と役割を分ける。

codex は `--dangerously-bypass-approvals-and-sandbox` で動くため追加フラグを要さない
（E1 の信頼境界のまま）。非対称だが実害はない。

## 4. インターフェース

### 4.1 IPC in（**破壊的変更** — cwd を project_id に置換）

```jsonc
{"kind":"echoes","cmd":{"type":"attach","project_id":"0198f3a2-..."}}
{"kind":"echoes","cmd":{"type":"create_project","name":"サンプル施設","engine":"claude"}}
{"kind":"echoes","cmd":{"type":"add_data_dir","project_id":"..."}}   // picker → data_dirs へ追加
{"kind":"echoes","cmd":{"type":"rename","project_id":"...","name":"..."}}
{"kind":"echoes","cmd":{"type":"remove","project_id":"..."}}
{"kind":"echoes","cmd":{"type":"submit","text":"..."}}               // active project へ投入（不変）
```

`open_project`（フォルダ picker → その場所を cwd にする）は **`create_project` と
`add_data_dir` に分解して廃止**する。「フォルダを開く」は identity の生成ではなく、
データの参照追加になった。

### 4.2 IPC out（**破壊的変更**）

```jsonc
"gfp:echoes-event"    detail = {"project_id": "...", "event": {...}}
"gfp:echoes-sessions" detail = {"active_project_id": "...",
                                "projects": [{"id":"...","name":"...","engine":"claude",
                                              "model":"claude-sonnet-5-5","last_active_ms":0}]}
```

`EchoesEvent` の語彙は**不変**（engine 語彙を汚さない原則は D4b から継承）。envelope の
キーだけが `cwd` → `project_id` に変わる。

`projects[].model` は保存済みのモデル（CLI alias または実測 ID、未記録は `null`）。
Claude の初回送信前にも選択欄を復元するための値で、実行中モデルの観測は `SessionInit` が担う。

`active_project_id` 空文字の意味（active を remove した際の遷移は GUI の optimistic 判断が
正）と、attach 時の発火順序（sessions を replay より先に）は **D4c で確定した規律をそのまま
維持**する。

### 4.3 config plane の生成

gfp-app は初回起動時に workspace root を生成する（既存なら触らない）。

- `~/CreoApps/GFP/CLAUDE.md` — 積算の共通ルール雛形。ユーザー編集可
- `~/CreoApps/GFP/.mcp.json` — **`gfp-oauth` エントリを含む**。これにより全プロジェクトで積算 MCP が効く

**決定③（記録のみ、実装は将来）**: MCP 認証は **OAuth に寄せる**。`Gfp-Api-Key` ヘッダは
claude 形であり codex は任意ヘッダを送れないが、`codex mcp login <name>`（OAuth 認証、
`--scopes` 対応）が使える。よって **gfp-estimate 側に Bearer 受理を足さない** — API 契約
（`Gfp-Api-Key` は不変）を広げずに済む。これは「やらないことを決めた」記録であり、本 SPEC の
実装対象ではない。

> **見直し（2026-08-22）**: claude engine の Echoes は OAuth token の失効（~1 ヶ月）で積算 tools が
> 黙って消え、headless は再認証できず、`claude mcp login` は `.mcp.json` 承認ゲートで拒否される
> （実測）。よって claude Echoes は **app が `gfp_` API キーを握る経路**へ
> （[`ECHOES-MCP-AUTH.md`](./ECHOES-MCP-AUTH.md)）。gfp-estimate の契約は広げない（`Gfp-Api-Key` は
> `/mcp` 扉の既存の主役経路）。codex と `.mcp.json` seed（`gfp-oauth`、対話用）は据え置き。

claude 側は `~/CreoApps/GFP/.mcp.json` の `gfp-oauth`（既存の clientId / callbackPort をそのまま使う）で
足りる。これにより **todo「gfp-oauth を headersHelper で product 化」
は不要になる**見込み — API キーを設定へ注入する必要がなく、
Keychain の未文書化挙動にも依存しない。

## 5. 段階

| Phase | 内容 |
|---|---|
| **P1** | identity 反転。`project.json`（cad-core Project）/ `echoes.json` / uuid ディレクトリ / IPC を `project_id` へ / replay を `sessions/replay.jsonl` へ / `sanitize` + `fnv1a` + `title_from_cwd` 削除 / 既存 store は破棄（移行なし） |
| **P2** | config plane 生成（`~/CreoApps/GFP/CLAUDE.md` + `.mcp.json`）+ `create_project` / `rename` の GUI |
| **P3** | `data_dirs` + `--add-dir` 配線（実図面がプロジェクトに繋がる = 完全性の要） |

P1 が主柱で、P2 / P3 は独立に載る。

> **実装メモ（P1 出荷時点）**: working slice を成立させるため、当初 P2/P3 予定の一部を P1 に
> 前倒しした — ①`ensure_scaffold` で config plane（CLAUDE.md + gfp-oauth 入り .mcp.json）を初回
> 起動時に seed（P2 の生成側）、②`create_project` の GUI（Sidebar の名前 input + engine 2 ボタン。
> cwd は GFP 所有なので folder picker は出さない）、③`data_dirs` + `add_data_dir` IPC + `--add-dir`
> spawn 配線（P3 の backend 一式。store でテスト済）。**未了**: `rename` / `add_data_dir` の GUI
> トリガ（IPC・store・spawn は wired だが sidebar のボタンは未設置 = P2/P3 で載せる）。replay log は
> P1 は 1 project 1 session のため `sessions/replay.jsonl` 固定名（E2 で `<session-id>.jsonl` へ分割）。

## 6. 検収条件

1. `cargo test -p gfp-app` green / `cargo clippy -p gfp-app -- -D warnings` / `tsc --noEmit` + `bun run build`
2. `replay_log.rs` から `sanitize` / `fnv1a` が**消えている**（#51 の回帰テストは不要になり削除）
3. プロジェクトのディレクトリを **rename してもセッションが生き残る**（identity が path から独立した証明）
4. **同名プロジェクトを 2 つ作れる**（日本語名を含む。#51 の再来が構造的に不可能な証明）
5. `project.json` が **cad-core `Project` として読める**（背骨との接続の証明 — `serde_json` で
   `cad_core::Project` にデシリアライズできる）
6. 実機 E2E: `~/CreoApps/GFP/projects/<uuid>/` の claude セッションで **`gfp-oauth` の tools が載る**
   （`system/init` の `mcp_servers` に出る = §1 の継承が実機で効く証明）
7. E1 の既存動作（engine 2 本立て / replay 復元 / resume 継続 / model 切替）が不変

## 7. 非目標（over-scope 防止）

- **BYO / engine 軸の深掘り** — E1 で出荷した claude | codex の 2 本立てを**維持するだけ**。
  codex の OAuth 導線・model 切替・engine 追加は本 SPEC の対象外。この段階でこだわるのは
  engine の幅ではなく**アプリの完全性**
- **既存 store の移行** — 開発中フェーズのため破棄する（本 SPEC の前提）
- **E2 の N session UI** — data model は容れるが、UI は別途
- **cad-db 一本化** — Phase 0e。`project.json` が SurrealDB に置き換わる形で後から載る
- **積算セッション（gfp-estimate）との紐付け** — 将来。`Project.id` を estimate session に
  持たせれば繋がる。器が先
- **workspace（team）層** — EPIC 第 1 層。`~/CreoApps/GFP/` は単一ユーザーの器に留める
- **`--mcp-config` / `--strict-mcp-config` による注入** — §1 の実測により不要（配布について。
  **認証の注入は [`ECHOES-MCP-AUTH.md`](./ECHOES-MCP-AUTH.md) で解除**、2026-08-22。`--strict` は使わない）
