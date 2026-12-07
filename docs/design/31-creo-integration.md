# 31. Creoの認証・MCP接続と案件Atlas

> **Status**: Draft
> **Related**: spec 31、design 11・23、設計記録
> **対象**: `apps/desktop/native/src/creo/`、`apps/desktop/native/src/creo.rs`、`apps/desktop/native/src/app/creo.rs`、`apps/desktop/ui/src/shell/components/CreoSettings.tsx`

## 構成

WebViewは`{kind:"creo", request_id, project_id, action}`を送る。nativeは`gfp:creo`へ接続状態・Atlas一覧・保存済み選択・エラーだけを返す。秘密情報はIPCを通さない。UIは案件IDと要求IDが両方一致する応答のみ受理する。設定を閉じる・案件を切り替えると古い応答の受理を止める。

案件の未マウント・`creo.kdl`破損は`case_error`として認証操作の`error`から分離する。
アプリ全体の接続・確認・解除は案件読取失敗時も実行する。案件のAtlasは「確認できません」と表示し、
選択・解除による案件ファイル更新は拒否する。資格情報ストア自身の削除失敗は接続解除成功と扱わない。

接続先は`https://mcp.creo-memories.in`に固定する。2026-11-06に公開OAuth metadataとサーバ実装を照合し、`/register`・`/authorize`・`/token`、PKCE S256、public client、refresh tokenに対応していることを確認した。

## 認証

動的クライアント登録後、`127.0.0.1`の一時ポートをcallbackにしたシステムブラウザ認証を行う。state、callbackのpath、code/stateの重複・欠落を検査する。HTTP要求は20秒、ブラウザのcallback待ちは300秒で打ち切る。redirectはHTTP clientで追従しない。

access/refresh token、client ID、期限、接続IDはOS資格情報ストアのservice `works.gfp.app` / account `creo_oauth`に保存する。既存GFP認証・積算APIキーのaccountと共用しない。MCP初期化と一覧読取が成功した後で認証情報を保存し、保存失敗は接続成功として返さない。認証・HTTPエラー本文をUIへ転送しない。

接続IDはブラウザでの接続ごとに更新し、refreshでは保持する。GUIとstdio adapterのrefresh rotationはapp supportのlock fileで排他する。秘密をlock fileには書かない。解除はこのアプリの資格情報の削除であり、サーバ全体のセッション失効ではない。

## MCP

JSON-RPCをStreamable HTTPで送る。`initialize`→`notifications/initialized`→`tools/call(list_atlas)`の実応答で接続を判定する。JSONとSSEの両方を受け付け、SSEは完全なeventと要求IDを照合する。返されたsession IDとprotocol versionを後続要求へ付ける。HTTP・RPC・toolエラーや一覧形式不正は成功扱いしない。

チャットはGFP自身の`--creo-mcp-stdio`を`gfp-creo`としてプロセス限定で注入する。条件は案件Atlas選択とこのアプリの認証情報があること。Claudeは既存MCP JSON、Codexは既存のプロセス限定TOML変換を通す。argv/envへ渡すのは実行ファイルと秘密ではない接続IDだけで、個人設定ファイルは書き換えない。CodexのCreo接続はoptionalとし、Creo障害でローカルMCPの起動を必須失敗にしない。

stdio adapterは資格情報をnativeで読み、HTTPへ渡す。接続IDが変わった・解除された場合、旧プロセスからの要求を送らない。sampling/elicitation/rootsは提供しない。処理中の会話は設定変更で停止せず、次の送信時に接続変更を検知してhostを更新する。現行の呼出しが既に送信済みの場合、その応答は完了まで受け取る。

## 案件の保存

`<案件>/GFP/creo.kdl`を共通`CaseFile`（`Kind::Preferences`、案件フォルダにscope）で保存する。文書はversion 1、project_id、atlas（id/name/displayName/pathまたはnull）だけを持つ。資格情報は入れない。別案件のID、未知の版、破損、消えたフォルダは上書きせず失敗とする。

選択時に再取得したAtlas一覧にIDがあることを確認してから保存する。HTTP待ちの前後で同じ案件フォルダかを再検査する。解除はオフラインでも可能。接続解除では案件選択を消さない。

各チャット送信時に保存済みAtlas IDを文脈として渡し、記憶操作にはIDを明示するよう伝える。表示名を命令へ展開しない。設定や案件の切替から記憶作成・チャット送信は発火しない。

この文脈は`creo::chat_context`が送信文の先頭へ追加する。共通初期指示の
`rules/estimate.md`とは別経路で、Atlasの切替を理由に共通ファイルを書き換えない。
共通ファイルは全案件の両方の Agent へhost起動時に渡し、再利用中は再読込しない。
使用範囲と更新手順は[PROJECT-LAYOUT §4.3](../PROJECT-LAYOUT.md#43-共通指示はclaude--codexの起動時に渡す)を参照する。
共通ファイルへのAtlas利用手順追加と`AGENTS.md`化は、本設計の接続実装ではまだ行っていない。

## 検証と境界

`creo::tests`はcallback・JSON/SSE・案件保存・文脈の契約を検証する。`creo::connection::tests`は実loopback socketのOAuth/MCP fixtureで認証・rotation・保存失敗・HTTP 401・無応答・stdio転送・解除後の送信拒否を検証する。UIはstateの単体検証とDOMでの案件切替・選択・失敗表示を検証する。

fixtureは実アカウントやKeychainを使わない。実アカウントの新規認証・同意、再起動後のKeychain読取、Claude/Codexから実Creoを使う確認は、署名アプリの画面確認と分けて記録する。

## Status log

- 2026-11-06: 認証、MCP、案件Atlas保存とチャット注入の境界を追加した。
- 2026-11-06: 共通初期指示と毎送信のAtlas IDの経路を区別し、現行の更新手順へリンクした。
- 2026-11-06: PRレビューで、案件の読取失敗がアプリ全体の接続解除まで止める問題を修正。通知・資格情報構築から処理を機械的に分離し、旧分岐順で未マウント・破損時の失敗を再現してから修正した。一時案件とメモリ内資格情報ストアで削除実行・更新拒否・原本保持・削除失敗を検証し、UIでも接続状態と案件エラーを分けた。
