# Box Drive 案件フォルダ

2026-11-04: サイドバーの一覧・資料探索・案件を開く操作は、Box Driveの
`~/Library/CloudStorage/Box-Box/案件`（または任意の設定パス）を直接参照する。
`GFP_BOX_DRIVE_ROOT` で開発時のルートを変更できる。接続先選択UIは未実装。
BoxのクラウドAPI・CLIによる資料コピーは通常の案件導線から外した。

## 一覧と資料探索

`box` IPC はルート直下の案件フォルダを返す。`boxbrowse` は `drive:` に続く
ルート相対パスを受け、ファイル・フォルダを返す。数値の旧Box IDは受け付けない。
隠し項目・シンボリックリンクは一覧に出さず、ルート外のパスやリンクの参照も拒否する。
未接続のルートを自動作成しない。失敗は空一覧と区別する。
古いrequest_idの応答は反映せず、更新失敗時はサイドバーの前回一覧を保持する。

中央のBoxDiscoveryで階層を辿り、現在のフォルダ内を名前・種類で絞り込む。
資料の「Finderで表示」は `boxreveal` IPC でルート内の項目を検証して表示する。
資料探索だけでは案件登録・資料コピーをしない。

## 案件を開く

ルート直下の案件を選んで「作業案件として開く」を押す。
下層の資料を見ているときも、その案件フォルダを開く。
案件ルート自体・案件内のサブフォルダは作業案件として登録できない。

`boxopen` → Box Drive上の案件を検証 → ProjectStore登録/再利用 → attach。
資料は案件フォルダから直接読み、積算・資料台帳・タスク履歴は `<案件>/GFP/` に保存する。
同期はBox Driveの責務。アプリはクラウドへの同期完了を判定しない。
既存project.kdlのID・名前を採用し、KDL正本が無い既存案件は上書きせずエラーにする。
同じIDが別のパスで登録済みの場合も、別コピーを開けたと誤報せずエラーにする。

## 既存ローカル案件の引き継ぎ

旧 `~/Library/Application Support/works.gfp.app/box-cases/<folder_id>/` は
削除可能なキャッシュではなく作業成果なので、自動削除・自動上書きしない。
移行はBox側のGFPの有無・内容を照合し、コピー上でKDL正本とデータ保全を検証してから行う。
保存先の切替時はアプリを停止し、既存成果を保全してマシン側の案件パスを更新する。
旧Box受領メタデータは由来の記録として残す。表示中の保存先が現在の正本である。
Box側とローカル側に別々の成果がある案件は、自動統合しない。

既知の人見積を独立積算から隔離する作業は、Box Driveを直接使う場合も必要。
フォルダ内の資料を自動的に図面と判定したり、旧コピー時の隔離済み状態を仮定しない。

## 検証

- `cargo test -p gfp-app --lib`（ルート境界、未接続、既存KDL、旧JSON拒否、登録先照合）
- `cd apps/desktop/ui && bun test src/workspace`（階層移動から案件を開くUI動作）
- `node apps/desktop/ui/scripts/test-box-case-open.mjs`（実WKWebView・疑似IPC）
- 実Box Drive上の一覧、案件の保存先、既存積算の読込は通常アプリで別途確認する。

- 2026-11-04: レビューでWindowsの既定root・階層ID・ファイル表示のMac固定を修正。
  Windowsはhome/Box、macOSはLibrary/CloudStorage/Box-Boxから開発案件rootを探す。
  GFP_BOX_DRIVE_ROOTで変更可能。項目IDはOSに依存しない/区切り、表示はExplorer/Finderへ分岐。
  rootと起動コマンドをRED→GREEN、下層IDの再解決を回帰検証。Windows実機は別確認。
  Windows既定位置の根拠: https://support.box.com/hc/en-us/articles/360043697454-Configuring-the-Default-Box-Drive-Folder-Location-Windows-Only
