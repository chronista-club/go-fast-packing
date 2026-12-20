# Lean 4 構成的定理証明 — 無損失 KDL バイト編集核 (`formal/lean/`)

建築 CAD 正本（`plan.gfp`）の無損失 KDL バイト編集核（`crates/cad/cad-plan/src/edit/*`）が依存する改行最長一致・区間置換の局所性と降順適用・行内隣接ノードの逆順削除・KDL v2 文字列エスケープ往復無損失性を、Lean 4（[lean-toolchain](lean-toolchain): `leanprover/lean4:v4.36.0` 固定、外部 Lake パッケージ非依存）で構成的に証明する。

## 1. 実行コマンドと合格条件

```sh
mise run formal:lean
# または直接:
bun formal/lean/check.ts
```

**合格条件**:
1. [check.ts](check.ts) の静的プリフライト（コメント除去後ソースに対し `sorry` / `admit` / `axiom` / `native_decide` / `@[implemented_by` / `@[extern` / `@[csimp` / `run_cmd` / `by_elab` / `elab ` / `macro ` / `initialize` / `builtin_initialize` / `unsafe ` を default-deny 拒否）を通過すること。
2. `lean --version` が [lean-toolchain](lean-toolchain) の版（`4.36.0`）と一致し、`lean -DwarningAsError=true formal/lean/KdlEditCore.lean` が exit 0 で通過すること。
3. [KdlEditCore.lean](KdlEditCore.lean) 内の全 **35 定理**（正定理・補助補題 29 件 ＋ 規則を外した誤実装の反例定理 6 件）について完全修飾名での `#print axioms` が実行され、すべて **`does not depend on any axioms`**（完全空公理ホワイトリスト：`propext` / `Classical.choice` / `Quot.sound` / `sorryAx` すべて禁止）であること。

## 2. 実装との対応表

| 実コード (`path::symbol`) | モデル定義・定理 ([KdlEditCore.lean](KdlEditCore.lean)) | 検証する性質 | 反例定理（誤実装が壊れる証明） |
|---|---|---|---|
| `crates/cad/cad-plan/src/edit/text.rs` — `newline_matching`, `newline_prefix`, `newline_suffix` | `newlinePrefix`, `newlinePrefix_crlf_exact`, `newlinePrefix_sound` | `["\r\n", "\r", "\n"]` の最長一致により CRLF を `\r` 単体で切り詰めない | `naiveNewlinePrefix_truncates_crlf`（`\r` 先行照合で孤立 `\n` が残る） |
| `crates/cad/cad-plan/src/edit/text.rs` — `insert_after`, `remove_node`, `insert_into_empty` | `replaceRange`, `insertAt`, `replaceRange_preserves_prefix`, `replaceRange_preserves_suffix`, `insertAt_remove_roundtrip` | 編集区間の前後バイト列（コメント・インデント・兄弟ノード）を 1 バイトも変えず、挿入直後の削除で原文へ完全往復する | `ascending_two_edits_corrupts_offset` |
| `crates/cad/cad-plan/src/edit/wall.rs` — `remove_wall`（`indices.sort_unstable()` + `.into_iter().rev()`）<br>`crates/cad/cad-plan/src/edit/text.rs` — `remove_node`（`paired_start`・`tail_has_comment` の置換結果） | `descending_two_edits_exact`, `removeAt_eq_filterNotSingle`, `removeInlinePairedSecond`, `removeNodeWithTailComment`, `removeInlinePairedSecond_preserves_first_and_comment`, `removeNodeWithTailComment_preserves_comment`, `removeNodeWithTailComment_semicolon_omits_term`, `remove_inline_pair_desc_preserves_comment` | 非重複 2 区間の降順適用で前方オフセットが保存され、フラット文字列上の `paired_start`（共有区切り `"; "`＋第 2 ノード削除）および `tail_has_comment`（非セミコロン終端は `tail ++ term` 復元、セミコロン終端は `tail` のみ復元）で末尾コメントと前後テキストが保存される | `ascending_two_edits_corrupts_offset`（昇順適用で後方オフセット破壊）、`naiveRemoveNodeDroppingComment_loses_comment`（`tail_has_comment` 省略でコメント消失）、`remove_adjacent_inline_nodes_asc_removes_wrong_node`（昇順削除で誤ノード削除） |
| `crates/cad/cad-plan/src/edit/node.rs` — `quoted_entry` | `escapeKdlV2Char`, `escapeKdlV2`, `unescapeKdlV2`, `unescapeKdlV2_escapeChar_append`, `unescapeKdlV2_escapeKdlV2_roundtrip` | `\0` → `\u{0}`・`'` → `'`・`"` / `\` / `\n` / `\r` / `\t` の KDL v2 文字列エスケープが任意の入力列で完全往復する | `rustEscapeDebug_nul_rejected_by_kdlv2`（`\0` 拒否）、`rustEscapeDebug_single_quote_rejected_by_kdlv2`（`\'` 拒否） |

## 3. 保証の範囲と信頼境界（Trust Boundary）

### モデルが証明するもの
- 任意の長さのリストに対する構成的法則（有界テストでは網羅できない任意長・任意前後の区間置換局所性、フラット列上での `paired_start` / `tail_has_comment` 削除のコメント保存、任意長の KDL v2 文字列エスケープ往復無損失性、改行最長一致の健全性、降順編集のオフセット不変性）を空公理で証明している。
- 6 つの反例定理により、改行照合順の逆転・昇順編集・`tail_has_comment` 省略・昇順インデックス削除・Rust `escape_debug` の `\0` / `\'` 流用が実際に壊れることを構成的に示している。

### モデルが捨象しているもの（信頼境界の前提）
- **手書き構造モデルと Rust 実装の接続**: 本層は手書き構造モデル（`formal/lean/`）であり、Charon / Aeneas による実 Rust MIR の自動抽出証明ではない。また `text.rs::remove_node` の分岐選択条件（`paired_start` / `tail_has_comment` の真偽判定や空白トリム・`kdl` span からのオフセット算出）はモデルの入力引数として捨象しており、モデルが証明するのは選択後の区間置換演算そのものの保存性である。実 Rust コードとの接続は `crates/cad/cad-plan/src/edit/{text.rs, node.rs}` および `crates/cad/cad-plan/tests/edit_*.rs` の実往復テスト（`quoted_entry_roundtrips_all_ascii_and_kdlv2_special_chars`, `insert_after_then_remove_node_roundtrips_byte_exact_with_comments_and_crlf` 等）で裏付けている。
- **UTF-8 バイト境界と上流 `kdl` パーサ**: Rust `String::replace_range` / `insert_str` に渡すオフセットが UTF-8 文字境界であること、`kdl` クレート（`Cargo.toml` で `=6.5.0` 固定）の `KdlDocument::parse_v2` / `KdlNode::span()` が正確なバイト範囲を返すこと、および上記 7 特殊文字以外の制御文字（Rust `char::escape_debug()` が生成する `\u{...}` 形式、ASCII 制御文字 `0x01..=0x1f` / `0x7f` は `quoted_entry_roundtrips_all_ascii_and_kdlv2_special_chars` で実テスト済み）の KDL v2 構文解釈は上流クレートと Rust テストの信頼境界とする。
- **静的プリフライトの性質**: `formal/lean/check.ts` の静的プリフライトは主要なカーネル／elaborator 抜け道に対する実務防御であり、独立したカーネルリプレイ検証器（`lean4checker` 等）ではない。
