# 14. Blueprintと案件正本のKDL依存

> **Status**: Active — Blueprintと案件正本はclub-kdl 0.17、Unisonの内部依存は現行版を維持
> **Related**: 設計記録、[GFP Blueprint](../GFP-BLUEPRINT.md)

## 更新する境界

GFPが直接使う `club-kdl` を0.8から0.14へ更新する。
`cad-core` のderiveと、`cad-gltf`・`cad-mcp`・`gfp-estimate` の
`from_str` / `to_string` / `to_string_pretty` が対象になる。
これらの呼び出し方は0.14でも使えるため、GFP側の型やAPIは変更しない。

0.14は独自のKDL v2パーサーとwriterを使う。書き出し時の字下げ・空白は変わるが、
Blueprintのフィールド定義は維持する。制御文字のエスケープと、任意項目に明示された
`#null` の読み込みは上流の修正を取り込む。

## featureとUnison

`compose` と `kdl-rs` は有効にしない。ファイル合成やkdl-rsのASTとの直接変換は
GFPのclub-kdl呼び出しでは使わない。`gfp-program` のdesign-spec解析と
`gfp-estimate` のmulti-group抽出が使う `kdl` crateは引き続き別の依存として保持する。

通信側の `club-unison` はlock済みの1.5.0を維持する。この公開版が内部で
`club-kdl ^0.8` を要求するため、lockfileには0.8.0と0.14.0の両方が入る。
GFPとUnisonの境界はJSONのrequest/eventで、KDLのtraitやASTを受け渡さない。
Unisonのメジャー更新を同時に行わず、公開版が0.14へ追従した時点で統合を検討する。
2026-10-14時点のUnison最新版2.0.0も `club-kdl ^0.12` を要求しており、
それへ更新するだけでは単一化できない。

## 検証する契約

- 制御文字を含む案件名をKDLへ書き出し、同じ文字列として読み戻せる。
- `Option`のpropertyとchild argumentにある `#null` を未設定として読める。
- 既存Blueprint、multi-group抽出、不正入力の400応答を維持する。
- 住宅サンプルのKDL往復、派生物のgolden、Unisonの案件操作を検証する。

Rustのビルドにはclub-kdl 0.14のMSRVである1.95以降が必要。
性能倍率は上流の計測であり、GFPでの実測値として扱わない。

## やってはいけない

- `kdl` crateの利用があるという理由だけで `club-kdl/kdl-rs` を有効にしない。
- 重複依存を消すためにUnisonのKDL依存を非互換版へ強制置換しない。
- writerの字下げ変更をBlueprintのスキーマ変更や案件データ移行と扱わない。

## 参照

- [club-kdl v0.14.0](https://github.com/chronista-club/club-kdl/releases/tag/v0.14.0)
- [club-kdl v0.13.0](https://github.com/chronista-club/club-kdl/releases/tag/v0.13.0)

## 2026-11-04: 0.17への追随

直接依存を0.14.1から0.17.0へ更新。Blueprintに加え、案件正本のAST変換と
移行記録も同じ版を使用する。MSRVは1.95のまま。Unison内部の0.8.0は保持する。

0.15のcompact、0.16の短縮参照 `> "a"`、0.17のコメントを保つ値編集は
opt-inのため、今回の依存更新では有効にしない。既存の保存形式とAPIを維持する。
ファイル分割・書戻し・案件境界と保存世代の整合はGFP側で別途設計する。

- [club-kdl v0.17.0](https://github.com/chronista-club/club-kdl/releases/tag/v0.17.0)

## 2026-11-04: 積算の分割保存

[design 26](26-session-kdl-references.md)で案別KDLと短縮参照を導入する。
公開composeには読込方法を差し込む入口がないため、GFP管理の内容アドレス参照だけを
既存ASTと案件境界で解決する。`compose` featureは有効化しない。
