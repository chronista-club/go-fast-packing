//! Building JSON を読んで .stl (バイナリ) を書き出す CLI（製作出力 v0）
//!
//! 使い方:
//! ```text
//! cargo run -p cad-gltf --bin cad-gltf-stl -- <input.json> <output.stl> [<ratio>]
//! ```
//! `<ratio>` は模型縮尺の分母（既定 200 = 1:200）。出力は **mm 単位・Z-up**。

use cad_core::Building;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: {} <input.json> <output.stl> [<ratio=200>]", args[0]);
        std::process::exit(2);
    }
    let input = PathBuf::from(&args[1]);
    let output = PathBuf::from(&args[2]);
    let ratio: f32 = args.get(3).map(|s| s.parse()).transpose()?.unwrap_or(200.0);

    let raw = fs::read_to_string(&input)?;
    let bldg: Building = serde_json::from_str(&raw)?;

    let scale = cad_gltf::scale_for_ratio(ratio);
    let stl = cad_gltf::export_building_stl(&bldg, scale);
    fs::write(&output, &stl)?;

    // 三角形数 = (バイト長 - ヘッダ84) / 50
    let tri = stl.len().saturating_sub(84) / 50;
    println!("=== cad-gltf STL export ===");
    println!("入力     : {}", input.display());
    println!("出力     : {}", output.display());
    println!("建物     : {}", bldg.name);
    println!("縮尺     : 1:{ratio} (mm 出力・Z-up)");
    println!("三角形数 : {tri}");
    println!(".stl     : {:.1} KB", stl.len() as f64 / 1024.0);
    Ok(())
}
