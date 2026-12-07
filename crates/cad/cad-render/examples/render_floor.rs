//! 図面文書の 1 つの階を、GPU と今の SVG の両方で画像にして見比べる。
//!
//! `cargo run --release -p cad-render --example render_floor -- <plan.gfp> <階> <出力先> [倍率]`
//! 倍率は「1 px = 10 mm」の何倍で描くか（既定 2。SVG の PNG と同じ）。

use std::path::PathBuf;
use std::time::Instant;

use cad_render::camera::Camera;
use cad_render::gpu::{OFFSCREEN_FORMAT, Renderer, headless, render_to_rgba};
use cad_render::text::Font;
use cad_render::{adapter, scene};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("使い方: render_floor <plan.gfp> <階> <出力先> [倍率]");
        std::process::exit(2);
    }
    let out = PathBuf::from(&args[3]);
    let scale: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    std::fs::create_dir_all(&out).expect("出力先を作れない");

    let text = std::fs::read_to_string(&args[1]).expect("図面文書を読めない");
    let plan = cad_plan::parse(&text).expect("図面文書を解釈できない");

    let t = Instant::now();
    let list = cad_plan::display_list::floor_display_list(&plan, &args[2], None)
        .expect("表示リストを導けない");
    let list_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let drawing = adapter::drawing(&list).expect("この図はまだ GPU で描けない");
    let geometry = scene::build(&drawing);
    let build_ms = t.elapsed().as_secs_f64() * 1000.0;

    let (device, queue) = headless().expect("GPU が無い");
    let mut renderer = Renderer::new(device, queue, OFFSCREEN_FORMAT);
    let t = Instant::now();
    // `GFP_RENDER_NO_TEXT=1` で文字を省く。フォントの違いを除いて、線と塗りだけを比べるため。
    let no_text = std::env::var_os("GFP_RENDER_NO_TEXT").is_some();
    let mut font_ms = 0.0;
    if !no_text {
        let font = Font::system().expect("フォントが見つからない");
        font_ms = t.elapsed().as_secs_f64() * 1000.0;
        println!("フォント: {}", font.family);
        renderer.set_font(font);
    }
    let t = Instant::now();
    let uploaded = renderer.upload(&geometry);
    let upload_ms = t.elapsed().as_secs_f64() * 1000.0;

    // SVG の PNG と同じ大きさ（1 px = 10 mm の `scale` 倍）で描く。
    let px = |mm: f32| ((mm / list.mm_per_px as f32).round() * scale).ceil() as u32;
    let (width, height) = (px(drawing.size[0]), px(drawing.size[1]));
    let camera = Camera::fit(drawing.size, [width as f32, height as f32]);
    let t = Instant::now();
    let rgba = render_to_rgba(
        &renderer,
        &uploaded,
        camera,
        width,
        height,
        [1.0, 1.0, 1.0, 1.0],
    );
    let render_ms = t.elapsed().as_secs_f64() * 1000.0;

    write_png(&out.join("gpu.png"), &rgba, width, height);
    let mut svg = cad_plan::svg::render_floor(&plan, &args[2]).expect("SVG を作れない");
    if no_text {
        svg = svg
            .lines()
            .filter(|l| !l.starts_with("<text"))
            .collect::<Vec<_>>()
            .join("\n");
    }
    std::fs::write(out.join("svg.svg"), &svg).expect("SVG を書けない");

    // 今の経路（SVG を resvg で画像にしたもの）と画素で比べる。倍率 2 のときだけ大きさが合う。
    let reference = cad_plan::svg::render_png(&svg).expect("SVG を画像にできない");
    std::fs::write(out.join("svg.png"), &reference).expect("PNG を書けない");
    let reference = resvg::tiny_skia::Pixmap::decode_png(&reference).expect("PNG を読めない");
    if (reference.width(), reference.height()) == (width, height) {
        let mut diff = vec![255u8; rgba.len()];
        let (mut far, mut sum) = (0u64, 0u64);
        for (i, (a, b)) in rgba.chunks(4).zip(reference.data().chunks(4)).enumerate() {
            let d = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
            sum += d as u64;
            if d > 64 {
                far += 1;
            }
            // 差が大きいほど赤く。
            diff[i * 4..i * 4 + 3].copy_from_slice(&[255, 255 - d, 255 - d]);
        }
        let n = (width * height) as f64;
        println!(
            "SVG の絵との差: 大きく違う画素 {:.3}% / 平均の差 {:.3} (0〜255)",
            far as f64 / n * 100.0,
            sum as f64 / n
        );
        write_png(&out.join("diff.png"), &diff, width, height);
    } else {
        println!(
            "SVG の絵は {}x{} px。大きさが違うので画素の比較は省いた",
            reference.width(),
            reference.height()
        );
    }
    println!(
        "{}x{} px / 項目 {} / 塗りの三角形 {} / 線分 {} / 文字列 {}",
        width,
        height,
        drawing.items.len(),
        geometry.fill_indices.len() / 3,
        geometry.lines.len(),
        geometry.texts.len()
    );
    println!(
        "表示リスト {list_ms:.2} ms / 素片 {build_ms:.2} ms / フォント探し {font_ms:.0} ms / GPU へ送る {upload_ms:.2} ms / 描いて読み戻す {render_ms:.2} ms"
    );
}

/// 見比べ用の PNG。resvg が使っている tiny-skia の書き出しを借りる。
fn write_png(path: &std::path::Path, rgba: &[u8], width: u32, height: u32) {
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).expect("画像を確保できない");
    // 背景は不透明なので、そのまま写してよい。
    pixmap.data_mut().copy_from_slice(rgba);
    pixmap.save_png(path).expect("PNG を書けない");
}
