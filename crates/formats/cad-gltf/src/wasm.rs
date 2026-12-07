//! Wasm バインディング (JS 相互運用)
//!
//! Rust の `mesh::build_meshes(&Building) -> Vec<Mesh>` をブラウザから呼び出せるように
//! wasm-bindgen で公開する。これにより apps/viewer/interactive.html は Three.js で
//! Project JSON を直接描画でき、JS 側に mesh 生成ロジックの重複を作らない (DRY)。
//!
//! ビルド:
//! ```
//! wasm-pack build crates/formats/cad-gltf --target web --out-dir ../../../apps/viewer/pkg --no-typescript
//! ```

use cad_core::Building;
use wasm_bindgen::prelude::*;

use crate::mesh::{Mesh, build_meshes};

/// デバッグ用: Wasm モジュール初期化時に panic hook を設定する
#[wasm_bindgen(start)]
pub fn init_panic_hook() {
    console_error_panic_hook::set_once();
}

/// Building JSON 文字列を受け取り、Mesh 配列 JSON を返す
///
/// JS 側の使い方:
/// ```js
/// import init, { build_meshes_from_json } from './pkg/cad_gltf.js';
/// await init();
/// const projectJson = await (await fetch('./models/residence14.json')).text();
/// const meshesJson = build_meshes_from_json(projectJson);
/// const meshes = JSON.parse(meshesJson);
/// // meshes: [{ name, kind: {type:"Wall", ...}, positions, indices, color }, ...]
/// ```
#[wasm_bindgen]
pub fn build_meshes_from_json(building_json: &str) -> Result<String, JsError> {
    let building: Building = serde_json::from_str(building_json)
        .map_err(|e| JsError::new(&format!("JSON parse error: {e}")))?;
    let meshes = build_meshes(&building);
    serde_json::to_string(&meshes).map_err(|e| JsError::new(&format!("serialize error: {e}")))
}

/// Building JSON → .glb bytes (Uint8Array)
///
/// 1 回の呼び出しで glb を生成したい場合に使う。
/// 通常は path B (build_meshes_from_json → Three.js 直接描画) を推奨。
#[wasm_bindgen]
pub fn export_glb_from_json(building_json: &str) -> Result<Vec<u8>, JsError> {
    let building: Building = serde_json::from_str(building_json)
        .map_err(|e| JsError::new(&format!("JSON parse error: {e}")))?;
    let (glb, _stats) = crate::export_building(&building);
    Ok(glb)
}

/// Mesh 1 つの軽量記述 (統計表示用、JS 側からは JSON 経由で読むので通常未使用)
#[wasm_bindgen]
pub struct MeshSummary {
    wall_meshes: usize,
    space_meshes: usize,
    vertices: usize,
    indices: usize,
}

#[wasm_bindgen]
impl MeshSummary {
    #[wasm_bindgen(getter)]
    pub fn wall_meshes(&self) -> usize {
        self.wall_meshes
    }
    #[wasm_bindgen(getter)]
    pub fn space_meshes(&self) -> usize {
        self.space_meshes
    }
    #[wasm_bindgen(getter)]
    pub fn vertices(&self) -> usize {
        self.vertices
    }
    #[wasm_bindgen(getter)]
    pub fn indices(&self) -> usize {
        self.indices
    }
}

/// 統計だけ返す (JSON パースコストを避けたい軽量用途)
#[wasm_bindgen]
pub fn mesh_stats_from_json(building_json: &str) -> Result<MeshSummary, JsError> {
    let building: Building = serde_json::from_str(building_json)
        .map_err(|e| JsError::new(&format!("JSON parse error: {e}")))?;
    let meshes: Vec<Mesh> = build_meshes(&building);
    let stats = crate::mesh::MeshStats::from_meshes(&meshes);
    Ok(MeshSummary {
        wall_meshes: stats.wall_meshes,
        space_meshes: stats.space_meshes,
        vertices: stats.vertices,
        indices: stats.indices,
    })
}
