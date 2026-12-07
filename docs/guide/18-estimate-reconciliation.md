# 18. 図面・工事範囲・明細を照合する

> **Related**: [spec 18](../spec/18-estimate-reconciliation.md)、[design 18](../design/18-estimate-reconciliation.md)

図面を読んだ事実と、見積に含める判断を出典付きで残す。図面に機器名があっても、
範囲や明細への対応を自動で決めない。読取記録がない部分の網羅性は、この照合では判断できない。

## 読んだ内容を記録する

GetSessionで資料IDとrevisionを確認し、GetExtract / IndexSheets / ExtractTable / RenderRegionで読む。
UpdateSessionのpatchにreconciliationを渡す。以下は架空の例で、資料ID・ページ・読取内容は
実際に確認したものへ置き換える。RenderRegionのsource_refをsourceへ渡せる。

```json
{
  "reconciliation": {
    "action": "add",
    "expected_revision": 1,
    "name": "ホイストクレーン本体",
    "drawings": [{
      "source": {"document_id": "GetSessionで確認した資料ID", "page": 3, "drawing_no": "A-030"},
      "method": "vision",
      "text": "平面図に2.8tホイストクレーンの記載",
      "certainty": "clear"
    }]
  }
}
```

読取方法はtext / vision / manual、不確かな読取はcertainty=uncertainにする。
応答とGetSessionのreconciliationに対象のIDが返る。

範囲表を読んだらaction=updateとそのidを指定し、scopeに
`{"reading": 読取と出典のobject, "status": "blank"}`の配列を入れる。
statusはincluded / excluded / blank / not_listed / unreadable。
未読ならscopeを記録せず、表の空欄と区別する。not_listedには確認した表の範囲をtextに残す。
空欄や記載なしだけで別途とは決めない。

## 明細との対応と工事範囲を確認する

既存明細の内容を確認し、action=updateでitem_idsに対応する明細IDの配列を渡す。
「クレーン梁」と「クレーン本体」のように同じ語を含む別の対象を対応させない。
未計上なら範囲と計上内容を確認してAddItemした後、作成した明細との対応を記録する。
item_ids=[]で対応を外せる。

範囲を確認した場合はdecisionにscope=included/excluded、空でないreason、資料がある場合の
sourcesを指定する。口頭等の確認ならsources=[]とし、reasonに誰と何を確認したかを残す。
別途の理由を確認できれば、図面の実体との併存の指摘は解除できる。
別途なのに対応明細が残っている場合は、計上範囲の確認が続く。decision=nullで確認を外せる。

全ての変更で、最新のGetSessionのrevisionをexpected_revisionに指定する。
古い場合は読み直して変更を組み直す。drawings / scopeを書き換えると以前のdecisionは外れる。
同じ更新でdecisionを明示した場合は、その読取に対する新しい判断として保存する。
対象名やdrawingsを変えた場合は明細の対応も外れる。確認後にitem_idsを記録し直す。

## 再確認と取り消し

明細の工種・名称・仕様・単位・出典を変えた場合、以前の対応は再確認になる。
内容を確認し、同じitem_idsをもう一度指定すると現在の明細との対応を記録できる。
数量・単価だけの変更では対応を維持する。数量の不足や単価の確度は既存の別チェックで確認する。

資料を外すと、影響する記録数がDeleteDocumentのaffected_reconciliationに返る。
読取記録は残り、参照切れの指摘が出る。正しい資料を束ね、drawings / scopeの出典を訂正する。
記録自体が不要なら、action=deleteとid、expected_revisionでその一件を取り消す。

sessions.jsonはv6になるため、手元配布時はgfp-appとgfp-estimateを同じ版へ揃える。
古いアプリで開けなくなっても、保存版の数字を手で下げない。
