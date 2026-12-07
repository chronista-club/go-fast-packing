# AGENTS.md — go-fast-packing agent 規約

> 対象: この repo で作業するすべての coding agent（Claude Code / Antigravity / Codex / Grok 等）。
> 本ファイルは cross-agent な最小規約の SSOT。ビルドコマンド・クレート構成・環境変数等の詳細は `CLAUDE.md` を参照。

## branch / lane 規約

dev trunk は **`nightly`**（GitHub default の `main` は公開 release 専用・直 push 禁止）。
並列に作業する agent は lane（= git worktree）単位で隔離する。**並列 lane で作業する agent は lead checkout（この repo 本体）の branch を切り替えない**こと — branch の checkout は自分の worktree 内でのみ行う（lead checkout の branch 操作は lead session だけが行う）。

### ブランチ命名（branch-step）— prefix が段、slug は不変

ブランチ名は **「今どの段にいるか」だけ**を語る（chronista-style plugin の `branch-step` スキル。設計は plugin-chronista-style の `docs/design/02-branch-step-naming.md`）。

| 段 | 名前 | 意味 |
|---|---|---|
| 探っている | `spike/<slug>` | **ローカル専用**（pre-push hook が push を拒否）。捨ててよい |
| 作っている | `wip/<slug>` | 作業ブランチの既定。`origin/nightly` 起点 |
| 見せている | `review/<slug>` | PR が開いている（base = `nightly`） |
| 生かしておく実験 | `exp/<slug>` | 掃除・停滞検知の対象外 |
| main 起点の緊急修正 | `hotfix/<slug>` | `main` へ PR、tag、`nightly` へ back-merge |

- **slug** = 起票 memory の Branch slug と同じ `[a-z0-9-]+`。type（feat / fix）は commit message の仕事でブランチ名には載せない。
- `git next` / `git keep` / `git drop` / `git board` の呼び方と、新しい clone での導入（`branch-step install`）は、chronista-style plugin の `branch-step` skill（「呼び方」「導入」の節）に従う。**ここには写さない**（plugin の更新で写しが古くなるのを防ぐため）。
- PR を手で開く場合は base を明示する: `gh pr create --base nightly`（body 冒頭に memory ID `mem_xxx`）。merge は `gh pr merge --squash --delete-branch`。

この repo に固有の `wip → review` の門の設定:

```bash
# 門 = GFP のデスクトップ手元検証（WebView bundle 生成 → gfp-app Rust test/clippy → UI tsc/test）。
# env -u は、git が子プロセスに渡す GIT_DIR 等を剥がす防御。
git config branch-step.test 'env -u GIT_DIR -u GIT_WORK_TREE -u GIT_INDEX_FILE -u GIT_PREFIX -u GIT_CONFIG_PARAMETERS mise run check'
```

### lane 分担と worktree（`lead` / `estimate` / `cad`）

この repo では VP lane として継続利用する作業台を分けている：

| lane | worktree | 主な担当範囲 |
|---|---|---|
| `lead` | repo 本体（`~/repos/go-fast-packing`） | 通常 `nightly` に立つ。要件整理・共有契約・共通 Shell / デスクトップ画面の統合・レビュー・PR merge・常用アプリ確認（`mise run bundle-mac` / `install-mac`）・配布 |
| `estimate` | `.vp/lanes/estimate` | `crates/estimate/*`、`apps/desktop/ui/src/apps/estimate/*`、native `estimate*.rs` |
| `cad` | `.vp/lanes/cad` | `crates/cad/*`（`cad-plan` / `cad-render` 等）、`docs/spec/16-cad-plan.md`、`docs/design/16-cad-plan.md` |

- `estimate` / `cad` lane のブランチは担当名に固定せず、作業単位ごとに `origin/nightly` から `wip/<slug>` を切って `review/<slug>` で PR を出し、merge は `lead` が行う。
- 新しい worktree を作ったときは、共有チャット基盤の submodule を初期化する：
  ```bash
  git -C .vp/lanes/<slug> submodule update --init --recursive   # vendor/agent-chat を埋める
  ```
- 重い build（`cargo`）は同じ Mac の他 lane と枠を分け合う — `cargo` を直接打つ場合も macOS では `taskpolicy -c utility`（不在時は `nice -n 10`）を付ける。

### sub lane の権限 — task の段

sub lane が「どこまで自分で判断してよいか」は lane ではなく **task ごと**に決まる。lead が handoff の spec の頭に `段: A | B | C | 調査` を書く（書き忘れは **B 扱い**）。決め方の軸は **壊れたときに戻せるか、誰を巻き込むか**。

| 段 | 対象の目安 | Ready 前の自己レビュー | PR | merge |
|---|---|---|---|---|
| **A: 直し** | 1 か所の bug 修正、doc、設定値。revert 1 発で戻る | なし（gate で足りる） | 出す | lead（CI 緑で） |
| **B: 機能** | 複数ファイル、新しい挙動、UI 変更 | **moody-blues を 1 回**。指摘と対応を PR 本文に書く | 出す（または Draft） | lead（lead 側のレビューも残す） |
| **C: 危ないもの** | 保存形式・履歴契約・排他制御・共有 protocol（`agent-chat`）・2 repo にまたがるもの | **santa**（moody-blues × sticky-fingers） | **draft** で出し、lead レビュー後に ready へ | lead レビュー後、**利用者が可否** |
| **調査** | 読むだけ・実測だけ・設計案。何も変えない | — | **出さない**（`spike/` or `exp/`、報告は wire + creo annotation） | — |

全段共通:
- TDD（RED → GREEN）、対象 crate の test / clippy `-D warnings` / `cargo fmt --check`、デスクトップに触れる場合は `mise run check`、語彙検査（`apps/desktop/ui/src/shell/vocabulary.test.ts`）。Ready 報告は証拠付き。
- 禁止: `~/Applications/GFP.app` の差し替え（`install-mac`）、PR の merge、他 lane の worktree を触ること、実案件データの書き換え。

## コーディング・語彙規約

- 日本語コメント・日本語コミットメッセージ・日本語ドキュメントを基本とする。
- **単位**: 高さ・平面座標を含む全寸法はミリメートル（`mm`）。面積は平方メートル（`m²`）。
- **Simplicity**: 派生の計算部分は純関数（副作用なし・決定論）に保ち、保存・MCP・外部アプリ接続の I/O と分ける（`docs/ARCHITECTURE.md`）。
- **ツールチェーン**: Web / デスクトップ UI は **bun** を使用する（**npm 禁止** — `bun.lock` が SSOT）。

### 語彙（2026-11-15 裁定）

| 指すもの | 書き方 | 書かない |
|---|---|---|
| 利用者の Claude / Codex CLI。チャットで動き、MCP の tool を使う相手 | **Agent** | 相棒、エージェント、AI |
| チャットの入れ物。画面の端のパネル（既定は右）。コード上は `Companion` | チャット、チャットパネル | Agent |

- 和文と `Agent` の間は半角で空ける（「Agent が直す」）。
- `Agent` は相手だけを指す。開閉や左右の話は「チャット」「チャットパネル」で書く（「チャットの開閉」「チャットパネルを左へ」）。
- 頼むボタンの名前に相手の名を入れない。ボタン名に「頼む」と書くなら「チャットで頼む」とする（「この修正をチャットで頼む」）。
- 見張りテストは `apps/desktop/ui/src/shell/vocabulary.test.ts`（`apps/desktop/ui/src`、`apps/desktop/ui/scripts`、`apps/desktop/native/src`、`crates/` を検査）。例外と細則は `CLAUDE.md`「語彙」節を参照。
