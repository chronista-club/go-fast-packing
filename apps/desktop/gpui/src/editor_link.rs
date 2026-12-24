//! `CreoEditorHost` (`gfp-gpui#0`) のフィールド定義と `MaterialPalette` 双方向同期（Pure Core）。

use cad_plan::{MaterialPalette, MaterialParams, MaterialSlot, SurfaceFinish};
use creo_ui_gpui::{ControlShape, EditorFieldSpec, EditorLinkConfig, EditorMode};
use serde_json::{Value, json};

pub const GFP_APP_NAME: &str = "Go Fast Packing";
pub const GFP_SURFACE_ID: &str = "gfp-gpui#0";
pub const GFP_DECK_STEM: &str = "gfp-materials";
/// `vp-daemon` (32000/32100) や `mf-studio` (32200) と衝突しない GFP 専用 `/link` ポート。
pub const GFP_LINK_PORT: u16 = 32210;
pub const GFP_DECK_KDL: &str = include_str!("../decks/gfp-materials.kdl");

pub const FIELD_MAT_HUE: &str = "mat.hue";
pub const FIELD_MAT_SATURATION: &str = "mat.saturation";
pub const FIELD_MAT_LIGHTNESS: &str = "mat.lightness";
pub const FIELD_MAT_ROUGHNESS: &str = "mat.roughness";
pub const FIELD_MAT_GRAIN: &str = "mat.grain";
pub const FIELD_MAT_SCALE: &str = "mat.scale";
pub const FIELD_MAT_METALLIC: &str = "mat.metallic";
pub const FIELD_MAT_FINISH: &str = "mat.finish";

pub const FIELD_SLOT_EXTERIOR: &str = "action.slot_exterior";
pub const FIELD_SLOT_INTERIOR: &str = "action.slot_interior";
pub const FIELD_SLOT_FLOOR: &str = "action.slot_floor";
pub const FIELD_SLOT_FRAME: &str = "action.slot_frame";
pub const FIELD_PREV_PRESET: &str = "action.prev_preset";
pub const FIELD_NEXT_PRESET: &str = "action.next_preset";
pub const FIELD_RESET_SLOT: &str = "action.reset_slot";
pub const FIELD_SAVE_MATERIALS: &str = "action.save_materials";

pub fn gfp_editor_link_config(port: u16) -> EditorLinkConfig {
    EditorLinkConfig::new(GFP_APP_NAME, GFP_SURFACE_ID)
        .with_port(port)
        .with_auto_reconnect(true)
        .with_initial_mode(EditorMode::On)
}

pub fn gfp_editor_fields(palette: &MaterialPalette, slot: MaterialSlot) -> Vec<EditorFieldSpec> {
    let p = palette.get(slot).clamped();
    let mut fields = vec![
        EditorFieldSpec::number(FIELD_MAT_HUE, "色相", f64::from(p.hue), 0.0, 360.0, 1.0)
            .unit("deg")
            .group("Material")
            .short("HUE")
            .control_shape(ControlShape::Knob)
            .order(1),
        EditorFieldSpec::number(
            FIELD_MAT_SATURATION,
            "彩度",
            f64::from(p.saturation),
            0.0,
            0.72,
            0.01,
        )
        .group("Material")
        .short("SAT")
        .control_shape(ControlShape::Knob)
        .order(2),
        EditorFieldSpec::number(
            FIELD_MAT_LIGHTNESS,
            "明度",
            f64::from(p.lightness),
            0.12,
            0.96,
            0.01,
        )
        .group("Material")
        .short("LIGHT")
        .control_shape(ControlShape::Knob)
        .order(3),
        EditorFieldSpec::number(
            FIELD_MAT_ROUGHNESS,
            "粗さ",
            f64::from(p.roughness),
            0.14,
            0.96,
            0.01,
        )
        .group("Material")
        .short("ROUGH")
        .control_shape(ControlShape::Knob)
        .order(4),
        EditorFieldSpec::number(FIELD_MAT_GRAIN, "凹凸", f64::from(p.grain), 0.0, 1.0, 0.01)
            .group("Material")
            .short("GRAIN")
            .control_shape(ControlShape::Knob)
            .order(5),
        EditorFieldSpec::number(
            FIELD_MAT_SCALE,
            "粒度",
            f64::from(p.scale),
            0.35,
            2.50,
            0.02,
        )
        .group("Material")
        .short("SCALE")
        .control_shape(ControlShape::Knob)
        .order(6),
        EditorFieldSpec::number(
            FIELD_MAT_METALLIC,
            "金属",
            f64::from(p.metallic),
            0.0,
            0.88,
            0.01,
        )
        .group("Material")
        .short("METAL")
        .control_shape(ControlShape::Knob)
        .order(7),
        EditorFieldSpec::number(
            FIELD_MAT_FINISH,
            "仕上げ",
            f64::from(p.finish.shader_id()),
            0.0,
            3.0,
            1.0,
        )
        .group("Material")
        .short("FINISH")
        .control_shape(ControlShape::Knob)
        .order(8),
        EditorFieldSpec::boolean(FIELD_SLOT_EXTERIOR, "外壁", slot == MaterialSlot::Exterior)
            .group("Slots")
            .short("外壁")
            .order(9),
        EditorFieldSpec::boolean(FIELD_SLOT_INTERIOR, "内壁", slot == MaterialSlot::Interior)
            .group("Slots")
            .short("内壁")
            .order(10),
        EditorFieldSpec::boolean(FIELD_SLOT_FLOOR, "床", slot == MaterialSlot::Floor)
            .group("Slots")
            .short("床")
            .order(11),
        EditorFieldSpec::boolean(FIELD_SLOT_FRAME, "サッシ", slot == MaterialSlot::Frame)
            .group("Slots")
            .short("サッシ")
            .order(12),
        EditorFieldSpec::boolean(FIELD_PREV_PRESET, "前のプリセット", false)
            .group("Actions")
            .short("PRESET -")
            .order(13),
        EditorFieldSpec::boolean(FIELD_NEXT_PRESET, "次のプリセット", false)
            .group("Actions")
            .short("PRESET +")
            .order(14),
        EditorFieldSpec::boolean(FIELD_RESET_SLOT, "リセット", false)
            .group("Actions")
            .short("RESET")
            .order(15),
        EditorFieldSpec::boolean(FIELD_SAVE_MATERIALS, "保存", false)
            .group("Actions")
            .short("SAVE")
            .order(16),
    ];

    for (idx, (name, _)) in MaterialParams::exterior_presets().iter().enumerate() {
        fields.push(
            EditorFieldSpec::boolean(format!("preset.{idx}"), *name, false)
                .group("Presets")
                .short(*name)
                .order(17 + idx as i64),
        );
    }

    fields
}

/// 現在の `MaterialPalette` / `MaterialSlot` の全フィールド値をスナップショット化する（純関数）。
pub fn snapshot_field_values(
    palette: &MaterialPalette,
    slot: MaterialSlot,
) -> Vec<(String, Value)> {
    let p = palette.get(slot).clamped();
    let mut vals = vec![
        (FIELD_MAT_HUE.to_string(), json!(f64::from(p.hue))),
        (
            FIELD_MAT_SATURATION.to_string(),
            json!(f64::from(p.saturation)),
        ),
        (
            FIELD_MAT_LIGHTNESS.to_string(),
            json!(f64::from(p.lightness)),
        ),
        (
            FIELD_MAT_ROUGHNESS.to_string(),
            json!(f64::from(p.roughness)),
        ),
        (FIELD_MAT_GRAIN.to_string(), json!(f64::from(p.grain))),
        (FIELD_MAT_SCALE.to_string(), json!(f64::from(p.scale))),
        (FIELD_MAT_METALLIC.to_string(), json!(f64::from(p.metallic))),
        (
            FIELD_MAT_FINISH.to_string(),
            json!(f64::from(p.finish.shader_id())),
        ),
        (
            FIELD_SLOT_EXTERIOR.to_string(),
            json!(slot == MaterialSlot::Exterior),
        ),
        (
            FIELD_SLOT_INTERIOR.to_string(),
            json!(slot == MaterialSlot::Interior),
        ),
        (
            FIELD_SLOT_FLOOR.to_string(),
            json!(slot == MaterialSlot::Floor),
        ),
        (
            FIELD_SLOT_FRAME.to_string(),
            json!(slot == MaterialSlot::Frame),
        ),
        (FIELD_PREV_PRESET.to_string(), json!(false)),
        (FIELD_NEXT_PRESET.to_string(), json!(false)),
        (FIELD_RESET_SLOT.to_string(), json!(false)),
        (FIELD_SAVE_MATERIALS.to_string(), json!(false)),
    ];
    for idx in 0..MaterialParams::exterior_presets().len() {
        vals.push((format!("preset.{idx}"), json!(false)));
    }
    vals
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EditorApplyResult {
    pub dirty: bool,
    pub request_save: bool,
    pub resync_host: bool,
    pub status: Option<String>,
}

/// LPD8 Rack / `CreoEditorHost` からのフィールド更新を `MaterialPalette` へ適用する（純関数）。
pub fn apply_editor_field_update(
    palette: &mut MaterialPalette,
    slot: &mut MaterialSlot,
    preset_idx: &mut usize,
    field_id: &str,
    value: &Value,
) -> EditorApplyResult {
    let mut res = EditorApplyResult::default();
    let num = value
        .as_f64()
        .filter(|v| v.is_finite() && (*v as f32).is_finite());
    let triggered = value.as_bool().unwrap_or(false) || num.is_some_and(|n| n > 0.5);

    match field_id {
        FIELD_MAT_HUE => {
            if let Some(v) = num {
                palette.get_mut(*slot).hue = (v as f32).rem_euclid(360.0);
                res.dirty = true;
            }
        }
        FIELD_MAT_SATURATION => {
            if let Some(v) = num {
                palette.get_mut(*slot).saturation = (v as f32).clamp(0.0, 1.0);
                res.dirty = true;
            }
        }
        FIELD_MAT_LIGHTNESS => {
            if let Some(v) = num {
                palette.get_mut(*slot).lightness = (v as f32).clamp(0.05, 0.98);
                res.dirty = true;
            }
        }
        FIELD_MAT_ROUGHNESS => {
            if let Some(v) = num {
                palette.get_mut(*slot).roughness = (v as f32).clamp(0.10, 0.98);
                res.dirty = true;
            }
        }
        FIELD_MAT_GRAIN => {
            if let Some(v) = num {
                palette.get_mut(*slot).grain = (v as f32).clamp(0.0, 1.0);
                res.dirty = true;
            }
        }
        FIELD_MAT_SCALE => {
            if let Some(v) = num {
                palette.get_mut(*slot).scale = (v as f32).clamp(0.25, 3.0);
                res.dirty = true;
            }
        }
        FIELD_MAT_METALLIC => {
            if let Some(v) = num {
                palette.get_mut(*slot).metallic = (v as f32).clamp(0.0, 0.95);
                res.dirty = true;
            }
        }
        FIELD_MAT_FINISH => {
            if let Some(v) = num {
                let idx = (v.round().clamp(0.0, 3.0)) as usize;
                palette.get_mut(*slot).finish = SurfaceFinish::ALL[idx];
                res.dirty = true;
            }
        }
        FIELD_SLOT_EXTERIOR if triggered => {
            *slot = MaterialSlot::Exterior;
            res.resync_host = true;
            res.status = Some("対象: 外壁".into());
        }
        FIELD_SLOT_INTERIOR if triggered => {
            *slot = MaterialSlot::Interior;
            res.resync_host = true;
            res.status = Some("対象: 内壁".into());
        }
        FIELD_SLOT_FLOOR if triggered => {
            *slot = MaterialSlot::Floor;
            res.resync_host = true;
            res.status = Some("対象: 床".into());
        }
        FIELD_SLOT_FRAME if triggered => {
            *slot = MaterialSlot::Frame;
            res.resync_host = true;
            res.status = Some("対象: サッシ".into());
        }
        FIELD_PREV_PRESET | FIELD_NEXT_PRESET if triggered => {
            let presets = MaterialParams::exterior_presets();
            let len = presets.len();
            if len > 0 {
                *preset_idx = if field_id == FIELD_NEXT_PRESET {
                    (*preset_idx + 1) % len
                } else {
                    (*preset_idx + len - 1) % len
                };
                let (name, preset) = presets[*preset_idx];
                *palette.get_mut(*slot) = preset;
                res.dirty = true;
                res.resync_host = true;
                res.status = Some(format!("{} → {name}", slot.label()));
            }
        }
        FIELD_RESET_SLOT if triggered => {
            *palette.get_mut(*slot) = MaterialParams::default_for(*slot);
            res.dirty = true;
            res.resync_host = true;
            res.status = Some(format!("{} をリセット", slot.label()));
        }
        FIELD_SAVE_MATERIALS if triggered => {
            res.request_save = true;
            res.resync_host = true;
        }
        other => {
            if triggered
                && let Some(idx_str) = other.strip_prefix("preset.")
                && let Ok(idx) = idx_str.parse::<usize>()
                && let Some((name, preset)) = MaterialParams::exterior_presets().get(idx)
            {
                *palette.get_mut(*slot) = *preset;
                *preset_idx = idx;
                res.dirty = true;
                res.resync_host = true;
                res.status = Some(format!("{} → {name}", slot.label()));
            }
        }
    }

    if res.dirty && res.status.is_none() {
        let p = palette.get(*slot);
        res.status = Some(format!(
            "{} · {} · L{:.0}% R{:.2}",
            slot.label(),
            p.finish.label(),
            p.lightness * 100.0,
            p.roughness
        ));
    }

    res
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn editor_field_updates_mutate_material_slot_and_presets() {
        let mut pal = MaterialPalette::default();
        let mut slot = MaterialSlot::Exterior;
        let mut pidx = 0usize;

        let r = apply_editor_field_update(
            &mut pal,
            &mut slot,
            &mut pidx,
            FIELD_MAT_FINISH,
            &json!(1.0),
        );
        assert!(r.dirty);
        assert_eq!(pal.exterior.finish, SurfaceFinish::Concrete);

        let r2 = apply_editor_field_update(
            &mut pal,
            &mut slot,
            &mut pidx,
            FIELD_SLOT_FRAME,
            &json!(true),
        );
        assert_eq!(slot, MaterialSlot::Frame);
        assert!(r2.resync_host);

        let r3 =
            apply_editor_field_update(&mut pal, &mut slot, &mut pidx, "preset.2", &json!(true));
        assert!(r3.dirty);
        assert_eq!(pal.frame.finish, SurfaceFinish::GalvaRib);

        let r4 = apply_editor_field_update(
            &mut pal,
            &mut slot,
            &mut pidx,
            FIELD_SAVE_MATERIALS,
            &json!(true),
        );
        assert!(r4.request_save);

        // f64 -> f32 オーバーフローする極端な値でも NaN を混入させない
        let prev_hue = pal.frame.hue;
        let r5 =
            apply_editor_field_update(&mut pal, &mut slot, &mut pidx, FIELD_MAT_HUE, &json!(1e40));
        assert!(!r5.dirty);
        assert!(pal.frame.hue.is_finite());
        assert_eq!(pal.frame.hue, prev_hue);
    }

    #[test]
    fn bundled_deck_kdl_parses_with_unique_control_ids() {
        let deck = creo_ui_inspector::deck::DeckSpec::parse_kdl(GFP_DECK_KDL)
            .expect("bundled gfp-materials.kdl must parse without duplicate control ids");
        assert_eq!(deck.pages.len(), 3);
        for page in &deck.pages {
            assert_eq!(
                page.controls.len(),
                8,
                "page {} should have 8 slots",
                page.id
            );
        }
    }
}
