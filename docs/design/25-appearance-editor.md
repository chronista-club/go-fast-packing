# 25. Creo Editorとネイティブ外観保存

> **Status**: Draft
> **Related**: spec 25、guide 25、design 23、設計記録、設計記録
> **対象**: `apps/desktop/appearance-fields.json`、`apps/desktop/ui/src/shell/components/AppearanceEditor.tsx`、`apps/desktop/native/src/appearance.rs`

## Editorの寿命

Editor Host 0.11.0の公開Provider / Layerを使用する。本体のProviderは外観を適用するcontrollerとショートカットを持ち、Layerを表示しない。通常画面とチャットはProviderの外に置き、名前付き外観とテーマIDをkeyとしてcontrollerだけを再生成する。Hostの相対色相調整がテーマの基準色を保持するため、テーマ切替では旧instanceのinline値を除去してから基準色を取り直す。

別のtao Window / wry WebViewで `AppearancePanel` を表示する。同じHTML bundleを使い、nativeのinitialization scriptで専用entryを選ぶ。操作窓はApp・Chatをmountせず、外観操作だけを送れるIPC handlerを持つ。Window IDを照合し、破棄済みの旧窓からのイベントを無視する。Editorを閉じる操作はEditorだけを破棄し、本体のCloseRequestedだけでevent loopを終了する。既存の窓へのopenは前面化する。

Providerが登録する全体調整項目に、文字色と主・副アクセントの直接調整を加える。登録項目の名前・型・保存可能な数値範囲は `appearance-fields.json` をUI/nativeで共有する。component discovery、Console API、URL同期、Editor Linkは有効化しない。任意CSSや外部入力の評価を保存経路へ持ち込まない。

Editorは手動で開く。業務画面はEditorの開閉に関係なく通常操作できる。閉じる・Escape後も、保存前の調整は本体のテーマ別下書きとして保持する。再起動は保存済みの調整だけを復元する。

設定ボタンとCtrl+Shift+Eは同じ開閉状態へ同期する。窓のタイトルは「GFPエディタ」とし、本文の重複ヘッダ・閉じるボタンは置かない。パンくずは「GFPエディタ / 外観」とする。最初に開いている「アプリ全体」パネルに、4テーマのラジオ選択を横一列に置き、その下に `color.surface.bg.base` の色選択・色コード入力を置く。並ぶ「ヘッダ」パネルは `color.header.background` を扱い、案件名・ツール切替の `.app-header` だけへ `--gfp-header-background` を適用する。未指定のCSSはアプリ全体の基調色へfallbackし、タイトルバーは対象外とする。色入力と復元は共通部品、保存・失敗表示は各パネルの下で共用する。文字サイズなど他の調整UIは表示しない。保存済みの外観と本体のテーマ別下書きはテーマ選択・開閉でも保持する。

## 状態とIPC

名前付き外観とベーステーマの組ごとに `saved` / `draft` / `loaded` / `pending` / `error` を持つ。保存payloadは送信時のdraftのコピー。保存応答はsavedだけを更新し、その後に編集されたdraftを置き換えない。

この正本は本体側だけが持つ。`appearance_window` IPCで操作窓がreadyを通知すると、nativeが最後のsnapshotを返す。操作は `set` / `reset_field` / `save` / `restore` / `reset` / `reload` のintentと、操作窓の `client_id` / 連番 `seq` / `theme` / テーマ選択世代 `epoch` を送る。本体は受理した連番をackとして返し、異なるテーマ・世代の操作を適用しない。同じテーマへ戻った場合も世代が異なるため、旧操作は復活しない。`reset_field` は登録された単一項目をinitialへ戻し、保存payloadから除く。ヘッダのinitialは未指定の空値で、CSSのfallbackとEditorの色見本が現在の全体背景を参照する。空値は色として保存せず、保存状態への復元もキーが無ければ `reset_field` を使う。

テーマ選択は `choose_theme` intentの `theme_id` を本体で4種に検証し、既存の `set_theme` 保存経路へ委譲する。外観値の読込とは独立して選択できる。snapshotの `themeSaving` / `themeError` で保存中・失敗を操作窓にも表示する。テーマは選択時に保存し、背景色は明示的に「外観を保存」することをUIで区別する。背景の編集は既存の外観controllerとファイル契約を使う。

本体からのsnapshotは単調増加の `version` を持つ。操作窓は古いsnapshotを無視する。未ackの連続入力をsnapshotの上へ重ねて表示し、途中の応答で手元の入力を巻き戻さない。テーマ・世代が変わると旧入力を破棄する。保存・再読込は本体の状態機械へ委譲し、操作窓からファイル保存IPCや Agent への送信IPCを直接受け付けない。色選択は共通の `OklchColorInput` でL/C/HのスライダーとHEX欄を表示する。Culori 4のconverterで読取り、sRGB外のHEX見本だけclampChromaで近似する（[API](https://culorijs.org/api/)）。Canvasやnative color inputは使わない。開閉・読取・HEX表示だけでは元の値を書き戻さない。スライダー操作はOKLCH literalを送り、透明度を保持する。6桁HEX入力は不透明sRGBとして反映し、途中入力・不正値はローカルに留めて保存を無効にする。背景復元では不正な途中入力も解除する。

`appearance/get|save` は `preset`・`theme`・`request_id` を要求し、`gfp:appearance` で同じ3識別子と `values` または `error` を返す。アプリ内の単一workerでI/Oを受信順に処理する。UIは一致する未完了要求だけを受け付ける。読込完了まではEditorの項目を表示せず、保存も無効にする。10秒で結果未確認を表示し、自動再送はしない。保存結果が不明な場合は再読込で確認できる。

## 名前付き外観と保存契約

起点: 設計記録。`default` は「必要なタイミングで現在のAppの外観を上書き保存する」という裁定。自動追随する特別枠にはしない。

`GFP_APP_SUPPORT_DIR/appearance/presets.kdl` に `{version:1, selected, presets:{name:{theme,themes:{baseTheme:values}}}}` を保存する。root kindは既存と同じ `gfp-appearance`。名前はファイルパスにしない。1〜48文字の小文字ASCII英数字・`-`・`_`、最大100件、全体1MiBまで。

既存の `appearance/<baseTheme>.kdl` は `{version:1,values}` のまま読み、削除・書換えない。一覧がまだないときだけ4テーマの旧保存値を読み取り、`fuji`・`default` の初期値として提示する。一覧の読取だけでは書き込まず、最初の明示的な作成・選択・保存で一覧へ複製する。旧値が壊れていれば初期化せずエラーにする。

`list` は保存名とその保存時のベーステーマ、最後の選択名を返す。`create` は現在のテーマと送信時のdraftを新規名で保存し、その名前を選ぶ。重複名はエラー。`select` は選択名だけを更新する。`save` は対象名・対象ベーステーマの値と、その名前の保存時テーマを更新し、選択名は変えない。全更新は `CaseFile::transaction` の同じ排他内で既存モデルを検証して更新する。未知の版・キー・テーマ・登録項目・不正色を保存しない。初回後は旧ファイルを再取込しない。

本体は一覧要求を直列化し、要求IDの一致した応答だけ採用する。作成・選択成功の確認前は表示名を変えない。作成時のsnapshotを新しい名前の保存値にし、送信後の追加編集は元の名前のdraftに残す。`update_default` intentは現在のsnapshotを `default` へ `save` し、表示名を変えない。既にdefault側に未保存の編集があればdraftを残し、savedだけ更新する。未編集なら新保存値を表示する。

ベーステーマの選択と起動時のベーステーマ復元は既存の `set_theme` / settings経路を保つ。名前を切り替えると、その名前の手元のベーステーマ（未操作なら保存時テーマ）を同じ経路で選ぶ。起動時は最後のベーステーマと選択名の組で復元する。テーマ保存失敗は従来どおり画面で知らせる。名前付き外観の保存とsettings保存は別のI/Oであり、単一トランザクションではない。

snapshotの `preset` と `epoch` は同じベーステーマ間の名前切替でも変わる。古い窓操作はepochで拒否する。保存応答は対象の名前とテーマのsavedだけを更新し、別名や送信後のdraftへ混ぜない。一覧の失敗と個別値の失敗を別表示し、再読込を可能にする。10秒の結果未確認でも自動再送はしない。

## 依存パッチ

0.11.0は `typeof localStorage` をtryの外で評価するため、opaque originのWebViewではSecurityErrorでProvider/Layerの生成が止まる。`apps/desktop/ui/patches/` のBun patchで、fieldとpanel位置のstorageアクセスを既存try/catch内に収める。APIや保存方式は変更しない。App DOMテストはlocalStorage getterがSecurityErrorを投げる条件で実行する。上流修正版への更新時には同条件のテストを通してパッチを除去する。

## やってはいけない

- テーマ切替のためにApp全体をremountしてチャット入力を捨てない。
- 読取エラーを空設定として保存しない。保存応答で新しいdraftを置き換えない。
- 保存対象外のEditor項目を黙って保存済みと表示しない。依存更新時は登録項目と保存manifestを照合する。
- ブラウザlocalStorageをネイティブ外観の正本にしない。
- 操作窓にAppやChatをmountしない。全ウィンドウのCloseRequestedをアプリ終了として扱わない。

## Status log

- 2026-11-01: 設定からの開閉、テーマ別プレビュー・保存・復元、失敗通知を実装。Editor Hostのopaque origin修正を依存パッチとして保持。
- 2026-11-01: Editorを独立ウィンドウへ移し、本体の正本とintent/snapshotで同期。連続編集・テーマ世代・窓の寿命を分離。
- 2026-11-01: GFPエディタのヘッダ・パンくず・折りたためるアプリ全体パネルとテーマ選択を追加。利用者の回答に従い、既存の細かな調整は画面から外してテーマ選択だけにした。保存済みの外観は保持。

- 2026-11-02: 画面レビューに従い、nativeタイトルと重複する本文ヘッダを削除。4テーマを横一列のコンパクトなラジオ選択に変更。閉じる操作はnativeボタン・Escape・ショートカットを使う。
- 2026-11-02: アプリ全体の背景色を調整・保存できるUIを追加。未ack入力の保持、背景だけの復元、保存・読込エラー表示を既存のintent/snapshot契約へ接続。
- 2026-11-02: ヘッダ背景パネルと単一項目の指定解除を追加。全体背景への追従と独自色を分離し、共通の色入力・保存操作で扱う。

- 2026-11-02: 全体・ヘッダにOKLCHピッカーと6桁HEX入力を追加。広色域のsRGB近似表示、既存透明度、途中入力と復元を扱う。

- 2026-11-04: サイドバー背景パネルを追加。`color.sidebar.background` を共有manifestに登録し、`.sidebar` だけへ `--gfp-sidebar-background` を適用する。未指定は従来の `--color-surface-bg-subtle` へfallback。色見本も保存済みのパネル背景調整またはテーマ初期値を参照し、指定解除はキーを保存payloadから除く。OKLCH/HEX・単一項目復元・テーマ別保存は共通経路を使用する。

- 2026-11-06: `fuji`・`default` を含む名前付き外観、作成・切替・明示上書き、defaultへの現在値コピーを追加。旧KDLを保全し、一覧を独立したCaseFileとして保存。
