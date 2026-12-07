# 08. Codex MCP 承認と会話の権限

> **Status**: Draft
> **Related**: 設計記録、[承認・質問](07-codex-interactions.md)

## 問題と振る舞い

`ListSessions` の呼出しに Codex が `mcpServer/elicitation/request` を発行する。
従来は未対応エラーを返したため、利用者が拒否していないのに `user rejected MCP tool call`
となり、カードも表示されなかった。

`mode=form`、`_meta.codex_approval_kind=mcp_tool_call`、入力項目のない object schema を
ツール承認として表示する。サーバー名、確認文、説明、引数を見せ、今回だけ許可・拒否・中断を
`action=accept/decline/cancel` で返す。汎用フォームや URL 誘導は
許可できないカードとして扱い、未対応であることを明示する。会話・turn・host の照合は維持する。

### 「この会話では許可」とフルアクセス（2026-09-29 追加）

Codex は `approvalPolicy=never`（フルアクセス）でも MCP ツールの承認を別に求める
（2026-09-17 の rollout で、フルアクセスの turn に承認要求 15 件）。表示と挙動を揃えるため 2 つを足す。

- **フルアクセスの turn では、GFP 自身の積算 MCP（`gfp-estimate`）のツール承認をカードにせず自動で accept する。**
  個人設定の MCP サーバー、未対応フォーム、コマンド・ファイル変更の承認は対象外（従来どおりカード）。
  判定は `Interactions::auto_accept`（その turn の送信時の権限で判定する）。
- **カードに「この会話では許可」を出す。** Codex が要求の `_meta.persist` に `session` を示したときだけ
  `{"action":"accept","_meta":{"persist":"session"}}` を返し、Codex がその会話の間は同じツールを聞かない。
  `always` は個人の Codex 設定へ書かれうるので使わない（会話が権限を所有する方針）。

実 Codex（0.158.0）+ 一時案件で確認: フルアクセスはカード 0 回で ListSessions 2 回実行、
「この会話では許可」は 1 回目だけカードが出て 2 回実行（`real_codex_*` の ignored テスト）。

## 会話ごとの権限

Codex のチャットに「この会話の権限」を追加する。`sessions[]` の現在の会話に保存し、
個人の config.toml は変更しない。新しい会話は標準、別会話へフルアクセスを引き継がない。
保存成功まで選択を確定せず、IPC の案件 ID と会話 key が現在の会話に一致する場合だけ保存する。
案件を切り替える瞬間に前案件の権限表示を失効させ、切替先の状態を受信するまで変更を受け付けない。
初期会話では複数案件が同じ `legacy` key を使うため、会話 key の照合だけに依存しない。

| 表示 | approvalPolicy | sandbox | approvalsReviewer |
|---|---|---|---|
| 承認を求める | on-request | read-only | user |
| 標準（既定） | on-request | workspace-write | user |
| 代わりに承認 | on-request | workspace-write | auto_review |
| フルアクセス | never | danger-full-access | user |

標準・代わりに承認の、承認なしで書き込める範囲は案件の GFP フォルダ。networkAccess は false。
自動レビューは利用者が明示的に選んだ会話だけで有効にする。
各送信で `turn/start` に権限を渡す。処理中の設定変更は次の送信で適用し、進行中の turn を
中断・再起動しない。送信時点の設定は actor に値で渡し、その turn の途中では変更しない。
待機入力の追加・再開にも、操作時点で保存済みの権限を渡す。

### 個人設定と再開した会話の書き込み先（2026-10-27、B6）

利用者の裁定: 「案件のGFPフォルダに限定する（推奨）」。
`writableRoots=[cwd]` だけでは足りない。Codex 0.164.0 では個人設定の
`sandbox_workspace_write.writable_roots` が `runtimeWorkspaceRoots` に合算され、
実際の会話ターンでも追加フォルダに書き込めた。起動設定だけを空にしても、古い会話の再開で復活した。

GFP の会話プロセスにだけ、次の指定を行う。個人の config.toml に権限設定を書き戻さない。

- 起動時の `-c`: `sandbox_workspace_write.writable_roots=[]`、`network_access=false`、
  `exclude_slash_tmp=true`、`exclude_tmpdir_env_var=true`。
- `thread/start`・`thread/resume`・各 `turn/start`: `runtimeWorkspaceRoots=[cwd]` で置換。
- 標準・代わりに承認の `sandboxPolicy`: `writableRoots=[cwd]`、`networkAccess=false`、
  `excludeTmpdirEnvVar=true`、`excludeSlashTmp=true`。

開始・再開の応答で cwd、runtimeWorkspaceRoots、sandbox、承認方法を照合する。
追加の書き込み先・一時フォルダの許可・想定外の承認方法が残る、または確認に必要な項目が欠ける場合は、
最初の `turn/start` より前に接続を止め、エラーを表示する。古い CLI を推測で通さない。
確認済みの CLI は **0.164.0 / macOS**。バージョン文字列だけでなく応答内容で判定する。

`thread/queue/add`・`thread/queue/start` は権限パラメータを持たず、直前のフルアクセスが
残りうる。両操作の前に `thread/settings/update` で次 turn の cwd・sandbox・承認方法を送り、
成功応答と、同じ会話の `thread/settings/updated` に一致する設定が届いたことを確認する。
応答と通知の前後関係は問わない。設定が変わらない場合は Codex が通知を省略するため、
開始・再開応答または直近の設定通知で同じ内容を確認済みなら、成功応答で先へ進む。
通常送信で権限を変更した時は以前の確認値を失効させ、設定通知で更新する。
拒否・確認不能・タイムアウトでは待機入力を送らず接続を止める。
確認中に一覧や turn が変わっていれば、操作の宛先を再検証する。
更新 API は runtimeWorkspaceRoots を持たないため、開始・再開・通常送信時の GFP 固定を維持する。
`queue/add` は idle なら自動開始するため、手動再開だけに設定を適用してはならない。
実行中の turn の承認処理と適用表示は元の権限を保ち、次 turn の開始で更新する。

同版には cwd に二重引用符（`"`）を含むと `sandbox-exec` のポリシー解析が失敗して
コマンドを起動できない制約がある。変更前のパラメータでも再現した Codex 側の問題で、
本変更では回避しない。日本語・空白を含むパスは回帰試験の対象に含める。

この範囲は Codex のコマンド・ファイル編集に対するもの。利用者が範囲外の操作を承認した場合、
既に許可したルール、明示的な「代わりに承認」「フルアクセス」は別の許可となる。
接続先 MCP 子サーバーのファイル操作は B7 で扱う。Codex 自身の会話保存・認証・プロジェクト信頼の
記録も、コマンドの sandbox とは別である。

UI は保存済みの選択と、app-server が受理・開始した turn の適用済み設定を分けて表示する。
見出しは「適用済み設定」とし、実際に観測した書き込み範囲とは区別する。
未起動・切断後は「未適用」に戻す。適用済み状態は履歴へ保存しない。
この表示は Codex に受理された設定であり、MCP 子サーバーのファイル制限を保証するものではない。

## 検証

- 実ログと同じ MCP 承認の表示、今回限りの応答、未対応フォームの許可拒否。
- 子プロセスとの JSONL で MCP 許可・拒否・中断、次 turn の権限切替。
- 会話単位の保存・再読込、Agent の乗換え後の標準復帰、古い会話 key の変更拒否。
- UI の保存失敗、選択と実効状態の分離、切断時の実効表示の解除。
- `unconfirmed_write_scope_never_starts_a_turn`: 応答の欠落・追加 root・ネット許可・一時フォルダ許可・
  想定外の承認方法では、モデルを動かす turn を送らない。
- `queue_add_and_start_confirm_selected_permissions_before_sending`: フルアクセス↔標準の双方向、
  実行中の追加・idle 自動開始・手動再開を確認する。応答と通知の順序を入れ替えても適用し、
  新しい設定の拒否・片方のみ・不一致・別会話の通知では送らない。確認済み設定が不変なら
  通知省略でも送信できる。実行中の適用表示は元の権限を保つ。
- `cargo test -p gfp-app real_codex_case_write_boundary -- --ignored --nocapture`:
  本番の起動・会話・turn パラメータを `scripts/test-codex-boundary.py` に渡し、
  認証情報のない一時設定とローカル Responses fixture で、実 Codex の固定コマンドを実行する。
  モデル API は使わない。標準で GFP 内だけ許可、親・個人追加先・/tmp・TMPDIR・外向き symlink は拒否。
  新規、フルアクセス→標準、読み取り→標準、旧会話の再開に加え、待機入力の自動開始と
  中断後の手動再開でフルアクセス↔標準を検証する。起動・turn・キュー設定は本番関数から生成する。
  旧パラメータでは追加先・一時フォルダへ書ける対照実験も含める。
  fixture のプロジェクト信頼は事前登録し、権限変更で設定ファイルが書き換わらないことを byte 比較する。
  Windows は別途確認する。

## Status log

- 2026-09-18: 実機で ListSessions の承認カード欠落を確認。利用者から会話権限 UI の追加依頼。上記方針で修正・実装。
- 2026-09-18: `mise run check` 成功（native 270 passed / 4 ignored、UI 109 passed、Clippy・型検査・bundle）。追加の実 Codex smoke test も成功し、一時案件で 2 回の MCP 承認を経て ListSessions → CreateSession と空セッションの保存を確認。追加後の Clippy も成功。Chrome で 4 選択肢・保存失敗・適用状態・MCP 承認応答を確認。修正版を署名して起動済み。GFP 実画面での利用者による確認は未実施。
- 2026-09-18: 利用者の実画面で、青葉様邸の積算セッション作成・図面 4 冊の登録・保存後の再取得を確認。MCP 接続経路の実機確認は完了。権限切り替えと送信後の適用表示は、実機確認結果の報告待ち。
- 2026-09-21: 開発再開。PR #109 の Rust / Web CI 成功を確認。権限変更の差分レビューを開始。
- 2026-09-21: レビューで、案件切替直後・attach 応答前に前案件の権限を操作できる不具合を Chrome で再現。切替と同時に権限表示・保存待ち状態を失効させる修正を追加。
- 2026-09-21: 修正後の Chrome 回帰確認で、切替先の状態受信前は操作不可・前案件の遅延通知も無視・切替先の会話 key でのみ変更送信、を確認。UI bundle・型検査・109 テストが成功。
- 2026-09-21: Moody Blues レビューの残存重要指摘なし。`mise run check` は native 270 passed / 5 ignored、Clippy・型検査・UI 109 テストを含め成功。GitHub Actions の利用上限のため、CI 相当チェックをローカルへ移す運用を追加。
- 2026-09-23: 利用者の GFP 実画面で 4 種の権限切替（承認を求める / 標準 / 代わりに承認 / フルアクセス）と送信後の適用表示を確認、問題なし。`mise run ci-rust` 成功（gfp-estimate-core fmt 必須チェック OK、test 152 / 141（2 ignored）/ 148（9 ignored）passed・失敗 0、release build OK。全体の整形差分は CI と同じ警告のみ）。GitHub Actions の直近 3 commit の FAILURE はジョブ未起動（steps=0、利用上限）でありコード失敗ではない。これで Draft 解除条件が揃ったため nightly へ統合する。
- 2026-09-29: 利用者から「フルアクセスでも MCP の承認が出る」「今回だけ以外の許可が欲しい」。フルアクセス時の積算 MCP 自動許可と、カードの「この会話では許可」（persist=session）を追加。実 Codex で両方を確認。標準の書き込み先に個人設定が合算される差異を記録。
- 2026-10-27: B6。0.164.0 で個人設定の合算と旧会話の再開による復活を実ターンで再現。
  プロセス設定・runtimeWorkspaceRoots の置換・一時フォルダ除外を実装し、実書き込みの RED→GREEN を確認。
  受理設定を確認できない場合は会話を開始しない。UI を「適用済み設定」に変更。MCP 境界は B7 として残す。
- 2026-10-27: 独立レビューで、標準選択後も待機入力が前 turn のフルアクセスを継承する経路を再現。
  追加・再開前の設定確認を実装し、確認できない場合は送信しない回帰試験を追加。
