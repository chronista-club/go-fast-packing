# 中庭スタジオ住宅（架空サンプル） — GFP Program サンプル

`gfp-program` クレートの入力サンプルとして作成した、中庭・多階レベル・視覚軸を持つ架空の「住居兼スタジオ」設計条件データです。

## 使い方

リポジトリのルートから実行します：

```bash
cargo run -p gfp-program --example parse_courtyard
cargo test -p gfp-program --test courtyard_e2e --test courtyard_void
```

> **注意**: このサンプルは設計条件から診断用の配置案を生成する検証データであり、アプリの図面文書 `plan.gfp` とは別経路です。出力される判定を法適合の証明には使用しないでください。

## ライセンス

Apache-2.0（リポジトリ本体の `LICENSE` に準拠）
