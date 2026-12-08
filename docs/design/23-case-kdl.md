# 23. KDL専用の正本保存

> **Status**: Implemented — 通常I/OはKDL専用。明示変換はdesign 30
> **Related**: spec/guide 23、design 22、設計記録
> **対象**: `crates/formats/gfp-case-format/`、`crates/integrations/gfp-case-store/`、`crates/estimate/`、`apps/desktop/native/src/`

## 構成

`gfp-case-format` は `club-kdl` のASTと既存serdeモデルの間を変換する純粋な層。
`gfp-case-store` は案件境界、排他、原子的保存、案別参照を所有する。
estimate-coreはformatだけに依存し、ファイルI/Oを持たない。
nativeとestimateのreader/writerは共通の `CaseFile` を使う。

## 文書形式

root名は `gfp-sessions` / `gfp-sources` / `gfp-project` / `gfp-box-source` / `gfp-tasks` /
`gfp-preferences` / `gfp-echoes`。KDL表現の版はrootの `version=1`。
積算の分割索引は `version=2` を使う（[design 26](26-session-kdl-references.md)）。
CaseFileが参照を検証・展開してから、以下の単体文書codecへ渡す。
内部モデルのschema版（積算は `gfp_case_format::SESSIONS_VERSION`、資料は `SOURCES_VERSION`）は文書内の `version` フィールドとして保持する。
Projectは現行モデルのフィールドをそのまま持つ。

```kdl
gfp-sessions version=1 {
    version 6
    sessions type="object" {
        s1 type="object" {
            id "s1"
            revision 3
            items type="array" {
                item type="object" {
                    quantity 1.5
                    unit_price 75000
                    note #null
                }
            }
        }
    }
}
```

objectはフィールド名の子ノード、arrayは順序付きの `item`、scalarは引数にする。
空object/arrayも `type` で区別する。JSON値はserde境界でのみ使い、文字列として埋め込まない。
整数をf64へ経由させない。
未知のKDL版・型・プロパティ、重複フィールド、非有限実数はエラー。

## 読取・保存

通常の読取・保存はKDLだけを扱う。通常I/OのJSONデコーダと移行CLIは持たない。
2026-11-06から、案件を開く際の明示的な初期化・変換を[design 30](30-sidebar-drive-setup.md)で扱う。
既存のJSON・移行記録・初期KDLバックアップは変更せず、通常の読取・保存から切り離す。
新規保存時にJSONパスや移行記録は作らない。

現在のKDLがあれば、その構文・版・モデル・参照先を検査して読む。
KDLが無い場所に旧データが残る場合は、新規初期化せずエラーにする。
未完了の旧切替ディレクトリが残る場合も、自動復旧せずエラーにする。
破損正本からバックアップへのfallback、読取失敗後の空保存は行わない。

読取は非待機の共有lock、保存は排他lockを取る。既存KDL writerと同じlock identityを保持する。
FileLock guardで明示解除し、forkでfdが継承されても操作終了後に排他を残さない。
単体KDLも案別参照KDLも同じCaseFileで扱い、保存は原子的に公開する。
案件ディレクトリが無いときに再作成せず、案件境界とsymlink検査を維持する。
Windowsの実行時検証・電源断時の永続性検証は未実施。

## 呼出元

- estimate store: 既存プロセス間lockとrevision更新を維持。JSON/KDLを同じidentityへ揃える。
  open/getは派生flagをメモリ上で引き直し、読んだだけでは保存・退避しない。
- native snapshot: 同じ読取時点から工程と積算表示を作る。完全な積算モデルが読めれば
  共有coreでflagを引き直す。旧版の部分集合読取は維持する。
- ProjectStore: 読めない案件を新規Projectで上書きせず、旧Library配置へ黙って戻さない。
  保存に失敗した案件をavailableとして表示しない。
- アプリ設定・Echoes・Box受領記録・タスク: 同じCaseFileで読取と保存を行う。
  タスクのrevision排他と4 MiB上限を維持し、読込上限はKDLの構文解析前に検査する。
- MCP注入: `GFP_ESTIMATE_STORE_PATH` は `sessions.kdl` を渡す。
- Box登録: `ProjectView.available` と実際の保存先で判定する。
- 廃止したCLI引数は、GUI・認証・サーバを起動する前にエラーにする。

## やってはいけない

- 既存のバックアップを削除しない。今回の廃止対象は製品の旧JSON対応コードである。
- 未完記録を無視したfallback、破損正本の自動隔離後の空保存、競合ファイルの上書きをしない。
- 全モデルをf64やJSON文字列へ丸めない。外部ツール設定や会話の追記ログまで一律変換しない。
- fixtureで成功したことを実案件適用、Windows実機、稼働アプリの確認済みと言わない。

## Status log

- 2026-10-30: 形式とI/Oを2crateに分離し、3正本とMCP/native readerを接続。
  故障注入で中断再開、旧writer競合、破損、未知版、境界外参照を検証するテストを追加。
  実案件は変更せず、CLIの検証・適用入口を追加した。
- 2026-10-30: ユーザーの範囲拡張により、Box受領・タスク・アプリ設定・Echoesも追加。
  レビューで検出したBox登録判定と旧MCPへのKDLパス注入を、失敗する回帰テストから修正。
  再検証で、子プロセスに継承されたfdによるロック残存を決定論的に再現して修正。
  タスク引継ぎpromptもKDL優先・旧JSON互換へ更新した。PDF取消テストの開始通知は
  完成JSONを原子的に公開し、存在確認と書込途中の競合を除いた。

- 2026-10-31: 積算v2と既存工程の同時読取が実アプリの再起動時に競合したため、読取を共有lockへ変更。
  JSON/KDLの同時読取、writerの排他、継承fdが残った場合の明示解除を回帰テストで確認する。

- 2026-11-04: 通常のJSON読書き互換を廃止。明示移行と原本保全、旧writer拒否境界は維持する。
  `club-kdl` 0.17へ追随。compose / editは未使用で、分割保存・参照解決は後続の設計とする。
- 2026-11-04: design 26の積算案別保存を追加。文書版2の索引とpartsをCaseFileで解決する。
  単体KDLの読取、移行時の原本バイト保全、共通lockを維持する。

- 2026-11-04: ユーザー指定により旧JSON対応コード・移行導線を廃止。バックアップは保持する。
  新規保存はKDLのみ。既存バックアップに依存しない読取・保存、旧データのみの場所での
  初期化拒否をRED→GREENで検証。過去の切替手順の記録は履歴であり、現行仕様ではない。

- 2026-11-06: ユーザー指定により、開く際の明示変換をdesign 30で追加。通常I/Oのfallback廃止は維持し、案件準備中の全体停止印をCaseFileで検査する。
