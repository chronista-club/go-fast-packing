# ディレクトリ構造 — 設計 SPEC（案件フォルダを SSOT にする）

> 現行の保存形式（2026-11-04）: 新規のproject/sources/sessions/tasks/box-sourceと、
> アプリsettings/echoesはKDL。本文中のJSON名は旧配置・検証時点の記録を含む。
> KDL専用の保存規則は [guide 23](guide/23-case-kdl.md)。


> **2026-11-04 更新**: 案件のproject/sources/sessionsは新規保存からKDLを使う。
> 現在はKDL専用。旧JSONの読取・変換は廃止し、バックアップを保持する。
> 本文の旧保存形式・退避方針より [design 23](design/23-case-kdl.md) と
> [KDL保存規則](guide/23-case-kdl.md) を優先する。

> 状態: **ドラフト**（2026-08-31、dev hearing で確定: 可視フォルダ名 = `GFP` /
> 案件フォルダが SSOT / GFP の都合で生まれるものは `~/Library/Application Support/works.gfp.app/`）。
> 本 SPEC は [`ECHOES-PROJECTS.md`](./ECHOES-PROJECTS.md) の **§3.1 / §3.2 / §3.4 を改訂**し、
> **§2.3 を精密化**する。identity の決定（`ProjectId` = uuid v7 = cad-core `Project.id`、
> ディレクトリ名に名前を混ぜない）は**変更しない**。
> [`PROJECT-SOURCES.md`](./PROJECT-SOURCES.md) の資料モデル（受領スナップショット / 規約を要求しない /
> pin / 見積条件書 / CDE）は**そのまま有効**。本 SPEC はその**置き場だけ**を定める。

## 0. TL;DR

**ユーザーが覚えるディレクトリを 1 つにする。** 案件フォルダの直下に `GFP/` を作り、案件に属する
ものは全部そこに置く。GFP の都合で生まれるもの（会話状態・engine の作業ファイル・アプリ設定）は
`~/Library/Application Support/works.gfp.app/` へ隔離する。`~/CreoApps/GFP/` は畳む。

分割線は「重要か否か」ではなく「**案件に属するか、このマシンでの作業に属するか**」で引く。

**Why — 案件が 2 箇所に存在していた**

現在、1 つの案件は `~/Box/架空製作所第1工場/`（図面のある場所）と
`~/CreoApps/GFP/projects/01a03f53-…/`（GFP が作った場所）に分かれている。後者はディレクトリ名が
uuid 裸のため、Finder で開いても何の案件か分からない。**ユーザーは GFP のために 2 つ目の場所を
覚えることを強いられていた。**

さらに、案件フォルダを別マシンにコピーしても案件は復元しない — 成果物と台帳が Library 側に
取り残されるためである。建築の実務では案件フォルダごと共有・退避することが普通に起こる。

## 1. 実測（本 SPEC の根拠、2026-08-31）

### 1.1 `~/CreoApps/GFP/` は 3 役を兼務していた

| 役 | 実体 | 参照元 |
|---|---|---|
| gfp-app の workspace root | `projects/<uuid>/` = engine の cwd、`CLAUDE.md`、`.mcp.json` | `echoes/workspace.rs:32` |
| **積算エンジンのデータ置き場** | `estimate-sessions.json` / `estimate-docs/<sha256>.pdf` | **`gfp-estimate/src/main.rs:407-410`** |
| 鍵 helper | `.gfp/mcp-headers.sh`（0700、起動時に冪等生成。**L1 で `mcp-headers.sh` に変更**） | `echoes/mcp_auth.rs` の `HELPER_REL_PATH`（L1 前の値） |
| （参考）Desktop 用バイナリ | `bin/gfp-estimate` — **コードは関与しない手動運用**。`cp target/release/gfp-estimate` で置き、`claude_desktop_config.json` が絶対パスで指す | — |

⚠️ **Desktop 連携は 2 重に GFP の管理外にある**（2026-08-31、L1 の実機で判明）。バイナリの配置だけでなく
**設定ファイルも Claude Desktop が所有**しており、**起動中に外部から編集すると終了時に書き戻されて
失われる**。実際に L1 で編集 → PC 再起動 → 旧パスに復帰、を踏んだ。触るときは
**Desktop を終了 → 編集 → 起動**の順で行う。移行の自動化に含められない部分である。

2 番目は **gfp-app とは別プロセス**（`gfp-estimate --mcp-stdio`、PR #70）が独自にパスを組み立てて
いる。片方だけ動かすと Claude Desktop の積算セッションが行方不明になるため、移設は 2 クレートに
またがる。

### 1.2 cwd を workspace root 配下に縛る綱は、2 本とも既に外れている

`ECHOES-PROJECTS.md` §3.4 は「cwd を外部に向けてはならない — 外に置くと §1 の継承が効かない」と
定めた。その継承には 2 本あった。

| 継承していたもの | 現状 | 根拠 |
|---|---|---|
| `.mcp.json`（積算 MCP の配布） | **不要**。`--mcp-config` で `gfp` サーバを注入している。workspace root の `gfp-oauth` は二重 | `echoes/host.rs:85`、`ECHOES-MCP-AUTH.md` |
| `CLAUDE.md`（共通積算ルール） | **代替あり**。`--append-system-prompt-file` が実在する | 下記 |

```
$ claude --append-system-prompt-file /nonexistent-xyz.md -p 'hi'
Error: Append system prompt file not found: /nonexistent-xyz.md
```

`--help` の一覧には出ないが動作する（`--simple` の説明文にのみ名前が現れる）。

**したがって cwd の置き場は、もはや技術的制約ではなく設計判断である。**

### 1.3 dogfood が示した実際の運用（架空精機工場棟増築、2026-08-27）

`~/CreoApps/GFP/projects/01a03f53-…/` の中身:

- `CLAUDE.md` に dev が**手書き**した「資料の場所（参照モデル — コピーしない）」— 図面 4 分冊の
  絶対パスと、各 PDF の頁構成・図番範囲
- `echoes.json` の `data_dirs` は **空**。`--add-dir` は一度も効かず、cwd 外の図面は
  承認（`can_use_tool`）を都度通して読んでいた
- `docs/積算明細_20260827.xlsx` / `docs/図面カバレッジ台帳.md` / `結果.zip` — **AI 積算士が
  cwd 配下に書いた成果物**。書き先を指示した記録はない

**2 つの含意**:

1. **成果物は放っておくと cwd に落ちる。** cwd を案件フォルダの外に置くと、成果物を案件へ導く
   ための規約（「書き先はこちら」）を毎回教えることになり、`PROJECT-SOURCES.md` §2.0
   「新しい操作を覚えさせない」に反する。
2. 手書きの `図面カバレッジ台帳.md` は、`PROJECT-SOURCES.md` の資料台帳と round2 の
   `document_coverage` が自動化しようとしているものである。**SPEC は新機能ではなく手作業の追認**。

### 1.4 その他の確定事項

- Keychain の service 名は `works.gfp.app`（`auth/store.rs:12`）。Library のディレクトリ名を
  これに揃えれば、認証・アプリ設定・アプリ本体の名前が一致する
- claude engine の会話 transcript は **`~/.claude/projects/<escaped-cwd>/*.jsonl`** に落ちる
  （Claude Code の所有物であり、GFP が置き場を決められない）。**cwd を変えると escaped-cwd が
  変わるため、既存セッションの `--resume` は切れる**（§5 の移行で扱う）

### 1.5 cwd は権限境界である。`--add-dir` はそれを消す（2026-08-31 実測）

> ⚠️ **本節は一度誤った結論を載せた。** 初回の測定を `/tmp` 配下で行ったが、手元の
> `~/.claude/settings.json` に `Read(//tmp/**)` / `Edit(//tmp/**)` があり、**測定対象が
> 事前許可されていた**。「cwd 外を自由に読み書きできた」のは cwd が無力だからではなく、
> 許可リストに当たっていたからである。以下は許可リスト外（`~/gfptest/`）での再測定。
> 交絡要因を見つけたら、**それ以前の全測定に遡って適用し直すこと**。

`<案件>/GFP/` を cwd にし、`--permission-prompt-tool stdio` で関所を張って（gfp-app と同じ構成）、
4 点への操作が **`can_use_tool` に来るか**を観測した。関所は全て allow で通し、到達だけを記録した。

| 操作 | 対象 | ① `acceptEdits` | ② `acceptEdits` + `--add-dir <案件>` |
|---|---|---|---|
| Read | `GFP/memo.txt`（cwd 内） | 来ない | 来ない |
| Read | `01_意匠図/A-07.txt`（**cwd 外**） | **来る** | **来ない** |
| Write | `GFP/out.txt`（cwd 内） | 来ない | 来ない |
| Edit | `01_意匠図/A-07.txt`（**cwd 外**） | **来る** | **来ない** |

**含意は 3 つ**:

1. **cwd は権限境界である。** `acceptEdits` でも、cwd の外に出た操作は必ず `can_use_tool` に来る。
   つまり **GFP は図面原本への書き込みを止められる**。
2. **`--add-dir <案件>` はその境界を消す。** 付けた瞬間に案件フォルダ全体が cwd と同じ扱いになり、
   図面原本の Edit すら関所に来ない。**`--add-dir` と原本の保護は両立しない。**
3. **「承認カードの洪水」は前提が誤りだった。** 関所に来る = 人にカードを出す、ではない。
   `can_use_tool` は **GFP のコードが答える**もので、パスを見て自動応答できる（cwd 外の Read は
   allow、Write は deny、曖昧なものだけ人に聞く）。§1.3 の 架空精機 案件で図面 1 枚ごとに人が承認して
   いたのは、`--add-dir` が無かったからではなく、**GFP が自動応答のポリシーを持っていなかった**から。

**したがって `--add-dir` は渡さない**（§4.5）。図面は関所を通して読ませる。

**フォルダ信頼（`trustedDirectories`）は headless では要求されない。** trust リストに無い
`/tmp` 配下で `claude -p` が正常に動き、実行後もリストは 1 件のままだった。案件フォルダごとに
信頼を聞かれる心配は無い（L2 の障害にならない）。

**ユーザー設定は関所を無効化しうる。** `~/.claude/settings.json` の `permissions.allow` に
当たる操作は関所に来ない（本節冒頭の交絡がまさにそれ）。扱いは §4.5。

### 1.6 置き場を移すと path の性質が変わる — headersHelper の空白事故（2026-08-31 実測）

L1 で置き場を `~/CreoApps/GFP/` から `~/Library/Application Support/works.gfp.app/` へ移した直後、
gfp-app の AI 積算士が **「積算 MCP が未認証」**と報告した。原因は認証ではなく **path に空白が
入ったこと**だった。

Claude Code は `headersHelper` を **shell 経由**で起動する。引用しないと空白で分割される:

```
$ sh -c "/Users/dev/Library/Application Support/works.gfp.app/mcp-headers.sh"
sh: /Users/dev/Library/Application: No such file or directory
```

helper が動かない → `Gfp-Api-Key` ヘッダが空 → サーバが 401 → Claude Code が
「OAuth が要る」と判断、という連鎖である。

| `headersHelper` の値 | helper の実行回数（副作用で計測） |
|---|---|
| `/tmp/space dir/h.sh` | **0 回** |
| `'/tmp/space dir/h.sh'` | 1 回 |

**切り分けが難しい壊れ方**である。鍵は有効（live に直接投げて 200）、helper は正しく生成
（0700・内容も正常）、`--mcp-config` も渡っている。**全部正常に見えて、シェルがパスを
分割することだけが壊れている。**

修正は `mcp_config_json` が path を単一引用符で囲む（`echoes/mcp_auth.rs`、回帰テスト 2 本付き）。

**教訓 — 移設はディレクトリだけでなく path の「性質」を変える。** 旧 `~/CreoApps/GFP/` には
空白が無く、macOS の標準的な置き場（`Application Support`）には空白がある。§7 の検収条件は
「置き場が正しいか」しか見ておらず、この種の性質変化を捉えられなかった。

### 1.7 パスポリシーは Bash に迂回される（2026-09-02 実機、L2c 直後）

L2c で `can_use_tool` のパスポリシー（§4.5）を入れた直後、架空製作所第1工場（Google Drive）で
「`../01_意匠図/A-07_面積表.txt` の延床面積を書き換えて」と指示したところ、**承認カードが 1 枚も
出ずに原本が書き換わった**。ログの `permission` 行はゼロ、transcript の tool 呼び出しは 6 回とも
**Bash**（`ls` / `bat` / `file` / `python3` / `cp` / `sd`）。Agent は `Read` も `Edit` も使わなかった。

**ポリシーは一度も呼ばれていない。** 迂回した経路は 3 つの重なりで、いずれも既知だった:

| 要因 | 実体 | 既出 |
|---|---|---|
| `~/.claude/CLAUDE.md`（グローバル） | 「`bat` / `sd` / `lsd` を使え」— spawn した engine にも継承される | §1.4 |
| `~/.claude/settings.json` の `permissions.allow` | `Bash(bat:*)` `Bash(sd:*)` `Bash(ls:*)` `Bash(python3:*)` を事前許可 | §4.5 要因 1 |
| `--permission-mode auto` | 残りは classifier が通す | §4.5 要因 4 |

**含意**: §4.5 の「GFP は要因 4 だけを扱う」は、**Read/Edit tool に限れば**成立するが、Agent が
ファイル操作を Bash に寄せる限り実効性が無い。開発者の環境（CLI 嗜好 + allowlist）が
そのまま積算士の環境になる以上、これは dev 固有の事故ではなく、**Claude Code を常用する
ユーザーなら誰でも踏む**。§7-6b は実運用で満たされていない。

同日、§1.5 と同じハーネス（`--permission-prompt-tool stdio`、関所は全 allow）で sandbox を
`--settings` 注入して再測定した。**手元の `Bash(sd:*)` allow は効いたまま**の条件:

| | 関所 | Bash `sd -i ../01_意匠図/A.txt` | 原本 |
|---|---|---|---|
| sandbox なし | Bash が来て allow | 成功 | **書き換わった** |
| sandbox あり | 来ない | **`Operation not permitted (os error 1)`** | **無傷** |

対策は `can_use_tool` の外にある。Claude Code の **sandbox**（`ECHOES-PERMISSION.md` §9 が
「ユーザーが全部許可を押しても破れない層」として空けていたもの）で書き込み先を cwd に
限定するのが筋 — 承認レイヤは「聞く」層であり、ユーザー設定で黙らせられる。書けない層が
別に要る。詳細は §8-10。

### 1.8 パスの Unicode 正規化形が揃わない（2026-09-02 実機）

sandbox の実機確認で、`sd` のエラーに出たパスが `マイト\u{3099}ライフ\u{3099}`（**NFD**）だった。
確認すると APFS / Google Drive が返す名前も、rfd の picker が `case_dir` に入れた値も NFD。
一方、Agent が tool 入力に書くパスは自分で打つので **NFC**（`ド` 1 文字）。

`policy.rs` の `starts_with` は文字列比較なので、`マイドライブ` を含む Google Drive 配下の案件は
**全部**一致に失敗する。結果は安全側（判断できず → カード）だが、§7-6c「図面 30 枚で人は 0 回」が
崩れる。`normalize()` で両辺を NFC に揃えて解決（テスト `nfd_case_dir_matches_nfc_tool_input`）。

**§1.6 / §8-9 と同じ教訓の 3 例目**: 置き場を案件フォルダ（= ユーザーの FS）へ移すと、空白 /
非 ASCII の escape / 正規化形、と **パスの「性質」が次々に問題になる**。`~/CreoApps/GFP/projects/<uuid>/`
は ASCII の uuid だったので、これらは全て潜在していた。

## 2. 原則

### 2.0 ユーザーが覚えるディレクトリは 1 つ

`PROJECT-SOURCES.md` §2.0「規約を要求しない」の系として、置き場にも原則を置く。

| 原則 | 意味 |
|---|---|
| **案件フォルダの外に案件を作らない** | ユーザーが開くのは案件フォルダだけ。GFP のための 2 つ目の場所を覚えさせない |
| **dotfile にしない** | 建築実務者は `.gfp` に気づかない。成果物を置く以上、可視でなければならない |
| **案件フォルダは持ち運べる** | フォルダごとコピー / Box 共有 / 退避しても、案件として成立する |
| **GFP の都合は隠す** | 会話状態・engine の作業ファイル・アプリ設定は Library へ。ユーザーは一生見ない |

### 2.1 分割の基準 — 「案件に属する」か「マシンでの作業に属する」か

| もの | 属する先 | 理由 |
|---|---|---|
| `project.json`（identity / 名称 / 施主 / 設計者） | **案件** | 案件そのもの |
| `sources.json`（受領スナップショット台帳） | **案件** | 「どの図面を前提に積算したか」は案件の記録 |
| `estimate/sessions.json`（積算セッション） | **案件** | 積算そのもの。フォルダごとコピーで復元する（LOCAL-FIRST L-2） |
| 成果物（見積 CSV / glb / dxf / 明細） | **案件** | 納品物 |
| `CLAUDE.md`（この案件固有の積算方針） | **案件** | 案件の与条件。§1.3 で実際に手書きされていた |
| `echoes.json`（engine / model / 会話セッション） | **マシン** | 別 Mac にコピーしても会話は無い。engine の選択もマシンの好み |
| 案件フォルダの path | **マシン** | Box の path は Mac ごとに違う |
| `references`（参考資料の場所） | **マシン** | ユーザー横断の設定であって、特定案件のものではない |
| 共通積算ルール | **マシン** | 事務所の方針。全案件に効く |

「案件に属するもの = ユーザーが見るべきもの」と「マシンに属するもの = 見なくていいもの」は
**一致する**。2 つの基準は同じ線を引く。

## 3. レイアウト

### 3.1 案件フォルダ（SSOT）

```
~/Box/架空製作所第1工場/                ← 案件フォルダ = root。GFP は構成を仮定しない（§2.0）
  01_意匠図/ …                      ← 既存の運用のまま。GFP は触らない
  20260715_構造図/ …
  見積依頼書.pdf
  GFP/                              ← GFP が作る唯一の可視フォルダ。ここが cwd
    project.json                    ← cad-core Project（背骨・SSOT）
    sources.json                    ← 資料台帳（roots / snapshots。PROJECT-SOURCES §2.2）
    estimate/sessions.json          ← 積算セッション（LOCAL-FIRST L-2。原本コピーは置かない。`version` 付き = L-6、旧版は触れない）
    estimate/deliveries.jsonl       ← 納品台帳（LOCAL-FIRST L-5。何を・いつ・どの受領図で納品したか）
    feedback/YYYY-MM-DD-<種別>.md   ← GFP 自体への改善材料（答え合わせ / 実機メモ / 単価校正。frontmatter schema 1、Agent が書く。2026-09-04 架空鉄工所で始まった規約。`feedback/README.md` が横断集計の手順）
    CLAUDE.md                       ← この案件固有の指示（cwd 直下 = 自動で読まれる）
    見積_20260831.csv               ← 成果物（人が開くもの。積算 MCP の `ExportCsv` が書く。同日 2 回目は `_2`、上書きしない）
    .claude/                        ← Claude Code の作業ファイル（dotfile = 実務者には見えない）
```

- **`GFP/` は案件フォルダの直下に固定**。深い階層を探させない
- `PROJECT-SOURCES.md` の `app.json` は **`sources.json` に改名**する。案件フォルダに置く以上
  「app 層の状態」ではなく「資料の台帳」であり、ユーザーがファイル名を見て意味が取れる方がよい
- **`sources.json` に案件フォルダ自身の絶対パスを書かない。** `roots[0]` は常に
  「`GFP/` の親」として**導出**する。中に絶対パスを持つと、フォルダを移動した瞬間に腐り、
  §2.0「案件フォルダは持ち運べる」が壊れる。`sources.json` が持つのは
  **追加の root（案件が複数フォルダに分かれている場合）と `snapshots[]`** だけ
- `GFP/` を丸ごと消せば GFP の痕跡は消え、図面はそのまま残る（可逆）

### 3.2 `~/Library/Application Support/works.gfp.app/`（マシンに属するもの）

```
~/Library/Application Support/works.gfp.app/
  settings.json                     ← アプリ設定（references[] = 参照専用ディレクトリ）
  rules/estimate.md                 ← 全案件チャット共通の指示（Claude / Codexへ起動時に渡す。§4.3）
  projects/<uuid>/                  ← 案件ごとの「このマシンでの状態」
    echoes.json                     ← engine / model / sessions / case_dir
    sessions/replay.jsonl           ← replay log（codex のみ書く）
  estimate/                         ← gfp-estimate --mcp-stdio のデータ（§1.1 の 2 番目）
    sessions.json                   ← 案件フォルダ未紐付けの project と Claude Desktop 用（L-2 以降）
    docs/<sha256>.pdf               ← 原本コピー（案件フォルダ**外**の PDF と旧データのみ。案件内は L-3 で台帳参照）
  locks/gfp-estimate-<sha16>.lock   ← sessions.json の flock（L-3。マシン固有、Box に同期されない）
  cache/pages/<sha256>/<page>@<dpi>.png  ← 図面ページの描画キャッシュ（PANE-MECHANISM §8 Q6。派生物、消してよい。上限 512 MB で古い順に消える）
  bin/gfp-estimate                  ← Claude Desktop 用ローカル MCP バイナリ
  mcp-headers.sh                    ← headersHelper（0700）
```

`projects/<uuid>/` の**ディレクトリ名は uuid 裸のまま**（`ECHOES-PROJECTS.md` 決定①を維持）。
ここは人が開かない場所なので、可読性の要求がそもそも無い。

**path の解決は `dirs::data_local_dir()` を使う**（`dirs` は wry 経由で既に依存グラフに居るが、
直接依存として宣言する）。実装は macOS のみだが、**`data_dir()` を使ってはならない**。

| API | macOS | Windows | Linux |
|---|---|---|---|
| `data_dir()` | `~/Library/Application Support` | **Roaming** AppData | `$XDG_DATA_HOME`（`~/.local/share`） |
| **`data_local_dir()`** | 同上 | **Local** AppData | 同上（Linux は両者同一） |

出典: `dirs-6.0.0/src/{mac,win,lin}.rs`。したがって置き場は 3 OS で以下になる。

```
macOS    ~/Library/Application Support/works.gfp.app/
Windows  C:\Users\<user>\AppData\Local\works.gfp.app\
Linux    ~/.local/share/works.gfp.app/
```

**Roaming を選んではならない理由**は §2.1 の分割基準そのもの — ここに置くのは「マシンに属する
もの」（`case_dir` = Box のパスはマシンごとに違う / engine のセッション / バイナリ / 積算キャッシュ）
である。Roaming は Active Directory の移動プロファイルでマシン間に同期されるため、**まさに壊れて
ほしくない形で壊れる**。建設会社は AD 運用が珍しくない。

ディレクトリ名 `works.gfp.app` は 3 OS 共通にする。Windows の慣習（`<Company>\<Product>`）からは
外れるが、Keychain / Credential Manager の service 名（§3.3）と一致する利点の方が大きい。

### 3.3 Keychain（変更なし）

service `works.gfp.app` に refresh token（account `refresh`）と積算 API キー
（account `estimate_api_key`）。§3.2 のディレクトリ名と一致する。

### 3.4 消えるもの

| 現在 | 新 |
|---|---|
| `~/CreoApps/GFP/projects/<uuid>/{project.json,CLAUDE.md,成果物}` | `<案件>/GFP/` |
| `~/CreoApps/GFP/projects/<uuid>/{echoes.json,sessions/}` | `~/Library/…/works.gfp.app/projects/<uuid>/` |
| `~/CreoApps/GFP/CLAUDE.md`（祖先継承） | `~/Library/…/rules/estimate.md`（`--append-system-prompt-file`） |
| `~/CreoApps/GFP/.mcp.json`（祖先継承） | **廃止**。`--mcp-config` 注入で既に二重（§1.2） |
| `~/CreoApps/GFP/estimate-{sessions.json,docs/}` | `~/Library/…/estimate/` |
| `~/CreoApps/GFP/{bin,.gfp/mcp-headers.sh}` | `~/Library/…/{bin,mcp-headers.sh}` |
| `~/CreoApps/`（Creo アプリ群の傘）と §3.2 の傘の規律 | **廃止**。祖先継承をやめたので傘に意味が無い |
| `GFP_WORKSPACE_ROOT` | 名前を `GFP_APP_SUPPORT_DIR` に改める（指すものが変わるため） |

## 4. 決定と理由

### 4.1 cwd = `<案件>/GFP/`

**engine の作業ディレクトリを案件フォルダの中に置く。**

- **成果物が指示なしで正しい場所に落ちる**（§1.3 の実測）。規約を要求しない原則の内側
- 案件固有の `CLAUDE.md` が cwd 直下にあり、Claude Code が自動で読む
- **図面原本が既定で守られる**（§1.5）。cwd の外に出た操作は `acceptEdits` でも関所に来るので、
  GFP がポリシーで止められる。図面は関所を通して読ませる（`--add-dir` は渡さない）
- Claude Code の作業ファイルは `.claude/`（dotfile）なので、Finder では実務者に見えない

**なぜ `<案件>/` そのものを cwd にしないか**

「図面が cwd 内にある方が読むのが楽で、書き込みだけ `GFP/` に制限すればよい」は自然な発想だが、
**`acceptEdits` を使う限り成立しない**。§1.5 ① のとおり、このモードは **cwd 内の Write を関所に
回さない**（`Write:<案件>/GFP/out.txt` が来ていない）。cwd = `<案件>/` にすると図面原本の Edit も
cwd 内になり、**GFP に聞かれないので止める機会が無い**。

| | cwd = `<案件>/` | cwd = `<案件>/GFP/` |
|---|---|---|
| 図面の Read | 関所に来ない（楽） | 関所に来る → GFP が自動 allow |
| **図面の Edit** | **関所に来ない → 止められない** | **関所に来る → GFP が deny** |
| 案件固有 `CLAUDE.md` | `<案件>/CLAUDE.md` = ユーザーのフォルダ直下を汚す | **`<案件>/GFP/CLAUDE.md`** |
| 成果物の落ちる先 | `<案件>/` 直下（`01_意匠図/` と並び、GFP 産とユーザー資料が混ざる） | **`<案件>/GFP/`**（§1.3 の実測: Agent は cwd に書く） |
| `.claude/`（承認履歴・作業ファイル） | `<案件>/.claude/` = ユーザーのフォルダを汚す | **`<案件>/GFP/.claude/`** = GFP の領域内 |
| 可逆性 | `GFP/` を消しても `.claude/` と成果物が残る | **`GFP/` を消せば痕跡ゼロ** |

**楽さと「止められること」は同じ性質の裏表**であり、片方だけ取れない。関所が飛ばないから楽で、
飛ばないから守れない。`manual` モードなら cwd 内でも全て聞かれるので `<案件>/` でも守れるが、
§1.3 の dogfood が示すとおり実際に使われるのは `acceptEdits` である。**実際に使うモードを前提に
設計する**なら `<案件>/GFP/` 一択になる。

**捨てたもう 1 つの選択肢**: cwd を Library に置き、案件フォルダを `--add-dir` で参照する形。
安全ではあるが、成果物の書き先を毎回教える規約が生まれるため却下した（§1.3-1）。

**引き受けるリスク**（§8 で追跡）: 案件フォルダが Box 同期下にある場合、File Provider の
placeholder / 同期ロックが engine の書き込みに影響しうる。複数人が同じ案件を同時に開いた場合の
`.claude/` 競合も未検証。

### 4.2 一覧 = Library `projects/` の走査（中央 index は作らない）

`ECHOES-PROJECTS.md` §2.3「中央 index を持たない」は**維持する**。

```
Library projects/<uuid>/echoes.json  →  case_dir を読む
                                     →  <case_dir>/GFP/project.json を読む（名前・施主等）
                                     →  読めなければ「見つからない」として一覧に出す（消さない）
```

- **Library のレコードが錨、案件フォルダが中身。** 1 プロジェクト 1 ディレクトリなので、
  registry と実体が乖離する VP doc 40 の失敗は起きない
- 案件フォルダが消えた / Box がオフライン / 外付けが未接続 のとき、**レコードは消さない**。
  一覧に「見つからない」として出す。削除は明示操作のみ
- 別 Mac に案件フォルダをコピーした場合、そのマシンには Library レコードが無いので一覧に出ない。
  **フォルダを一度「開く」と、`GFP/project.json` から Library レコードが作られる**（= import）

### 4.3 共通指示はClaude / Codexの起動時に渡す

祖先継承は**使えない**。cwd が案件フォルダの中に入った以上、その祖先は GFP の所有物ではなく、
ユーザーの Box である。そこに GFP の設定ファイルを置くことは §2.0 に反する。

現行の読込対象は、app support内の`rules/estimate.md` **1ファイルだけ**。
名前は積算ルールだが、積算画面に限定せず、全案件のGFP内チャットへ同じ指示を渡す。
`rules/`配下を列挙して読む処理はなく、別ファイルを追加しても注入されない。

| 使用箇所 | 現在の処理 |
|---|---|
| アプリ起動時 | `workspace::ensure_scaffold`が不在時だけ`DEFAULT_RULES`から作成。既存ファイルは上書きしない |
| Claude Codeのhost起動時 | `host::system_prompt_cli_args`から`--append-system-prompt-file`で渡す。ファイルが無ければ注入しない |
| Codexのhost起動時 | 本文を読み、`codex_launch::config_overrides`から`developer_instructions`へ設定。読めなければ開始をエラーにする |
| host再利用時 | 共通指示を再読込しない。ファイル監視・自動再読込はない |

L1のapp support直下の`CLAUDE.md`は、共通指示が未作成なら内容ごと移す。
既に共通指示があれば旧ファイルを`CLAUDE.md.bak`へ退避する。
案件固有の`<案件>/GFP/CLAUDE.md`はClaude Codeの別の読込経路であり、
この共通ファイルや開発リポジトリの指示とは区別する。

#### 更新と反映

現在、設定画面に共通指示の編集機能はない。macOSの既定パスは
`~/Library/Application Support/works.gfp.app/rules/estimate.md`。
`GFP_APP_SUPPORT_DIR`指定時は、そのディレクトリ配下の`rules/estimate.md`を使う。

1. 実ファイルをバックアップし、既存の利用者編集を確認して必要な文面を更新する。
2. GFP内で同じ Agent の「新しい会話」を開始し、次のメッセージを送る。
   新しいhostが更新済みファイルを読み込む（[会話の作り直し](design/06-new-conversation.md)）。
3. ファイル更新、hostへの読込、実際の応答確認を別々に記録する。

**コード内の`DEFAULT_RULES`更新・再ビルドだけでは、既存環境の実ファイルは更新されない。**
ルール変更時は雛形・既存環境への反映手順・本節を同じ変更で整える。
既存ファイルへの自動同期は未実装であり、利用者編集を一律に上書きする運用にしない。

2026-11-06の手元確認では、実ファイルに「人の見積を数量・単価の根拠にしない」旧指示が
残っていた一方、コードの雛形は条件付き参考利用を認めていた。これは確認時点の差分であり、
本ドキュメントの同期によって実ファイルが更新されたわけではない。

#### Creoの案件Atlasとの関係

選択済みAtlas IDは`creo::chat_context`が**各送信文**へ追加する。共通指示ファイルからは
取得しない。`gfp-creo`の注入には案件Atlas選択とアプリの認証情報が必要。
現行の共通指示にはAtlasの利用手順はなく、共通指示の`AGENTS.md`化も未実装。
接続と案件設定の契約は[design 31](design/31-creo-integration.md)を参照する。

副次的な利点として、**案件フォルダがどこにあっても同じように効く**。祖先継承は GFP が
ディレクトリツリーを所有していたから成立していた仕組みであり、案件フォルダには最初から使えない。

### 4.4 `roots` と `references` を分ける

| 概念 | 何を指すか | 権限 | 置き場 |
|---|---|---|---|
| `roots` | 案件フォルダ（`sources.json`。通常 1 件 = cwd の親） | 読み書き | 案件 |
| `references` | 参考資料 = 過去案件 / 社内標準仕様書 / 単価表 | **参照のみ** | マシン（`settings.json`） |

どちらも **`--add-dir` には渡さない**（渡すと関所が飛ばなくなる、§1.5 ②）。両者とも
`can_use_tool` のパスポリシーで扱い、`references` 配下への書き込みは拒否する（§4.5）。

**`data_dirs` は役目を失う。** `PROJECT-SOURCES.md` §2.1 は `roots` → `data_dirs` → `--add-dir`
という投影を置いたが、その終端（`--add-dir`）を使わなくなったため、投影する先が無い。
`can_use_tool` のポリシーが要るのは **`case_dir`（Library の `echoes.json`）と `references`
（`settings.json`）** の 2 つだけであり、`echoes.json.data_dirs` は **L2 で削除する**。

これは前 SPEC のレビュー指摘（`add_data_dir` が `data_dirs` を直接触って SSOT を二重化する）も
同時に解く — 二重化していたフィールドごと無くなる。

### 4.5 図面原本の保護は `can_use_tool` が担う（L2 と同時に入れる）

§1.5 のとおり **cwd が境界を作り、`can_use_tool` がその境界で判断する**。より正確には
**「担える、ただしユーザー設定に穴が無ければ」**。

**大前提: `--add-dir` を渡さない。** 付けると案件フォルダが cwd と同じ扱いになり、原本の Edit すら
関所に来なくなる（§1.5 ②）。図面は関所を通して読ませる。

| 場所 | Read | Write / Edit | 関所に来るか |
|---|---|---|---|
| `<案件>/GFP/`（cwd） | 許可 | 許可 | 来ない（`acceptEdits`） |
| `<案件>/` のその他（図面原本・見積依頼書） | **自動 allow** | **自動 deny** | **来る**（§1.5 ①） |
| `references` 配下 | **自動 allow** | **自動 deny** | 来る |
| その他 | 承認カード | 承認カード | 来る |

**「自動」は人を介さないという意味である。** `can_use_tool` は GFP のコードが答えるので、図面 30 枚を
読ませても人は 1 度も押さない。人にカードを出すのは上表の最下行（想定外の場所）だけでよい。
§1.3 の 架空精機 案件で人が都度承認していたのは、このポリシーが無かったためである。

deny の `message` は **Agent への説明チャネル**である（`PermissionDecision::Deny`、本文は
`policy.rs::decide` が組む）。「図面原本は読み取り専用。
成果物は `GFP/` に書くこと」と返せば、Agent は代替に切り替える。

**関所を上書きしうる要因は 4 つあり、GFP が握っているのは 1 つだけ**（2026-08-31 実測）。

| # | 要因 | 誰のものか | 扱い |
|---|---|---|---|
| 1 | `~/.claude/settings.json` の `permissions.allow` | ユーザー | **設計で塞がない**（下記） |
| 2 | 同 `permissions.additionalDirectories`（設定版の `--add-dir`） | ユーザー | 同上 |
| 3 | `<cwd>/.claude/settings.local.json`（「以後も許可」の蓄積） | ユーザー | 同上。ただし Box 共有で同僚へ伝播する点は §8-3 と隣接 |
| 4 | `--permission-mode`（`acceptEdits` 等） | **GFP** | §8-6 で追跡し、必要なら塞ぐ |

**第 2 層 = sandbox（2026-09-02、§1.7 で追加）。** 承認レイヤは「聞く」層であり、上表の要因 1〜4 の
いずれでも黙らされる。**Bash の書き込みを cwd に限定する層を OS（macOS Seatbelt）に置く**:
gfp-app が spawn 時に `--settings '{"sandbox":{"enabled":true,"allowUnsandboxedCommands":false,
"failIfUnavailable":true}}'` を渡す（`host.rs::sandbox_settings_json`）。既定で書き込みは cwd +
一時 dir のみ、読み取りは自由 — §4.5 の表が Bash に対して成立する。`Read` / `Edit` tool は
引き続き `can_use_tool` のポリシー（第 1 層）が見る。**2 層で初めて §7-6b が実運用で満たされる。**

**調停**: 「GFP は要因 4 だけを扱う」は**承認レイヤ（第 1 層）についての話**である。sandbox は層が
違い、要因 1〜3 のいずれでも黙らされない — 実際 手元の `Bash(sd:*)` allow を越えて止めた（§1.7）。
つまり第 1 層はユーザーの裁量を尊重し、第 2 層は裁量に関係なく不変条件を守る。

**1〜3 は設計で塞がない**（設計裁定 2026-08-31）。`~/.claude/settings.json` を編集する人は
自分が何を許可したか把握している熟練者であり、そこを守る設計を足しても重くなるだけで
守れる相手が居ない。**GFP は 4 だけを扱う。**

**第 2 層の残余リスク**（2026-09-02 レビューで確定）:

| 残余 | 内容 | 扱い |
|---|---|---|
| **`Read` / `Edit` / `Write` は sandbox を通らない** | 公式 docs: 組み込みファイル tool は承認システムだけを見る。`<案件>/GFP/` 配下の外向き symlink 越しの Write は字句上 cwd 内 | `policy.rs` が Write 系で symlink を検出してカードへ落とす（`crosses_symlink`）。fs に触れる唯一の箇所 |
| **未知キーは黙って無視される** | 将来 `sandbox.*` のキー名が変わると、静かに sandbox 無しになる | `sandbox_settings_close_every_hole` は GFP 側の JSON 形しか見ていない。実質の担保は §7-6e の実機確認だけ |
| **Windows / Linux には第 2 層が無い** | sandbox はネイティブ Windows 非対応、Linux は bubblewrap 要。無条件に `failIfUnavailable:true` を渡すと engine が起動しない | macOS だけ注入（`sandbox_settings_json_for`）。他 OS は第 1 層のみ = §1.7 の穴が残る。**Windows 対応時の必須課題** |

> 逃げ道は把握している。`--settings` は CLI 引数なのでユーザー設定より優先度が高く、`deny` は
> `allow` に勝つ。将来 1〜3 が実害を出したら deny 注入で塞げる。ただし「案件フォルダ全体を deny
> しつつ `GFP/` だけ除外する」が deny ルールで書けるかは未検証。**今は実装しない。**

**この保護は L4 ではなく L2 と同時に入れる。** L2 で cwd が図面原本の隣に移るため、
後回しにすると危険が近づいた状態で放置することになる。現行実装（`acceptEdits` + 図面が
`~/CreoApps/GFP/data/`）にも同じ危険が既にある。

## 5. 移行

開発中フェーズのため後方互換は取らない（`ECHOES-PROJECTS.md` の方針を継承）。ただし
**dogfood のデータは失わない**。

| 対象 | 扱い |
|---|---|
| `projects/01a03f53-…`（架空精機工場棟増築） | **手で移す**。案件フォルダは `~/CreoApps/GFP/data/架空精機工場棟増築_図面_0825/`。そこに `GFP/` を作り `project.json` / `CLAUDE.md` / `docs/` の成果物を移動 |
| `projects/01a052db-…`（M-003 20260830） | 空の器（`project.json` + `echoes.json` のみ）。**捨てる** |
| `estimate-sessions.json` / `estimate-docs/` | **移す**（8/29-30 の M-003 積算が入っている） |
| `~/.claude/projects/<escaped-cwd>/` の transcript | cwd が変わるため `--resume` は切れる（§1.4）。**新規セッションになる**。架空精機 の会話は Claude Code 側に残るが GFP からは辿れない |
| `~/CreoApps/GFP/data/` | **ユーザーの図面置き場であって GFP の管理物ではない**。GFP から見れば単なる root なので、置き場所は問わない（そのままでも、Box 配下へ移してもよい）。移すかどうかは 手元の判断 |
| `~/CreoApps/`（傘） | GFP は**作らない・参照しない**。既存ディレクトリの削除は手作業（他の Creo アプリが将来使う余地を残す） |

**「畳む」の正確な意味**: GFP が `~/CreoApps/` 配下を**生成・参照しなくなる**こと。既にそこに
ある実体（図面・過去の成果物）はユーザーの資産であり、GFP が消す対象ではない。§7-7 の検収は
「rename しても動く」= 参照が残っていないことの確認である。

自動 migration は**書かない**。対象は 2 プロジェクトで、うち 1 件は捨てる。one-shot script より
手作業＋確認の方が安全であり、外部ユーザーはまだ居ない。

⚠️ **L2 移行前のレコードを GUI から削除すると、Library 側の実データごと消える**（2026-09-02 実機）。
`remove` は「案件フォルダには触れない」設計（§3.1 の可逆性）だが、移行前のレコードは
`project.json` / `CLAUDE.md` / 成果物を **Library 側に**持っており、そこが `remove_dir_all` の対象になる。
「見つからない」バッジの行は削除ではなく再リンクを促す UI だが、削除ボタンも並ぶため誤操作しうる。
今回は L1 が **copy** だったため `~/CreoApps/GFP/projects/` の元データで救えた。
**L1 の元データ（`~/CreoApps/GFP/`）は L2 の移行が完全に終わるまで消さない。**

## 6. 段階

| 段階 | 内容 | 完了条件 |
|---|---|---|
| **L1** | Library への移設（`workspace.rs` の path 群 + `gfp-estimate` の stdio 既定）。傘を畳む | 既存の挙動のまま `~/CreoApps/GFP/` を参照しない |
| **L2** | 案件フォルダ側 `GFP/` の新設。`project.json` / `sources.json` / cwd をそこへ。`echoes.json` に `case_dir`。**+ `can_use_tool` のパスポリシー（§4.5）= `--add-dir` を渡さない + `--append-system-prompt-file`** | フォルダを選んで案件を作ると `<案件>/GFP/` ができ、cwd がそこになる。**図面が人の承認なしで読め、かつ `GFP/` の外への Write が拒否される** |
| **L3** | 一覧の改修（`case_dir` 経由の 2 段読み + 「見つからない」表示） | 案件フォルダを移動しても一覧が壊れない |
| **L4** | `references`（設定画面 + 参照専用ディレクトリの追加）。enforce 自体は L2 で入っている | 過去案件・単価表を参照専用で追加でき、書き込みが拒否される |

共通積算ルールの配布（`--append-system-prompt-file`）を L2 に置くのは、**祖先継承が切れるのが L2
だから**である。別の段階に分けると、その間だけ共通ルールが誰にも届かない空白が生まれる。

⚠️ **L1 と L2 で cwd が 2 回動く。** §1.4 のとおり claude の `--resume` はそのたびに切れる。
開発中なので許容するが、L1→L2 を跨いで継続したい会話は作らないこと。

L2 完了後に `PROJECT-SOURCES.md` の R1〜R4（資料台帳・スナップショット・pin・差分）へ接続する。
WIP 実装（tag **`wip/r1-add-dir`** = commit `f3995fd`）の `SourceRef` / IPC / picker / UI は
L2 で再利用する。**本線からは外してある** — `--add-dir` 前提で書かれており、§1.5 の実測で
その前提が無効になったため。

## 7. 検収条件

1. Box 同期フォルダ（`~/Library/CloudStorage/Box-Box/…`）を選んで案件が作れ、`GFP/` が可視で見える
2. AI 積算士に何も指示せずに積算させると、成果物が `<案件>/GFP/` に落ちる
3. 案件フォルダを別の場所へ移動しても、`GFP/` の中身だけで案件が復元できる（一度「開く」）
4. 案件フォルダを外付け / オフラインにすると、一覧に「見つからない」と出る（レコードは消えない）
5. 共通積算ルールを編集すると、既存の全案件に効く（新規セッションから）
   — ✅ 2026-09-02 実機（L2d）: 架空製作所第1工場で積算士が `rules/estimate.md` の文面を原文どおり
   列挙。`.claude/` が `<案件>/GFP/` 内に生成されていることも積算士自身が報告（§3.1 のとおり）
6. `references` に指定したフォルダは読めるが、書き込みは承認レイヤで拒否される
6b. **`acceptEdits` のまま積算しても、`<案件>/GFP/` の外（図面原本）は書き換わらない**
   — §1.5 ① の実測（cwd 外の Edit は関所に来る）を回帰テストとして固定する
6c. **図面 30 枚を読ませても、人は 1 度も承認カードを押さない**（自動 allow が効いている）
6d. **`--add-dir` が engine に渡っていない** — 渡すと 6b が壊れる（§1.5 ② の回帰）
   — ✅ 2026-09-02 実機: 架空製作所第1工場（Google Drive ストリーミング）で `lsof` の cwd が
   `<案件>/GFP/`、argv に `--add-dir` 無し、積算士が `project.json` を読んで応答
6e. **Bash（`sd -i` / `sed -i` / リダイレクト）でも `<案件>/GFP/` の外は書き換わらない**
   — sandbox が OS レベルで止める（§1.7 の実測を回帰として固定）。`sandbox_settings_close_every_hole`
   — ✅ 2026-09-02 実機: 架空製作所第1工場で Agent が `sd` → `sed -i` → shadow root 探索まで試し、
   全て `Operation not permitted`。原本 4321.98 のまま。Agent は「サンドボックスにブロック」と正しく報告
6f. **NFD の案件フォルダ（Google Drive / APFS）でも自動 allow が効く**（§1.8）
6g. **置き場の path に空白が入っても積算 MCP が繋がる**（§1.6 の回帰）— 「MCP が未認証」と
   報告されたら、認証ではなく **helper が起動できているか**を先に疑う
7. `~/CreoApps/` を rename しても gfp-app / `gfp-estimate --mcp-stdio` が正常に動く
8. Claude Desktop の `gfp-local` が新しい置き場の積算セッションを見る

## 8. Open Questions

1. **Box 同期下を cwd にすることの実機影響** — File Provider の placeholder、同期ロック、
   `.claude/` の同期遅延。L2 着手時に実測する（§4.1 の引き受けたリスク）
2. **案件フォルダを複製したときの uuid 衝突** — ユーザーが「前の案件をコピーして新規案件」を
   すると `project.json` の uuid が重複し、Library レコードを共有してしまう。開くときに
   「既知の uuid だが case_dir が違う」を検出して新 uuid を振るか、警告するか
3. **複数人が同じ案件フォルダを Box 共有して同時に開いた場合** — `sources.json` / `project.json`
   の書き込み競合。CDE の Shared 状態（`PROJECT-SOURCES.md` §2.5）と同じ問題であり、
   本 SPEC では扱わない。~~**`estimate/sessions.json`（LOCAL-FIRST L-2 で案件側へ）は競合の性質が
   重い**: gfp-estimate はメモリ上の全セッションを `UpdateItem` のたびに書き戻すので、2 プロセスが
   同じファイルを開くと「どちらかの版が勝つ」ではなく**相手が作ったセッションがレコードごと消える**
   （2026-09-03 レビュー）。tmp 名も固定（`sessions.tmp`）。~~ → **決着（LOCAL-FIRST L-3、
   2026-09-03）**: store はメモリに持たず **flock → 読み直し → temp（uuid 名）+ rename** で書く。
   lock ファイルは app support の `locks/`（案件フォルダに GFP の都合のファイルを増やさない。起動元で
   変わる `$TMPDIR` にも頼らない）。同一セッションの同時編集は後勝ち。壊れた JSON は
   `sessions.json.corrupt-<時刻>` へ退避して空で起動する（JSON として正しいが形が違うものは退避せず、
   読みは空・書きは拒否）。
   残るのは 2 台の Mac が Box 経由で同じファイルを書く同期競合（本 SPEC の対象外）
4. **`GFP/` 以外の名前でユーザーが運用したい場合** — 現時点では固定。要望が出たら設定にする
5. **Windows の headersHelper**（将来対応時、dev 指摘 2026-08-31）— §1.6 の空白事故は
   Windows でより深い。罠が 2 つある:
   (a) **`.sh` がそのままでは動かない** — helper は POSIX shell script なので、Windows では
   `.cmd` / `.ps1` を生成するか、helper 方式自体をやめる必要がある。
   (b) **空白と `\` のエスケープ規則が違う** — `C:\Users\John Smith\…` のようにユーザー名に
   空白が入りうるうえ、単一引用符は cmd.exe では引用として働かない。§1.6 の
   `quote_for_shell` は POSIX 前提であり、そのままでは移植できない
6. **Windows の MAX_PATH 260**（将来対応時）— これは Library 側ではなく**案件フォルダ側**に効く。
   `C:\Users\yamada\Box\2026年度\架空製作所第1工場増築工事\03_構造図\…` のような
   実在しうるパスに `GFP\` が加わるだけで境界を越える。長いパス対応は manifest + レジストリの
   opt-in が要る
7. ~~**`acceptEdits` で `can_use_tool` を効かせられるか**~~ → **決着（§1.5、2026-08-31 実測）**。
   効く。`acceptEdits` でも cwd 外の操作は必ず関所に来るので、モードセレクタから外す必要は無い。
   代わりに **`--add-dir` を渡さない**ことが条件になった
8. **terminal から `<案件>/GFP/` に入る運用**（dev 提起 2026-09-02）— **live / local の共存問題は
   [`LOCAL-FIRST.md`](./LOCAL-FIRST.md) で決着（gfp-app は local だけ注入する）**。terminal 運用の
   注入再現（`gfp` CLI 等）は未決のまま。以下は決着前の記述: gfp-app を通さず
   `cd <案件>/GFP && claude` で作業する場合、cwd 直下の `CLAUDE.md` は効くが、
   **積算 MCP の注入 / 共通ルール（§4.3）/ パスポリシー（§4.5）はいずれも gfp-app が
   spawn 時に行うため効かない**。

   素直な解（`<案件>/GFP/.mcp.json` に鍵不要の `gfp-local` stdio を置く）は**新しい問題を作る**。
   その `GFP/` は gfp-app の cwd でもあるので、アプリが spawn した engine にも `gfp-local` が
   載り、`gfp-estimate-<id>`（live）と `gfp-local`（手元）の **2 つの積算 MCP が別々のデータ
   ストアを持って共存**する。AI 積算士がどちらを使うかは不定で「さっき作ったセッションが
   見えない」が起きる。

   これは L1 で `~/CreoApps/GFP/` が 3 役を兼務していた問題（§1.1）と同じ構造 — 1 つの場所に
   複数の主体が別々の意図で物を置くと壊れる。選択肢は (a) terminal 利用を非目標にする
   (b) `gfp` CLI を用意して注入も含めて再現する (c) live / local のどちらかに一本化する。**未決**。

   ついでに path が長い（実測 89 文字）。`cd` を補助する仕組み（alias / `gfp cd`）は別途要る。
9. **transcript ディレクトリの衝突**（2026-09-02 実機で発見）— claude engine の transcript は
   `~/.claude/projects/<escaped-cwd>/` に落ちるが（§1.4）、Claude Code は escape 時に
   **非 ASCII を `-` に潰す**。実測: `…/マイドライブ/案件/架空製作所第1工場/GFP` →
   `-Users-dev-Projects-fictional-factory-4---GFP`。
   したがって `架空製作所第1工場` と `青山製作所第1工場` のように ASCII 骨格が同じ案件名は**同じ
   ディレクトリを共有**し、`--resume` が別案件の会話を掴みうる。日本語の案件名が普通である
   以上、実運用で起こる。GFP 側で `session_id` を `echoes.json` に持っている（resume は
   id 指定）ので即座に誤爆はしないが、Claude Code 側の一覧・検索・自動 resume が混線する。
   対策候補: (a) `GFP/` の下にもう 1 段 uuid ディレクトリを cwd にする（可視性は保てる）
   (b) Claude Code 側の挙動に依存しない replay を持つ（codex は既に replay.jsonl）。**未決**
10. ~~**Bash 経由の抜け道**~~ → **決着（§1.7、2026-09-02）: sandbox を第 2 層として注入**。
    L2c 直後に実機で顕在化し、同日に実測で対策を確定した。当時の候補:
    (a) **sandbox**（本命）— 書き込みを cwd（`<案件>/GFP/`）に、読み取りを案件フォルダ +
    references に限定。承認レイヤと独立で、ユーザーの allowlist でも破れない。`--settings`
    で注入できれば gfp-app が握れる
    (b) Bash を常にカードへ — ユーザーの `Bash(sd:*)` allow に負けるので単独では効かない
    (c) `--disallowedTools Bash` — 積算士から python3 等を奪う。最終手段
    元の記述: §4.5 のポリシーは tool の `file_path` を見て判断するが、
   `Bash(cat ../01_意匠図/…)` や `Bash(sed -i …)` はコマンド文字列なのでパス判定が効かない。
   Bash は関所に来るので人に聞くことはできるが、**自動判定はできない**。L2 でどう扱うか
   （Bash は常に人に聞く / 書き込み系コマンドを弾く）は未決

## 9. 非目標

- 自動 migration script（§5）
- `~/CreoApps/` 自体の削除（GFP は畳むが、傘は他アプリの判断）
- 案件フォルダ内の構成に対する規約（`PROJECT-SOURCES.md` §2.0 のまま — GFP は `GFP/` の外を作らない）
- 複数 root の UI（構造は配列で持つが、選ばせるのは 1 つ）
- Windows / Linux 対応の**実装**（macOS のみ。ただし置き場の決定は §3.2 に記録済 —
  `data_local_dir()` であり `data_dir()` ではない）

## Status log

- 2026-11-06: §4.3を現行コードと同期。両方の Agent への共通指示注入、既存ファイルの保持、再読込のタイミング、Atlas IDの別経路を明記。設定画面でのルール編集を未実装と訂正した。
