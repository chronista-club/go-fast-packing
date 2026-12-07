# 45. 日本法令コーパス（houritsu）と PageIndex 階層ツリー探索 MCP

> **Status**: Draft — Step 1 を実装
> **Related**: spec 45、design 16、design 44、設計記録
> **対象**: `crates/law/{Cargo.toml,src/lib.rs,src/frontmatter.rs,src/tree.rs,src/corpus.rs,src/mcp.rs,src/bin/gfp-law.rs}`、
> `apps/desktop/native/src/echoes/{mcp_local.rs,mcp_auth.rs,codex_launch.rs,agy_host.rs}`、
> `scripts/release/{desktop.py,mac.py,windows.iss}`

## 構成

1. **純関数コア（`crates/law/src/{frontmatter.rs,tree.rs}`）**:
   - `parse_frontmatter(markdown)`: 先頭の `---\n...\n---` から `LawMeta`（`law_id`, `law_num`, `title`, `title_kana`, `abbrev`, `law_type`, `category`, `revision_id`, `amendment`, `source`）と本文開始行番号を取り出す。外部 YAML クレートを増やさず、決定論的な行ベースパーサーで `houritsu` の frontmatter 形式を解析する。
   - `build_tree(markdown)`: 本文の ATX 見出し（`#`〜`######`）を走査し、スタックで見出しレベルの親子関係を解決して `Vec<LawNode>` の階層ツリーを作る。各ノードには `"0000"`, `"0001"`, ... の 4 桁連番 `node_id`、見出し `title`、条見出しから抽出した正規化条番号 `article`（例: `"第一条（目的）"` → `"1"`、`"第七条の二"` → `"7-2"`。附則の下の条は `"附則:1"` のように本則と区別）、1 始まりの `start_line` / `end_line`、および `children` を持たせる。
   - `extract_nodes(markdown, query)`: `node_ids` または `articles`（`"第2条"`, `"第二条"`, `"2"`, `"7-2"`, `"第七条の二"` 等をすべて同じ正規化キーへ写像）で対象ノードを特定し、該当行範囲の Markdown 本文を抜き出す。
   - `diff_article(main_md, upcoming_md, article_or_node)`: `upcoming` 側に同名法令があり `revision_id` が異なる場合、同じ条番号（または見出し）の本文を比較し、変更有無・未施行改正の `revision_id`・`amendment`（施行予定日 `enforced` と改正法令名）・`upcoming` 側の条文を返す。
2. **コーパス層（`crates/law/src/corpus.rs`）**:
   - ルートディレクトリ（環境変数 `GFP_HOURITSU_DIR` または `<GFP_APP_SUPPORT_DIR>/houritsu`、未設定時は `~/.gfp/houritsu`）配下の `main/laws/...` と `upcoming/laws/...`（または単一 checkout の `laws/...` + git branch `origin/upcoming`）を読む。
   - **建築・建設コア法令のビルトイン種データ（Embedded Core Seeds）**: 初回起動時やオフライン環境でまだ `law_sync`（`git clone`）を実行していなくても即座に法規照合が動くよう、建築基準法（`325AC0000000201`）・建築基準法施行令（`325CO0000000338`）・建設業法（`324AC0000000100`）の主要抜粋シードと同期案内をフォールバックとして内蔵し、`law_sync` でフルコーパス（8,994 法令）を `https://github.com/Kohei-Wada/houritsu.git` から shallow fetch（`main` & `upcoming`）できるようにする。
3. **MCP サーバー（`crates/law/src/mcp.rs`, `src/bin/gfp-law.rs`）**:
   - `gfp-plan` と同じ `rmcp` stdio 構成。`--version` と `--mcp-stdio` をサポート。
   - 5 ツール: `law_browse`, `law_structure`, `law_content`, `law_search`, `law_sync`。
4. **Agent 注入とバンドル（`gfp-app`, `scripts/release`）**:
   - `mcp_local.rs`: `LAW_SERVER_NAME = "gfp-law"`, `LAW_BIN_NAME = "gfp-law"`, `ENV_LAW_BIN = "GFP_LAW_BIN"` を定義。
   - `gfp-plan` は案件フォルダが紐付いているときのみ注入するが、`gfp-law` は案件フォルダの有無に依らず解決できれば常時注入する（環境変数 `GFP_HOURITSU_DIR` に `<support_root>/houritsu` を渡す）。
   - `codex_launch.rs` と `agy_host.rs` の許可サーバ一覧に `LAW_SERVER_NAME` を追加（Codex では `gfp-creo` と同様 `required = false` にし、万一法令コーパス同期中でも積算セッション起動を妨げない）。

## やってはいけない

- `houritsu` の git commit SHA を根拠メモや確認事項に保存しない（`houritsu` は force-push で履歴を再構築するため、必ず `revision_id` を使う）。
- 条文をチャンク分割して埋め込みベクトル検索しない。条・項・号の但し書きや除外規定（「ただし、次のイ又はロのいずれかに該当する部分を除く」等）がチャンク境界で切れると法規判断を誤るため、必ず PageIndex ツリーの条ノード単位で全文を読む。
- 附則の「第一条」と本則の「第一条」を混同しない（ツリー走査で `附則` セクション配下の条は本則の条番号検索と分離する）。

## Status log

- 2026-11-29: Step 1。`crates/law`（純関数 PageIndex ツリーエンジン + コーパス同期 + `gfp-law` MCP サーバー）を新設し、Claude / Codex / Gemini 全 Agent へのローカル自動注入と macOS アプリバンドル同梱を配線した。
