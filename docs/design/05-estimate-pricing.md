# 採用単価と数量確度

2026-09-30。Creo の「積算単価を差し替え可能なパラメータとして管理する」と
「中央町案件：不明単価は過去単価を仮採用する希望」を受けた初回実装。

## 契約

`SessionItem.quantity_confidence` と `price_basis.confidence` を独立させる。
従来の `confidence` は両方を合わせた値（仮置き > 推定 > 確定）。数量だけ確定しても
CSV の要確定リストから外れない。旧形式の行は従来の確度を保ち、分離形式へ編集した時点で
根拠なしの単価は未設定扱いとする。0円と未設定は同じではなく、状態は根拠で表現する。

採用金額は既存の `unit_price` / `base_price` が正本。`price_basis` はその金額に対応する
根拠のスナップショットで、kind（default / historical / supplier / manual）、confidence、
source、version、region、quoted_on、spec、scope、original_quantity、valid_until を持つ。
source と version は必須。日付は YYYY-MM-DD、元数量は正の有限数。default / historical を
confirmed にはできない。業者回答の適用条件と期限の確認は積算士が行う（自動地域補正はしない）。

数量・単価・基本料から金額を決定論的に再計算する。単価の差し替えは数量を変更しない。
単価・基本料・仕様・単位を変更して根拠を同時に渡さなかった場合は旧根拠を外す。
数量・仕様・単位を変更し数量確度を同時に渡さなかった場合は数量を推定へ戻す。
この無効化は分離形式の行に適用する。旧クライアントの `confidence` 編集では分離済みの
数量・単価確度は上書きできない。

保存形式は sessions.json v5。旧版のバイナリによる未知キー消失を版ガードで防ぐ。
新しい gfp-estimate と gfp-app を同時に配布する。旧データの金額・確度は自動変更しない。
初期積算は内蔵単価の採用版を保存する。CSV は既存11列を保ち、備考へ数量・単価確度と
単価根拠を日本語で付記する。API・MCP・画面にも構造化した根拠を渡す。

## MCP で差し替える

図面で数量が確定したら `UpdateItem` の patch に `quantity_confidence: "confirmed"` を渡す。
過去単価を仮採用する例（値は説明用）：

```json
{
  "unit_price": 24000,
  "price_basis": {
    "kind": "historical",
    "confidence": "assumed",
    "source": "過去案件の業者見積・コンクリート明細",
    "version": "回答1",
    "region": "群馬県",
    "quoted_on": "2026-04-15",
    "spec": "対象仕様を記載",
    "scope": "材料のみ",
    "original_quantity": 50
  }
}
```

回答が届いたら unit_price / base_price と price_basis 全体を一緒に置換する。
kind=supplier とし、条件が適合していることを確認した場合に confidence=confirmed。
変更前後の金額・総額・差額は GetSession で確認する。

## 運用と残る範囲

共通積算ルールは実務の標準方針とし、案件固有・会話中のユーザー指定に応じて調整する。
数量は原則図面から拾うが、参考資料からの転用を指定された場合は出典・条件差・未照合範囲を
記録して進める。未確定値があっても合意した概算提出は可能。業者確認済みと仮採用は区別する。
ユーザー編集済みの
`rules/estimate.md` は上書きしないため、既存環境へのルール反映は別途必要。

今回の保存単位は各明細の採用値と根拠。案件を横断する編集可能な共通単価台帳、
候補検索・一括適用・回答履歴の専用UIはまだ無い。内蔵デフォルトは既存の定数表を使う。
採用値は参照ではなくコピーなので、将来台帳を更新しても既存の見積を勝手に変えない。
実案件への値入れ、稼働中のローカルMCP差し替え、live配布はこの実装と別の操作。
