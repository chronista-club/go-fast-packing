# 平面図の互換基準

nightly `97169e5` の `svg::render_floor_with` で、2026-11-15 に実行して保存した出力。
`tests/common/floor_cases.rs` の全ケース・全階。既存の4文書に加え、斜め/小数/逆向き寸法/引き戸/開き戸/未解決要素/空の階、下図と候補線、下図だけ、片軸を含む。
`floor_svg_compat` はバイト一致を検査する。表示リストの移行に合わせて再生成しない。

`sketch-nan-0.svg`はレビューで追加。移行前commit `07a1656`の`svg.rs`と`geometry.rs`を実行して固定した。
入力は`../sketch-nan.gfp`。NaNの距離は「1mm未満」ではないため、旧実装と同じ帯のpolygonを保持する。
