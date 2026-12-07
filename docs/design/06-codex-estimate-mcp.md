# 06. Codexへの案件別積算MCP接続

> Status: Active
> Related: 設計記録、[Agent の設定](05-ai-settings.md)

## 問題と振る舞い

実機でCodexは図面を読めたが、GFP専用MCPが無いため拾い表ファイルの作成へ迂回した。
Claude/Codex共通の案件別MCP解決を使い、案件の`GFP/estimate/sessions.json`と
`GFP_CASE_DIR`を同じ意味で渡す。未マウントの案件へ代替保存先を作らない。

Codexの新規・再開の各起動で、`-c mcp_servers.gfp-estimate=...`を渡す。
設定値はTOMLとして生成し、シェルを介さずargvで渡す。個人config.tomlと他のMCP定義は変更しない。
GFPのserver定義はアプリが所有し、required=trueで接続できないままの開始を防ぐ。
PDF処理の共通期限120秒を踏まえ、tool_timeout_secは180秒とする。

共通積算ルールはClaudeと同じ`rules/estimate.md`を読み、Codex起動の
`developer_instructions`として渡す。このプロセスではGFPの開発者指示が優先されるが、
個人の設定ファイル自体やAGENTS.mdは書き換えない。既存threadの続きにも適用する。

## 結果と表示

MCPのserver/tool名から既存の`mcp__server__tool`を生成し、積算変更ツールの完了後に
共通の案件表示更新へ繋ぐ。結果本文はMCP contentから読み、status/error/isErrorを
失敗表示へ反映する。個人MCPを含む呼出しもserver/toolの区別を保つ。
接続状態は実際のMCP応答から通知し、turn終了で接続終了へ戻す（execは常駐しない）。
この状態通知は会話ログへ保存せず、過去の接続を現在の接続として表示しない。

## 範囲

今回のGFP接続はローカルstdio。凍結中のlive HTTP接続をCodexへ黙って流用しない。
既存exec hostの起動・resumeは保持。app-server、双方向承認、モデル選択は後続とする。
従来のCodex execは承認・原本保護がClaudeと同等ではなく、本変更で完全対応とは扱わない。

## 参考

- [公式MCP設定](https://learn.chatgpt.com/docs/extend/mcp?surface=cli)
- [起動ごとの設定](https://learn.chatgpt.com/docs/config-file/config-advanced)
- [設定項目](https://learn.chatgpt.com/docs/config-file/config-reference)
- VP `conversation/codex_rpc_translate.rs`のツール結果・失敗判定。execのsnake_case形式に合わせる。

## やってはいけない

- 個人のconfig.tomlや案件の履歴を接続のために編集しない。
- 未マウント時に案件フォルダを自動再作成してから接続可否を判定しない。
- MCPの失敗をexit_codeだけで判断しない。
- 必須MCPが無いのに接続済み・積算完了と扱わない。

## Status log

- 2026-09-17: [design07](07-codex-interactions.md) で常駐 app-server へ移行。案件別 `-c` 注入を維持し、MCP切断表示はturn終了ではなくhost終了へ変更。

- 2026-09-15: 実機でGFP MCP未接続を確認。ユーザーGOで着手。
- 2026-09-15: 実Codexの新規/同一thread再開でListSessions成功（一時案件、33.73秒）。設定readerで個人MCPの保持を確認。必須MCP起動失敗時はLLM呼出し前にthread/startを拒否することを、認証不要のローカルprovider設定で確認。

- 2026-09-17: PR #108 に Agent の設定・案件別MCP・承認対応を統合。Moody Blues quick レビュー PASS、`mise run check` 再実行成功（native 267 passed / 4 ignored、UI 108 passed、Clippy・型検査・bundle）。
