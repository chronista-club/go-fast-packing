# 20. 積算 MCP のファイル境界

> **Status**: Implemented (Mac。Windows の OS 制限は未検証)
> **Related**: 設計記録、[ARCHITECTURE](../ARCHITECTURE.md)、[Codex の権限](08-codex-permissions.md)
> **対象**: `crates/estimate/gfp-estimate/src/{file_boundary,main,delivery}.rs`、`estimate_session/`、`apps/desktop/native/src/echoes/{mcp_local,policy,host}.rs`

## 読むものと書くもの

Claude / Codex のコマンド用 sandbox と、積算 MCP 子プロセスの権限は別に扱う。
2026-10-28 のユーザー裁定により、`CreateSession(pdf_paths)` / `AddDocument(pdf_path)` で
明示する案件外 PDF の取込は維持する。Downloads 等の PDF は原本ストアへコピーする。
この入口は「任意のローカル PDF を指定して読める」契約であり、案件内限定の読取権限とは説明しない。

共有できる `sessions.kdl` / `sources.kdl` の値から解決する原本は、案件内と既存の原本ストアに限る。
SHA-256 をパスとして扱わず、64 桁の hex として検証する。ケース相対パスの既存検証を残し、
ディレクトリ fd から NOFOLLOW で開く。コピーの原本も同じ SHA-256 照合を通す。
資料台帳・セッション・納品台帳の親や末尾がリンクに置換されても、別の保存先を辿らない。

| 書込先 | 用途 |
|---|---|
| `<案件>/GFP/` | セッション、納品 CSV、納品台帳 |
| `<app support>/estimate/docs/` | 明示して取り込んだ案件外 PDF、base64 入力の原本コピー |
| `<app support>/locks/` | マシン内のセッション排他ロック |
| `<app support>/estimate/mcp-tmp/` | PDF worker、Poppler、一時読取、フォントキャッシュ |

納品先の `out_dir` は案件接続時には引き続き拒否する。既存 CSV は上書きしない。
アプリは納品台帳の環境変数も固定し、親から継承した別案件のパスを採用しない。
案件フォルダが無い場合は作り直さずに起動を拒否する。

## Mac の OS 制限

アプリが案件別の積算 MCP を注入するとき、`sandbox-exec` 経由で起動する。
上記の書込先と `/dev/null` 以外の書込、外部ネットワークを OS が拒否する。
`estimate/` 自体の初回作成だけは許可する。Agent 側で全アクセスを選んでもこの制限は残る。
パスの事前検査だけでは、検査後に共有ディレクトリが置換される競合を覆えないため、
fd 相対のファイル操作と OS の制限を併用する。sandbox を起動できない場合は接続失敗となり、
制限なしのコマンドへ切り替えない。

これはファイルを開く時点の境界であり、許可中に開いた fd を外部の rename で失効させる保証ではない。
実測では、開いた GFP ディレクトリが外へ移動された後の新規 `openat` は拒否されたが、
移動前に書込用に開いた同じ inode への `write` は継続できた。既存 fd は別の外部ファイルへ
付け替わらない。許可済みファイルを他プロセスが移動しても、その fd の権限は残る。

案件未接続の旧 Desktop 設定、手動の `gfp-estimate --mcp-stdio`、HTTP、図面 MCP は
このアプリ側の OS 制限の対象外。Windows の OS 制限は後段で検証し、Mac と同等とは扱わない。

## 読取中の寿命

原本を安全に開いた fd と実測した stat に対して SHA-256 を検証する。
同じ stat のハッシュ省略は維持する。PDF 処理には検証済み fd から作る私有の一時コピーを渡し、
元パスの検査後の置換を追わない。コピー前後で同じ版か検証し、PDF job が一時コピーを所有する。
資料のコピーと PDF 処理を同じ実行枠に置き、取消・エラー時も作業終了まで所有する。
ハッシュ照合と私有コピーには 256 MiB の上限を設ける。照合前に fd のサイズを確認し、
読取中に増えた場合も上限 + 1 byte で打ち切る。大きすぎる案件内候補があっても、
上限内でハッシュが一致する既存コピーがあれば利用できる。

## Claude Code チャットの図面原本保護（2 層境界）

積算 MCP 自身のファイル境界に加え、`gfp-app` が起動する Claude Code 本体に対しても図面原本を書き換えさせない 2 層保護を掛ける:

1. **第 1 層（`can_use_tool` パスポリシー、`echoes/policy.rs`）**: `cwd` を `<案件>/GFP/` に固定し、**`--add-dir` は渡さない**（渡すと案件全体が `cwd` 扱いになり原本の `Edit` が承認を通らなくなる）。APFS / Google Drive の NFD と Agent 入力の NFC を正規化して比較し、`<案件>/GFP/` 外の案件資料・`references` 配下は **Read を自動 allow、Write/Edit を自動 deny**（外向き symlink 越しの書込は `crosses_symlink` で承認カードへ落とす）。
2. **第 2 層（OS Seatbelt sandbox、`echoes/host.rs::sandbox_settings_json`）**: ユーザーの個人設定（`~/.claude/settings.json` の `Bash(...)` 事前許可等）が第 1 層を迂回しても原本が書き換わらないよう、macOS では `--settings '{"sandbox":{"enabled":true,"allowUnsandboxedCommands":false,"failIfUnavailable":true}}'` を注入し、Bash の書込先を OS レベルで `cwd`（`<案件>/GFP/`）と一時領域に限定する（Windows は非対応・Linux は `bubblewrap` 依存のため macOS 限定注入）。

## 検証

実 stdio MCP に、正常な案件内 PDF、明示の案件外 PDF、細工された SHA、外向きリンクを渡す。
共有 JSON の読取、CSV と台帳の書込について、成功応答だけでなく案件外の bytes と生成物も比較する。
アプリが生成した起動設定による OS の書込拒否と、通常の MCP 呼出しの成功を別々に確かめる。
本物の案件資料は使わず、外部通信を禁止した使い捨て領域で行う。

## Status log

- 2026-10-28: B7 に着手。現行の署名済み配布バイナリで、SHA によるパス脱出、原本コピーの
  symlink、GFP への symlink を経由した CSV 作成、納品台帳への symlink 追記、資料台帳の
  symlink 読取を再現。既存 source_path の `..` と明示 out_dir の拒否は正常。
- 2026-10-28: 修正後の実 stdio MCP で、元の境界ケースと Poppler 起動直前の原本パス置換の
  11 ケースを通過。アプリが生成した OS profile でも、正常な PDF / CSV 処理と外向き参照の
  拒否を 10 ケースで確認。固定操作による OS 検証で、新規 `openat` の拒否と既存 fd の
  権限残存を分けて観測した。`mise run check` は native 328 件、Web 160 件、clippy、型検査を通過。
  サーバーは通信不要の 189 件を通過。QUIC の 1 件は検証用の通信禁止環境では実行対象から外した。
- 2026-10-28: レビューで見つかった、案件未接続の相対ファイル名による納品台帳記録の互換性も修正。実 MCP と回帰テストで失敗を確認してから修正した。
