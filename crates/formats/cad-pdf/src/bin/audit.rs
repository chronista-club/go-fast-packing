//! gfp-audit — 積算評価 CLI
//!
//! 使い方:
//! ```sh
//! cargo run -p cad-pdf --bin gfp-audit --release
//!   → sample/fixtures/manifest.toml を読み込み、target/audit-report.md と audit-report.json を生成
//!
//! cargo run -p cad-pdf --bin gfp-audit --release -- --fixtures <dir> --out <dir>
//!   → カスタムパスを指定
//! ```

use cad_pdf::{
    AccuracySummary, Manifest, default_rules_dir, load_rules,
    measure_accuracy_for_sample_with_rules,
};
use std::path::PathBuf;

struct Cli {
    fixtures: PathBuf,
    out_dir: PathBuf,
    verbose: bool,
    llm: bool,
}

fn parse_args() -> Cli {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut fixtures = PathBuf::from("sample/fixtures");
    let mut out_dir = PathBuf::from("target");
    let mut verbose = false;
    let mut llm = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--fixtures" => {
                fixtures = PathBuf::from(it.next().expect("--fixtures <dir>"));
            }
            "--out" => {
                out_dir = PathBuf::from(it.next().expect("--out <dir>"));
            }
            "-v" | "--verbose" => verbose = true,
            "--llm" => llm = true,
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            _ => eprintln!("unknown arg: {}", arg),
        }
    }
    Cli {
        fixtures,
        out_dir,
        verbose,
        llm,
    }
}

fn print_help() {
    println!(
        "\
gfp-audit — PDF図面からの積算・法規適合評価レポート生成

USAGE:
    gfp-audit [--fixtures <dir>] [--out <dir>] [-v]

OPTIONS:
    --fixtures <dir>   マニフェストのあるフィクスチャディレクトリ (default: sample/fixtures)
    --out <dir>        レポート出力先 (default: target)
    -v, --verbose      詳細ログ
    --llm              LLM (Claude Sonnet) 補助を有効化 (要 ANTHROPIC_API_KEY)
    -h, --help         ヘルプ表示

OUTPUT:
    <out>/audit-report.md       Markdown (営業・クライアント向け)
    <out>/audit-report.json     JSON (CI/ダッシュボード)
"
    );
}

fn main() {
    let cli = parse_args();

    let manifest_path = cli.fixtures.join("manifest.toml");
    let manifest = match Manifest::load(&manifest_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("❌ manifest 読込失敗 ({:?}): {}", manifest_path, e);
            std::process::exit(1);
        }
    };
    if cli.verbose {
        println!("📋 manifest.toml ({} samples)", manifest.samples.len());
    }

    let rules = load_rules(&default_rules_dir()).unwrap_or_default();
    if cli.verbose {
        println!("📖 規則セット {} 件読み込み", rules.len());
    }

    // residential / commercial で expected 値があるサンプルを対象に
    let targeted: Vec<&cad_pdf::Sample> = manifest
        .samples
        .iter()
        .filter(|s| matches!(s.category.as_str(), "residential" | "commercial"))
        .collect();

    println!("🔍 対象サンプル: {} 件", targeted.len());

    let mut reports = Vec::new();
    for sample in targeted {
        let pdf = sample.pdf_path(&cli.fixtures);
        if !pdf.exists() {
            eprintln!("  skip [{}]: PDF が見つかりません ({:?})", sample.id, pdf);
            continue;
        }
        print!("  ⏳ {} ({})... ", sample.title, sample.id);
        match measure_accuracy_for_sample_with_rules(&cli.fixtures, sample, &rules) {
            Ok(r) => {
                println!("✅");
                reports.push(r);
            }
            Err(e) => {
                println!("❌ {}", e);
            }
        }
    }

    // LLM 補助 (--llm フラグ & ANTHROPIC_API_KEY が必要)
    if cli.llm {
        match cad_pdf::llm::AnthropicClient::from_env() {
            Some(client) => {
                println!("🤖 LLM 補助有効 (Claude Sonnet)");
                let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                rt.block_on(enrich_with_llm(&mut reports, &client, cli.verbose));
            }
            None => {
                eprintln!("⚠️  --llm 指定だが ANTHROPIC_API_KEY が未設定、スキップします");
            }
        }
    }

    let summary = AccuracySummary::new(reports);

    std::fs::create_dir_all(&cli.out_dir).ok();
    let md_path = cli.out_dir.join("audit-report.md");
    let json_path = cli.out_dir.join("audit-report.json");
    let html_path = cli.out_dir.join("audit-report.html");

    let md = render_report_with_header(&summary);
    std::fs::write(&md_path, &md).expect("write md");
    std::fs::write(&json_path, summary.to_json().expect("json")).expect("write json");
    std::fs::write(&html_path, markdown_to_html(&md)).expect("write html");

    println!();
    println!("📄 Markdown: {}", md_path.display());
    println!(
        "🌐 HTML:     {}  (ブラウザで開いて印刷→PDF保存可)",
        html_path.display()
    );
    println!("📊 JSON:     {}", json_path.display());

    // 見どころダイジェスト
    println!();
    print_digest(&summary);
}

/// 提出用テンプレート: Markdown にヘッダー (案件名、日時、凡例) を強化
fn render_report_with_header(summary: &AccuracySummary) -> String {
    let mut out = String::new();
    out.push_str("# GFP 積算・法規適合 評価レポート\n\n");
    out.push_str(&format!(
        "**生成日時**: {}  \n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S JST")
    ));
    out.push_str(&format!(
        "**対象サンプル数**: {}  \n",
        summary.samples.len()
    ));
    out.push_str("**生成元**: gfp-audit CLI (cad-pdf)  \n\n");

    // 🏢 案件サマリーカード (First View — 各案件の主要数字を一覧)
    out.push_str("## 🏢 案件サマリー\n\n");
    out.push_str("<div class=\"case-grid\">\n\n");
    for s in &summary.samples {
        out.push_str(&render_case_card(s));
    }
    out.push_str("</div>\n\n");
    out.push_str("---\n\n");
    out.push_str(&summary.to_markdown());
    out.push_str("\n\n---\n\n");
    out.push_str("_このレポートは gfp-audit により自動生成されました。_\n");
    out
}

/// 1案件のサマリーカード (HTML として埋め込み、Markdown パーサで保持される)
fn render_case_card(r: &cad_pdf::AccuracyReport) -> String {
    let (pass, fail, na, unknown) = count_statuses_of(r);
    let applicable = pass + fail;
    let pass_rate = if applicable > 0 {
        format!("{:.0}%", pass as f64 / applicable as f64 * 100.0)
    } else {
        "—".to_string()
    };

    let site_area = r
        .site_area
        .as_ref()
        .map(|m| format!("{:.1} m²", m.actual))
        .unwrap_or_else(|| "—".into());
    let bldg_area = r
        .building_area_from_site_plan
        .as_ref()
        .map(|m| format!("{:.1} m²", m.actual))
        .unwrap_or_else(|| format!("{:.1} m²", r.building_area.actual));
    let floor_area = if r.floor_area.actual > 0.0 {
        format!("{:.1} m²", r.floor_area.actual)
    } else {
        "—".into()
    };
    let height = r
        .max_height_mm
        .map(|h| format!("{:.0} mm", h))
        .unwrap_or_else(|| "—".into());

    let title = r.title.as_deref().unwrap_or(&r.pdf_name);
    let category = r.category.as_deref().unwrap_or("-");
    let cat_label = match category {
        "residential" => "🏠 住宅",
        "commercial" => "🏪 商業",
        "survey" => "📐 測量",
        _ => category,
    };

    let norm_block = if let Some(n) = &r.normalization {
        let module = n
            .detected_module_mm
            .map(|m| format!("{:.0}mm", m))
            .unwrap_or_else(|| "検出なし".into());
        format!(
            r#"<p class="case-norm">
🔧 正規化: モジュール <strong>{}</strong> · 最大ギャップ <strong>{:.1}mm</strong> · 平均 <strong>{:.2}mm</strong>
</p>
"#,
            module, n.max_gap_mm, n.avg_gap_mm
        )
    } else {
        String::new()
    };

    let estimate_block = if let Some(e) = &r.estimate {
        format!(
            r#"<div class="case-estimate">
<div class="estimate-label">推定工事費</div>
<div class="estimate-total">{}</div>
<div class="estimate-detail">{:.0}坪 × {:.0}万円/坪 <span class="est-source">({})</span></div>
</div>
"#,
            e.total_jpy_formatted(),
            e.floor_area_tsubo,
            e.unit_cost_jpy_per_tsubo / 10_000.0,
            e.source,
        )
    } else {
        String::new()
    };

    format!(
        r#"<div class="case-card">
<h3>{}</h3>
<p class="case-meta">{} · <code>{}</code></p>
{}<table class="case-table">
<tr><th>敷地面積</th><td>{}</td></tr>
<tr><th>建築面積</th><td>{}</td></tr>
<tr><th>床面積</th><td>{}</td></tr>
<tr><th>建物高さ</th><td>{}</td></tr>
<tr><th>壁 / 室</th><td>{} / {}</td></tr>
</table>
{}<p class="case-compliance">
規則適合: <strong>{}</strong> (Pass <b>{}</b> · Fail <b>{}</b> · N/A <b>{}</b> · Unk <b>{}</b>)
</p>
</div>

"#,
        title,
        cat_label,
        r.sample_id,
        estimate_block,
        site_area,
        bldg_area,
        floor_area,
        height,
        r.wall_count.actual,
        r.space_count.actual,
        norm_block,
        pass_rate,
        pass,
        fail,
        na,
        unknown
    )
}

fn print_digest(summary: &AccuracySummary) {
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!(" 📊 ダイジェスト");
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!("  サンプル数:  {}", summary.stats.total_samples);
    println!("  平均面積誤差: {:.2}%", summary.stats.avg_area_error_pct);
    println!("  最大面積誤差: {:.2}%", summary.stats.max_area_error_pct);
    println!("  最小面積誤差: {:.2}%", summary.stats.min_area_error_pct);
    println!();
    for s in &summary.samples {
        let (p, f, na, u) = count_statuses_of(s);
        println!(
            "  🏠 {} ({})",
            s.title.as_deref().unwrap_or(""),
            s.sample_id
        );
        if let Some(e) = &s.estimate {
            println!(
                "     💰 推定工事費: {} ({:.0}坪 × {:.0}万円/坪)",
                e.total_jpy_formatted(),
                e.floor_area_tsubo,
                e.unit_cost_jpy_per_tsubo / 10_000.0
            );
        }
        if let Some(site) = &s.site_area {
            println!("     敷地面積 (敷地図): {:.1} m²", site.actual);
        }
        if let Some(bldg) = &s.building_area_from_site_plan {
            println!("     建築面積 (敷地図推論): {:.1} m²", bldg.actual);
        }
        if let Some(h) = s.max_height_mm {
            println!("     建物最大高さ (立面図): {:.0} mm", h);
        }
        if let Some(n) = &s.normalization {
            let m = n
                .detected_module_mm
                .map(|m| format!("{:.0}mm", m))
                .unwrap_or_else(|| "—".into());
            println!(
                "     🔧 正規化: module={} maxGap={:.1}mm avgGap={:.2}mm",
                m, n.max_gap_mm, n.avg_gap_mm
            );
        }
        println!(
            "     規則適合: Pass={} Fail={} N/A={} Unknown={}",
            p, f, na, u
        );
    }
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
}

/// Markdown を HTML に変換 (簡易CSS付き、A4印刷対応)
fn markdown_to_html(md: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(md, opts);
    let mut body = String::new();
    html::push_html(&mut body, parser);

    let css = r#"
<style>
  @page { size: A4; margin: 15mm; }
  body {
    font-family: "Hiragino Kaku Gothic ProN", "Yu Gothic", "Meiryo", -apple-system, sans-serif;
    line-height: 1.6; max-width: 1100px; margin: 2rem auto; padding: 0 1rem; color: #222;
    background: #f6f7f9;
  }
  h1 {
    border-bottom: 4px solid #2b5d8a; padding-bottom: .5rem; color: #1a4068;
    font-size: 1.8rem;
  }
  h2 {
    border-left: 6px solid #2b5d8a; padding-left: .75rem;
    margin-top: 2.5rem; color: #1a4068;
  }
  h3 { color: #2b5d8a; margin: 0 0 .4rem 0; font-size: 1.1rem; }
  table { border-collapse: collapse; width: 100%; margin: 1rem 0; font-size: .88em; background: white; }
  th, td { border: 1px solid #d0d7de; padding: .4rem .6rem; text-align: left; }
  th { background: #eef3f7; font-weight: 600; }
  tr:nth-child(even) td { background: #fafbfc; }
  code { background: #f3f3f3; padding: .1rem .3rem; border-radius: 3px; font-size: .9em; }
  strong { color: #1a4068; }
  hr { border: none; border-top: 1px solid #ddd; margin: 2rem 0; }

  /* 🏢 案件サマリーカードグリッド */
  .case-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
    gap: 1rem;
    margin: 1rem 0 2rem;
  }
  .case-card {
    background: white;
    border-left: 5px solid #2b5d8a;
    border-radius: 4px;
    padding: 1rem 1.2rem;
    box-shadow: 0 1px 3px rgba(0,0,0,0.06);
  }
  .case-meta { color: #666; font-size: .85em; margin: 0 0 .8rem; }
  .case-table { margin: .4rem 0 .8rem; font-size: .88em; background: transparent; }
  .case-table th {
    background: transparent; border: none; padding: 2px 8px 2px 0;
    color: #666; font-weight: normal; width: 40%;
  }
  .case-table td { border: none; padding: 2px 0; font-weight: 600; color: #1a4068; }
  .case-table tr:nth-child(even) td { background: transparent; }
  .case-compliance {
    font-size: .85em; background: #eef3f7; padding: .4rem .6rem;
    border-radius: 3px; margin: .5rem 0 0;
  }
  .case-compliance b { color: #1a4068; }

  .case-estimate {
    background: linear-gradient(135deg, #fff4e1 0%, #ffe7c2 100%);
    border-left: 4px solid #c8841d;
    padding: .6rem .8rem; margin: .6rem 0; border-radius: 4px;
  }
  .estimate-label { font-size: .75em; color: #8b5a11; margin-bottom: .1rem; }
  .estimate-total { font-size: 1.5rem; font-weight: 700; color: #8b5a11; }
  .estimate-detail { font-size: .8em; color: #8b5a11; margin-top: .1rem; }
  .est-source { color: #b37f3a; font-size: .9em; }

  .case-norm {
    font-size: .78em; color: #476a8c; margin: .4rem 0;
    padding: .3rem .5rem; background: #f0f7ff; border-radius: 3px;
  }
  .case-norm strong { color: #1a4068; }

  @media print {
    body { margin: 0; background: white; }
    h1, h2 { page-break-after: avoid; }
    table, .case-card { page-break-inside: avoid; }
    .case-grid { gap: .5rem; }
  }
</style>
"#;

    format!(
        "<!DOCTYPE html>\n<html lang=\"ja\"><head><meta charset=\"UTF-8\"><title>GFP 積算評価レポート</title>{}</head><body>{}</body></html>",
        css, body
    )
}

/// LLM 補助で AccuracyReport を拡充する
/// - Unknown/Fail 規則の原因を日本語で説明 (最大3件/案件)
/// - 結果をローカルファイルキャッシュに保存し、2回目以降は API 呼出しを回避
async fn enrich_with_llm(
    reports: &mut [cad_pdf::AccuracyReport],
    client: &cad_pdf::llm::AnthropicClient,
    verbose: bool,
) {
    use cad_pdf::llm_cache::{CachedResult, FileCache, LabelCache, label_key};
    use futures::future::join_all;

    let cache_path = FileCache::default_path();
    let mut cache = FileCache::load(&cache_path);
    if verbose {
        println!(
            "💾 キャッシュ: {} 件 (from {})",
            cache.len(),
            cache_path.display()
        );
    }

    for r in reports.iter_mut() {
        // Unknown or Fail の rule について、説明を追加
        let targets: Vec<(String, String)> = r
            .compliance_checks
            .iter()
            .filter(|c| {
                matches!(
                    c.status,
                    cad_pdf::CheckStatus::Unknown | cad_pdf::CheckStatus::Fail
                )
            })
            .take(3)
            .map(|c| (c.rule_id.clone(), c.rule_title.clone()))
            .collect();

        if targets.is_empty() {
            continue;
        }

        // キャッシュヒットと未ヒットに分離
        let mut cached_hits: Vec<(String, String)> = Vec::new();
        let mut to_fetch: Vec<(String, String, String)> = Vec::new(); // (rule_id, title, key)
        for (rule_id, title) in &targets {
            let key = label_key("explain", rule_id);
            if let Some(hit) = cache.get(&key)
                && let Some(s) = hit.value.as_str()
            {
                cached_hits.push((rule_id.clone(), s.to_string()));
            } else {
                to_fetch.push((rule_id.clone(), title.clone(), key));
            }
        }

        if verbose {
            println!(
                "  🤖 {}: cache_hit={} api_fetch={}",
                r.sample_id,
                cached_hits.len(),
                to_fetch.len()
            );
        }

        // キャッシュヒットをレポートに反映
        for (rule_id, text) in cached_hits {
            if let Some(check) = r
                .compliance_checks
                .iter_mut()
                .find(|c| c.rule_id == rule_id)
            {
                let existing = check.message.clone().unwrap_or_default();
                check.message = Some(if existing.is_empty() {
                    format!("🤖 {}", text)
                } else {
                    format!("{} | 🤖 {}", existing, text)
                });
            }
        }

        // 未ヒットだけ API 呼出
        if to_fetch.is_empty() {
            continue;
        }
        let context = format!(
            "サンプル: {}, 床面積: {:.0}m², 壁数: {}",
            r.sample_id, r.floor_area.actual, r.wall_count.actual
        );
        let fetches = to_fetch
            .iter()
            .map(|(id, title, _)| client.explain_violation(id, title, &context));
        let results = join_all(fetches).await;

        for ((rule_id, _, key), result) in to_fetch.iter().zip(results) {
            if let Ok(text) = result {
                let trimmed = text.trim().to_string();
                cache.put(
                    key.clone(),
                    CachedResult::from_llm(serde_json::Value::String(trimmed.clone()), 1.0),
                );
                if let Some(check) = r
                    .compliance_checks
                    .iter_mut()
                    .find(|c| c.rule_id == *rule_id)
                {
                    let existing = check.message.clone().unwrap_or_default();
                    check.message = Some(if existing.is_empty() {
                        format!("🤖 {}", trimmed)
                    } else {
                        format!("{} | 🤖 {}", existing, trimmed)
                    });
                }
            }
        }
    }

    if let Err(e) = cache.save() {
        eprintln!("⚠️  キャッシュ保存失敗: {}", e);
    } else if verbose {
        println!("💾 キャッシュ保存: {} 件", cache.len());
    }
}

fn count_statuses_of(r: &cad_pdf::AccuracyReport) -> (usize, usize, usize, usize) {
    use cad_pdf::CheckStatus;
    let mut p = 0;
    let mut f = 0;
    let mut na = 0;
    let mut u = 0;
    for c in &r.compliance_checks {
        match c.status {
            CheckStatus::Pass => p += 1,
            CheckStatus::Fail => f += 1,
            CheckStatus::NotApplicable => na += 1,
            CheckStatus::Unknown => u += 1,
        }
    }
    (p, f, na, u)
}
