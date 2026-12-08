# 05. アプリ設定による Agent の選択と会話の区切り

> **Status**: Active
> **Related**: 設計記録、[共有チャット](11-shared-agent-chat.md)、[案件表示](04-app-view-errors.md)
> **対象**: `echoes/preferences.rs`、`echoes/store.rs`、`app/ai_settings.rs`、`apps/desktop/ui/src/shell/components/AppSettings.tsx`

## 振る舞い

サイドバー左下の歯車から開く「アプリの設定」で、使用する Agent をClaude/Codexから選ぶ。好みはアプリ全体に属し、
アプリがsettings.jsonへ保存する。案件の新規作成時に Agent を選ばせない。
既存案件でも次の送信で設定を適用する。処理中の Agent は最後まで処理し、途中で交換しない。

Agent が変わった最初の送信で新しい会話を開始する。案件・資料・積算データはそのまま使う。
過去の会話は履歴から読む。前の Agent の契約・CLI起動は閲覧に不要。旧会話を新しい Agent へ自動入力しない。
Agent を戻した場合も、別の会話を開始する。変更後にまだ送っていなければ、戻しても会話は区切らない。

## 保存と実行

settings.jsonはversion付き。読取失敗は表示し、壊れた/新しすぎる設定を上書きしない。
初回の既定は直近案件の Agent、案件がなければClaude。保存成功後だけ実行時の選択を変更する。

echoes.jsonのsessionsは現在→過去の順。会話ごとに Agent とGFP内のUUID keyを記録し、
CLIのsession/thread IDと区別する。旧先頭のengineは案件から補い、旧固定replay.jsonlも残す。
会話の切替はechoes.jsonのatomic write完了後にメモリへ反映する。
Claudeの本文は既存transcript、Codexは会話key別replay logから復元する。
ClaudeのtranscriptをPCから削除した場合の復元は対象外。独立した履歴の複製は作らない。

実行中の案件をnativeでも管理し、二重送信や実行中のhost差替を拒否する。
古いhostのrecorder/pumpが新しい会話のIDや状態を書かないよう、会話とhostの世代を確認する。
次hostのspawnに失敗しても、旧hostの世代は停止前に無効化する。attach後のbusyは過去の
完了通知から推定せず、nativeの現在状態を別イベントで返す。
履歴の応答は現在のliveイベントへ混ぜず、要求番号を照合して閲覧専用stateへ畳む。

## Claude のモデル表示

Claude の transcript replay は `SessionInit` を含まない。再起動直後にも保存済みモデルを
選択欄へ表示するため、native は `gfp:echoes-sessions` の `projects[].model` に
ProjectStore の値を載せる。alias と実測 ID の両方を受け取り、未記録は `null` とする。

選択欄の優先順位は、利用者の明示選択 → `SessionInit` の実測 → 現在の案件の保存値 → 既定。
保存値は表示の補助値として扱い、実測 header は `SessionInit` から更新する。
「次のメッセージから適用」は明示選択と実測が異なる場合に表示する。
案件切替では明示選択を解除し、replay で前の header をクリアして、切替先の保存値を参照する。

## 参考と範囲

VP design59の「好みはアプリが所有」とdesign65の「履歴はlive通知と分離」を参照。
今回Codexのexec host自体は置き換えない。app-server移行・承認UI・モデル選択・MCP注入の
完全対応は次段で扱う。CLI検出は実行ファイルの有無であり、ログイン有効性の保証ではない。

## やってはいけない

- Agent の変更のたびに案件・資料・積算データを複製しない。
- 元の Agent の会話IDを別の Agent のresumeへ渡さない。
- 設定保存だけで実行中のhostを停止しない。
- 旧会話を閲覧している間の送信・承認操作を許可しない。
- 履歴読み込みをliveのReplayStartとして再配信しない。
- 次hostの起動成功まで旧hostの世代を有効なまま残さない。
- Codexの診断itemをToolUseやturnの失敗に変換しない。非終端の通知として扱う。

## Status log

- 2026-09-14: ユーザーGO。案件ごとに固定する Agent の選択を廃し、設定と会話の区切りを導入する。
- 2026-09-15: 実装と手元検証完了。native 255件・UI 102件、型検査、Clippy通過。ブラウザで設定保存・失敗表示・履歴閲覧・再読み込みを確認。実際のClaude/Codexとの会話は実機確認待ち。
- 2026-09-15: 実機でCodexへの切替後、開発中機能の起動警告がerrorというToolUseに見えた。item.type=errorを非終端のNoticeとして表示し、既存ログ内の同じ誤分類も読取時に補正する。利用者のCodex設定や保存済みログは書き換えない。

- 2026-09-17: PR #108 に Agent の設定・案件別MCP・承認対応を統合。Moody Blues quick レビュー PASS、`mise run check` 再実行成功（native 267 passed / 4 ignored、UI 108 passed、Clippy・型検査・bundle）。

- 2026-11-15: 語彙の裁定で、相手を指す「AI」を「Agent」に揃えた（決まりは `CLAUDE.md` の「語彙」）。
  - 設定の画面: 節の見出し「AI」を「Agent」に、「使用するAI」を「使用する Agent」にした。説明文の「選んだAI」「AIが変わると」「それぞれのAI」も同じように直した。
  - チャット: 「AIからの通知」を「Agent からの通知」にした。承認カードの説明「理由が AI に伝わり、別の手段を検討します」は
    「理由が Agent に伝わり、別の手段を検討します」にした。
  - エラー文: 「AI設定を保存できませんでした」「AI設定を読めませんでした」「AIの検出に失敗しました」「AIを切り替えられませんでした」
    「AIとの接続が終了しました。もう一度送信してください。」は、AI を Agent に置き換えた。「AI設定」は「Agent の設定」にした
    （「Agent の設定を保存できませんでした」「Agent との接続が終了しました。もう一度送信してください。」など）。
  - 「この版のAI設定は読めません」は「保存された設定の版 … には対応していません」にした。語を置き換えるだけだと、Agent の版の話にも読めたため。
  - コードの名前（`ai_settings`、`app-settings-ai` など）、ファイル名、保存の形式は変えていない。
