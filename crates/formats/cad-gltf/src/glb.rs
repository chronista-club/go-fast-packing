//! Mesh 列 → glTF 2.0 Binary (.glb) シリアライザ
//!
//! mesh.rs の `build_meshes` が生成した汎用 Mesh を glb バイナリに焼く。
//! ここは「ファイルフォーマットの知識」だけを持ち、ジオメトリ生成には関与しない。

use byteorder::{LittleEndian, WriteBytesExt};
use serde_json::{Value, json};
use std::io::Write;

use crate::mesh::{Mesh, MeshStats};

/// Mesh 列を .glb バイナリにシリアライズ
pub fn meshes_to_glb(scene_name: &str, meshes: &[Mesh]) -> (Vec<u8>, MeshStats) {
    let stats = MeshStats::from_meshes(meshes);
    let glb = GlbBuilder::from_meshes(meshes).into_glb(scene_name);
    (glb, stats)
}

struct GlbBuilder<'a> {
    meshes: &'a [Mesh],
}

impl<'a> GlbBuilder<'a> {
    fn from_meshes(meshes: &'a [Mesh]) -> Self {
        Self { meshes }
    }

    fn into_glb(self, scene_name: &str) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let mut accessors: Vec<Value> = Vec::new();
        let mut buffer_views: Vec<Value> = Vec::new();
        let mut meshes_json: Vec<Value> = Vec::new();
        let mut nodes: Vec<Value> = Vec::new();
        let mut materials: Vec<Value> = Vec::new();

        for m in self.meshes {
            if m.positions.is_empty() || m.indices.is_empty() {
                continue;
            }

            // positions
            let pos_offset = bin.len();
            for v in &m.positions {
                bin.write_f32::<LittleEndian>(*v).unwrap();
            }
            let pos_len = bin.len() - pos_offset;
            align4(&mut bin);
            let pos_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": pos_offset,
                "byteLength": pos_len,
                "target": 34962
            }));
            let (min_p, max_p) = pos_minmax(&m.positions);
            let pos_acc = accessors.len();
            accessors.push(json!({
                "bufferView": pos_bv,
                "byteOffset": 0,
                "componentType": 5126,
                "count": m.positions.len() / 3,
                "type": "VEC3",
                "min": min_p,
                "max": max_p
            }));

            // indices
            let idx_offset = bin.len();
            for v in &m.indices {
                bin.write_u32::<LittleEndian>(*v).unwrap();
            }
            let idx_len = bin.len() - idx_offset;
            align4(&mut bin);
            let idx_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": idx_offset,
                "byteLength": idx_len,
                "target": 34963
            }));
            let idx_acc = accessors.len();
            accessors.push(json!({
                "bufferView": idx_bv,
                "byteOffset": 0,
                "componentType": 5125,
                "count": m.indices.len(),
                "type": "SCALAR"
            }));

            let mat_idx = materials.len();
            let alpha_mode = if m.color[3] < 0.99 { "BLEND" } else { "OPAQUE" };
            materials.push(json!({
                "name": format!("Mat_{}", m.name),
                "pbrMetallicRoughness": {
                    "baseColorFactor": m.color,
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9
                },
                "alphaMode": alpha_mode,
                "doubleSided": true
            }));

            let mesh_idx = meshes_json.len();
            meshes_json.push(json!({
                "name": m.name,
                "primitives": [{
                    "attributes": {"POSITION": pos_acc},
                    "indices": idx_acc,
                    "material": mat_idx,
                    "mode": 4
                }]
            }));

            nodes.push(json!({
                "name": m.name,
                "mesh": mesh_idx
            }));
        }

        let child_indices: Vec<usize> = (0..nodes.len()).collect();
        nodes.push(json!({
            "name": scene_name,
            "children": child_indices
        }));
        let root_node = nodes.len() - 1;

        let json_doc = json!({
            "asset": {"version": "2.0", "generator": "cad-gltf 0.1"},
            "scene": 0,
            "scenes": [{"name": scene_name, "nodes": [root_node]}],
            "nodes": nodes,
            "meshes": meshes_json,
            "materials": materials,
            "accessors": accessors,
            "bufferViews": buffer_views,
            "buffers": [{"byteLength": bin.len()}]
        });

        let json_str = serde_json::to_string(&json_doc)
            .expect("glTF JSON serialization is infallible (constructed from json! macro)");
        let mut json_bytes = json_str.into_bytes();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(0x20);
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }

        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total_len);
        out.write_all(b"glTF").unwrap();
        out.write_u32::<LittleEndian>(2).unwrap();
        out.write_u32::<LittleEndian>(total_len as u32).unwrap();
        out.write_u32::<LittleEndian>(json_bytes.len() as u32)
            .unwrap();
        out.write_all(b"JSON").unwrap();
        out.write_all(&json_bytes).unwrap();
        out.write_u32::<LittleEndian>(bin.len() as u32).unwrap();
        out.write_all(b"BIN\0").unwrap();
        out.write_all(&bin).unwrap();
        out
    }
}

fn align4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn pos_minmax(pos: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for chunk in pos.as_chunks::<3>().0 {
        for (i, v) in chunk.iter().enumerate() {
            if *v < min[i] {
                min[i] = *v;
            }
            if *v > max[i] {
                max[i] = *v;
            }
        }
    }
    (min.to_vec(), max.to_vec())
}
