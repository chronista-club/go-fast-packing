//! Building JSON を読んで .glb を書き出す CLI
//!
//! 使い方:
//!   cargo run -p cad-gltf --bin cad-gltf-export -- <input.json> <output.glb>

use cad_core::Building;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: {} <input.json> <output.glb>", args[0]);
        std::process::exit(2);
    }
    let input = PathBuf::from(&args[1]);
    let output = PathBuf::from(&args[2]);

    let raw = fs::read_to_string(&input)?;
    let bldg: Building = serde_json::from_str(&raw)?;

    let (glb, stats) = cad_gltf::export_building(&bldg);
    fs::write(&output, &glb)?;

    println!("=== cad-gltf export ===");
    println!("入力   : {}", input.display());
    println!("出力   : {}", output.display());
    println!("建物   : {}", bldg.name);
    println!("壁メッシュ   : {}", stats.wall_meshes);
    println!("空間メッシュ : {}", stats.space_meshes);
    println!("頂点数       : {}", stats.vertices);
    println!("インデックス : {}", stats.indices);
    println!("ファイルサイズ: {:.1} KB", glb.len() as f64 / 1024.0);
    Ok(())
}
