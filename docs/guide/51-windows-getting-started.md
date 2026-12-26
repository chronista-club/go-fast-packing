# Windows はじめてガイド（環境構築・起動・開発参加）

Windows で **Go Fast Packing (GFP)**（GPUI ネイティブ版）を手元で動かしたい方、開発に参加してみたい方のためのガイドです。Windows での開発経験がなくても、**手元の Agent（Claude Code / Codex / Gemini CLI）に下のプロンプトをそのまま貼り付けるだけ**でセットアップから起動まで進められます。

> [!TIP]
> **ただアプリを使いたいだけの場合**
> 配布インストーラー（`GFP-<version>-x86_64-pc-windows-msvc.exe`）を使えば、Rust などの開発ツールや Poppler の個別導入なしでインストールできます（[desktop-release.md](desktop-release.md)）。このガイドは「ソースコードから動かしたい・開発に参加したい」方向けです。

---

## 1. 一番かんたんな始め方（Agent にプロンプトを投げるだけ）

Windows の **PowerShell**（スタートメニューで「PowerShell」と検索して開く黒い／青い画面）で、普段お使いの Agent（`claude` / `codex` / `agy`）を起動し、次のプロンプトをそのままコピー＆ペーストして送ってください。

### セットアップ〜アプリ起動用プロンプト

```text
https://github.com/chronista-club/go-fast-packing.git をクローンして（すでにリポジトリ内にいる場合はそのまま）、Windows で GPUI 版の GFP がビルド・起動できる状態に整えてください。

手順:
1. `git submodule update --init --recursive` で `vendor/agent-chat` を初期化する
2. Bun が未導入なら導入方法を案内（または導入）したうえで、`bun scripts/dev.ts doctor` を実行して環境診断する
3. 不足している必須ツール（Rust stable 1.100.1 以上、Visual Studio C++ Build Tools / CMake、protoc 等）があれば `winget` や `rustup` で順番に整える
4. `bun scripts/dev.ts app --build-only` で本体 (`gfp-gpui`) と同梱 MCP 3 本 (`gfp-estimate` / `gfp-plan` / `gfp-law`) がすべてエラーなくビルドできることを確認する
5. ビルドが通ったら結果を教えてから `bun scripts/dev.ts app` でアプリを起動する
```

---

## 2. 手動でセットアップする場合（PowerShell コピペ手順）

Windows のセキュリティ設定（`ExecutionPolicy`）を変更する必要はありません。GFP の開発スクリプトはすべて **`bun scripts/*.ts`**（Bun + TypeScript）で統一されているため、標準の PowerShell でそのまま動きます。

### Step 1: 前提ツールの導入（初回のみ）

PowerShell を開いて、まだ入っていないものだけ実行します。

```powershell
# 1. Git と Rust (rustup) と protoc と CMake
winget install Git.Git Rustlang.Rustup Google.Protobuf Kitware.CMake

# 2. C++ ビルドツール（未導入の場合のみ。Rust が Windows 実行ファイルを作るために使います）
winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"

# 3. Bun（開発ランナー・検証スクリプト実行用）
powershell -c "irm bun.sh/install.ps1 | iex"
```

導入したら **一度 PowerShell を閉じて開き直し**（`PATH` を反映させるため）、Rust を最新の `stable` に合わせます。

```powershell
rustup toolchain install stable --component rustfmt --component clippy
rustup default stable
```

> **PDF 図面の読取・下図トレースも開発ビルドで試したい場合（任意）**:
> [Scoop](https://scoop.sh/) をお使いなら `scoop install main/poppler` で `pdftotext` / `pdfinfo` / `pdftoppm` が入ります（配布インストーラー版には最初から同梱されます）。

### Step 2: クローンと環境診断 (`doctor`)

```powershell
git clone https://github.com/chronista-club/go-fast-packing.git
cd go-fast-packing
git submodule update --init --recursive

# 足りないものが無いか一発で診断（Visual Studio 同梱の CMake 等も自動検出します）
bun scripts/dev.ts doctor
```

`結果: GPUI 版のビルド・起動に必要な前提がすべて揃っています！` と出れば準備完了です。

### Step 3: ビルドと起動 (`app`)

```powershell
# GPUI 本体 + 同梱ローカル MCP 3 本 (gfp-estimate / gfp-plan / gfp-law) をビルドして起動
bun scripts/dev.ts app
```

> `mise` を導入済みの環境では、`mise run doctor` / `mise run app` / `mise run check` / `mise run health` でもまったく同じ処理が走ります。

---

## 3. 開発に参加するとき（機能追加・バグ修正・PR 作成）

GFP の開発ブランチ（trunk）は **`nightly`** です（`main` は公開リリース専用）。
変更を加えたら、PR を出す前に下の 2 コマンドが通ることを確かめます。

```powershell
# 1. 文書リンク・mise タスク参照・ワークスペース構成の健全性チェック（< 1 秒）
bun scripts/health.ts

# 2. デスクトップ手元検証ゲート（gfp-gpui / gfp-app の Rust test & clippy + UI 型検査 & test）
bun scripts/dev.ts check
```

### 開発参加用プロンプト（Agent と一緒に直すとき）

```text
AGENTS.md と CONTRIBUTING.md の規約（日本語コメント・単位 mm / m²・純関数コアと I/O の分離・語彙規約）を読んでから作業してください。
`nightly` から作業ブランチ `wip/<変更内容の短い英語slug>` を切り、テストを先に書いて失敗を確認してから（TDD）実装し、最後に `bun scripts/health.ts` と `bun scripts/dev.ts check` が両方通ることを確かめてください。
```

---

## 4. よくあるつまずきと対処（Troubleshooting）

### `rustc 1.96.0 is not supported by the following packages` と出る
`creo-ui` が `rustc 1.100.1` 以上を使用します。PowerShell で次を実行してください。
```powershell
rustup toolchain install stable --component rustfmt --component clippy
rustup default stable
```

### `cmake` が見つからないと言われて `aws-lc-sys` のビルドが止まる
`bun scripts/dev.ts app`（または `mise run app`）経由で起動すると、Visual Studio Build Tools の奥にある同梱 `cmake.exe` を自動検出して `PATH` に補完します。素の `cargo build` を直接打ちたい場合は `winget install Kitware.CMake` を入れておくと確実です。

### PowerShell で「このシステムではスクリプトの実行が無効になっているため…」と出る
Windows 既定の `ExecutionPolicy` が `.ps1` ファイルの直実行をブロックしています。設定を緩める必要はなく、本ガイドのとおり **`bun scripts/dev.ts ...`**（または `mise run ...`）を使ってください（`.exe` 経由で `.ts` を実行するためブロックされません）。

### `python3` を打つと Microsoft Store が開く／終了コード 9009 になる
Windows 標準のダミーエイリアス（`WindowsApps\python3.exe`）による挙動です。GFP の日常開発ランナー（`scripts/dev.ts`）と健全性チェック（`scripts/health.ts`）は **Bun + TypeScript** に移行済みのため、日常開発で Python を呼ぶ必要はありません。
