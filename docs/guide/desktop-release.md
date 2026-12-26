# デスクトップ配布候補の作成

これは公開前の検収手順。mainへの統合・タグ・公開サイトへの配置は、design 13の受入条件が揃ってから行う。

**配布物は手元の PC でビルドする**（2026-10-21 裁定）。Mac は Mac で、Windows は Windows で、**同じ commit** から作る。
両 OS の manifest の `revision` が一致することで同じ commit からのビルドだと確かめる。
GitHub Actions の `Desktop candidates` は手動実行だけ（クリーンな runner で確かめたいとき用）。
組み立ての契約（`scripts/release/*.test.ts`）は通常の CI が毎回見る。

## Mac

前提: `bun`、Rust、`protoc`、`vendor/agent-chat` submodule、`brew install poppler`。
`.app` には GPUI 版 `gfp-gpui`（`Contents/MacOS/gfp-app` として配置）/ `gfp-estimate` / `gfp-plan` / `gfp-law` の4本と、Homebrew の Poppler（3本の道具と dylib の閉包）が入る
（`Contents/Resources/poppler/`、ライセンスは同じ場所の `THIRD-PARTY-NOTICES.txt` と `licenses/`）。
Poppler の日本語データ（`share/poppler`）は同梱できない（design 13）。Homebrew の無い Mac では、フォントを埋め込んでいない
和文 PDF の文字が読めないことがある。
署名証明書名は `mise.local.toml` の `[env]` に `GFP_CODESIGN_IDENTITY` として設定する
（既存の Developer ID Application 証明書を使う）。パッケージングスクリプトはすべて `bun` で動作する。

```bash
git submodule update --init --recursive

# 普段のローカル生成: GPUI 本体 + MCP 3 本の release build → .app 組立 → 署名・検証
bun run bundle-mac          # mise 導入環境では mise run bundle-mac でも同じ
# 出力: dist/GFP.app。旧出力があれば同じ親ディレクトリに GFP.backup-*.app として退避

# 配置・起動は別操作。起動中の GFP を終了してから実行する
bun run install-mac         # または mise run install-mac
# ~/Applications/GFP.app へ配置し起動。旧アプリは同じ親ディレクトリに退避

# 開発用の軽い生成（配布用ではない）
bun run bundle-mac -- --debug

# Poppler の場所を変える / 同梱しない（PDF は手元の Poppler が要る）
bun run bundle-mac -- --poppler-prefix /usr/local/opt/poppler
bun run bundle-mac -- --no-poppler

# 配布候補: release build → 署名DMG → 公証 → staple・検証 → manifest
bun run bundle-mac -- --notary-profile YOUR_KEYCHAIN_PROFILE
```

公証は `--notary-profile` 指定時だけ生成側で実行する。DMG・manifest・sha256 は
`dist/desktop-<日時>-<ID>/` に生成する。公証失敗時は旧 `dist/GFP.app` を保持し、
失敗した候補は診断のためそのディレクトリに残す。通常の生成と配置では Apple への公証送信を行わない。
公証・stapleの対象は **DMG**。単体 `.app` はローカル確認用で、公証済み配布物としては渡さない。
配布検収はDMGをマウントし、Applicationsへコピーして行う。

`bundle-mac -- --output /path/to/GFP.app`、
`install-mac -- --source /path/to/GFP.app --destination /path/to/Applications/GFP.app`
で出力・配置先を変えられる。配置処理はコピー前後で署名を検証し、実行中アプリの置換を拒否する。
既存の案件・設定・会話・保存データは変更しない。旧アプリの退避先は自動削除しない。

低レベルの配布処理は直接利用できる:

```bash
bun scripts/release/desktop.ts \
  --binaries target/release --output dist/desktop-candidate \
  --target aarch64-apple-darwin --notary-profile YOUR_KEYCHAIN_PROFILE
```

この直接呼出しはビルドせず、出力先には新規ディレクトリを使う。`--notary-profile` を省けば署名DMGだけ生成する。
CI成果物の `GFP-macos-binaries.tar.gz` を使う場合は、同梱の `revision.txt` を `--revision-file` で渡す。
署名側checkoutも同じCargo versionであることを確認する。manifestに署名側のHEADを誤記しないため、
CIから取り出したバイナリでは省略しない。

## Windows

Inno Setup の日本語対応 installer（`GFP-<ver>-x86_64-pc-windows-msvc.exe`）を作る。初期候補は未署名で、GitHub Release に添付する（正式配布ゲート通過前は候補版として扱う）。
GPUI ネイティブ版（Direct3D 11 描画）のため WebView2 Runtime は不要で、同梱 Poppler（CJK CMap・GPL ライセンス一式）を `desktop.ts` が取得・sha256 照合して同梱する。ウィザードは日本語 UI・デスクトップショートカット作成オプション付きで、旧 WebView 版からの更新時には古い `gfp-app.exe` を自動掃除する。

### GitHub Release への自動添付（`.github/workflows/release-windows.yml`）

- `gh release create vX.Y.Z` を publish すると、`Release (Windows)` workflow が自動起動し、該当 tag から 4 本（`gfp-gpui.exe` / `gfp-estimate.exe` / `gfp-plan.exe` / `gfp-law.exe`）をビルドして installer を組み立て、`smoke_windows.ps1` を通過した上で同じ GitHub Release に次の 3 ファイルを添付する:
  - `GFP-<ver>-x86_64-pc-windows-msvc.exe`（Inno Setup インストーラー）
  - `GFP-<ver>-x86_64-pc-windows-msvc.exe.sha256`（SHA-256 チェックサム）
  - `GFP-<ver>-x86_64-pc-windows-msvc.json`（版・revision・Poppler の manifest）
- 既存の Release tag に後付け（または再生成して上書き）する場合は手動起動できる:
  ```bash
  gh workflow run release-windows.yml --ref nightly -f tag=v0.5.2
  ```

### 手元の Windows PC でワンコマンド生成・スモーク検証する場合

前提: `iscc`（Inno Setup 6）が PATH にある（例: `winget install JRSoftware.InnoSetup` または `scoop install extras/inno-setup`）、`bun`。

```powershell
# 4 バイナリの release ビルド → Poppler 取得/照合 → Inno Setup 組立 → 無言インストール & 和文 PDF スモーク検証まで一括実行
bun run bundle-win                # または mise run bundle-win

# 開発中の高速スモーク確認（debug バイナリを使用）
bun run bundle-win -- --debug
```

低レベルのスクリプトを個別に呼ぶこともできる:

```powershell
cargo build --locked --release -p gfp-gpui
cargo build --locked --release -p gfp-estimate
cargo build --locked --release -p cad-plan --bin gfp-plan
cargo build --locked --release -p gfp-law --bin gfp-law
bun scripts/release/desktop.ts --binaries <target>/release --output dist/desktop --target x86_64-pc-windows-msvc
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/release/smoke_windows.ps1
```

`<target>` は cargo の出力先（`cargo metadata` の `target_directory`。既定は `target`）。
`smoke_windows.ps1` は一時ディレクトリへ無言インストール（`/NOICONS` 指定で開発 PC のデスクトップは汚さない）し、旧 `gfp-app.exe` 掃除・4 バイナリ・埋込アイコン・同梱 Poppler での和文 PDF 読み取りと描画を確かめてからアンインストールする。
取得済みの Poppler アーカイブを使うときは `--poppler-zip <path>`（sha256 照合に通らなければ止まる）。

## 現段階の検証

```bash
bun run test:scripts
```

実Windowsでのビルド・署名・起動、Macの公証/Gatekeeper確認、クリーン環境の依存解決は別の証拠を残す。

## 2026-10-14 の候補検証

- PR #120 の CI run `38437041795`、revision `a8cb2ce0fc4e010dbf6e95967f4e8969a80a118d` から作成したMac ARM64候補。版は既存の0.3.2を使った検証用で、新しい正式リリースではない。
- Anycreative Developer ID署名、Apple公証Accepted、staple/validate、`spctl` の `Notarized Developer ID` accepted を確認。
- 同梱した `gfp-estimate --version` は `gfp-estimate 0.3.2`。`codesign --verify --deep --strict` 成功。
- DMG SHA256: `dceb51d54b2ad2e8cea137f6e66fd4a97255c6aa3d683233640f42f2ebc1a0d8`。
- 同梱エンジンを一時storeで `--mcp-stdio` 起動し、initialize (protocol 2025-03-26) と tools/list (17 tools) を確認。
- GUI・PDF・Agent との接続のクリーン環境での検収は未実施。manifestは `ready_for_publication: false` のまま。
