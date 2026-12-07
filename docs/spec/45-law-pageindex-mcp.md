# 45. 日本法令コーパス（houritsu）と PageIndex 階層ツリー探索 MCP

> **Status**: Draft — Step 1（`crates/law` 純関数エンジン・コーパス同期・`gfp-law` MCP・全 Agent 自動注入）を実装
> **Related**: spec 16（図面文書と MCP）、spec 24（積算v2）、design 45、設計記録

日本の法令データ（`Kohei-Wada/houritsu`、e-Gov 法令 API v2 由来の YAML frontmatter + Markdown）をローカルで保持し、ベクトル DB やチャンク分割を使わない **PageIndex 型の階層ツリー探索（Vectorless, Reasoning-based Retrieval）** を Rust ネイティブ（`crates/law` / `gfp-law` MCP）で提供する。
CAD（図面文書 `plan.gfp` の法規チェック）および積算（確認事項・前提条件・法定項目の根拠付け）において、Agent がハルシネーションや旧条文混入を起こさず、`revision_id`（法令ID・施行日・改正法令ID）と未施行改正（`upcoming`）の差分を決定論的に引けるようにする。

## 要件

### REQ-LAW-001: 法令の参照単位は `revision_id`
`houritsu` の git commit SHA は再ビルドで変わるため、法令・条文の引用および保存キーには YAML frontmatter の `revision_id`（`<法令ID>_<施行日>_<改正法令ID>`、例: `325AC0000000201_20261124_508AC0000000023`）と `source`（e-Gov URL）を必ず添える。commit SHA を永続参照に使わない。

### REQ-LAW-002: Rust ネイティブの PageIndex 階層ツリー索引（純関数）
法令 Markdown の見出し階層（`## 第一章 ...`、`### 第一節 ...`、`#### 第一条（見出し）`、`## 附　則...`）から、LLM や外部 Vector DB を介さず純関数で決定論的に階層ツリー（`node_id` 4 桁連番、`title`、正規化した条番号 `article`、`start_line`、`end_line`、`children`）を構築する。
Agent はまず `law_structure` で目次ツリーを眺め、必要な `node_id` または条番号（`article`）だけを `law_content` で読むことで、長大な政令・省令でも最小トークンで正確な条文に到達できる。

### REQ-LAW-003: 現行施行版（`main`）と未施行改正版（`upcoming`）の条単位比較
コーパスは現行施行版（`main`）と公布済み・未施行改正版（`upcoming`）の 2 系統を扱う。
`law_content` で条文を取得する際、`upcoming` 側に異なる `revision_id`（未施行の改正）が存在する場合は、その条文が未施行改正で変わるかどうか、および改正法令番号・施行予定日（`enforced`）・変更後の条文（または差分）を返す。

### REQ-LAW-004: `gfp-law` MCP の 5 ツール契約
`gfp-law --mcp-stdio` は以下の 5 ツールを stdio MCP として提供する：
1. `law_browse`: 分野（`category`、例: `"建築・住宅"`）や題名・略称（`"建基法"`、`"施行令"`、`"建設業法"` 等）で法令カタログを検索し、`law_id`・`title`・`abbrev`・`revision_id`・未施行改正の有無を返す。
2. `law_structure`: 指定した `law_id` の PageIndex 階層ツリー（章・節・条の見出し、`node_id`、行範囲）を返す（`max_depth` や親 `node_id` で絞り込み可）。
3. `law_content`: 指定した `law_id` と `node_ids` または `articles`（例: `["第2条", "第20条"]`）の条文本文、`revision_id`、e-Gov URL、および `upcoming` の未施行改正情報を返す。
4. `law_search`: 条番号が不明なときにキーワードで条文本文を高速検索し、該当する条の `node_id`・見出し・抜粋スニペットを返す。
5. `law_sync`: ローカルの法令コーパス（既定 `<app_support>/houritsu` または `GFP_HOURITSU_DIR`）の状態確認、および `Kohei-Wada/houritsu` からの shallow clone / fetch 更新を行う。

### REQ-LAW-005: 全 Agent（Claude / Codex / Gemini）へのローカル自動注入
`gfp-app` は `gfp-estimate`・`gfp-plan` と同じ探索順で隣の `gfp-law` を解決し、ローカルモードのすべての Agent（Claude / Codex / Gemini `agy`）にセッション単位で自動注入する。案件フォルダが未紐付けのプロジェクトでも法令参照は利用できる。

## 検証

- Rust 単体テスト（`crates/law`）:
  - YAML frontmatter の解析（`law_id`, `title`, `abbrev`, `category`, `revision_id`, `amendment`, `source`）。
  - Markdown 見出しからの PageIndex 階層ツリー構築（章・節・条・枝番号「第七条の二」・附則の階層化、`node_id` 採番、行範囲、`max_depth` と親 `node_id` ドリルダウン）。
  - `node_id` および条番号（`"第2条"`, `"2"`, `"第七条の二"`, `"7-2"`）での条文抽出。
  - `main`（現行施行版）と `upcoming`（未施行改正版）の条単位差分検出。
  - カタログ検索（`law_browse`）・全文キーワード検索（`law_search`）・MCP ツール呼び出し（`LawMcp`）の往復。
- Rust 単体テスト（`gfp-app`）:
  - `mcp_local` / `codex_launch` / `agy_host` での `gfp-law` 注入。
- Python 単体テスト（`scripts/release/tests`）:
  - `GFP.app` バンドルへの `gfp-law` 同梱。
