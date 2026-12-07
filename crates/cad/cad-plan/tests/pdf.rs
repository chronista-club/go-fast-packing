//! 清書の PDF (spec 16 REQ-PLAN-016、Epic「建築 CAD 1st」の段 11)。平面図と展開図を A3 の頁にし、原寸で印刷すると縮尺どおり。

use std::process::Command;

use cad_plan::mcp::{ExportInput, PlanMcp, WriteInput};
use cad_plan::parse;
use cad_plan::pdf::{document_pdf, floor_sheet};
use rmcp::handler::server::wrapper::Parameters;

const HOUSE: &str = include_str!("fixtures/sample-house.gfp");
const SURVEY: &str = include_str!("fixtures/survey-washitsu.gfp");

/// 頁の数 (`/Type/Page` の数。`/Pages` は数えない)
fn pages(pdf: &[u8]) -> usize {
    let s = String::from_utf8_lossy(pdf);
    s.matches("/Type/Page").count() - s.matches("/Type/Pages").count()
}

/// A3 横 (420 × 297 mm = 1190.55 × 841.89 pt) の MediaBox がある
fn has_a3(pdf: &[u8]) -> bool {
    let s = String::from_utf8_lossy(pdf);
    s.contains("/MediaBox[0 0 1190.55") && s.contains(" 841.88")
}

#[test]
fn a_floor_becomes_an_a3_sheet_at_a_standard_scale_without_the_tracing_aids() {
    // 7,280 × 7,280 の 1F (まわりに寸法と通り芯の余白 2,600 ずつ) は 1:50 で A3 に収まる
    let plan = parse(HOUSE).unwrap();
    let svg = floor_sheet(&plan, "1F").unwrap();
    assert!(
        svg.contains(r#"width="420mm" height="297mm""#),
        "{}",
        &svg[..300]
    );
    assert!(svg.contains("1F 平面図"));
    assert!(svg.contains("A3・1:50（原寸印刷）"), "{}", &svg[..1200]);
    // 下図の画像と壁候補 (なぞるための補助) は清書に入れない
    let traced = HOUSE.replace(
        "        // 通り芯のスパン寸法",
        "        sketch source=\"設計図/x.pdf\" page=1 {\n            line x1=0 y1=0 x2=1000 y2=0\n        }\n        // 通り芯のスパン寸法",
    );
    let svg = floor_sheet(&parse(&traced).unwrap(), "1F").unwrap();
    assert!(!svg.contains("data-kind=\"sketch\""));
}

#[test]
fn the_document_pdf_has_one_a3_page_per_plan_and_elevation() {
    let plan = parse(SURVEY).unwrap();
    let pdf = document_pdf(&plan).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    // 実測メモだけの階 (平面が無い) は展開図 1 枚
    assert_eq!(pages(&pdf), 1);
    assert!(has_a3(&pdf));

    let plan = parse(HOUSE).unwrap();
    assert_eq!(pages(&document_pdf(&plan).unwrap()), 1, "平面 1 枚");

    let empty = parse("gfp version=1\nbuilding \"b\" {\n    floor \"1F\" level=0 height=2400\n}\n")
        .unwrap();
    let e = document_pdf(&empty).unwrap_err();
    assert!(e.contains("図が無い"), "{e}");
}

#[test]
fn the_pdf_keeps_the_japanese_text_selectable() {
    if Command::new("pdftotext").arg("-v").output().is_err() {
        eprintln!("pdftotext 不在のため skip");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("survey.pdf");
    std::fs::write(&path, document_pdf(&parse(SURVEY).unwrap()).unwrap()).unwrap();
    let out = Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    // 書体を埋め込んだ文字 (輪郭にしない) なので、検索・コピーできる
    assert!(text.contains("2,320"), "{text}");
    // 和文は、和文の書体がある環境で (Hiragino / Noto CJK 等。無い CI では字が落ちる)
    let fonts = Command::new("pdffonts").arg(&path).output();
    let cjk = fonts.is_ok_and(|o| {
        let f = String::from_utf8_lossy(&o.stdout);
        ["Hiragino", "Noto", "CJK", "Yu", "Meiryo", "IPA"]
            .iter()
            .any(|n| f.contains(n))
    });
    if cjk {
        assert!(text.contains("和室 展開図"), "{text}");
    }
}

#[tokio::test]
async fn plan_export_writes_the_pdf_next_to_the_document() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: HOUSE.to_string(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let r = m
        .plan_export(Parameters(ExportInput {
            path: None,
            format: "pdf".into(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["path"], "GFP/plan.pdf");
    assert_eq!(v["sheets"][0], "1F 平面図 (1:50)");
    let bytes = std::fs::read(case.path().join("GFP/plan.pdf")).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}
