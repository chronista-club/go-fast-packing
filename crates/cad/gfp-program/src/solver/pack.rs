//! P6.1: region-fit 矩形の shelf packing。
//!
//! 縦長 wing (west/east) は [`Rect::transpose`] で「長軸 = x」の canonical 空間に
//! 写して同一コードで処理し、出力時に書き戻す。

use cad_core::units::Point2D;

use super::Rect;

/// aspect (long/short) の警告閾値。clamp はしない (面積保存が BCR/FAR 集計の前提)。
pub const ASPECT_CAP: f64 = 4.0;

/// wing 名から site 内の region を返す。
///
/// "コの字" 配置: north=top strip / south=bottom strip / west=left strip /
/// east=right strip (各 1/3)。中央 1/3 は courtyard に予約 (P3.4)。
/// wing 不明は default = full site。
pub fn wing_region(wing: &str, site_w_mm: f64, site_d_mm: f64) -> Rect {
    let third_w = site_w_mm / 3.0;
    let third_d = site_d_mm / 3.0;
    match wing {
        "north" => Rect::new(0.0, site_d_mm - third_d, site_w_mm, site_d_mm),
        "south" => Rect::new(0.0, 0.0, site_w_mm, third_d),
        "west" => Rect::new(0.0, 0.0, third_w, site_d_mm),
        "east" => Rect::new(site_w_mm - third_w, 0.0, site_w_mm, site_d_mm),
        _ => Rect::new(0.0, 0.0, site_w_mm, site_d_mm),
    }
}

/// region の短軸に fit する矩形 (canonical 空間: long=w, short=h)。面積は保存する。
///
/// side = sqrt(area) が region 奥行に収まるならそのまま正方形。収まらなければ
/// h = region 奥行、w = area / h の横長矩形に。
pub fn fit_rect(area_sqm: f64, region_short_mm: f64) -> (f64, f64) {
    let area_mm2 = area_sqm * 1_000_000.0;
    let side = area_mm2.sqrt();
    let h = side.min(region_short_mm);
    let w = area_mm2 / h;
    (w, h)
}

/// P6.2: 区間 `[x0, x1]` から「band (y_lo..y_hi) と interior 交差する obstacle の
/// x 区間」を差し引いた free 区間列を返す (昇順)。接触 (辺一致) は非干渉。
fn free_intervals(x0: f64, x1: f64, band: (f64, f64), obstacles: &[Rect]) -> Vec<(f64, f64)> {
    let (y_lo, y_hi) = band;
    let mut blocked: Vec<(f64, f64)> = obstacles
        .iter()
        .filter(|o| o.y0 < y_hi && o.y1 > y_lo)
        .map(|o| (o.x0.max(x0), o.x1.min(x1)))
        .filter(|(a, b)| b > a)
        .collect();
    blocked.sort_by(|a, b| a.0.total_cmp(&b.0));

    // merge overlapping/adjacent
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in blocked {
        match merged.last_mut() {
            Some(last) if a <= last.1 + 1e-9 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }

    // complement
    let mut free = Vec::new();
    let mut cursor = x0;
    for (a, b) in merged {
        if a > cursor {
            free.push((cursor, a));
        }
        cursor = cursor.max(b);
    }
    if cursor < x1 {
        free.push((cursor, x1));
    }
    free
}

/// [`ShelfPacker::place`] の結果。rect は site 座標系。
#[derive(Debug, Clone, Copy)]
pub struct PlaceOutcome {
    pub rect: Rect,
    /// region を (主に縦に) はみ出して配置した
    pub overflowed: bool,
    /// free 区間が無く obstacle 回避を諦めて強制配置した (overlap の可能性あり)
    pub forced: bool,
    /// aspect (long/short) が [`ASPECT_CAP`] を超えた場合その値
    pub aspect_exceeded: Option<f64>,
}

/// region-fit 矩形 + obstacle-aware free-interval の shelf packer
/// (canonical 空間 = 長軸 x で動く)。
pub struct ShelfPacker {
    /// canonical region (w >= h に正規化済み)
    region: Rect,
    /// 入力 region が縦長で transpose されたか
    transposed: bool,
    /// canonical 空間の obstacle (既設 + 自分が配置した rect)
    obstacles: Vec<Rect>,
    cursor_x: f64,
    row_y: f64,
    row_h: f64,
}

impl ShelfPacker {
    /// `obstacles` は site 座標系 (courtyard 等の既設 + 同 floor の配置済み rect)。
    pub fn new(region: Rect, obstacles: &[Rect]) -> Self {
        let transposed = region.h() > region.w();
        let region = if transposed {
            region.transpose()
        } else {
            region
        };
        let obstacles = obstacles
            .iter()
            .map(|o| if transposed { o.transpose() } else { *o })
            .collect();
        Self {
            region,
            transposed,
            obstacles,
            cursor_x: region.x0,
            row_y: region.y0,
            row_h: 0.0,
        }
    }

    /// area_sqm の矩形を obstacle を避けて配置する。
    ///
    /// `preferred`: visual axis の整列 target 点 (site 座標系)。row 内の free 区間
    /// のうち target に最近接できる区間を選び、区間内で clamp する (soft 整列)。
    ///
    /// region overflow 時は obstacle 回避を維持したまま region 外に配置を試み、
    /// それも不可能なら cursor 位置に強制配置する (`forced`)。いずれも outcome の
    /// flag で報告される (P6.3 で Infeasibility に変換)。
    pub fn place(&mut self, area_sqm: f64, preferred: Option<Point2D>) -> PlaceOutcome {
        let (w, h) = fit_rect(area_sqm, self.region.h());
        let aspect_exceeded = (w / h > ASPECT_CAP).then_some(w / h);
        let preferred_long = preferred.map(|p| if self.transposed { p.y } else { p.x });

        loop {
            let overflow = self.row_y + h > self.region.y1 + 1e-6;
            let band = (self.row_y, self.row_y + h);
            let ivals = free_intervals(self.region.x0, self.region.x1, band, &self.obstacles);

            // cursor 以降で幅 w が入る候補区間
            let cands: Vec<(f64, f64)> = ivals
                .iter()
                .filter_map(|&(a, b)| {
                    let lo = a.max(self.cursor_x);
                    (b - lo >= w - 1e-9).then_some((lo, b))
                })
                .collect();

            if let Some(x) = choose_position(&cands, w, preferred_long) {
                return PlaceOutcome {
                    rect: self.commit(x, w, h),
                    overflowed: overflow,
                    forced: false,
                    aspect_exceeded,
                };
            }

            if overflow {
                // region 外でも free 区間が無い → 回避を諦めて cursor 位置に強制配置
                let x = self.cursor_x.min((self.region.x1 - w).max(self.region.x0));
                return PlaceOutcome {
                    rect: self.commit(x, w, h),
                    overflowed: true,
                    forced: true,
                    aspect_exceeded,
                };
            }

            // next row: 行高 と「band と交差する obstacle の最小 top」の大きい方へ jump
            // (band 全閉塞時の進行保証)
            let next_obstacle_top = self
                .obstacles
                .iter()
                .filter(|o| o.y0 < band.1 && o.y1 > band.0 && o.y1 > self.row_y + 1e-9)
                .map(|o| o.y1)
                .fold(f64::INFINITY, f64::min);
            let by_row = if self.row_h > 0.0 {
                self.row_y + self.row_h
            } else {
                f64::INFINITY
            };
            let next_y = by_row.min(next_obstacle_top);
            self.row_y = if next_y.is_finite() {
                next_y
            } else {
                // row が空で obstacle も無い (= 純粋に幅不足) → h だけ進める
                self.row_y + h
            };
            self.cursor_x = self.region.x0;
            self.row_h = 0.0;
        }
    }

    fn commit(&mut self, x: f64, w: f64, h: f64) -> Rect {
        let rect = Rect::new(x, self.row_y, x + w, self.row_y + h);
        self.cursor_x = x + w;
        self.row_h = self.row_h.max(h);
        self.obstacles.push(rect);
        if self.transposed {
            rect.transpose()
        } else {
            rect
        }
    }
}

/// 候補区間から配置 x を選ぶ。preferred があれば「区間内 clamp 後の位置が
/// target に最近接」の区間、無ければ最初の区間の左端。
fn choose_position(cands: &[(f64, f64)], w: f64, preferred_long: Option<f64>) -> Option<f64> {
    if cands.is_empty() {
        return None;
    }
    match preferred_long {
        None => Some(cands[0].0),
        Some(t) => {
            let desired = t - w / 2.0;
            cands
                .iter()
                .map(|&(lo, hi)| {
                    let x = desired.clamp(lo, hi - w);
                    (x, (x - desired).abs())
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(x, _)| x)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::TSUBO_TO_SQM;

    #[test]
    fn rect_fits_region_depth_for_horizontal_wing() {
        // north wing (18m × 6m strip) に 20 坪 (66.12 m²): side 8.13m > 6m
        // → h = 6000mm, w = area/h ≈ 11019.6mm
        let region = wing_region("north", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let rect = packer.place(20.0 * TSUBO_TO_SQM, None).rect;
        assert!((rect.h() - 6_000.0).abs() < 1e-6, "h = {}", rect.h());
        assert!((rect.w() - 11_019.28).abs() < 1.0, "w = {}", rect.w());
        // region 内に収まる
        assert!(rect.y0 >= 12_000.0 - 1e-6 && rect.y1 <= 18_000.0 + 1e-6);
        assert!(rect.x1 <= 18_000.0 + 1e-6);
    }

    #[test]
    fn rect_stays_square_when_it_fits() {
        // 3 坪 (9.92 m²): side ≈ 3149mm < 6000mm → 正方形のまま
        let region = wing_region("north", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let rect = packer.place(3.0 * TSUBO_TO_SQM, None).rect;
        assert!((rect.w() - rect.h()).abs() < 1e-6);
    }

    #[test]
    fn vertical_wing_constrains_width() {
        // west wing (6m × 18m strip) に 12 坪 (39.67 m²): side 6.30m > 6m
        // → 短軸 = x 方向が 6000mm に制約され、縦長矩形になる
        let region = wing_region("west", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let rect = packer.place(12.0 * TSUBO_TO_SQM, None).rect;
        assert!((rect.w() - 6_000.0).abs() < 1e-6, "w = {}", rect.w());
        assert!(rect.h() > rect.w(), "縦長になるはず: {rect:?}");
        assert!(rect.x1 <= 6_000.0 + 1e-6, "west strip 内: {rect:?}");
    }

    #[test]
    fn area_preserved_after_rect_fit() {
        for area_sqm in [3.0, 9.92, 39.67, 66.12, 99.17, 120.0] {
            let (w, h) = fit_rect(area_sqm, 6_000.0);
            let got_sqm = w * h / 1_000_000.0;
            assert!(
                (got_sqm - area_sqm).abs() < 1e-3,
                "area {area_sqm} → {got_sqm} (w={w}, h={h})"
            );
        }
    }

    #[test]
    fn north_wing_ldk_and_genkan_fit_without_overflow() {
        // courtyard 北 wing 再現: ldk 20 坪 (先・面積降順) + genkan 3 坪
        let region = wing_region("north", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let ldk = packer.place(20.0 * TSUBO_TO_SQM, None).rect;
        let genkan = packer.place(3.0 * TSUBO_TO_SQM, None).rect;
        for (name, r) in [("ldk", &ldk), ("genkan", &genkan)] {
            assert!(
                r.x0 >= -1e-6
                    && r.x1 <= 18_000.0 + 1e-6
                    && r.y0 >= 12_000.0 - 1e-6
                    && r.y1 <= 18_000.0 + 1e-6,
                "{name} overflows north strip: {r:?}"
            );
        }
        assert!(!ldk.intersects_interior(&genkan));
    }

    #[test]
    fn axis_anchor_clamps_forward_when_cursor_passed() {
        // ldk (cursor を x≈11020 まで進める) の後の genkan は、target x=9000 への
        // 整列が cursor より後方になるため jump せず cursor 位置に置かれる
        let region = wing_region("north", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let ldk = packer.place(20.0 * TSUBO_TO_SQM, None).rect;
        let genkan = packer
            .place(3.0 * TSUBO_TO_SQM, Some(Point2D { x: 9_000.0, y: 0.0 }))
            .rect;
        assert!(
            (genkan.x0 - ldk.x1).abs() < 1e-6,
            "cursor 位置に配置: {genkan:?}"
        );
        assert!(!ldk.intersects_interior(&genkan));
    }

    // ── P6.2: free-interval / obstacle avoid ──────────────────────────────

    #[test]
    fn free_intervals_subtract_overlapping_obstacles() {
        let obstacle = Rect::new(6_000.0, 0.0, 12_000.0, 9_000.0);
        let free = free_intervals(0.0, 18_000.0, (0.0, 3_000.0), &[obstacle]);
        assert_eq!(free, vec![(0.0, 6_000.0), (12_000.0, 18_000.0)]);
    }

    #[test]
    fn free_intervals_merge_adjacent_obstacles() {
        let obstacles = [
            Rect::new(3_000.0, 0.0, 6_000.0, 5_000.0),
            Rect::new(6_000.0, 0.0, 9_000.0, 5_000.0),
        ];
        let free = free_intervals(0.0, 12_000.0, (0.0, 3_000.0), &obstacles);
        assert_eq!(free, vec![(0.0, 3_000.0), (9_000.0, 12_000.0)]);
    }

    #[test]
    fn free_intervals_ignore_non_overlapping_band() {
        // band の外 (上方) にある obstacle と、辺で接するだけの obstacle は無視
        let obstacles = [
            Rect::new(3_000.0, 5_000.0, 6_000.0, 9_000.0), // band より上
            Rect::new(9_000.0, 3_000.0, 12_000.0, 9_000.0), // y0 = band 上端に接触
        ];
        let free = free_intervals(0.0, 18_000.0, (0.0, 3_000.0), &obstacles);
        assert_eq!(free, vec![(0.0, 18_000.0)]);
    }

    #[test]
    fn placement_skips_over_courtyard_obstacle() {
        // 24m×12m region 中央に courtyard (9000,3000)-(15000,9000)。
        // 36 m² (6m 角) を 2 つ置くと、2 つ目は courtyard を飛び越えて x=15000 に落ちる
        let region = Rect::new(0.0, 0.0, 24_000.0, 12_000.0);
        let courtyard = Rect::new(9_000.0, 3_000.0, 15_000.0, 9_000.0);
        let mut packer = ShelfPacker::new(region, &[courtyard]);
        let a = packer.place(36.0, None).rect;
        let b = packer.place(36.0, None).rect;
        assert_eq!((a.x0, a.y0), (0.0, 0.0));
        assert!((b.x0 - 15_000.0).abs() < 1e-6, "courtyard を skip: {b:?}");
        assert!(!a.intersects_interior(&courtyard));
        assert!(!b.intersects_interior(&courtyard));
        assert!(!a.intersects_interior(&b));
    }

    #[test]
    fn row_advances_past_obstacle_top_when_band_full() {
        // 下半分が全幅 obstacle で閉塞 → row が obstacle top (9000) へ jump して配置
        let region = Rect::new(0.0, 0.0, 12_000.0, 12_000.0);
        let blocker = Rect::new(0.0, 0.0, 12_000.0, 9_000.0);
        let mut packer = ShelfPacker::new(region, &[blocker]);
        let rect = packer.place(9.0, None).rect; // 3m 角
        assert!(
            (rect.y0 - 9_000.0).abs() < 1e-6,
            "obstacle top へ jump: {rect:?}"
        );
        assert!(!rect.intersects_interior(&blocker));
    }

    #[test]
    fn axis_anchor_exact_when_wing_is_empty() {
        // 単独 wing なら exact 整列 (P3.8 semantics 維持): centroid x = 9000
        let region = wing_region("north", 18_000.0, 18_000.0);
        let mut packer = ShelfPacker::new(region, &[]);
        let genkan = packer
            .place(3.0 * TSUBO_TO_SQM, Some(Point2D { x: 9_000.0, y: 0.0 }))
            .rect;
        let centroid_x = (genkan.x0 + genkan.x1) / 2.0;
        assert!(
            (centroid_x - 9_000.0).abs() < 1.0,
            "centroid_x = {centroid_x}"
        );
    }
}
