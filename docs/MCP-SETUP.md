# GFP ローカル MCP 接続ガイド

Go Fast Packing (GFP) の各専門エンジンは、すべて**完全ローカルの stdio MCP サーバ**として動作します。外部クラウド API キー・アカウント登録・ログインは不要で、案件データは手元の案件フォルダ（`<案件>/GFP/`）内に KDL / JSONL として保存されます。

> 実務利用の前に必ず [`DISCLAIMER.md`](../DISCLAIMER.md) をお読みください。

## 1. 既定: デスクトップアプリ（`gfp-app`）による自動注入

デスクトップアプリ `gfp-app` 内のチャットパネルから Claude Code / Codex / Gemini CLI を使う場合、手動設定は不要です。`gfp-app` が起動中の案件フォルダに合わせて以下の stdio MCP を自動注入します。

| MCP 名 | バイナリ | 役割 |
|---|---|---|
| `gfp-estimate` | `gfp-estimate --mcp-stdio` | 図面集 PDF の読取・積算セッション管理・決定論クロスチェック・CSV 出力 |
| `gfp-plan` | `gfp-plan` (`cad-plan`) | 建築 CAD 正本 `<案件>/GFP/plan.gfp` の編集・平面/アクソメ/展開図 SVG・清書 PDF・DXF/GLB 出力・展開図からの数量算出 |
| `gfp-law` | `gfp-law` | 日本建築関連法令コーパスの階層ツリー探索・条文参照 |

バイナリの探索順（環境変数 `GFP_*_BIN` → `gfp-app` の隣 → アプリサポート `bin/` → `PATH`）と保存構造の詳細は [`ARCHITECTURE.md`](./ARCHITECTURE.md) および [`guide/desktop-release.md`](./guide/desktop-release.md) を参照してください。

---

## 2. 単体 CLI（Claude Code / Claude Desktop / Codex CLI）から直接使う場合

デスクトップアプリを介さず、ターミナルの Claude Code や Claude Desktop 等から直接ローカル MCP として呼び出すこともできます。

### ビルド

```bash
cargo build --release -p gfp-estimate
cargo build --release -p cad-plan --bin gfp-plan
cargo build --release -p gfp-law --bin gfp-law
```

### Claude Code / `.mcp.json` の設定例

案件ディレクトリ直下の `.mcp.json`（またはユーザー設定）に以下を記述します:

```json
{
  "mcpServers": {
    "gfp-estimate": {
      "command": "/path/to/go-fast-packing/target/release/gfp-estimate",
      "args": ["--mcp-stdio"],
      "env": {
        "GFP_CASE_DIR": "/path/to/your-case",
        "GFP_ESTIMATE_STORE_PATH": "/path/to/your-case/GFP/estimate/sessions.kdl",
        "GFP_ESTIMATE_DOCS_PATH": "/path/to/your-case/GFP/estimate/docs",
        "GFP_DELIVERY_STORE_PATH": "/path/to/your-case/GFP/estimate/deliveries.jsonl"
      }
    },
    "gfp-plan": {
      "command": "/path/to/go-fast-packing/target/release/gfp-plan",
      "args": ["--mcp-stdio"],
      "env": {
        "GFP_CASE_DIR": "/path/to/your-case"
      }
    },
    "gfp-law": {
      "command": "/path/to/go-fast-packing/target/release/gfp-law",
      "args": ["--mcp-stdio"]
    }
  }
}
```

### 主な環境変数

| 変数 | 用途 |
|---|---|
| `GFP_CASE_DIR` | 案件フォルダのルート。指定すると案件内の PDF を複製せず台帳 `GFP/sources.kdl`（相対パス + SHA-256）を参照する |
| `GFP_ESTIMATE_STORE_PATH` | 積算セッション KDL 正本（`sessions.kdl`）のパス |
| `GFP_ESTIMATE_DOCS_PATH` | 積算資料キャッシュ・抽出テキストの保存先ディレクトリ |
| `GFP_DELIVERY_STORE_PATH` | 納品台帳（追記専用 JSONL）のパス |
| `GFP_POPPLER_DIR` | `pdfinfo` / `pdftotext` / `pdftoppm` を含む Poppler `bin/` ディレクトリの明示指定 |
