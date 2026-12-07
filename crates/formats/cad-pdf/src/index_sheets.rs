//! 図面集の目次抽出 — 図面集リーダー層 第三スライス (IndexSheets)。
//!
//! ## 位置づけ (2026-07-14)
//!
//! 図面集 PDF の各ページ右下タイトル欄から {図面番号・図面名・分野} を決定論で拾い、
//! ページ→図面のマップを返す。生 PDF と完全 cad-core モデル (Phase 2) の間を埋める層で、
//! 幾何抽出なしで成立する (AI 積算士が図面集を navigate するための目次)。
//!
//! ## なぜ word 層 + ラベルアンカリングか (実データ検証、大和リース A3 図面)
//!
//! タイトル欄は「図面番号」「図面名称」「工事名称」等のラベルと値が並ぶミニ帳票で、
//! 値はラベルの**右〜右下にオフセット**する (例: 図面番号ラベル y=803 → 値 AG-01 y=810)。
//! [`crate::table::extract_table`] の行クラスタリングはラベルと値を別行に割ってしまい
//! 空間関係が失われるため、ここでは [`crate::table::extract_words`] の座標付き word 層を
//! 使い、ラベル word の右下近傍を値として拾う (ラベルアンカリング)。
//!
//! ## 決定論に徹する (needs_vision で RenderRegion へ委譲)
//!
//! text 層が読める限りサーバ側の純関数で完結する。埋込 CID で化ける図面は word が空になり、
//! `needs_vision=true` を立てて [`crate::render::render_region`] (vision) に委ねる
//! (`suspect_decimal → RenderRegion` と同型)。値が拾えなくても `raw_text` (タイトル欄全文)
//! を常に返すのでロスレス — 積算士が目視で補える。

use std::path::Path;

use serde::Serialize;

use crate::error::{PdfError, Result};
use crate::render::Region;
use crate::table::{TextWord, extract_words_with_page_size};

/// 図面集の 1 ページ = 1 図面の目次エントリ。
#[derive(Debug, Clone, Serialize)]
pub struct SheetEntry {
    /// ページ番号 (1 始まり)
    pub page: usize,
    /// 図面番号 (例: "AG-01")。タイトル欄で拾えなければ None。
    pub drawing_no: Option<String>,
    /// 図面名称 (例: "工事区分表(1)")。拾えなければ None。
    pub name: Option<String>,
    /// 分野 (意匠 / 構造 / 電気 / 機械設備 / 外構)。best-effort 推定、確信が無ければ None。
    pub discipline: Option<String>,
    /// 決定論で図番**または**図面名が取れなかった — RenderRegion (vision) で補読すべきページ。
    /// (B2, MCP-FEEDBACK-2026-08-30: 旧仕様の「両方取れなかった時のみ」では、図面名だけ
    /// 取れたページの図番欠落が黙って通り、目次の出典台帳としての役目が崩れる)
    pub needs_vision: bool,
    /// タイトル欄領域の全 word を読み順で連結した生テキスト (ロスレスなフォールバック)。
    pub raw_text: String,
}

/// 図面集全体の目次。
#[derive(Debug, Clone, Serialize)]
pub struct SheetIndex {
    /// PDF の総ページ数
    pub page_count: usize,
    pub sheets: Vec<SheetEntry>,
}

/// 図面集 PDF の目次を返す。`start_page`/`end_page` は 1 始まり (省略時は全ページ)。
///
/// 各ページのタイトル欄 ([`Region::title_block`]) をword層で読み、
/// ラベルアンカリングで {図面番号・図面名・分野} を決定論抽出する。
/// ページ数と走査範囲の寸法をそれぞれ1回のpdfinfoで取得する。
pub fn index_sheets(
    pdf_path: &Path,
    start_page: Option<usize>,
    end_page: Option<usize>,
) -> Result<SheetIndex> {
    let total = page_count(pdf_path)?;
    if total == 0 {
        return Ok(SheetIndex {
            page_count: 0,
            sheets: Vec::new(),
        });
    }
    let start = start_page.unwrap_or(1).max(1);
    let end = end_page.unwrap_or(total).min(total);

    let mut sheets = Vec::new();
    if start > end {
        return Ok(SheetIndex {
            page_count: total,
            sheets,
        });
    }
    let geometries = match crate::render::page_geometries(pdf_path, start, end) {
        Ok(geometries) => geometries,
        Err(error @ PdfError::ExecutionLimit(_)) => return Err(error),
        Err(error) => {
            tracing::warn!("pdfinfo の一括寸法を読めず bbox の寸法へ倒す: {error}");
            Default::default()
        }
    };
    for page in start..=end {
        let page_size = geometries
            .get(&page)
            .map(|geometry| geometry.displayed_size_pt());
        if page_size.is_none() {
            tracing::warn!("pdfinfo の実効寸法が無いため bbox の寸法へ倒す (page {page})");
        }
        let entry = page_entry(
            page,
            extract_words_with_page_size(pdf_path, page, Some(Region::title_block()), page_size),
        )?;
        sheets.push(entry);
    }

    Ok(SheetIndex {
        page_count: total,
        sheets,
    })
}

/// 読めないページはvisionへ渡す。実行失敗の扱いをページ分類から分離する。
fn page_entry(page: usize, extracted: Result<crate::table::WordLayer>) -> Result<SheetEntry> {
    Ok(match extracted {
        Ok(layer) => classify_page(page, &layer.words),
        Err(error @ PdfError::ExecutionLimit(_)) => return Err(error),
        Err(_) => SheetEntry {
            page,
            drawing_no: None,
            name: None,
            discipline: None,
            needs_vision: true,
            raw_text: String::new(),
        },
    })
}

/// PDF の総ページ数を返す。`pdfinfo` (poppler) の "Pages:" 行を読む。
pub fn page_count(pdf_path: &Path) -> Result<usize> {
    let output = crate::process::output(crate::process::command("pdfinfo").arg(pdf_path))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PdfError::Extract(format!(
            "pdfinfo がページ数の取得に失敗: {}",
            stderr.trim()
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("Pages:"))
        .and_then(|rest| rest.trim().parse::<usize>().ok())
        .ok_or_else(|| PdfError::Extract("pdfinfo 出力から Pages: を読めませんでした".to_string()))
}

/// タイトル欄の word 群から 1 ページ分の目次エントリを組む。
fn classify_page(page: usize, words: &[TextWord]) -> SheetEntry {
    let raw_text = raw_text_of(words);

    // CAD 出力では「E-02」が「E」「-」「02」の 3 word に割れる (実測) ので、ハイフン前後の
    // 空白を詰める (台帳の図番照合 = R4 の差分検出で同一視できるように)。
    let drawing_no = value_after_label(words, "図面番号").map(|v| normalize_drawing_no(&v));
    // 「図面名称」が一般的だが「図面名」表記もあるため両方試す
    let name = value_after_label(words, "図面名称").or_else(|| value_after_label(words, "図面名"));
    let discipline = classify_discipline(name.as_deref(), drawing_no.as_deref());

    // 図番・図面名のどちらかが欠けたら vision で補読すべき、という印 (B2)。
    // 「どちらか拾えれば十分」だと図番 null が黙って通り、目次を数量拾いの
    // 出典台帳にする設計意図が静かに崩れる (M-003 実測)。
    let needs_vision = drawing_no.is_none() || name.is_none();

    SheetEntry {
        page,
        drawing_no,
        name,
        discipline,
        needs_vision,
        raw_text,
    }
}

/// word を読み順 (上→下、左→右) に連結する。
fn raw_text_of(words: &[TextWord]) -> String {
    let mut ws: Vec<&TextWord> = words.iter().collect();
    ws.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
    ws.iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 横ギャップ上限の下限 (pt)。値セルの中央に置かれた短い値まで届く幅 (≈ 42mm)。
///
/// ラベル寸法比例 (`aw*2` / `ah*6`) だけだと、極小フォントのラベル (実測: 高さ 2.8pt・
/// 幅 8.4pt → 上限 16.8pt) で値セルに届かない。値はセル中央寄せが多く、短い名前ほど
/// ラベルから離れる (実測: 「特記仕様書（１）」は 51pt、「配置図」は 67pt)。
/// 広げても隣のセルを盗まないのは、ラベル行の**次のラベル**を境界にして候補を切るため
/// (`value_after_label` の `cell_end`)。候補は近い順に選ぶので、近くに値があれば上限は効かない。
const H_CAP_MIN_PT: f64 = 120.0;

/// 図番の表記ゆれを詰める: ハイフン (半角 / 全角 / ダッシュ) の前後の空白を除く。
/// 全角→半角の変換はしない (Ｍ－003 のような原本表記を保つ。照合側で正規化する)。
fn normalize_drawing_no(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let is_dash = |c: char| matches!(c, '-' | '－' | '‐' | '–' | '—');
    for (i, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            let prev_dash = out.chars().last().is_some_and(is_dash);
            let next_dash = chars[i + 1..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_some_and(|c| is_dash(*c));
            if prev_dash || next_dash {
                continue;
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// ラベル word の近傍の値を拾う (ラベルアンカリング)。
///
/// タイトル欄は 2 形式ある:
/// - **横並び** (大和リース型): 値がラベルの右〜右下にオフセットする
/// - **縦 2 段組** (M-003 型、日本の図面で主流): ラベル行の直下に値行が並ぶ
///
/// 判定順: ① ラベルと**同じ視覚行**の右に値があればそれ (横並び) → ② ラベルの**真下**
/// (x が重なる) に値があればそれ (2 段組) → ③ 右〜右下の近傍 (右下オフセット)。
/// ② を ③ より先に見るのは、2 段組では**隣のセル**の値 (縮尺の 1/200) も「右下」に入り、
/// 真下の本命 (Ｍ－003) より横距離で勝ってしまうため (M-003 実測、
/// 回帰テスト `two_row_title_block_anchors_below`)。
fn value_after_label(words: &[TextWord], label: &str) -> Option<String> {
    let anchor = words.iter().find(|w| w.text.contains(label))?;
    let ah = (anchor.y1 - anchor.y0).abs().max(1.0);
    let aw = (anchor.x1 - anchor.x0).abs().max(1.0);
    let acy = (anchor.y0 + anchor.y1) / 2.0;
    let v_tol = ah * 2.5;
    // 横ギャップの上限 (誤った値を返すより None にして raw_text フォールバックに委ねる)。
    let h_cap = (aw * 2.0).max(ah * 6.0).max(H_CAP_MIN_PT);

    let others = || {
        words
            .iter()
            .filter(|w| !std::ptr::eq(*w, anchor))
            .filter(|w| !looks_like_label(&w.text))
    };

    // 隣のセルの境界 = ラベル行でラベルより右にある**次のラベル語**の x0。ここより右は
    // 別のセル (2 段組で図番セルが空のとき、隣の縮尺の値 1/200 を図番にしない)。
    // 次のラベルが無ければ無限 (境界なし)。
    let cell_end = words
        .iter()
        .filter(|w| looks_like_label(&w.text))
        .filter(|w| (center_y(w) - acy).abs() <= ah && w.x0 > anchor.x1 + 0.5)
        .map(|w| w.x0)
        .fold(f64::INFINITY, f64::min);

    // 右〜右下の候補 (横方向に近い順 → 縦距離が近い順。同じ y 帯に受領印「年 月 日」等が
    // 同居するため、縦近さより横近さを優先する)。隣のセルは候補にしない。
    let mut right: Vec<&TextWord> = others()
        .filter(|w| w.x0 >= anchor.x1 - 2.0 && w.x0 < cell_end - 0.5)
        .filter(|w| w.x0 - anchor.x1 <= h_cap)
        .filter(|w| (center_y(w) - acy).abs() <= v_tol)
        .collect();
    right.sort_by(|a, b| {
        (a.x0 - anchor.x1).total_cmp(&(b.x0 - anchor.x1)).then(
            (center_y(a) - acy)
                .abs()
                .total_cmp(&(center_y(b) - acy).abs()),
        )
    });
    // ① 同じ視覚行 (縦中心がラベル高さ以内) の右隣 — 横並びタイトル欄。見るのは横に一番近い
    // 候補だけ。同じ行でも遠い語 (78pt 先の受領印「年」) が、右隣の少し下にある値 (AG-01) に
    // 勝たないように (Poppler 26.10 で「年」の縦中心がラベル高さの内側に入った、2026-10-25 実測)。
    let same_row = right
        .first()
        .filter(|w| (center_y(w) - acy).abs() <= ah)
        .copied();

    // ② 真下 (x が重なり、縦に 1〜2 行分だけ下) — 2 段組タイトル欄。縦距離 → x 位置の近さ。
    let mut below: Vec<&TextWord> = others()
        .filter(|w| w.x1 > anchor.x0 - 2.0 && w.x0 < anchor.x1 + aw)
        .filter(|w| {
            let dy = center_y(w) - acy;
            dy > ah * 0.5 && dy <= ah * 3.5
        })
        .collect();
    below.sort_by(|a, b| {
        (center_y(a) - acy).total_cmp(&(center_y(b) - acy)).then(
            (a.x0 - anchor.x0)
                .abs()
                .total_cmp(&(b.x0 - anchor.x0).abs()),
        )
    });

    // ③ 右下オフセット (大和リース型で真下判定に掛からない配置)。
    let seed: &TextWord = same_row
        .or_else(|| below.first().copied())
        .or_else(|| right.first().copied())?;
    let scy = center_y(seed);
    let sh = (seed.y1 - seed.y0).abs().max(1.0);

    // seed と同じ視覚行 (縦中心が近い) の word を左→右に並べ、横ギャップが開くか
    // 隣セルの境界 (`cell_end`) に当たるまで連結。2 段組では隣セルの値が同じ値行に並ぶ
    // (Ｍ－003 の右 20pt に縮尺の 1/200) ため、横ギャップだけでは切れない。境界をラベル語で
    // 取るのは、同じ行に割れた値 (「衛生設備」「平面図」) を切らないため。
    let mut run: Vec<&TextWord> = words
        .iter()
        .filter(|w| (center_y(w) - scy).abs() <= sh * 0.7)
        .filter(|w| w.x0 >= seed.x0 - 0.5 && w.x0 < cell_end - 0.5)
        .collect();
    run.sort_by(|a, b| a.x0.total_cmp(&b.x0));

    let mut out: Vec<&TextWord> = Vec::new();
    for w in run {
        match out.last() {
            None => out.push(w),
            Some(prev) if w.x0 - prev.x1 <= sh * 3.0 => out.push(w),
            _ => break,
        }
    }
    let text = out
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn center_y(w: &TextWord) -> f64 {
    (w.y0 + w.y1) / 2.0
}

/// タイトル欄の定番ラベル語 — 値の探索候補から除外する。2 段組タイトル欄では
/// ラベルの右隣に**別セルのラベル**が同じ行に並ぶため、除外しないとラベル語を
/// 値と誤認する (誤値より None が安全 = 本モジュールの原則)。
fn looks_like_label(text: &str) -> bool {
    [
        "図面番号",
        "図面名称",
        "工事名称",
        "設計年月日",
        "設計完了日",
        "依頼番号",
        "縮尺",
        "尺度",
        // 極小ラベル横長型タイトル欄 (2026-09-02 実測): 「JOB No,」「TEL」「承認 / 検図」の欄
        "JOB",
        "TEL",
        "承認",
        "検図",
    ]
    .iter()
    .any(|l| text.contains(l))
}

// 既存の公開パスは保ち、分野の判定規則は cad-core と共有する。
pub use cad_core::drawing::classify_discipline;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::table::extract_words;
    use std::process::Command;

    // 設計記録: pdfinfo→pdftotext→分類の接続を実PDFで確認する。
    #[test]
    fn index_generated_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let path = crate::test_fixture::write_rotated_fixture(tmp.path(), true);
        let index = index_sheets(&path, None, None).unwrap();
        assert_eq!(index.page_count, 1);
        assert_eq!(index.sheets.len(), 1);
        assert_eq!(index.sheets[0].page, 1);
        assert_eq!(index.sheets[0].raw_text, "TITLE");
        assert!(index.sheets[0].needs_vision);
    }

    // 実Popplerを透過wrapperで数える。環境変数は別test processだけへ渡し、並列テストへ漏らさない。
    #[cfg(unix)]
    fn run_counted_index(mode: &str, expected_info: usize, expected_text: usize) -> Vec<String> {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let pdf = crate::test_fixture::write_mixed_geometry_fixture(tmp.path());
        let log = tmp.path().join("calls.log");
        for program in ["pdfinfo", "pdftotext"] {
            let script = tmp.path().join(program);
            let failure = if program == "pdfinfo" {
                "if [ \"$1\" = -f ]; then
case \"$GFP_INDEX_TEST_MODE\" in
failed_info) exit 1;;
missing_page) \"$GFP_REAL_pdfinfo\" \"$@\" | sed '/^Page *2 size:/d'; exit $?;;
info_limit) dd if=/dev/zero bs=1048576 count=17 2>/dev/null; exit 0;;
esac
fi\n"
            } else {
                "if [ \"$GFP_INDEX_TEST_MODE\" = failed_text ] && [ \"$3\" = 3 ]; then exit 1; fi\n"
            };
            std::fs::write(&script, format!(
                "#!/bin/sh\nprintf '{program} %s\\n' \"$*\" >> \"$GFP_INDEX_TEST_LOG\"\n{failure}exec \"$GFP_REAL_{program}\" \"$@\"\n"
            )).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "index_sheets::tests::counted_index_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("GFP_POPPLER_DIR", tmp.path())
            .env(
                "GFP_REAL_pdfinfo",
                crate::process::command("pdfinfo").get_program(),
            )
            .env(
                "GFP_REAL_pdftotext",
                crate::process::command("pdftotext").get_program(),
            )
            .env("GFP_INDEX_TEST_MODE", mode)
            .env("GFP_INDEX_TEST_PDF", &pdf)
            .env("GFP_INDEX_TEST_LOG", &log)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let calls: Vec<String> = std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            calls.iter().filter(|s| s.starts_with("pdfinfo ")).count(),
            expected_info,
            "{calls:?}"
        );
        assert_eq!(
            calls.iter().filter(|s| s.starts_with("pdftotext ")).count(),
            expected_text,
            "{calls:?}"
        );
        calls
    }

    #[cfg(unix)]
    #[test]
    fn index_batches_geometry_and_preserves_mixed_rotations() {
        let calls = run_counted_index("full", 2, 4);
        assert!(calls.iter().any(|s| s.starts_with("pdfinfo -f 1 -l 4 ")));
    }

    #[cfg(unix)]
    #[test]
    fn index_batches_only_requested_pages() {
        let calls = run_counted_index("range", 2, 2);
        assert!(calls.iter().any(|s| s.starts_with("pdfinfo -f 2 -l 3 ")));
    }

    #[cfg(unix)]
    #[test]
    fn index_empty_range_only_reads_page_count() {
        run_counted_index("empty", 1, 0);
    }

    #[cfg(unix)]
    #[test]
    fn index_geometry_failure_keeps_bbox_fallback_without_per_page_retry() {
        run_counted_index("failed_info", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_missing_page_geometry_does_not_shift_other_pages() {
        run_counted_index("missing_page", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_text_failure_still_returns_a_vision_entry() {
        run_counted_index("failed_text", 2, 4);
    }

    #[cfg(unix)]
    #[test]
    fn index_geometry_execution_limit_aborts_before_reading_pages() {
        run_counted_index("info_limit", 2, 0);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "run_counted_indexから隔離processとして実行"]
    fn counted_index_fixture() {
        let path = std::path::PathBuf::from(std::env::var_os("GFP_INDEX_TEST_PDF").unwrap());
        let mode = std::env::var("GFP_INDEX_TEST_MODE").unwrap();
        if mode == "info_limit" {
            assert!(matches!(
                index_sheets(&path, None, None),
                Err(PdfError::ExecutionLimit(_))
            ));
            return;
        }
        let (start, end) = match mode.as_str() {
            "range" => (2, 3),
            "empty" => (5, 4),
            _ => (1, 4),
        };
        // 単ページAPIとの結果を比較する。wrapperは同じ失敗条件を両経路へ適用する。
        let expected: Vec<SheetEntry> = (start..=end)
            .map(|page| {
                page_entry(
                    page,
                    extract_words(&path, page, Some(Region::title_block())),
                )
                .unwrap()
            })
            .collect();
        if mode != "failed_info" && mode != "missing_page" {
            for entry in &expected {
                let title = if mode == "failed_text" && entry.page == 3 {
                    String::new()
                } else {
                    format!("TITLE-{}", entry.page)
                };
                assert_eq!(entry.raw_text, title);
                assert!(entry.needs_vision);
            }
        }
        std::fs::write(std::env::var_os("GFP_INDEX_TEST_LOG").unwrap(), "").unwrap();
        let index = index_sheets(&path, Some(start), Some(end)).unwrap();
        assert_eq!(index.page_count, 4);
        assert_eq!(
            serde_json::to_value(index.sheets).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    // 設計記録: 資源上限を「文字を拾えなかった」に変換しない。
    #[test]
    fn execution_limit_aborts_indexing_instead_of_becoming_vision_fallback() {
        let result = page_entry(2, Err(PdfError::ExecutionLimit("timeout".into())));
        assert!(matches!(result, Err(PdfError::ExecutionLimit(_))));
        let unreadable = page_entry(1, Err(PdfError::Extract("unreadable text".into()))).unwrap();
        assert!(unreadable.needs_vision);
        assert_eq!(unreadable.page, 1);
    }

    fn tw(text: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> TextWord {
        TextWord {
            text: text.into(),
            x0,
            y0,
            x1,
            y1,
        }
    }

    /// 実データ (大和リース A3 図面 page1 タイトル欄) の座標でラベルアンカリングを検証。
    fn yamato_title_block() -> Vec<TextWord> {
        vec![
            tw("工事名称", 846.12, 766.58, 872.63, 773.21),
            tw("図面名称", 846.12, 785.30, 872.63, 791.93),
            tw("（仮称）さくらドラッグ東店", 873.60, 772.41, 984.09, 781.61),
            tw("新築工事", 993.30, 772.41, 1030.13, 781.61),
            tw("工事区分表(1)", 873.60, 791.01, 933.45, 800.21),
            tw("依頼番号", 928.92, 803.42, 955.43, 810.17),
            tw("図面番号", 1011.96, 803.54, 1038.47, 810.17),
            tw("75-5001", 966.60, 810.67, 994.96, 818.78),
            tw("AG-01", 1049.52, 810.67, 1069.77, 818.78),
        ]
    }

    #[test]
    fn drawing_no_anchored_to_label() {
        // 「図面番号」ラベルの右下 = AG-01 を拾う (左にある 75-5001=依頼番号 は拾わない)
        let no = value_after_label(&yamato_title_block(), "図面番号");
        assert_eq!(no.as_deref(), Some("AG-01"));
    }

    #[test]
    fn date_stamp_on_the_label_row_does_not_beat_the_adjacent_value() {
        // Poppler 26.10 の座標 (2026-10-25 実測): 右へ 78pt 先の受領印「年 月 日」は縦中心が
        // ラベルと 6.1pt (ラベル高 6.6 以内 = 同じ行)、右隣 11pt の AG-01 は 7.9pt 下。
        // 同じ行だからと遠い「年」を取らず、横に近い AG-01 を取る。
        let mut words = yamato_title_block();
        words.extend([
            tw("年", 1116.41, 809.27, 1123.77, 816.64),
            tw("月", 1131.14, 809.27, 1138.51, 816.64),
            tw("日", 1145.87, 809.27, 1153.24, 816.64),
        ]);
        assert_eq!(
            value_after_label(&words, "図面番号").as_deref(),
            Some("AG-01")
        );
    }

    #[test]
    fn drawing_name_anchored_to_label() {
        // 「図面名称」ラベルの直右下 = 工事区分表(1)。工事名称の値は拾わない
        let name = value_after_label(&yamato_title_block(), "図面名称");
        assert_eq!(name.as_deref(), Some("工事区分表(1)"));
    }

    #[test]
    fn full_page_classification() {
        let e = classify_page(1, &yamato_title_block());
        assert_eq!(e.page, 1);
        assert_eq!(e.drawing_no.as_deref(), Some("AG-01"));
        assert_eq!(e.name.as_deref(), Some("工事区分表(1)"));
        // 図番プレフィックス A → 意匠 (名称に分野キーワードが無いのでプレフィックスで判定)
        assert_eq!(e.discipline.as_deref(), Some("意匠"));
        assert!(!e.needs_vision);
        assert!(e.raw_text.contains("図面番号"));
    }

    #[test]
    fn empty_words_need_vision() {
        let e = classify_page(3, &[]);
        assert!(e.needs_vision);
        assert!(e.drawing_no.is_none());
        assert!(e.name.is_none());
        assert_eq!(e.raw_text, "");
    }

    #[test]
    fn unlabeled_prose_not_misdetected_as_drawing_no() {
        // 過去の text-heuristic IndexSheets は ラベル無し形式で散文 (A4 / H600 / No.2 等) を
        // 図面番号に誤認して破綻した。label-anchoring は「図面番号」ラベルが無ければ
        // 何も拾わない = 誤検出せず needs_vision に倒す (誤値より None が安全)。
        let words = vec![
            tw("担当者サイン", 800.0, 760.0, 860.0, 768.0),
            tw("A4", 900.0, 760.0, 915.0, 768.0),
            tw("H600", 950.0, 760.0, 985.0, 768.0),
            tw("3-1-46", 1000.0, 770.0, 1040.0, 778.0),
            tw("No.2", 1050.0, 770.0, 1080.0, 778.0),
        ];
        let e = classify_page(5, &words);
        assert_eq!(e.drawing_no, None, "ラベル無しの散文を図番に誤認しない");
        assert_eq!(e.name, None);
        assert!(e.needs_vision, "決定論で取れない → vision へ倒す");
        assert!(e.raw_text.contains("3-1-46"), "raw_text はロスレス");
    }

    #[test]
    fn discipline_from_name_keywords() {
        assert_eq!(
            classify_discipline(Some("1階 平面図"), None).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("基礎伏図"), None).as_deref(),
            Some("構造")
        );
        assert_eq!(
            classify_discipline(Some("電気設備図"), None).as_deref(),
            Some("電気")
        );
        assert_eq!(
            classify_discipline(Some("機械設備図"), None).as_deref(),
            Some("機械設備")
        );
        assert_eq!(
            classify_discipline(Some("外構図"), None).as_deref(),
            Some("外構")
        );
        // 屋根伏図・天井伏図は generic「伏図」では構造にしない (意匠)
        assert_eq!(classify_discipline(Some("天井伏図"), None), None);
        // キーワードもプレフィックスも無ければ None
        assert_eq!(classify_discipline(Some("工事区分表"), None), None);
    }

    /// 縦 2 段組タイトル欄 (M-003 実測型、B2): ラベル行の直下に値行が並ぶ。
    /// 右探索は隣のラベル (縮尺) をラベル語ガードで弾き、真下の値を拾う。
    #[test]
    fn two_row_title_block_anchors_below() {
        let words = vec![
            // ラベル行
            tw("工事名称", 500.0, 760.0, 526.0, 768.0),
            tw("図面名称", 700.0, 760.0, 726.0, 768.0),
            tw("図面番号", 950.0, 760.0, 976.0, 768.0),
            tw("縮尺", 1000.0, 760.0, 1014.0, 768.0),
            // 値行 (各ラベルの真下)
            tw("架空製作所第1工場新築工事", 490.0, 772.0, 690.0, 780.0),
            tw("衛生設備平面図", 695.0, 772.0, 800.0, 780.0),
            tw("Ｍ－003", 948.0, 772.0, 980.0, 780.0),
            tw("1/200", 1000.0, 772.0, 1030.0, 780.0),
        ];
        assert_eq!(
            value_after_label(&words, "図面番号").as_deref(),
            Some("Ｍ－003"),
            "右隣の「縮尺」ラベルではなく真下の値を拾う"
        );
        let e = classify_page(1, &words);
        assert_eq!(e.drawing_no.as_deref(), Some("Ｍ－003"));
        assert_eq!(e.name.as_deref(), Some("衛生設備平面図"));
        assert_eq!(e.discipline.as_deref(), Some("機械設備"), "衛生 キーワード");
        assert!(!e.needs_vision);
    }

    /// B2: 図面名だけ取れて図番が null のページは vision へ倒す (黙って通さない)
    #[test]
    fn missing_drawing_no_needs_vision_even_if_name_found() {
        let words = vec![
            tw("図面名称", 700.0, 760.0, 726.0, 768.0),
            tw("衛生設備平面図", 730.0, 760.0, 800.0, 768.0),
        ];
        let e = classify_page(1, &words);
        assert_eq!(e.name.as_deref(), Some("衛生設備平面図"));
        assert!(e.drawing_no.is_none());
        assert!(e.needs_vision, "図番欠落は黙って通さず vision へ");
    }

    /// 工場電気設備図 p2 の実測座標 (2026-09-02): ラベルが極小 (高さ 2.8pt) で、図面名の値セルは
    /// 51pt 右。図番は「E」「-」「02」に割れる。横並びタイトル欄 (工事名 / 図面名 / 縮尺・図面番号)。
    fn sample_wide_title_block() -> Vec<TextWord> {
        vec![
            tw("工事名", 981.09, 772.96, 989.49, 775.76),
            tw("架空工業株式会社", 1001.73, 774.80, 1079.97, 781.31),
            tw("工場棟増築工事", 1086.51, 774.80, 1132.11, 781.31),
            tw("図面名", 981.09, 784.48, 989.49, 787.28),
            tw("構内配置", 1040.85, 787.52, 1066.89, 794.03),
            tw("平面図", 1073.49, 787.52, 1092.99, 794.03),
            tw("縮尺", 980.67, 797.40, 989.13, 801.64),
            tw("1/500", 1001.73, 805.30, 1020.00, 812.34),
            tw("図面番号", 1079.91, 797.40, 1096.89, 801.64),
            tw("E", 1105.95, 805.30, 1109.49, 812.34),
            tw("-", 1113.03, 805.30, 1116.57, 812.34),
            tw("02", 1120.11, 805.30, 1127.19, 812.34),
        ]
    }

    /// 極小ラベル + 広い値セル (極小ラベル横長型): 横ギャップ上限の下限 (`H_CAP_MIN_PT`) で図面名に届く。
    #[test]
    fn tiny_label_reaches_wide_value_cell() {
        let words = sample_wide_title_block();
        assert_eq!(
            value_after_label(&words, "図面名").as_deref(),
            Some("構内配置 平面図"),
            "51pt 右の値セルを拾う (工事名の値行は拾わない)"
        );
        let e = classify_page(2, &words);
        assert_eq!(
            e.drawing_no.as_deref(),
            Some("E-02"),
            "割れた word を詰める"
        );
        assert_eq!(e.name.as_deref(), Some("構内配置 平面図"));
        assert_eq!(
            e.discipline.as_deref(),
            Some("電気"),
            "平面図 より E プレフィックスを信じる"
        );
        assert!(!e.needs_vision);
    }

    /// 工場意匠図 p7 の実測座標: 値「配置図」がセル中央にあり、ラベル右端から 67pt 離れる。
    /// 60pt の上限では届かなかった (図面本体ページだけ図面名が欠け、短い名前ほど落ちる偏り)。
    /// 同じ行の左下に TEL / 電話番号、下の行に 縮尺 / JOB No, / 図面番号 / 設計完了日 が並ぶ。
    #[test]
    fn centered_short_value_within_widened_cap() {
        let words = vec![
            tw("図面名", 981.09, 784.60, 989.49, 787.40),
            tw("配置図", 1057.0, 787.40, 1076.0, 793.90),
            tw("TEL", 949.0, 788.60, 954.0, 792.00),
            tw("000(000)0000", 956.0, 788.60, 976.0, 792.00),
            tw("縮尺", 980.0, 797.30, 989.0, 801.60),
            tw("JOB", 1037.0, 797.30, 1044.0, 801.60),
            tw("No,", 1048.0, 797.30, 1054.0, 801.60),
            tw("図面番号", 1080.0, 797.30, 1097.0, 801.60),
            tw("設計完了日", 953.0, 798.00, 970.0, 801.40),
            tw("A1:****", 995.0, 801.50, 1020.0, 808.50),
            tw("26001", 1049.0, 805.50, 1066.0, 812.60),
            tw("A", 1106.0, 805.50, 1109.0, 812.60),
            tw("-", 1113.0, 805.50, 1116.0, 812.60),
            tw("06", 1120.0, 805.50, 1127.0, 812.60),
        ];
        assert_eq!(
            value_after_label(&words, "図面名").as_deref(),
            Some("配置図")
        );
        let e = classify_page(7, &words);
        assert_eq!(
            e.drawing_no.as_deref(),
            Some("A-06"),
            "JOB No の 26001 を図番にしない"
        );
        assert_eq!(e.name.as_deref(), Some("配置図"));
        assert_eq!(e.discipline.as_deref(), Some("意匠"));
        assert!(!e.needs_vision);
    }

    /// 2 段組で図番セルが**空**のとき、上限を広げても隣セル (縮尺) の値を図番にしない。
    /// ラベル行の次のラベル (縮尺) が境界になる。誤値より None (raw_text へ委ねる)。
    #[test]
    fn empty_cell_does_not_steal_neighbour_value() {
        let words = vec![
            tw("図面番号", 950.0, 760.0, 976.0, 768.0),
            tw("縮尺", 1000.0, 760.0, 1014.0, 768.0),
            tw("1/200", 1000.0, 772.0, 1030.0, 780.0),
        ];
        assert_eq!(value_after_label(&words, "図面番号"), None);
        assert_eq!(
            value_after_label(&words, "縮尺").as_deref(),
            Some("1/200"),
            "縮尺自身の値は取れる"
        );
    }

    #[test]
    fn drawing_no_whitespace_is_normalized() {
        assert_eq!(normalize_drawing_no("E - 02"), "E-02");
        assert_eq!(normalize_drawing_no("A - 06A"), "A-06A");
        assert_eq!(normalize_drawing_no("Ｍ－003"), "Ｍ－003", "全角はそのまま");
        assert_eq!(
            normalize_drawing_no("S ー 01"),
            "S ー 01",
            "長音符はハイフン扱いしない"
        );
        assert_eq!(normalize_drawing_no(" AG-01 "), "AG-01");
    }

    /// 図面種別語 (平面図) は分野ではない — プレフィックスがあればそちら、無ければ意匠。
    #[test]
    fn drawing_type_words_yield_to_prefix() {
        assert_eq!(
            classify_discipline(Some("構内配置 平面図"), Some("E-02")).as_deref(),
            Some("電気")
        );
        assert_eq!(
            classify_discipline(Some("空調設備 平面図"), Some("A-99")).as_deref(),
            Some("機械設備"),
            "分野固有語はプレフィックスより先"
        );
        assert_eq!(
            classify_discipline(Some("1階 平面図"), Some("A-08")).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("1階 平面図"), None).as_deref(),
            Some("意匠")
        );
        assert_eq!(
            classify_discipline(Some("基礎伏図"), Some("S-08")).as_deref(),
            Some("構造")
        );
    }

    /// サンプル和文 PDF（ラベル付きタイトル欄なし）では散文を図番に誤検出せず needs_vision に倒す。
    #[test]
    fn index_sheets_unlabeled_pdf_falls_back_to_vision() {
        if Command::new("pdfinfo").arg("-v").output().is_err() {
            eprintln!("pdfinfo 不在のため skip");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip: {}", fixture.display());
            return;
        }

        let idx = index_sheets(&fixture, None, None).expect("目次抽出");
        assert_eq!(idx.page_count, 1);
        assert!(
            idx.sheets.iter().all(|s| s.drawing_no.is_none()),
            "散文を図番に誤認しない"
        );
        assert!(
            idx.sheets.iter().all(|s| s.needs_vision),
            "全頁 needs_vision で RenderRegion へ誘導"
        );
    }
}
