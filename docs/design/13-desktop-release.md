# Mac / Windows アプリの同時リリース

2026-10-14。ユーザー裁定: mainの版付けより先にMacアプリの配布を整え、Windowsも同時にリリースできるフローにする。

## 配布単位

- 最初の対象: Mac Apple Silicon / Windows x64。Intel Mac / Windows ARM64は別途検証して追加する。
- 1つのCargo workspace versionとGit commitから、GPUI ネイティブ正本 `gfp-gpui`・`gfp-estimate`・`gfp-plan`（図面 MCP、`cad-plan` の bin）・`gfp-law`（法令 MCP）の 4 本を構築する（Direct3D 11 / Metal ネイティブ描画のため埋込 WebView や WebView2 Runtime は不要）。
  本体は自分の隣の `gfp-estimate` / `gfp-plan` / `gfp-law` を注入する（design 16 / design 45 / design 50）。
- Mac: `works.gfp.app` を安定したbundle IDに使い、4本（`gfp-gpui` を `gfp-app` 名で配置 + MCP 3 本）を`Contents/MacOS`へ配置する。Developer ID・hardened runtimeで内側から署名し、DMGを公証・stapleする。
- Windows: Inno Setup（日本語 `Japanese.isl` 既定・デスクトップアイコン選択・旧 `gfp-app.exe` 自動削除・`icon.ico` 適用）によるユーザー単位インストール。4つのexe（`gfp-gpui.exe` / `gfp-estimate.exe` / `gfp-plan.exe` / `gfp-law.exe`）を同じ場所へ配置。初期候補は未署名であり、正式公開しない。
- パッケージ組立・検証スクリプト（`scripts/release/{desktop.ts,mac.ts,mac_poppler.ts}`）はすべて Bun + TypeScript で統一し、Python 実行環境を必要としない。
- artifact manifestにversion/revision/target/sha256と署名・公証状態を記録する。

## ビルドと公開の分離

**配布物は手元のPCでビルドする**（2026-10-21 ユーザー裁定。原文「基本アプリのビルドは、手元のPCでやりたいけどね」）。
2026-08-29 の「macOS runner はまだ使わない、手元でビルド」を引き継ぐ。PRごとにGitHubのmacOS / Windows runnerで回すと、
private repo では課金枠を大きく使う（macOS 10x・Windows 2x、Mac 1回で約240分相当だった）。
- `Desktop candidates` workflow は**手動実行だけ**。クリーンなrunnerで確かめたいときに使う。
- Windowsのインストール検証は `scripts/release/smoke_windows.ps1` に切り出し、手元（`mise run bundle-win`）と workflow が同じものを呼ぶ。
- 組み立ての契約（`scripts/release/*.test.ts`）は通常のCI（Linux `bun test`）が毎回見る。
- 両OSが同じcommitからのビルドであることは、各manifestの `revision` で照合する。

`Desktop candidates` workflowは2OSのビルドと候補artifact保存まで。タグ・GitHub Release・公開サイトへの配置は行わない。
Macは既存の手元Developer ID証明書を用い、秘密鍵のCI移送を必須にしない。
候補生成時のmanifestは常にready_for_publication=false。Mac単独の公証成功では公開しない。

最終公開では以下が同じ版・commitについて揃うことを要求する（公開ジョブはこの初期段階には未実装）:
1. Macの公証済みDMG。
2. Windowsの署名済みinstaller。
3. 両OSのクリーン環境で、インストール・起動・PDF表示/抽出・実際の Agent との会話・再起動・アンインストールの検収。
4. 同じversion/revisionのmanifestとSHA256一覧。
5. すべて揃った後、両OSの成果物を同時に公開サイトへ配置し、ダウンロードページを更新する。

## 配布先

2026-10-20。ユーザー裁定（原文）: 「公開サイトにおこうか。誰でも落とせるかたちで」

- 公開サイト（`gfp.works`、`apps/portal`）にダウンロードページを置き、**ログイン不要で誰でも**Mac DMG / Windows installerを落とせるようにする。
  アプリはアカウント登録・ログイン不要で動作し、利用者自身の Agent CLI を手元で接続して使う（配布物には認証情報を入れない）。
- リポジトリは Apache-2.0 で公開されており、版の記録（tag / release note / manifest）と R2 公開 URL の役割分担は公開ジョブで揃える。
- Storeは使わない。`gfp-app` は外部CLI（claude / codex / gemini / Poppler）を起動するため、Mac App Storeのsandboxと合わない。
- ダウンロードページには、上の受入条件を満たした版だけを載せる（公開面は実装・実証済みのものだけ、2026-07-08の方針）。
  manifestのSHA256をページにも表示し、利用者が照合できるようにする。

### 配布ファイルの置き場

2026-10-20。ユーザー裁定: オブジェクトストレージ（Cloudflare R2）+ 公開URL。

- インストーラーとmanifest・SHA256一覧はR2のbucketへ置き、公開URL（カスタムドメイン）から配る。
  portalのダウンロードページはそのURLへリンクするだけで、portalのコンテナimageには入れない（版ごとの肥大を避ける）。
- 却下: アプリサーバー上の永続ディレクトリをCaddyで配信 — 誰でも落とせる形では帯域とサーバー停止がそのまま配布に響く。
- 版ごとにパスを分け（例 `/<version>/`）、公開済みのファイルは上書きしない。「最新」はページ側（または最新版を指すmanifest）で示す。
- 将来の自動アップデートの配信元もここに寄せる想定。

## 公開前に残る決定・実装

- R2のbucket・公開ドメイン・書き込み用credentialの用意と、公開ジョブからのアップロード（候補artifactを直接上げず、受入条件を満たした版だけ）。
- Windows署名は2026-09-04の既決方針に従い、ANYCREATIVE名義のAzure Artifact Signingを使う（Creo 設計記録）。exe本体・積算エンジン・installerを正式release時に署名する。2026-10-14の手元Azure CLIからのリソース照会は `SubscriptionNotFound` で接続を確認できていない。選定ではなく、契約・認証・署名profileの確認が残件。
- PDFの実行時依存 `pdfinfo` / `pdftotext` / `pdftoppm` (Poppler) は**配布物に同梱する**（2026-10-20 ユーザー裁定）。
  pdf_oxide等への置換は、和文の描画脱落・文字化けを実証済み（`cad-pdf` の `render.rs` / `table.rs`）で精度が出ないため見送り。
  - アプリ側は対応済み: `cad-pdf::process::command` が `GFP_POPPLER_DIR` → 同梱 → PATH の順に実体を選ぶ。
    同梱位置は実行ファイルからの相対で、Windows は `<インストール先>/poppler/Library/bin/`（旧 `<インストール先>/poppler/bin/` も互換探索）、Mac は `GFP.app/Contents/Resources/poppler/bin/`。
  - Windowsは対応済み（2026-10-21、`scripts/release/desktop.ts`）: `oschwartz10612/poppler-windows` の
    Release zip（版・sha256を固定）を照合し、`poppler/Library/bin`（exe + DLL）と `poppler/share/poppler`（poppler-data、和文CMap）に並べて
    Inno Setupへ渡す（conda-forge 由来の `poppler.dll` は DLL から 2 階層上 `../../share/poppler` を参照するため、`poppler/bin` に平坦化してはならない）。開発PCのscoopは `Library/` しか展開しないため和文CMapが欠けるが、同梱版は含む。
    Win11実機で、Popplerの無いPATHでも同梱版が起動し、和文PDFの `pdftotext -bbox` と `pdftoppm` が通ることを確認。
  - 配る bin は3本が読み込むDLLの閉包だけ（`POPPLER_BIN_FILES`、21 DLL + 3 exe。zipのbinは122 DLL / 86 MB）。
    GLib / Cairo / Kerberos 等は3本から辿れないので配らない。`poppler.dll` 自体が libcurl（→ OpenSSL / libssh2 / libpsl → ICU）に
    依存するため、それらは残る。版を上げたら `scripts/release/poppler_closure.ts` で出し直す。
    絞った一式で `cad-pdf` のPoppler依存テストが全て通ること（PATHもその一式だけ）と、installerが39.6→31.5 MBになることを確認（2026-10-21）。
  - `api-ms-win-crt-*.dll`（UCRTのAPI set転送用、11個）は配らない。Windows 10以降はOSがAPI setを自前で解決する
    （conda-forgeの `ucrt` 自身が「Windows 10より前だけ必要」と明記）。**GFPのWindows版の対象はWindows 10以降**（WebView2の前提とも一致）。
    抜いた一式で `cad-pdf` のPoppler依存テストが全て通ることをWin11で確認。
  - ライセンス表示（2026-10-21）: 配る各ファイルの部品・版・ライセンス・上流を `desktop.POPPLER_COMPONENTS` に持ち、
    installerの `poppler/THIRD-PARTY-NOTICES.txt` と `poppler/licenses/<パッケージ>-<版>/` に出す。
    本文は conda-forge の各パッケージの `info/licenses/` から `scripts/release/poppler_licenses.ts` で取り出して
    `scripts/release/poppler-licenses/` に置いている（lcms2 2.19 は conda に未同梱のため上流タグから、libjpeg-turbo の
    IJG条文 `README.ijg` も上流から）。版情報の無いDLL（libdeflate / LERC / libpng / OpenJPEG / libpsl）はビルド日時点の
    conda-forge最新版と推定し、表示にも推定と書く。IJGが求める謝辞も表示に含める。
  - **公開前の要件（GPL-2.0-or-later の Poppler）**: 公開サイトで配るとき、対応する Poppler のソース
    （`poppler-26.07.0.tar.xz` と conda-forge recipe）を **installer と同じ R2 の版ディレクトリに置く**。
    上流URLの案内だけに頼らない（GPLv2 §3）。公開ジョブの実装時にここを満たす。
  - Macは対応済み（2026-10-24、`scripts/release/mac_poppler.ts`）: Homebrew の `poppler` keg から3本と、それらが読み込む
    dylib の閉包（`otool -L` と LC_RPATH で辿る。OS のライブラリは除く。poppler 26.10 で 29 本・約 17 MB）を
    `Contents/Resources/poppler/{bin,lib}` に写し、`install_name_tool` で参照先を bundle の中へ書き換える
    （実行ファイルは `@executable_path/../lib/`、dylib は `@loader_path/` と自分の id）。`sign_mac` が dylib → 実行ファイル →
    自前の3本 → bundle の順に Developer ID + hardened runtime で署名する（同じ Team ID なので library validation に通る）。
    配る keg ごとの LICENSE / COPYING（REUSE/SPDX 形式の `LGPL-*.txt` 等および `LICENSES/` 配下を含む。単体 LICENSE ファイルを持たない `MPL-2.0` keg である `nss` / `nspr` は Homebrew `sbom.spdx.json` の上流ソース URL と MPL-2.0 URL から通知文書を生成し、それ以外の本文欠落は fail-closed で拒否）を `licenses/<formula>-<版>/` に写し、`THIRD-PARTY-NOTICES.txt` と `components.json`
    （manifest の `poppler` に入る）を書く。前提は `brew install poppler`（`--poppler-prefix` / `GFP_POPPLER_PREFIX` で場所、
    `--no-poppler` で同梱なし）。
  - Macの fontconfig: Homebrew の fontconfig は既定の設定を `/opt/homebrew/etc/fonts` に探す。同梱一式には macOS のフォントの
    場所だけを書いた `etc/fonts/fonts.conf` を置き、`cad-pdf::process` が同梱 Poppler を起こすとき `FONTCONFIG_FILE` で渡す
    （呼び手が決めていればそれに従う）。
  - **Macの残（poppler-data）**: Homebrew の libpoppler はデータ（日本語の CMap 等、`share/poppler`）の場所を
    `/opt/homebrew/Cellar/poppler/<版>/share/poppler` で焼き込んでいて、コマンドラインの道具には差し替える口が無い
    （Windows 版は DLL の場所から引く）。同梱しても読まれないので同梱しない。Homebrew の無い Mac では、フォントを
    埋め込まず予め定義された CMap（`90ms-RKSJ-H` 等）を使う和文 PDF の文字が読めない。Identity-H の埋め込みフォント
    （実案件の図面はこれ、`pdffonts` で確認）は影響しない。直すには Poppler を data の場所を相対にして自前で build するか、
    library の API（`GlobalParams` の custom data dir）を使う道具に替える。クリーン環境の検収で影響を確かめる。
  - Macの公証（同梱 dylib を含む）とクリーン環境での起動は未確認。
  - 開発PCのHomebrew / scoop導入済み環境だけを検収根拠にしない。
- Windows WebView2 Runtime 同梱の廃止（2026-12-26、design 50）:
  - GPUI ネイティブ版（`gfp-gpui.exe`、Direct3D 11 描画）への正本切替により、Windows 配布インストーラーから WebView2 Evergreen Bootstrapper の取得・署名検証・導入処理を撤去した。あわせて Inno Setup 標準の `Japanese.isl` による日本語ウィザード、デスクトップショートカット作成オプション（`desktopicon`）、および旧 WebView 版 `gfp-app.exe` の上書き時自動削除（`[InstallDelete]`）を導入した。
- BYO Claude / Codex / Gemini CLI の導入・認証案内（ユーザーの認証情報は配布物へ入れない）。
- WindowsのCLI検出は2026-10-20に対応（`echoes/cli_locate`）。`which` を起こさずPATHを自前で走査し（WindowsはPATHEXT）、既知パスにWindowsの公式インストーラー / npm / Codexアプリ同梱CLIを足した。Win11実機で claude（`%USERPROFILE%\.local\bin\claude.exe`）と codex（Codexアプリ同梱）の検出を確認。クリーン環境での検収は残る。
- Macの最小OSは暫定13.0（GPUI Metal 要件と一致）。リンクしたbinaryの実際のminimum OSとクリーン環境で照合する。

## 参照

- Apple: https://developer.apple.com/documentation/security/customizing-the-notarization-workflow
- Microsoft: https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution


## ローカル Mac タスク（2026-10-22）

ユーザー裁定: 生成と配置を分け、公証は `--notary-profile` 指定時だけ実行する。

- `mise run bundle-mac` → `bun scripts/release/mac.ts bundle`。既定で GPUI 版 4 本（`gfp-gpui` / `gfp-estimate` /
  `cad-plan --bin gfp-plan` / `gfp-law --bin gfp-law`）を個別に `cargo build --locked` する（`--legacy-webview` 指定時のみ旧 `gfp-app` + `build-ui`）。Cargo metadata の target_directory を使い、既定は release、
  `--debug` で debug。Homebrew の Poppler を同梱する（上記。無ければ止めて `brew install poppler` を案内する）。
- `.app` の組立と署名は `desktop.ts` の `assembleMac` / `signMac` を共有する。
  旧タスクの独自 Info.plist・署名env・entitlements は撤去し、`works.gfp.app` と
  `GFP_CODESIGN_IDENTITY` に統一する。
- 通常は一時ディレクトリで組立・署名検証が済んでから `dist/GFP.app` へ移す。
  公証指定時は `desktop.ts` にDMG作成・公証・staple・manifest生成を委譲し、成功後に `.app` を更新する。
- `mise run install-mac` は生成済み `.app` の契約・署名を検証し、配置先と同じ filesystem にコピーして
  再検証する。起動中の配置先は置換しない。旧版を `GFP.backup-*.app` に退避してから新しい版を移動し、起動する。
  新版の移動が失敗した場合は旧版を戻す。案件データ・設定には触れない。
- 公証される配布物はDMG。ローカル生成物の単体 `.app` と、公証済み配布物を同一視しない。
- 旧ID `works.gfp.desktop` は退避対象の識別だけで受け入れ、新規生成・配置元には使わない。

併せて、利用しない GHCR 用手動CIと旧 Podman デモは廃止し、公開サイト image 生成は `mise run portal-image`、ローカルアプリ起動は `mise run app` を使う。
