//! GPUI 2D CAD ビューポート（Design 50 Phase 2）。
//!
//! - **底面（Heavy Geometry）**: `cad-render`（`wgpu` 4x MSAA オフスクリーン）で GPU バッファ保持＋描画 → `gpui::RenderImage`
//! - **上面（Interactive Overlay）**: `cad_render::camera::Camera` を共有し、クリック選択・ハイライト・`チャットで頼む` 連携を行う。
//! - **Pure Core**: `hit_test`, `point_in_polygon`, `palette_from_creo_theme`, `mention_prompt`

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cad_plan::check::counts_as_floor_area;
use cad_plan::display_list::{DisplayList, RoomLabelMode, floor_display_list_with_mode};
use cad_plan::geometry::FloorGeometry;
use cad_plan::{MaterialPalette, Plan, SiteContext};
use cad_render::adapter::{
    CanvasPalette, drawing_with_palette, materials3d_from_palette, scene3d_from_plan_with_site,
};
use cad_render::camera::Camera;
use cad_render::gpu::{OFFSCREEN_FORMAT, Renderer, Uploaded, headless, render_to_rgba};
use cad_render::gpu3d::{Render3dParams, Renderer3d, Uploaded3d};
use cad_render::scene::{Rgba, build as build_scene};
use cad_render::scene3d::{Camera3d, Render3dStyle, SunLight};
use cad_render::text::Font;
use creo_ui::CreoTheme;
use creo_ui::tokens::Rgb;
use gpui::RenderImage;
use image::{Frame, RgbaImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CadPeekTab {
    #[default]
    Rooms,
    Elements,
    Materials,
    Warnings,
}

impl CadPeekTab {
    pub const ALL: [Self; 4] = [Self::Rooms, Self::Elements, Self::Materials, Self::Warnings];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rooms => "室名",
            Self::Elements => "部材",
            Self::Materials => "素材",
            Self::Warnings => "注意",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoomSummaryRow {
    pub number: usize,
    pub name: String,
    pub area_m2: f64,
    pub counted: bool,
    pub polygon: Vec<[f64; 2]>,
}

/// 2D ポリゴン（mm 座標）の面積を `m²` で返す（Pure Core）。
pub fn polygon_area_m2(poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 || !poly.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
        return 0.0;
    }
    let mut area2 = 0.0_f64;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        area2 += a[0] * b[1] - b[0] * a[1];
    }
    let area = (area2.abs() * 0.5) / 1e6;
    if area.is_finite() { area } else { 0.0 }
}

/// 階の部屋一覧（1 始まりの番号・面積・床面積算入有無）と床面積合計を導出する（Pure Core）。
pub fn room_summary_rows(geometry: &FloorGeometry) -> (Vec<RoomSummaryRow>, f64) {
    let mut rows = Vec::with_capacity(geometry.rooms.len());
    let mut total_m2 = 0.0_f64;
    for (idx, room) in geometry.rooms.iter().enumerate() {
        let area_m2 = polygon_area_m2(&room.polygon);
        let counted = counts_as_floor_area(room.use_.as_deref());
        if counted {
            total_m2 += area_m2;
        }
        rows.push(RoomSummaryRow {
            number: idx + 1,
            name: room.name.clone(),
            area_m2,
            counted,
            polygon: room.polygon.clone(),
        });
    }
    (rows, total_m2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CadViewMode {
    #[default]
    Plan2d,
    Orbit3d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasAppearance {
    #[default]
    Theme,
    Paper,
}

#[derive(Debug, Clone)]
pub struct CadFloorScene {
    pub floor: String,
    pub list_hybrid: DisplayList,
    pub list_legend: DisplayList,
    pub geometry: FloorGeometry,
}

impl CadFloorScene {
    pub fn list_for(&self, mode: RoomLabelMode) -> &DisplayList {
        match mode {
            RoomLabelMode::Legend => &self.list_legend,
            RoomLabelMode::Hybrid | RoomLabelMode::Classic => &self.list_hybrid,
        }
    }
}

static NEXT_BUNDLE_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct CadDocumentBundle {
    pub revision: u64,
    pub path: String,
    pub plan: Option<Arc<Plan>>,
    pub site: Option<Arc<SiteContext>>,
    pub materials: MaterialPalette,
    pub floors: Vec<CadFloorScene>,
    pub warnings: Vec<String>,
    pub parse_error: Option<String>,
}

#[cfg(target_os = "macos")]
fn is_cloud_provider_deadlock(err: &std::io::Error) -> bool {
    // macOS File Provider（Box Drive / iCloud 等）の dataless ファイル読込失敗時に EDEADLK (11) が返る。
    err.raw_os_error() == Some(11)
}

#[cfg(not(target_os = "macos"))]
fn is_cloud_provider_deadlock(_err: &std::io::Error) -> bool {
    false
}

fn format_io_read_error(err: &std::io::Error) -> String {
    if is_cloud_provider_deadlock(err) {
        format!(
            "クラウドストレージ（Box / iCloud 等）上のファイル実体がローカルにありません（{err}）。同期状態を確認するか、フォルダを「オフラインで使用可能にする」に設定して再読み込みしてください"
        )
    } else {
        err.to_string()
    }
}

fn read_text_with_cloud_hint(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if is_cloud_provider_deadlock(&err) => {
            // File Provider の一時的なハイドレーション待ちに備えて 1 回だけ短く再試行する。
            std::thread::sleep(std::time::Duration::from_millis(150));
            std::fs::read_to_string(path).map_err(|retry_err| format_io_read_error(&retry_err))
        }
        Err(err) => Err(format_io_read_error(&err)),
    }
}

/// 案件フォルダ配下の `GFP/plan.gfp`（最新 `.gfp`）を読み込み、各階の `DisplayList` と `FloorGeometry` を生成する。
pub fn load_case_cad_bundle(case_dir: &Path) -> Option<CadDocumentBundle> {
    let revision = NEXT_BUNDLE_REVISION.fetch_add(1, Ordering::Relaxed);
    let gfp_dir = case_dir.join("GFP");
    let plan_path = {
        let primary = gfp_dir.join("plan.gfp");
        if primary.is_file() {
            primary
        } else {
            let mut candidates: Vec<_> = std::fs::read_dir(&gfp_dir)
                .ok()?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().is_some_and(|ext| ext == "gfp")
                        && p.file_name()
                            .is_some_and(|n| n != "site.gfp" && n != "materials.gfp")
                        && p.is_file()
                })
                .collect();
            candidates.sort();
            candidates.into_iter().next()?
        }
    };
    let rel = plan_path
        .strip_prefix(case_dir)
        .unwrap_or(&plan_path)
        .to_string_lossy()
        .replace('\\', "/");
    let text = match read_text_with_cloud_hint(&plan_path) {
        Ok(t) => t,
        Err(e) => {
            return Some(CadDocumentBundle {
                revision,
                path: rel,
                plan: None,
                site: None,
                materials: MaterialPalette::default(),
                floors: Vec::new(),
                warnings: Vec::new(),
                parse_error: Some(format!("図面文書を読めませんでした: {e}")),
            });
        }
    };
    let plan = match cad_plan::parse(&text) {
        Ok(p) => p,
        Err(e) => {
            return Some(CadDocumentBundle {
                revision,
                path: rel,
                plan: None,
                site: None,
                materials: MaterialPalette::default(),
                floors: Vec::new(),
                warnings: Vec::new(),
                parse_error: Some(e.to_string()),
            });
        }
    };
    let report = cad_plan::check(&plan);
    let mut warnings: Vec<String> = report
        .errors
        .iter()
        .map(|v| v.message.clone())
        .chain(report.warnings.iter().map(|w| w.message.clone()))
        .collect();
    let site_path = gfp_dir.join("site.gfp");
    let site = if site_path.is_file() {
        match read_text_with_cloud_hint(&site_path)
            .and_then(|s| cad_plan::parse_site(&s).map_err(|e| e.to_string()))
        {
            Ok(sf) => Some(Arc::new(sf.site)),
            Err(e) => {
                warnings.push(format!("周辺レイヤー (GFP/site.gfp) の読込に失敗: {e}"));
                None
            }
        }
    } else {
        None
    };
    let mat_path = gfp_dir.join("materials.gfp");
    let materials = if mat_path.is_file() {
        match read_text_with_cloud_hint(&mat_path)
            .and_then(|s| cad_plan::parse_materials(&s).map_err(|e| e.to_string()))
        {
            Ok(pal) => pal,
            Err(e) => {
                warnings.push(format!(
                    "素材レイヤー (GFP/materials.gfp) の読込に失敗: {e}"
                ));
                MaterialPalette::default()
            }
        }
    } else {
        MaterialPalette::default()
    };
    let floors = plan
        .building
        .floors
        .iter()
        .filter_map(|fl| {
            let list_hybrid =
                floor_display_list_with_mode(&plan, &fl.name, None, RoomLabelMode::Hybrid).ok()?;
            let list_legend =
                floor_display_list_with_mode(&plan, &fl.name, None, RoomLabelMode::Legend).ok()?;
            let geometry = list_hybrid.geometry();
            Some(CadFloorScene {
                floor: fl.name.clone(),
                list_hybrid,
                list_legend,
                geometry,
            })
        })
        .collect();
    Some(CadDocumentBundle {
        revision,
        path: rel,
        plan: Some(Arc::new(plan)),
        site,
        materials,
        floors,
        warnings,
        parse_error: None,
    })
}

/// RGB 背景色がダーク寄りかどうかを相対輝度で判定する（Pure Core）。
pub fn is_dark_rgb(c: Rgb) -> bool {
    let lum = 0.2126 * (c.r as f32 / 255.0)
        + 0.7152 * (c.g as f32 / 255.0)
        + 0.0722 * (c.b as f32 / 255.0);
    lum < 0.45
}

fn rgb_to_rgba(c: Rgb) -> Rgba {
    [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        1.0,
    ]
}

/// アクティブな `CreoTheme` から `cad-render` 用の `CanvasPalette` を導出する（Pure Core）。
pub fn palette_from_creo_theme(theme: &CreoTheme) -> CanvasPalette {
    CanvasPalette {
        background: rgb_to_rgba(theme.surface_bg_base),
        room_fill: rgb_to_rgba(theme.surface_bg_subtle),
        exterior_wall: rgb_to_rgba(theme.text_primary),
        partition_wall: rgb_to_rgba(theme.text_secondary),
        ink_primary: rgb_to_rgba(theme.text_primary),
        ink_secondary: rgb_to_rgba(theme.text_secondary),
        grid_line: rgb_to_rgba(theme.surface_border_subtle),
        grid_bubble_stroke: rgb_to_rgba(theme.surface_border),
        sketch_stroke: rgb_to_rgba(theme.brand_primary),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickedElement {
    Opening {
        name: String,
        kind: String,
        wall: String,
        width_mm: f64,
        polygon: Vec<[f64; 2]>,
    },
    Wall {
        name: String,
        kind: String,
        thickness_mm: f64,
        from: String,
        to: String,
        polygon: Vec<[f64; 2]>,
    },
    Room {
        name: String,
        polygon: Vec<[f64; 2]>,
    },
}

impl PickedElement {
    pub fn polygon(&self) -> &[[f64; 2]] {
        match self {
            Self::Opening { polygon, .. }
            | Self::Wall { polygon, .. }
            | Self::Room { polygon, .. } => polygon,
        }
    }

    pub fn summary_label(&self) -> String {
        match self {
            Self::Opening {
                name,
                kind,
                wall,
                width_mm,
                ..
            } => format!("開口 {name}（{kind} / 壁 {wall} / 幅 {width_mm:.0} mm）"),
            Self::Wall {
                name,
                kind,
                thickness_mm,
                from,
                to,
                ..
            } => format!("壁 {name}（{from} → {to} / {kind} / 厚さ {thickness_mm:.0} mm）"),
            Self::Room { name, .. } => format!("部屋 {name}"),
        }
    }
}

/// 選んだ部材をチャット入力欄へ差し込む定型参照文（Pure Core）。
pub fn mention_prompt(doc_path: &str, floor: &str, picked: &PickedElement) -> String {
    match picked {
        PickedElement::Opening {
            name,
            kind,
            wall,
            width_mm,
            ..
        } => format!(
            "[選んだ部材] {doc_path} · 階 {floor} · {kind} \"{name}\"（壁 {wall}、幅 {width_mm:.0} mm）\n"
        ),
        PickedElement::Wall {
            name,
            kind,
            thickness_mm,
            from,
            to,
            ..
        } => format!(
            "[選んだ部材] {doc_path} · 階 {floor} · wall \"{name}\"（今 thickness={thickness_mm:.0} kind={kind}、{from} → {to}）\n"
        ),
        PickedElement::Room { name, .. } => {
            format!("[選んだ部材] {doc_path} · 階 {floor} · room \"{name}\"\n")
        }
    }
}

/// 偶奇規則（ray casting）による 2D ポリゴン内包判定（Pure Core）。
pub fn point_in_polygon(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let (px, py) = (pt[0], pt[1]);
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        // (yi > py) != (yj > py) が成立する時点で yj != yi が保証される
        let intersects = ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 図面座標（`DisplayList` viewBox 座標系）から開口 > 壁 > 部屋の優先順で部材を拾う（Pure Core）。
pub fn hit_test(geometry: &FloorGeometry, pt: [f64; 2]) -> Option<PickedElement> {
    for o in &geometry.openings {
        if point_in_polygon(pt, &o.polygon) {
            return Some(PickedElement::Opening {
                name: o.name.clone(),
                kind: o.kind.to_string(),
                wall: o.wall.clone(),
                width_mm: o.width_mm,
                polygon: o.polygon.to_vec(),
            });
        }
    }
    for w in &geometry.walls {
        if point_in_polygon(pt, &w.polygon) {
            return Some(PickedElement::Wall {
                name: w.name.clone(),
                kind: w.kind.to_string(),
                thickness_mm: w.thickness_mm,
                from: w.from.clone(),
                to: w.to.clone(),
                polygon: w.polygon.to_vec(),
            });
        }
    }
    for r in &geometry.rooms {
        if point_in_polygon(pt, &r.polygon) {
            return Some(PickedElement::Room {
                name: r.name.clone(),
                polygon: r.polygon.clone(),
            });
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UploadKey {
    revision: u64,
    doc_path: String,
    floor: String,
    label_mode: RoomLabelMode,
    appearance: CanvasAppearance,
    theme_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Upload3dKey {
    revision: u64,
    doc_path: String,
    max_floor: Option<String>,
    style: Render3dStyle,
    dark_bg: bool,
    show_site: bool,
}

/// `cad-render`（`wgpu`）をオフスクリーン保持し、2D パン・ズームおよび 3D オービット時は
/// GPU バッファ再アップロードなしで 4x MSAA フレームを `gpui::RenderImage`（BGRA）として返すレンダラ。
pub struct CadGpuRenderer {
    renderer: Renderer,
    renderer_3d: Renderer3d,
    cached: Option<(UploadKey, Uploaded)>,
    cached_3d: Option<(Upload3dKey, Uploaded3d)>,
}

pub struct CadRenderRequest<'a> {
    pub revision: u64,
    pub doc_path: &'a str,
    pub floor: &'a CadFloorScene,
    pub label_mode: RoomLabelMode,
    pub appearance: CanvasAppearance,
    pub theme_id: &'a str,
    pub palette: &'a CanvasPalette,
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
}

pub struct CadRender3dRequest<'a> {
    pub revision: u64,
    pub doc_path: &'a str,
    pub plan: &'a Plan,
    pub site: Option<&'a SiteContext>,
    pub materials: MaterialPalette,
    pub max_floor: Option<&'a str>,
    pub style: Render3dStyle,
    pub sun: SunLight,
    pub dark_bg: bool,
    pub clear: [f64; 4],
    pub camera: Camera3d,
    pub width: u32,
    pub height: u32,
}

impl CadGpuRenderer {
    pub fn new() -> Option<Self> {
        let (device, queue) = headless()?;
        let renderer_3d = Renderer3d::new(device.clone(), queue.clone(), OFFSCREEN_FORMAT);
        let mut renderer = Renderer::new(device, queue, OFFSCREEN_FORMAT);
        if let Some(font) = Font::system() {
            renderer.set_font(font);
        }
        Some(Self {
            renderer,
            renderer_3d,
            cached: None,
            cached_3d: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_3d_bounds(
        &mut self,
        revision: u64,
        doc_path: &str,
        plan: &Plan,
        site: Option<&SiteContext>,
        max_floor: Option<&str>,
        style: Render3dStyle,
        dark_bg: bool,
    ) -> anyhow::Result<([f32; 3], [f32; 3])> {
        let key = Upload3dKey {
            revision,
            doc_path: doc_path.to_string(),
            max_floor: max_floor.map(ToString::to_string),
            style,
            dark_bg,
            show_site: site.is_some(),
        };
        let needs_upload = self.cached_3d.as_ref().is_none_or(|(k, _)| *k != key);
        if needs_upload {
            let scene = scene3d_from_plan_with_site(plan, site, max_floor, style, dark_bg)?;
            let uploaded = self.renderer_3d.upload(&scene);
            self.cached_3d = Some((key, uploaded));
        }
        let (_, uploaded) = self.cached_3d.as_ref().expect("3d uploaded just populated");
        Ok((uploaded.bounds_min, uploaded.bounds_max))
    }

    pub fn render_3d_frame(
        &mut self,
        req: &CadRender3dRequest<'_>,
    ) -> anyhow::Result<Arc<RenderImage>> {
        let width = req.width.clamp(1, 4096);
        let height = req.height.clamp(1, 4096);
        let _ = self.ensure_3d_bounds(
            req.revision,
            req.doc_path,
            req.plan,
            req.site,
            req.max_floor,
            req.style,
            req.dark_bg,
        )?;
        let (_, uploaded) = self.cached_3d.as_ref().expect("3d uploaded just populated");
        let mut pixels = self.renderer_3d.render_to_rgba(
            uploaded,
            &Render3dParams {
                camera: req.camera,
                sun: req.sun,
                style: req.style,
                materials: materials3d_from_palette(&req.materials),
                dark_bg: req.dark_bg,
                clear: req.clear,
                width,
                height,
            },
        );
        for chunk in pixels.as_chunks_mut::<4>().0 {
            chunk.swap(0, 2);
        }
        let img = RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| anyhow::anyhow!("3D RenderImage バッファサイズが一致しません"))?;
        Ok(Arc::new(RenderImage::new(vec![Frame::new(img)])))
    }

    pub fn render_frame(&mut self, req: &CadRenderRequest<'_>) -> anyhow::Result<Arc<RenderImage>> {
        let width = req.width.clamp(1, 4096);
        let height = req.height.clamp(1, 4096);
        let key = UploadKey {
            revision: req.revision,
            doc_path: req.doc_path.to_string(),
            floor: req.floor.floor.clone(),
            label_mode: req.label_mode,
            appearance: req.appearance,
            theme_id: req.theme_id.to_string(),
        };
        let needs_upload = self.cached.as_ref().is_none_or(|(k, _)| *k != key);
        if needs_upload {
            let pal = match req.appearance {
                CanvasAppearance::Theme => Some(req.palette),
                CanvasAppearance::Paper => None,
            };
            let drawing = drawing_with_palette(req.floor.list_for(req.label_mode), pal)?;
            let geometry = build_scene(&drawing);
            let uploaded = self.renderer.upload(&geometry);
            self.cached = Some((key, uploaded));
        }
        let (_, uploaded) = self.cached.as_ref().expect("uploaded just populated");
        let clear = match req.appearance {
            CanvasAppearance::Theme => [
                req.palette.background[0] as f64,
                req.palette.background[1] as f64,
                req.palette.background[2] as f64,
                1.0,
            ],
            CanvasAppearance::Paper => [1.0, 1.0, 1.0, 1.0],
        };
        let mut pixels = render_to_rgba(&self.renderer, uploaded, req.camera, width, height, clear);
        // gpui::RenderImage は BGRA バイト順を要求する
        for chunk in pixels.as_chunks_mut::<4>().0 {
            chunk.swap(0, 2);
        }
        let img = RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| anyhow::anyhow!("RenderImage バッファサイズが一致しません"))?;
        Ok(Arc::new(RenderImage::new(vec![Frame::new(img)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_prefers_opening_over_wall_over_room() {
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        let plan = cad_plan::parse(text).unwrap();
        let list = floor_display_list_with_mode(&plan, "1F", None, RoomLabelMode::Hybrid).unwrap();
        let geom = list.geometry();

        // 部屋 LDK の重心付近は Room を拾う
        let ldk = geom.rooms.iter().find(|r| r.name == "LDK").unwrap();
        let cx = ldk.polygon.iter().map(|p| p[0]).sum::<f64>() / ldk.polygon.len() as f64;
        let cy = ldk.polygon.iter().map(|p| p[1]).sum::<f64>() / ldk.polygon.len() as f64;
        assert!(matches!(
            hit_test(&geom, [cx, cy]),
            Some(PickedElement::Room { name, .. }) if name == "LDK"
        ));

        // 開口の重心は壁より優先して Opening を拾う
        let door = &geom.openings[0];
        let ox = door.polygon.iter().map(|p| p[0]).sum::<f64>() / door.polygon.len() as f64;
        let oy = door.polygon.iter().map(|p| p[1]).sum::<f64>() / door.polygon.len() as f64;
        assert!(matches!(
            hit_test(&geom, [ox, oy]),
            Some(PickedElement::Opening { name, .. }) if name == door.name
        ));
    }

    #[test]
    fn point_in_polygon_handles_diagonal_and_downward_slanted_edges() {
        // ひし形（上り・下りの斜辺を両方含む）
        let diamond = [[50.0, 0.0], [100.0, 50.0], [50.0, 100.0], [0.0, 50.0]];
        assert!(point_in_polygon([50.0, 50.0], &diamond));
        assert!(point_in_polygon([30.0, 40.0], &diamond));
        assert!(point_in_polygon([70.0, 60.0], &diamond));
        assert!(!point_in_polygon([10.0, 10.0], &diamond));
        assert!(!point_in_polygon([90.0, 10.0], &diamond));
        assert!(!point_in_polygon([90.0, 90.0], &diamond));
        assert!(!point_in_polygon([10.0, 90.0], &diamond));
    }

    #[test]
    fn room_summary_rows_computes_numbered_areas_and_counted_total() {
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        let plan = cad_plan::parse(text).unwrap();
        let list = floor_display_list_with_mode(&plan, "1F", None, RoomLabelMode::Hybrid).unwrap();
        let geom = list.geometry();
        let (rows, total) = room_summary_rows(&geom);
        assert!(!rows.is_empty());
        assert_eq!(rows[0].number, 1);
        assert!(rows.iter().all(|r| r.area_m2 > 0.0));
        let expected: f64 = rows.iter().filter(|r| r.counted).map(|r| r.area_m2).sum();
        assert!((total - expected).abs() < 1e-9);

        // 退化ポリゴン・CW/CCW・非有限座標の防御
        assert_eq!(polygon_area_m2(&[]), 0.0);
        assert_eq!(polygon_area_m2(&[[0.0, 0.0], [1000.0, 0.0]]), 0.0);
        let ccw = [[0.0, 0.0], [2000.0, 0.0], [2000.0, 3000.0], [0.0, 3000.0]];
        let cw = [[0.0, 0.0], [0.0, 3000.0], [2000.0, 3000.0], [2000.0, 0.0]];
        assert!((polygon_area_m2(&ccw) - 6.0).abs() < 1e-9);
        assert!((polygon_area_m2(&cw) - 6.0).abs() < 1e-9);
        let nan_poly = [[0.0, 0.0], [f64::NAN, 0.0], [1000.0, 1000.0]];
        assert_eq!(polygon_area_m2(&nan_poly), 0.0);
    }

    #[test]
    fn mention_prompt_formats_wall_and_room() {
        let wall = PickedElement::Wall {
            name: "EW-N".into(),
            kind: "exterior".into(),
            thickness_mm: 150.0,
            from: "X1/Y5".into(),
            to: "X4/Y5".into(),
            polygon: vec![],
        };
        assert_eq!(
            mention_prompt("GFP/plan.gfp", "1F", &wall),
            "[選んだ部材] GFP/plan.gfp · 階 1F · wall \"EW-N\"（今 thickness=150 kind=exterior、X1/Y5 → X4/Y5）\n"
        );
    }

    #[test]
    fn format_io_read_error_explains_macos_cloud_deadlock() {
        let not_found = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
        assert!(!format_io_read_error(&not_found).contains("クラウドストレージ"));

        #[cfg(target_os = "macos")]
        {
            let edeadlk = std::io::Error::from_raw_os_error(11);
            let msg = format_io_read_error(&edeadlk);
            assert!(msg.contains("クラウドストレージ"));
            assert!(msg.contains("オフラインで使用可能にする"));
        }
    }
}
