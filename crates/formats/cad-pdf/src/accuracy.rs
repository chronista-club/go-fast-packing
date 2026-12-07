//! 誤差計測・精度評価
//!
//! PDF内に記載されたテキスト (例: "1,779.88㎡") を ground truth とし、
//! パイプラインの出力値と比較する仕組み。
//!
//! 目的:
//! - リグレッション検知（変更で精度が落ちていないか）
//! - 改善効果の定量評価
//! - 複数サンプル間の横並び比較

use std::path::Path;

use regex::Regex;
use serde::Serialize;

use crate::error::Result;
use crate::extract::ExtractedText;

/// 期待値セット（PDF内のテキスト表記や手動入力から得られた正解値）
#[derive(Debug, Clone, Default, Serialize)]
pub struct Expected {
    /// 建築面積 (sqm)
    pub building_area_sqm: Option<f64>,
    /// 延べ面積 (sqm)
    pub total_floor_area_sqm: Option<f64>,
    /// 床面積（単一階） (sqm)
    pub floor_area_sqm: Option<f64>,
    /// 壁本数の最小値（検出が少なすぎないかだけチェック）
    pub wall_count_min: Option<usize>,
    /// 室数の最小値
    pub space_count_min: Option<usize>,
    /// 敷地面積 (sqm) — 敷地図から抽出される値
    pub site_area_sqm: Option<f64>,
    /// 坪単価 (円/坪) — 積算計算に使用
    pub unit_cost_jpy_per_tsubo: Option<f64>,
}

/// 単一サンプルの精度レポート
#[derive(Debug, Clone, Serialize)]
pub struct AccuracyReport {
    pub sample_id: String,
    pub pdf_name: String,
    pub title: Option<String>,
    pub category: Option<String>,
    pub building_area: Metric<f64>,
    pub floor_area: Metric<f64>,
    pub wall_count: Metric<usize>,
    pub space_count: Metric<usize>,
    /// 敷地面積 (敷地図 PDF から抽出、OptMetric として扱う)
    #[serde(default)]
    pub site_area: Option<Metric<f64>>,
    /// 建築面積 (敷地図ラベルから推論)
    #[serde(default)]
    pub building_area_from_site_plan: Option<Metric<f64>>,
    /// 建物高さ (立面図から抽出、最大候補)
    #[serde(default)]
    pub max_height_mm: Option<f64>,
    /// 積算結果 (床面積 × 坪単価)
    #[serde(default)]
    pub estimate: Option<crate::estimate::EstimateResult>,
    /// 幾何正規化の統計 (PDF 実測 vs 理想化数理モデルのギャップ)
    #[serde(default)]
    pub normalization: Option<crate::normalize::NormalizationStats>,
    /// 所属コンプライアンス層 (layer名 -> 規則IDリスト)
    #[serde(default)]
    pub compliance_layers: std::collections::BTreeMap<String, Vec<String>>,
    /// 規則別チェック結果
    #[serde(default)]
    pub compliance_checks: Vec<crate::compliance::ComplianceCheck>,
}

/// 期待値と実測値のペア + 誤差
#[derive(Debug, Clone, Serialize)]
pub struct Metric<T> {
    pub expected: Option<T>,
    pub actual: T,
}

impl Metric<f64> {
    /// 誤差 (%) — expected が None なら None
    pub fn error_percent(&self) -> Option<f64> {
        let e = self.expected?;
        if e.abs() < 1e-9 {
            return None;
        }
        Some(((self.actual - e) / e * 100.0).abs())
    }

    /// 許容範囲内か
    pub fn within(&self, tolerance_percent: f64) -> bool {
        match self.error_percent() {
            Some(err) => err <= tolerance_percent,
            None => true, // 期待値なしは常にOK
        }
    }
}

impl Metric<usize> {
    pub fn meets_minimum(&self) -> bool {
        match self.expected {
            Some(min) => self.actual >= min,
            None => true,
        }
    }
}

impl AccuracyReport {
    /// Markdown 形式の1行レポート
    pub fn markdown_row(&self) -> String {
        fn fmt_f(m: &Metric<f64>) -> String {
            match m.expected {
                Some(e) => {
                    let err = m.error_percent().unwrap_or(0.0);
                    format!("{:.1}/{:.1} ({:+.1}%)", m.actual, e, err)
                }
                None => format!("{:.1}/-", m.actual),
            }
        }
        fn fmt_opt_f(m: &Option<Metric<f64>>) -> String {
            match m {
                Some(m) => fmt_f(m),
                None => "—".into(),
            }
        }
        fn fmt_u(m: &Metric<usize>) -> String {
            match m.expected {
                Some(e) => format!("{}/≥{}", m.actual, e),
                None => format!("{}/-", m.actual),
            }
        }
        let label = if !self.sample_id.is_empty() {
            format!(
                "{} ({})",
                self.title.as_deref().unwrap_or(""),
                self.sample_id
            )
        } else {
            self.pdf_name.clone()
        };
        let height_str = match self.max_height_mm {
            Some(h) => format!("{:.0}", h),
            None => "—".into(),
        };
        format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            label,
            fmt_f(&self.building_area),
            fmt_opt_f(&self.building_area_from_site_plan),
            fmt_f(&self.floor_area),
            fmt_opt_f(&self.site_area),
            height_str,
            fmt_u(&self.wall_count),
            fmt_u(&self.space_count),
        )
    }

    /// 所属層の短縮表示 (例: "national:2, regional:1")
    pub fn layer_summary(&self) -> String {
        if self.compliance_layers.is_empty() {
            return "-".into();
        }
        self.compliance_layers
            .iter()
            .map(|(layer, rules)| format!("{}:{}", layer, rules.len()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// 全メトリクスが許容範囲内か
    pub fn is_pass(&self, tolerance_percent: f64) -> bool {
        self.building_area.within(tolerance_percent)
            && self.floor_area.within(tolerance_percent)
            && self.wall_count.meets_minimum()
            && self.space_count.meets_minimum()
    }
}

/// Markdown テーブルヘッダ
pub fn markdown_header() -> &'static str {
    "\
| PDF | 建築面積 (Hull) | 建築面積 (敷地図) | 床面積 | 敷地面積 | 建物高さmm (立面図) | 壁数 | 室数 |\n\
|-----|-----------------|---------------------|--------|----------|----------------------|------|------|"
}

/// 複数サンプルの集約レポート
#[derive(Debug, Clone, Serialize)]
pub struct AccuracySummary {
    pub generated_at: String,
    pub git_commit: Option<String>,
    pub samples: Vec<AccuracyReport>,
    pub stats: AccuracyStats,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AccuracyStats {
    pub total_samples: usize,
    pub avg_area_error_pct: f64,
    pub max_area_error_pct: f64,
    pub min_area_error_pct: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LayerCoverage {
    pub sample_count: usize,
    pub total_rules: usize,
    pub unique_rules: Vec<String>,
}

/// (pass, fail, not_applicable, unknown) の数
fn count_statuses(checks: &[crate::compliance::ComplianceCheck]) -> (usize, usize, usize, usize) {
    use crate::compliance::CheckStatus;
    let mut p = 0;
    let mut f = 0;
    let mut na = 0;
    let mut u = 0;
    for c in checks {
        match c.status {
            CheckStatus::Pass => p += 1,
            CheckStatus::Fail => f += 1,
            CheckStatus::NotApplicable => na += 1,
            CheckStatus::Unknown => u += 1,
        }
    }
    (p, f, na, u)
}

impl AccuracySummary {
    pub fn new(samples: Vec<AccuracyReport>) -> Self {
        let errs: Vec<f64> = samples
            .iter()
            .filter_map(|r| {
                r.building_area
                    .error_percent()
                    .or_else(|| r.floor_area.error_percent())
            })
            .collect();

        let stats = if errs.is_empty() {
            AccuracyStats {
                total_samples: samples.len(),
                ..Default::default()
            }
        } else {
            let avg = errs.iter().sum::<f64>() / errs.len() as f64;
            let max = errs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let min = errs.iter().cloned().fold(f64::INFINITY, f64::min);
            AccuracyStats {
                total_samples: samples.len(),
                avg_area_error_pct: avg,
                max_area_error_pct: max,
                min_area_error_pct: min,
            }
        };

        Self {
            generated_at: chrono::Utc::now().to_rfc3339(),
            git_commit: std::env::var("GIT_COMMIT").ok(),
            samples,
            stats,
        }
    }

    /// 共有用 Markdown レポート
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# gfp-cad PDF 解析精度レポート\n\n");
        out.push_str(&format!("生成日時: {}\n\n", self.generated_at));
        if let Some(commit) = &self.git_commit {
            out.push_str(&format!("Git commit: `{}`\n\n", commit));
        }

        out.push_str("## サマリー\n\n");
        out.push_str(&format!("- サンプル数: **{}**\n", self.stats.total_samples));
        out.push_str(&format!(
            "- 平均面積誤差: **{:.2}%**\n",
            self.stats.avg_area_error_pct
        ));
        out.push_str(&format!(
            "- 最大面積誤差: **{:.2}%**\n",
            self.stats.max_area_error_pct
        ));
        out.push_str(&format!(
            "- 最小面積誤差: **{:.2}%**\n\n",
            self.stats.min_area_error_pct
        ));

        out.push_str("## サンプル別精度\n\n");
        out.push_str(markdown_header());
        out.push('\n');
        for s in &self.samples {
            out.push_str(&s.markdown_row());
            out.push('\n');
        }
        out.push('\n');

        // コンプライアンス層のカバレッジ
        let layer_coverage = self.layer_coverage();
        if !layer_coverage.is_empty() {
            out.push_str("## コンプライアンス層カバレッジ\n\n");
            out.push_str("| 層 | 対象サンプル数 | 総規則数 | 適用ユニーク規則 |\n");
            out.push_str("|-----|-----|-----|-----|\n");
            for (layer, info) in &layer_coverage {
                out.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    layer,
                    info.sample_count,
                    info.total_rules,
                    info.unique_rules.join(", ")
                ));
            }
            out.push('\n');
        }

        // サンプル別所属層
        out.push_str("## サンプル別所属層\n\n");
        out.push_str("| サンプル | 所属層 |\n");
        out.push_str("|-----|-----|\n");
        for s in &self.samples {
            let label = if !s.sample_id.is_empty() {
                format!("{} ({})", s.title.as_deref().unwrap_or(""), s.sample_id)
            } else {
                s.pdf_name.clone()
            };
            out.push_str(&format!("| {} | {} |\n", label, s.layer_summary()));
        }
        out.push('\n');

        // サンプル別 規則適合チェック
        let has_checks = self.samples.iter().any(|s| !s.compliance_checks.is_empty());
        if has_checks {
            out.push_str("## サンプル別 規則適合チェック\n\n");
            out.push_str("| サンプル | Pass | Fail | N/A | Unknown | 合格率 |\n");
            out.push_str("|-----|-----|-----|-----|-----|-----|\n");
            for s in &self.samples {
                if s.compliance_checks.is_empty() {
                    continue;
                }
                let label = if !s.sample_id.is_empty() {
                    format!("{} ({})", s.title.as_deref().unwrap_or(""), s.sample_id)
                } else {
                    s.pdf_name.clone()
                };
                let (pass, fail, na, unknown) = count_statuses(&s.compliance_checks);
                let applicable = pass + fail;
                let rate = if applicable == 0 {
                    "-".to_string()
                } else {
                    format!("{:.1}%", pass as f64 / applicable as f64 * 100.0)
                };
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} |\n",
                    label, pass, fail, na, unknown, rate
                ));
            }
            out.push('\n');
        }

        // 層別適合ヒートマップ
        if has_checks {
            let matrix = self.layer_status_matrix();
            if !matrix.is_empty() {
                out.push_str("## 層別適合ヒートマップ (全サンプル合計)\n\n");
                out.push_str("| 層 | Pass | Fail | N/A | Unknown | 合格率 |\n");
                out.push_str("|-----|------|------|-----|---------|--------|\n");
                for (layer, counts) in &matrix {
                    let (p, f, na, u) = *counts;
                    let applicable = p + f;
                    let rate = if applicable == 0 {
                        "-".to_string()
                    } else {
                        format!("{:.1}%", p as f64 / applicable as f64 * 100.0)
                    };
                    out.push_str(&format!(
                        "| {} | {} | {} | {} | {} | {} |\n",
                        layer, p, f, na, u, rate
                    ));
                }
                out.push('\n');
            }
        }

        out.push_str("## 凡例\n\n");
        out.push_str("- `actual/expected (err%)`: 実測値/期待値 (誤差パーセント)\n");
        out.push_str("- 期待値は PDF 内のテキスト表記 (例: 「1,779.88㎡」) から取得\n");
        out.push_str("- 壁数・室数は最小値チェック（検出漏れの監視）\n");
        out.push_str(
            "- コンプライアンス層: national / regional / authority / inspector / company\n",
        );
        out
    }

    /// 層別にステータスを集計: layer -> (Pass, Fail, N/A, Unknown)
    pub fn layer_status_matrix(
        &self,
    ) -> std::collections::BTreeMap<String, (usize, usize, usize, usize)> {
        let mut map: std::collections::BTreeMap<String, (usize, usize, usize, usize)> =
            std::collections::BTreeMap::new();
        for s in &self.samples {
            for c in &s.compliance_checks {
                let entry = map.entry(c.layer.clone()).or_default();
                use crate::compliance::CheckStatus;
                match c.status {
                    CheckStatus::Pass => entry.0 += 1,
                    CheckStatus::Fail => entry.1 += 1,
                    CheckStatus::NotApplicable => entry.2 += 1,
                    CheckStatus::Unknown => entry.3 += 1,
                }
            }
        }
        map
    }

    /// コンプライアンス層ごとのサンプル数と規則カバレッジ
    pub fn layer_coverage(&self) -> std::collections::BTreeMap<String, LayerCoverage> {
        let mut map: std::collections::BTreeMap<String, LayerCoverage> =
            std::collections::BTreeMap::new();
        for s in &self.samples {
            for (layer, rules) in &s.compliance_layers {
                let entry = map.entry(layer.clone()).or_default();
                entry.sample_count += 1;
                entry.total_rules += rules.len();
                for r in rules {
                    if !entry.unique_rules.contains(r) {
                        entry.unique_rules.push(r.clone());
                    }
                }
            }
        }
        map
    }

    /// JSON 形式で保存
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

/// PDF を解析し、精度レポートを生成
pub fn measure_accuracy(pdf_path: &Path, expected: &Expected) -> Result<AccuracyReport> {
    measure_accuracy_with_hint(pdf_path, expected, None)
}

/// target_building_area_sqm ヒント付きで解析
pub fn measure_accuracy_with_hint(
    pdf_path: &Path,
    expected: &Expected,
    target_building_area_sqm: Option<f64>,
) -> Result<AccuracyReport> {
    measure_accuracy_with_options(pdf_path, 0, expected, target_building_area_sqm)
}

/// ページ + target ヒント付きで解析
pub fn measure_accuracy_with_options(
    pdf_path: &Path,
    page_index: usize,
    expected: &Expected,
    target_building_area_sqm: Option<f64>,
) -> Result<AccuracyReport> {
    let options = crate::BuildOptions {
        target_building_area_sqm,
        ..Default::default()
    };
    let project = crate::parse_pdf_with_options(pdf_path, page_index, &options)?;
    let norm_stats = crate::LAST_NORMALIZATION_STATS.with(|c| c.borrow().clone());

    let (building_area_actual, floor_area_actual, wall_count, space_count) = if let Some(site) =
        project.primary_site()
        && let Some(bldg) = site.buildings.first()
    {
        let ba = bldg.building_area();
        let (fa, wc, sc) = if let Some(floor) = bldg.floors.first() {
            (
                floor.floor_area_from_zones(),
                floor.walls.len(),
                floor.spaces.len(),
            )
        } else {
            (0.0, 0, 0)
        };
        (ba, fa, wc, sc)
    } else {
        (0.0, 0.0, 0, 0)
    };

    Ok(AccuracyReport {
        sample_id: String::new(),
        pdf_name: pdf_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        title: None,
        category: None,
        building_area: Metric {
            expected: expected.building_area_sqm,
            actual: building_area_actual,
        },
        floor_area: Metric {
            expected: expected.floor_area_sqm,
            actual: floor_area_actual,
        },
        wall_count: Metric {
            expected: expected.wall_count_min,
            actual: wall_count,
        },
        space_count: Metric {
            expected: expected.space_count_min,
            actual: space_count,
        },
        site_area: None,
        building_area_from_site_plan: None,
        max_height_mm: None,
        estimate: None,
        normalization: norm_stats,
        compliance_layers: std::collections::BTreeMap::new(),
        compliance_checks: Vec::new(),
    })
}

/// Manifest の Sample 定義に基づいて精度レポートを生成
pub fn measure_accuracy_for_sample(
    fixtures_root: &Path,
    sample: &crate::manifest::Sample,
) -> Result<AccuracyReport> {
    measure_accuracy_for_sample_with_rules(fixtures_root, sample, &[])
}

/// 規則セットを渡して適合チェック込みで評価する版
pub fn measure_accuracy_for_sample_with_rules(
    fixtures_root: &Path,
    sample: &crate::manifest::Sample,
    rules: &[crate::compliance::RuleFile],
) -> Result<AccuracyReport> {
    // Step 1: 敷地図・測量図 PDF を先に解析 (pdf_oxide の内部状態が
    // 他 PDF 解析後に汚染されるため。先に実行することで clean state を保証)
    let (site_area_metric, building_area_from_site): (Option<Metric<f64>>, Option<Metric<f64>>) = {
        let mut site_m: Option<Metric<f64>> = None;
        let mut bldg_m: Option<Metric<f64>> = None;

        // site_plan を試し、取れなければ survey をフォールバックとして試す
        let sources: Vec<(std::path::PathBuf, &str)> = ["site_plan", "survey"]
            .iter()
            .filter_map(|kind| {
                sample
                    .secondary_pdf_path(fixtures_root, kind)
                    .filter(|p| p.exists())
                    .map(|p| (p, *kind))
            })
            .collect();

        for (pdf_path, kind) in sources {
            let result = if kind == "survey" {
                crate::parse_survey(&pdf_path, 0)
            } else {
                crate::parse_site_plan(&pdf_path, 0)
            };
            match result {
                Ok(site_data) => {
                    if site_m.is_none()
                        && let Some(actual_site) = site_data.site_area_sqm
                    {
                        site_m = Some(Metric {
                            expected: sample.expected.site_area_sqm,
                            actual: actual_site,
                        });
                    }
                    if bldg_m.is_none()
                        && let Some(actual_bldg) = site_data.infer_building_area_sqm()
                    {
                        let exp = sample
                            .expected
                            .building_area_sqm
                            .or(sample.expected.floor_area_sqm);
                        bldg_m = Some(Metric {
                            expected: exp,
                            actual: actual_bldg,
                        });
                    }
                }
                Err(e) => {
                    tracing::warn!("{} 解析失敗 ({}): {}", kind, sample.id, e);
                }
            }
        }
        (site_m, bldg_m)
    };

    // Step 2: 平面図を解析 (敷地図由来の建物面積があれば、target ヒントとして渡す)
    let pdf_path = sample.pdf_path(fixtures_root);
    let expected = Expected::from(&sample.expected);
    let target_hint = building_area_from_site
        .as_ref()
        .map(|m| m.actual)
        .or(sample.expected.building_area_sqm)
        .or(sample.expected.floor_area_sqm);

    // メインページで解析 (後方互換のため page_index を使用)
    let main_page = if sample.pages.is_empty() {
        sample.page_index
    } else {
        sample.pages[0]
    };
    let mut report = measure_accuracy_with_options(&pdf_path, main_page, &expected, target_hint)?;
    report.sample_id = sample.id.clone();
    report.title = Some(sample.title.clone());
    report.category = Some(sample.category.clone());
    report.site_area = site_area_metric;
    report.building_area_from_site_plan = building_area_from_site;

    // 複数階対応: sample.pages に 2 階以上指定があれば、追加フロアを集計して延床更新
    if sample.pages.len() >= 2 {
        let mut total_floor_area = report.floor_area.actual;
        let mut extra_walls = 0usize;
        let mut extra_spaces = 0usize;
        for &page in &sample.pages[1..] {
            let options = crate::BuildOptions {
                target_building_area_sqm: target_hint,
                ..Default::default()
            };
            if let Ok(p) = crate::parse_pdf_with_options(&pdf_path, page, &options)
                && let Some(site) = p.primary_site()
                && let Some(b) = site.buildings.first()
                && let Some(f) = b.floors.first()
            {
                total_floor_area += f.floor_area_from_zones();
                extra_walls += f.walls.len();
                extra_spaces += f.spaces.len();
            }
        }
        // floor_area は「全階合計の延床」として上書き (1F単独の値ではなくなる)
        report.floor_area.actual = total_floor_area;
        report.wall_count.actual += extra_walls;
        report.space_count.actual += extra_spaces;
    }

    // 立面図から建物高さを抽出
    if let Some(elev_pdf) = sample.secondary_pdf_path(fixtures_root, "elevation")
        && elev_pdf.exists()
        && let Ok(elev) = crate::parse_elevation(&elev_pdf, 0)
    {
        report.max_height_mm = elev.max_height_mm;
    }

    // 積算計算 (床面積 × 坪単価)
    // 床面積優先順位: expected.floor_area_sqm → 敷地図推論 building_area → 平面図 floor_area
    let floor_area_for_estimate = sample
        .expected
        .floor_area_sqm
        .or_else(|| {
            report
                .building_area_from_site_plan
                .as_ref()
                .map(|m| m.actual)
        })
        .unwrap_or(report.floor_area.actual);
    if floor_area_for_estimate > 0.0 {
        let (unit_cost, source) = sample.expected.unit_cost_jpy_per_tsubo.map_or_else(
            || {
                (
                    crate::default_unit_cost_jpy_per_tsubo(&sample.category),
                    format!("category-default ({})", sample.category),
                )
            },
            |v| (v, "manifest".to_string()),
        );
        report.estimate = Some(crate::estimate_cost(
            floor_area_for_estimate,
            unit_cost,
            source,
        ));
    }

    // 所属コンプライアンス層をレポートに添付
    let cl = &sample.compliance_layers;
    let pairs: Vec<(&str, &[String])> = vec![
        ("national", &cl.national[..]),
        ("regional", &cl.regional[..]),
        ("authority", &cl.authority[..]),
        ("inspector", &cl.inspector[..]),
        ("company", &cl.company[..]),
    ];
    for (layer, rule_ids) in pairs {
        if !rule_ids.is_empty() {
            report
                .compliance_layers
                .insert(layer.to_string(), rule_ids.to_vec());
        }
    }

    // 実規則の評価: rules をもう一度読み直すか、PDF を再解析せずに Project を取得
    if !rules.is_empty() {
        // PDF を再解析 (measure_accuracy 内で既に解析済みだが、project を返していないため)
        let project = crate::parse_pdf(&pdf_path)?;
        // 所属層に属するルールセットのみを適用
        let targeted: Vec<&crate::compliance::RuleFile> = rules
            .iter()
            .filter(|rs| {
                let layer = rs.layer.as_str();
                let id = rs.id.as_str();
                let id_owned = id.to_string();
                match layer {
                    "national" => cl.national.contains(&id_owned),
                    "regional" => cl.regional.contains(&id_owned),
                    "authority" => cl.authority.contains(&id_owned),
                    "inspector" => cl.inspector.contains(&id_owned),
                    "company" => cl.company.contains(&id_owned),
                    _ => false,
                }
            })
            .collect();
        report.compliance_checks = crate::compliance::evaluate_multiple_rulesets_for_category(
            &project,
            &targeted,
            Some(sample.category.as_str()),
        );
    }

    Ok(report)
}

/// PDF内のテキストから建築面積を自動抽出する
///
/// "1,779.88㎡", "74.53 m2", "74.53m²" のようなパターンを拾う。
/// 複数ヒットした場合は最大値を建築面積とみなす（敷地面積との区別は次課題）。
pub fn infer_expected_from_texts(texts: &[ExtractedText]) -> Expected {
    // 数値 + 面積単位のパターン
    // 日本語: ㎡ m² M²
    let re = Regex::new(r"([\d,]+\.?\d*)\s*(?:㎡|m²|M²|m2|M2|ｍ2|ｍ2)").unwrap();

    let mut candidates: Vec<f64> = Vec::new();
    for t in texts {
        for cap in re.captures_iter(&t.content) {
            let raw = cap[1].replace(',', "");
            if let Ok(v) = raw.parse::<f64>()
                && (1.0..=1_000_000.0).contains(&v)
            {
                candidates.push(v);
            }
        }
    }

    candidates.sort_by(|a, b| b.partial_cmp(a).unwrap());

    Expected {
        building_area_sqm: candidates.first().copied(),
        total_floor_area_sqm: None,
        floor_area_sqm: None,
        wall_count_min: None,
        space_count_min: None,
        site_area_sqm: None,
        unit_cost_jpy_per_tsubo: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Point2D;

    #[test]
    fn test_metric_within_tolerance() {
        let m = Metric {
            expected: Some(100.0),
            actual: 105.0,
        };
        assert!((m.error_percent().unwrap() - 5.0).abs() < 1e-6);
        assert!(m.within(10.0));
        assert!(!m.within(3.0));
    }

    #[test]
    fn test_metric_no_expected() {
        let m = Metric {
            expected: None,
            actual: 100.0,
        };
        assert!(m.error_percent().is_none());
        assert!(m.within(0.0)); // expected が None なら常にpass
    }

    #[test]
    fn test_layer_status_matrix_aggregates() {
        use crate::compliance::{CheckStatus, ComplianceCheck};
        let make_check = |layer: &str, status: CheckStatus| ComplianceCheck {
            layer: layer.into(),
            ruleset_id: "test".into(),
            rule_id: "r".into(),
            rule_title: "t".into(),
            status,
            message: None,
        };
        let report = AccuracyReport {
            sample_id: "s1".into(),
            pdf_name: "s1.pdf".into(),
            title: None,
            category: None,
            building_area: Metric {
                expected: None,
                actual: 0.0,
            },
            floor_area: Metric {
                expected: None,
                actual: 0.0,
            },
            wall_count: Metric {
                expected: None,
                actual: 0,
            },
            space_count: Metric {
                expected: None,
                actual: 0,
            },
            site_area: None,
            building_area_from_site_plan: None,
            max_height_mm: None,
            estimate: None,
            normalization: None,
            compliance_layers: std::collections::BTreeMap::new(),
            compliance_checks: vec![
                make_check("national", CheckStatus::Pass),
                make_check("national", CheckStatus::Fail),
                make_check("regional", CheckStatus::NotApplicable),
                make_check("regional", CheckStatus::Unknown),
                make_check("regional", CheckStatus::Pass),
            ],
        };
        let summary = AccuracySummary::new(vec![report]);
        let matrix = summary.layer_status_matrix();
        assert_eq!(matrix.get("national"), Some(&(1, 1, 0, 0)));
        assert_eq!(matrix.get("regional"), Some(&(1, 0, 1, 1)));
    }

    #[test]
    fn test_infer_from_texts_japanese() {
        let texts = vec![
            ExtractedText {
                origin: Point2D::new(0.0, 0.0),
                font_size: 10.0,
                content: "1,779.88㎡".into(),
            },
            ExtractedText {
                origin: Point2D::new(0.0, 0.0),
                font_size: 10.0,
                content: "74.53m²".into(),
            },
        ];
        let expected = infer_expected_from_texts(&texts);
        // 最大値 1779.88 が建築面積候補
        assert!((expected.building_area_sqm.unwrap() - 1779.88).abs() < 1e-6);
    }

    #[test]
    fn test_markdown_row() {
        let report = AccuracyReport {
            sample_id: String::new(),
            pdf_name: "test.pdf".into(),
            title: None,
            category: None,
            compliance_layers: std::collections::BTreeMap::new(),
            compliance_checks: Vec::new(),
            building_area: Metric {
                expected: Some(100.0),
                actual: 98.0,
            },
            floor_area: Metric {
                expected: Some(100.0),
                actual: 95.0,
            },
            wall_count: Metric {
                expected: Some(4),
                actual: 10,
            },
            space_count: Metric {
                expected: Some(2),
                actual: 3,
            },
            site_area: None,
            building_area_from_site_plan: None,
            max_height_mm: None,
            estimate: None,
            normalization: None,
        };
        let row = report.markdown_row();
        assert!(row.contains("test.pdf"));
        assert!(row.contains("98.0/100.0"));
    }
}
