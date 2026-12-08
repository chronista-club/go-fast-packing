# 19. 積算へ登録しない比較用 PDF の読取

> **Status**: Draft
> **Related**: [`ARCHITECTURE.md`](../ARCHITECTURE.md)、[`design/29-estimate-documents.md`](29-estimate-documents.md)
> **対象**: `crates/estimate/gfp-estimate/src/estimate_session/`

## 目的と境界

人見積・答えキーを `AddDocument` で束ねると、独立積算の `documents` に比較対象が混入する。
既存の Box 取得が置く `GFP/reference/<file_id>/<filename>.pdf` を、登録せずに読む入口を設ける。
独立積算を終えてから比較し、人見積に合わせた数量・単価の校正は行わない。
差分は数量・仕様・工事範囲・見積時点を揃えて判断し、人見積を常に正解とは扱わない。

新しい入口はローカル stdio と接続済み案件を必要とする。
HTTP、案件未接続、未取得ファイルはエラーにする。今回の安全なファイル読取は Unix 向けで、
それ以外の OS では未対応として拒否する。ダウンロード・既存資料の移動・セッションへの登録は行わない。
既存 AddDocument / CreateSession の汎用入力契約や、既存セッションの資料は変更しない。

## MCP の契約

| ツール | 入力 | 出力 |
|---|---|---|
| `ExtractReferenceTable` | reference_path, page, 任意の領域と expected_sha256 | table, reference, hint |
| `RenderReferenceRegion` | 上記と任意の dpi | PNG と reference / dpi / cropped / bytes |

`reference_path` は案件を基準とした `GFP/reference/` 配下の PDF 相対パス。
絶対パス・空のパス要素・`.` / `..`・バックスラッシュ・制御文字・シンボリックリンクを拒否する。
ページは1始まりで、Popplerのsigned int上限（2147483647）まで。範囲外は呼出し前に拒否する。
領域は左上原点の0–1比率で、4座標すべてを指定するか、すべて省略する。
部分指定、逆転、空領域、非有限値、範囲外は拒否する。dpi は既定150、72–300に制限する。

`reference` は `path / sha256 / page / region / comparison_only: true` を返す。
表ではセルの外接矩形、画像では要求した領域を返す。全ページ画像の region は null。
`document_id` や `source_ref` は返さず、明細の `sources` と混同させない。
比較記録の保存機構は追加せず、読んだ箇所と差分を会話や既存の比較記録へ残す。

表は既存の text 層・座標クラスタリングを使う。`suspect_decimal`、文字化け、空表は
画像で補読する。前の `reference.sha256` を `expected_sha256` に渡すと、版の変化を拒否する。
新しい OCR や自動での数値確定は追加しない。

## ファイルの寿命と副作用

metadata で通常ファイル・未取得状態を確認し、案件ディレクトリの fd から各要素を
`openat` + `NOFOLLOW` で辿る。親や末尾が検査後に symlink へ置き換わっても追わない。
開いたファイルについても通常ファイル・未取得状態を検査する。macOS の未取得判定は
既存の `SF_DATALESS` 判定を使い、暗黙ダウンロードを避ける。他 OS のクラウド placeholder 検出は未対応。

最大256 MiBを64 KiBずつ私有の一時ファイルへ写し、その同じ bytes からSHA-256を計算する。
サイズとファイルの更新情報を読取前後で確認する。表抽出・画像化はその一時ファイルを使う。
一時ファイルはPDFの blocking job が所有し、成功・失敗とも作業終了時に削除する。
既存のPDF処理枠（4並列・応答120秒）とPopplerコマンドの制限を使う。
取消時に応答を止めても、一時ファイルと枠は実作業の終了まで保持する。

`sessions.json`、`sources.json`、原本ストア、納品台帳を操作せず、`SessionChanged` も通知しない。
元のPDFは読み取りだけで、数量・単価・revision・pinに変更を加えない。

## 検証

実際のJSON-RPC経路で表とPNGを取得し、内容・領域・ハッシュを確認する。
同じ呼出しの前後でセッション・台帳・PDFのbytesとイベントの無通知を比較する。
案件外パス、symlink（親・末尾・案件内へのリンク）、異なる版、欠落・空・過大ファイル、
未取得判定、無効なページと領域を拒否することを確認する。
未取得判定はmetadata分類の差し替えで検証し、実File Provider上の未取得ファイルの観測とは区別する。
実PDFの写しを隔離した案件で読んだ結果と、配布アプリからの利用確認も分けて記録する。

## Status log

- 2026-10-27: A2のteam-bレビュー後、ユーザーのGOでA3へ着手。MCPの5テストが
  未登録ツールで失敗することを確認してから、表・画像の2入口と一時読取を実装。
- 2026-10-27: 追加9テストを含めサーバ178件成功（外部DB等の既存11件はignore）、
  fmt・通常設定のClippy・ビルドが成功。依存先込みの `-D warnings` は変更対象外の
  gfp-programの既存13警告で失敗し、今回追加したコードにClippyの警告はない。
  人見積PDFの写しを隔離した案件で実stdio MCPから読み、表・全ページ画像・領域画像と
  SHA-256の一致、異なる版の拒否を確認。明細入りセッション・資料台帳・納品台帳・PDFを
  含む5ファイルのbytesとセッション応答は読取前後で一致した。元PDFも変更なし。
  配布アプリへの反映と実File Providerの未取得ファイルでの確認は未実施。
- 2026-10-27: team-bのレビューで、巨大なページ番号がPopplerで別ページとして成功する
  不具合と、比較手順が独立積算の補完・確認より前にある不整合を検出。
  両ツールの実MCPテストがu32::MAXで失敗することを確認し、ページ引数の上限を検査する。
  比較手順は補完・確認の後へ移し、対応する積算士スキルにも開始条件を明記する。
