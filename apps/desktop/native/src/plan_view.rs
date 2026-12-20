use std::path::Path;

use serde::Serialize;

/// 1 枚の SVG（と 1 本の図面文書）の上限。これより大きければ読まずに error で知らせる（GUI へ巨大文字列を流さない）
pub const MAX_SVG_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize)]
pub struct PlanView {
    pub documents: Vec<PlanDocument>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sketch_state: Option<crate::sketch_state::SketchStateView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanDocument {
    pub path: String,
    pub mtime_ms: u64,
    pub sheets: Vec<PlanSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<cad_plan::Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
    pub exports: Vec<ExportFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orbit: Option<cad_plan::axo::OrbitScene>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub floors: Vec<FloorValues>,
    /// 本文の版（sha256、design 39 単位 3c）。GUI がプレビュー・採用・取り消しのときに「この版のまま」を確かめる材料。
    /// 本文を読めた文書に付く（検証に通らない文書にも。取り消しで前の版へ戻せるように）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<HistoryView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_error: Option<String>,
}

/// GUI へ配る履歴の段数の上限。履歴は捨てないので、毎 turn 全段を配らない。
pub const HISTORY_WINDOW: usize = 30;

#[derive(Debug, Clone, Serialize)]
pub struct HistoryView {
    pub entries: Vec<cad_plan::store::Entry>,
    pub head: usize,
    pub total: usize,
    pub can_undo: bool,
    pub can_redo: bool,
    pub external_change: bool,
}

fn history_view(history: cad_plan::store::History) -> HistoryView {
    let total = history.entries.len();
    let head = history.head.min(total.saturating_sub(1));
    let can_undo = total > 0 && (head > 0 || history.external_change);
    let can_redo = !history.external_change && head + 1 < total;
    let end = total.min(head + 6);
    let start = end.saturating_sub(HISTORY_WINDOW);
    HistoryView {
        entries: history.entries[start..end].to_vec(),
        head: head - start,
        total,
        can_undo,
        can_redo,
        external_change: history.external_change,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FloorValues {
    pub floor: String,
    pub geometry: cad_plan::geometry::FloorGeometry,
    /// 文書から描いた平面図（design 39 単位 3c）。Agent が描いた図が今の文書と合っている階（その図に幾何が付く）には付けない。
    /// 図が古い・無い・範囲が合わない階でも、今の形の上で選んで直せるようにする。下図の画像は入らない。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    /// GPU の表示域で描くための図（design 42）。頼まれたときだけ作る。画面へは鍵だけを `scene_key` として渡し、
    /// 図の中身は native の置き場（[`crate::plan_gpu::scenes`]）に置く。まだ GPU で描けない階には付かない。
    #[serde(
        rename = "scene_key",
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_scene_key"
    )]
    pub scene: Option<crate::plan_gpu::Scene>,
}

fn serialize_scene_key<S: serde::Serializer>(
    scene: &Option<crate::plan_gpu::Scene>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match scene {
        Some(scene) => serializer.serialize_str(&scene.key),
        None => serializer.serialize_none(),
    }
}

/// 文書から、立体と階ごとの今の値を導く（純関数。書かない）。作れないものは省く（違反は検証結果が伝える）。
/// `sheets` = その文書の保存済みの図。今の文書と合う図（幾何が付いた図）のある階には、平面図を重ねて描かない。
/// `with_scenes` = GPU の表示域のための図も作る（design 42）。
pub(crate) fn derive_from_plan(
    plan: Option<&cad_plan::Plan>,
    sheets: &[PlanSheet],
    with_scenes: bool,
) -> (Option<cad_plan::axo::OrbitScene>, Vec<FloorValues>) {
    derive_with_sheet_match(plan, with_scenes, |floor, _| {
        sheets
            .iter()
            .any(|s| s.floor == floor && s.geometry.is_some())
    })
}

fn derive_with_sheet_match(
    plan: Option<&cad_plan::Plan>,
    with_scenes: bool,
    mut has_matching_sheet: impl FnMut(&str, &cad_plan::geometry::FloorGeometry) -> bool,
) -> (Option<cad_plan::axo::OrbitScene>, Vec<FloorValues>) {
    let Some(plan) = plan else {
        return (None, Vec::new());
    };
    let orbit = cad_plan::axo::orbit_scene(plan, None, cad_plan::axo::ViewFrom::Se)
        .ok()
        .filter(|scene| !scene.meshes.is_empty());
    let floors = plan
        .building
        .floors
        .iter()
        .filter_map(|f| {
            let list = cad_plan::display_list::floor_display_list(plan, &f.name, None).ok()?;
            let geometry = list.geometry();
            let drawn = has_matching_sheet(&f.name, &geometry);
            let svg = if drawn {
                None
            } else {
                cad_plan::svg::render_display_list(&list).ok()
            };
            // 同じ表示リストから、GPU の表示域のための図も作る（導出は階ごとに 1 回のまま）。
            let scene = with_scenes
                .then(|| crate::plan_gpu::Scene::from_list(&list))
                .flatten();
            Some(FloorValues {
                floor: f.name.clone(),
                geometry,
                svg,
                scene,
            })
        })
        .collect();
    (orbit, floors)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExportFile {
    pub path: String,
    pub kind: String,
    pub mtime_ms: u64,
    pub size: u64,
}

const EXPORT_KINDS: [&str; 4] = ["dxf", "glb", "json", "pdf"];

#[derive(Debug, Clone, Serialize)]
pub struct PlanSheet {
    pub floor: String,
    pub path: String,
    pub mtime_ms: u64,
    pub svg: String,
    /// 図の上で選ぶための幾何（design 39 単位 3a）。描画と同じ座標。文書から導いた階の図で、
    /// 保存済み SVG の viewBox が今の文書と合うときだけ。無ければ GUI は層を出さず、図を見るだけ。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<cad_plan::geometry::FloorGeometry>,
    pub stale: bool,
}

fn svg_view_box(svg: &str) -> Option<[f64; 4]> {
    let rest = &svg[svg.find("viewBox=\"")? + "viewBox=\"".len()..];
    let inner = &rest[..rest.find('"')?];
    let mut out = [0.0; 4];
    let mut n = 0;
    for tok in inner.split_whitespace() {
        if n == 4 {
            return None;
        }
        out[n] = tok.parse().ok()?;
        n += 1;
    }
    (n == 4).then_some(out)
}

fn geometry_matches_sheet(geometry: &cad_plan::geometry::FloorGeometry, svg: &str) -> bool {
    let Some(vb) = svg_view_box(svg) else {
        return false;
    };
    vb.iter()
        .zip(geometry.view_box.iter())
        .all(|(a, b)| (a - b).abs() < 0.5)
}

pub fn gather(case_dir: &Path) -> PlanView {
    gather_with(case_dir, crate::plan_gpu::active())
}

/// `with_scenes` = GPU の表示域のための図も作り、置き場に入れる（design 42）。
pub(crate) fn gather_with(case_dir: &Path, with_scenes: bool) -> PlanView {
    let gfp = case_dir.join("GFP");
    let Ok(entries) = std::fs::read_dir(&gfp) else {
        return PlanView::default();
    };
    // symlink は読まない: file_type() は symlink を追わないので、ここで落ちる
    let mut files: Vec<(String, std::fs::Metadata)> = entries
        .flatten()
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if !ft.is_file() {
                return None;
            }
            Some((e.file_name().to_str()?.to_string(), e.metadata().ok()?))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let stems: Vec<&str> = files
        .iter()
        .filter_map(|(n, _)| n.strip_suffix(".gfp"))
        .collect();
    let sheet_of = |sname: &str, stem: &str| {
        sname
            .strip_prefix(stem)
            .and_then(|r| r.strip_prefix('-'))
            .and_then(|r| r.strip_suffix(".svg"))
            .filter(|floor| !floor.is_empty())
            .is_some()
    };

    let mut error = None;
    let mut documents = Vec::new();
    for (name, md) in files.iter().filter(|(n, _)| n.ends_with(".gfp")) {
        let stem = &name[..name.len() - ".gfp".len()];
        let prefix = format!("{stem}-");
        let (plan, report, parse_error, version) = if md.len() > MAX_SVG_BYTES {
            (
                None,
                None,
                Some(format!("{name} が大きすぎて読めない ({} bytes)", md.len())),
                None,
            )
        } else {
            match std::fs::read_to_string(gfp.join(name)) {
                Ok(text) => {
                    let version = Some(cad_plan::store::version_of(&text));
                    match cad_plan::validate(&text) {
                        Ok((plan, report)) => (Some(plan), Some(report), None, version),
                        Err(e) => (None, None, Some(e.to_string()), version),
                    }
                }
                Err(e) => (None, None, Some(format!("{name} を読めない: {e}")), None),
            }
        };
        let (history, history_error) = match cad_plan::store::history(&gfp.join(name)) {
            Ok(history) => (Some(history_view(history)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let mut sheets = Vec::new();
        for (sname, smd) in files.iter().filter(|(n, _)| n.ends_with(".svg")) {
            let Some(rest) = sname.strip_prefix(&prefix) else {
                continue;
            };
            let floor = &rest[..rest.len() - ".svg".len()];
            if floor.is_empty() {
                continue;
            }
            if stems
                .iter()
                .any(|o| o.len() > stem.len() && sheet_of(sname, o))
            {
                continue;
            }
            if smd.len() > MAX_SVG_BYTES {
                error = Some(format!(
                    "{sname} が大きすぎて描けない ({} bytes)",
                    smd.len()
                ));
                continue;
            }
            match std::fs::read_to_string(gfp.join(sname)) {
                Ok(svg) => {
                    let stale = mtime_ms(smd) < mtime_ms(md);
                    sheets.push(PlanSheet {
                        floor: floor.to_string(),
                        path: format!("GFP/{sname}"),
                        mtime_ms: mtime_ms(smd),
                        svg,
                        geometry: None,
                        stale,
                    })
                }
                Err(e) => error = Some(format!("{sname} を読めない: {e}")),
            }
        }
        let exports = files
            .iter()
            .filter_map(|(ename, emd)| {
                let kind = EXPORT_KINDS
                    .iter()
                    .find(|ext| *ename == format!("{stem}.{ext}"))?;
                Some(ExportFile {
                    path: format!("GFP/{ename}"),
                    kind: kind.to_string(),
                    mtime_ms: mtime_ms(emd),
                    size: emd.len(),
                })
            })
            .collect();
        let (orbit, floors) =
            derive_with_sheet_match(plan.as_ref(), with_scenes, |floor, geometry| {
                let mut drawn = false;
                for sheet in sheets.iter_mut().filter(|s| s.floor == floor && !s.stale) {
                    if geometry_matches_sheet(geometry, &sheet.svg) {
                        sheet.geometry = Some(geometry.clone());
                        drawn = true;
                    }
                }
                drawn
            });
        // GPU の表示域が鍵で引けるよう、図を置き場に入れておく（画面へ配る前）。
        crate::plan_gpu::register(floors.iter().filter_map(|f| f.scene.as_ref()));
        documents.push(PlanDocument {
            path: format!("GFP/{name}"),
            mtime_ms: mtime_ms(md),
            sheets,
            report,
            parse_error,
            exports,
            orbit,
            floors,
            version,
            history,
            history_error,
        });
    }
    let sketch_state = Some(crate::sketch_state::load_view(case_dir));
    PlanView {
        documents,
        error,
        sketch_state,
    }
}

fn mtime_ms(md: &std::fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn next_seq() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub async fn numbered<F: std::future::Future>(read: F) -> (u64, F::Output) {
    let seq = next_seq();
    (seq, read.await)
}

pub fn to_js(project_id: &str, view: &PlanView, seq: u64) -> String {
    crate::appearance_window::event_js(
        "gfp:plan",
        &serde_json::json!({ "project_id": project_id, "view": view, "seq": seq }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gathered_view_has_no_scene_key_unless_the_gpu_viewer_is_active() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/cad/cad-plan/tests/fixtures/display-details.gfp"
        ))
        .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir_all(&gfp).unwrap();
        std::fs::write(gfp.join("plan.gfp"), &text).unwrap();

        assert!(!crate::plan_gpu::active());
        let json = serde_json::to_string(&gather(tmp.path())).unwrap();
        assert!(json.contains("\"floors\""), "階ごとの値は届く");
        assert!(!json.contains("scene_key"), "使えない間は鍵を出さない");

        let view = gather_with(tmp.path(), true);
        let floors = &view.documents[0].floors;
        assert_eq!(floors.len(), 2);
        for floor in floors {
            let scene = floor.scene.as_ref().expect("階ごとに図がある");
            assert!(crate::plan_gpu::scenes().get(&scene.key).is_some());
        }
    }

    #[test]
    fn floors_carry_a_scene_key_only_when_scenes_are_requested() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/cad/cad-plan/tests/fixtures/display-details.gfp"
        ))
        .unwrap();
        let plan = cad_plan::parse(&text).unwrap();

        let (_, plain) = derive_from_plan(Some(&plan), &[], false);
        assert!(plain.iter().all(|f| f.scene.is_none()));
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("scene_key"), "頼んでいなければ鍵を出さない");

        let (_, with) = derive_from_plan(Some(&plan), &[], true);
        assert_eq!(with.len(), 2);
        let json = serde_json::to_value(&with).unwrap();
        for (floor, value) in with.iter().zip(json.as_array().unwrap()) {
            let scene = floor.scene.as_ref().expect("階ごとに図がある");
            assert_eq!(value["scene_key"], serde_json::json!(scene.key));
            assert_eq!(scene.key.len(), 16);
            assert!(value.get("scene").is_none(), "図の中身は画面へ渡さない");
        }
        assert_ne!(
            with[0].scene.as_ref().unwrap().key,
            with[1].scene.as_ref().unwrap().key
        );
        for (a, b) in plain.iter().zip(&with) {
            assert_eq!(a.svg, b.svg);
            assert_eq!(
                serde_json::to_value(&a.geometry).unwrap(),
                serde_json::to_value(&b.geometry).unwrap()
            );
        }
    }

    #[test]
    fn reads_documents_and_their_floor_sheets_only() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir_all(&gfp).unwrap();
        std::fs::write(gfp.join("plan.gfp"), "gfp version=1").unwrap();
        std::fs::write(gfp.join("plan-2F.svg"), "<svg>2F</svg>").unwrap();
        std::fs::write(gfp.join("plan-1F.svg"), "<svg>1F</svg>").unwrap();
        std::fs::write(gfp.join("logo.svg"), "<svg/>").unwrap();
        std::fs::write(gfp.join("plan-.svg"), "<svg/>").unwrap();
        std::fs::write(gfp.join("sources.json"), "{}").unwrap();

        let view = gather(tmp.path());
        assert_eq!(view.error, None);
        assert_eq!(view.documents.len(), 1);
        let doc = &view.documents[0];
        assert_eq!(doc.path, "GFP/plan.gfp");
        let floors: Vec<&str> = doc.sheets.iter().map(|s| s.floor.as_str()).collect();
        assert_eq!(floors, vec!["1F", "2F"], "名前順");
        assert_eq!(doc.sheets[0].path, "GFP/plan-1F.svg");
        assert_eq!(doc.sheets[0].svg, "<svg>1F</svg>");
        assert!(doc.mtime_ms > 0);
    }

    #[test]
    fn attaches_geometry_only_to_floor_sheets_whose_svg_matches() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        std::fs::write(gfp.join("plan.gfp"), text).unwrap();
        let plan = cad_plan::parse(text).unwrap();
        std::fs::write(
            gfp.join("plan-1F.svg"),
            cad_plan::svg::render_floor(&plan, "1F").unwrap(),
        )
        .unwrap();
        std::fs::write(
            gfp.join("plan-3D.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"></svg>",
        )
        .unwrap();
        std::fs::write(gfp.join("plan-before.gfp"), text).unwrap();
        std::fs::write(
            gfp.join("plan-before-1F.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"></svg>",
        )
        .unwrap();
        let view = gather(tmp.path());
        let doc = |path: &str| view.documents.iter().find(|d| d.path == path).unwrap();
        let sheet = |path: &str, floor: &str| {
            doc(path)
                .sheets
                .iter()
                .find(|s| s.floor == floor)
                .unwrap_or_else(|| panic!("{path} に {floor} の図がある"))
        };
        assert!(!sheet("GFP/plan.gfp", "1F").stale);
        let g = sheet("GFP/plan.gfp", "1F")
            .geometry
            .as_ref()
            .expect("今の文書の図には幾何が付く");
        assert!(!g.walls.is_empty() && !g.rooms.is_empty());
        let expected = cad_plan::geometry::floor_geometry(&plan, "1F").unwrap();
        assert_eq!(g.view_box, expected.view_box);
        assert_eq!(g.walls.len(), expected.walls.len());
        assert!(sheet("GFP/plan.gfp", "3D").geometry.is_none());
        assert!(
            sheet("GFP/plan-before.gfp", "1F").geometry.is_none(),
            "viewBox が違う古い図には付けない"
        );
        assert!(
            !serde_json::to_string(&sheet("GFP/plan.gfp", "3D"))
                .unwrap()
                .contains("\"geometry\""),
            "無いときは鍵ごと出さない"
        );
        let js = to_js("p1", &view, 42);
        assert!(js.contains("\"geometry\"") && js.contains("\"doc_x\""));

        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(gfp.join("plan.gfp"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let view = gather(tmp.path());
        let doc = view
            .documents
            .iter()
            .find(|d| d.path == "GFP/plan.gfp")
            .unwrap();
        let sheet = doc.sheets.iter().find(|s| s.floor == "1F").unwrap();
        assert!(sheet.geometry.is_none(), "文書より古い図には付けない");
        assert!(
            sheet.stale,
            "古い図だと GUI に伝える（理由の表示と描き直しの導線）"
        );
        assert!(doc.sheets.iter().all(|s| s.stale));
    }

    #[test]
    fn derives_the_orbit_scene_and_floor_values_from_the_document_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        std::fs::write(gfp.join("plan.gfp"), text).unwrap();
        std::fs::write(gfp.join("broken.gfp"), "gfp version=1\nbuilding {").unwrap();
        let view = gather(tmp.path());
        let doc = |path: &str| view.documents.iter().find(|d| d.path == path).unwrap();
        let plan = cad_plan::parse(text).unwrap();

        let orbit = doc("GFP/plan.gfp")
            .orbit
            .as_ref()
            .expect("文書から立体を作る");
        let expected =
            cad_plan::axo::orbit_scene(&plan, None, cad_plan::axo::ViewFrom::Se).unwrap();
        assert_eq!(
            serde_json::to_value(orbit).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert_eq!(orbit.top, "1F");
        assert!(!orbit.meshes.is_empty() && !orbit.openings.is_empty());
        assert!(doc("GFP/plan.gfp").sheets.is_empty(), "図は無いまま");

        let floors = &doc("GFP/plan.gfp").floors;
        assert_eq!(
            floors.iter().map(|f| f.floor.as_str()).collect::<Vec<_>>(),
            plan.building
                .floors
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
        );
        let expected = cad_plan::geometry::floor_geometry(&plan, "1F").unwrap();
        assert_eq!(floors[0].geometry.walls.len(), expected.walls.len());
        assert_eq!(floors[0].geometry.openings.len(), expected.openings.len());

        std::fs::write(
            gfp.join("bones.gfp"),
            "gfp version=1\nbuilding \"骨\" {\n    floor \"1F\" level=0 height=2400 {\n    }\n}\n",
        )
        .unwrap();
        let view = gather(tmp.path());
        let doc = |path: &str| view.documents.iter().find(|d| d.path == path).unwrap();
        let bones = doc("GFP/bones.gfp");
        assert_eq!(bones.parse_error, None, "骨だけの文書は読める");
        assert!(bones.orbit.is_none(), "面の無い立体は配らない");
        assert_eq!(bones.floors.len(), 1);

        assert!(doc("GFP/broken.gfp").orbit.is_none());
        assert!(doc("GFP/broken.gfp").floors.is_empty());
        let broken = serde_json::to_string(doc("GFP/broken.gfp")).unwrap();
        assert!(!broken.contains("\"orbit\"") && !broken.contains("\"floors\""));
        let js = to_js("p1", &view, 42);
        assert!(
            js.contains("\"orbit\"") && js.contains("\"openings\"") && js.contains("\"floors\"")
        );

        let thicker = text.replacen("thickness=150", "thickness=180", 1);
        assert_ne!(thicker, text, "fixture に thickness=150 の壁がある");
        std::fs::write(gfp.join("plan.gfp"), &thicker).unwrap();
        let view = gather(tmp.path());
        let doc = view
            .documents
            .iter()
            .find(|d| d.path == "GFP/plan.gfp")
            .unwrap();
        let now = cad_plan::parse(&thicker).unwrap();
        assert_eq!(
            serde_json::to_value(doc.orbit.as_ref().unwrap()).unwrap(),
            serde_json::to_value(
                cad_plan::axo::orbit_scene(&now, None, cad_plan::axo::ViewFrom::Se).unwrap()
            )
            .unwrap()
        );
        assert!(
            doc.floors[0]
                .geometry
                .walls
                .iter()
                .any(|w| w.thickness_mm == 180.0)
        );
    }

    #[test]
    fn renders_the_floor_from_the_document_when_no_saved_figure_matches_it() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        std::fs::write(gfp.join("plan.gfp"), text).unwrap();
        let plan = cad_plan::parse(text).unwrap();
        let drawn = cad_plan::svg::render_floor(&plan, "1F").unwrap();
        let floor = |view: &PlanView| {
            view.documents[0]
                .floors
                .iter()
                .find(|f| f.floor == "1F")
                .cloned()
                .unwrap()
        };

        let view = gather(tmp.path());
        assert_eq!(floor(&view).svg.as_deref(), Some(drawn.as_str()));

        std::fs::write(gfp.join("plan-1F.svg"), &drawn).unwrap();
        let view = gather(tmp.path());
        assert!(view.documents[0].sheets[0].geometry.is_some());
        assert!(floor(&view).svg.is_none());
        assert!(
            !serde_json::to_string(&floor(&view))
                .unwrap()
                .contains("\"svg\"")
        );

        let thicker = text.replacen("thickness=150", "thickness=300", 1);
        std::fs::write(gfp.join("plan.gfp"), &thicker).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(gfp.join("plan.gfp"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let view = gather(tmp.path());
        assert!(view.documents[0].sheets[0].stale);
        let now = cad_plan::svg::render_floor(&cad_plan::parse(&thicker).unwrap(), "1F").unwrap();
        assert_ne!(now, drawn);
        assert_eq!(floor(&view).svg.as_deref(), Some(now.as_str()));

        std::fs::write(
            gfp.join("plan-1F.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"></svg>",
        )
        .unwrap();
        let far = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::File::options()
            .write(true)
            .open(gfp.join("plan-1F.svg"))
            .unwrap()
            .set_modified(far)
            .unwrap();
        let view = gather(tmp.path());
        assert!(!view.documents[0].sheets[0].stale);
        assert!(view.documents[0].sheets[0].geometry.is_none());
        assert_eq!(floor(&view).svg.as_deref(), Some(now.as_str()));
    }

    #[test]
    fn tells_the_version_and_recent_history_of_each_document() {
        use cad_plan::edit::Command;
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        let text = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/sample-house.gfp");
        std::fs::write(gfp.join("plan.gfp"), text).unwrap();
        std::fs::write(gfp.join("broken.gfp"), "gfp version=1\nbuilding {").unwrap();
        let doc = |view: &PlanView, path: &str| {
            view.documents
                .iter()
                .find(|d| d.path == path)
                .cloned()
                .unwrap()
        };

        let view = gather(tmp.path());
        let plan = doc(&view, "GFP/plan.gfp");
        assert_eq!(
            plan.version.as_deref(),
            Some(cad_plan::store::version_of(text).as_str())
        );
        let h = plan.history.as_ref().expect("履歴の状態");
        assert!(h.entries.is_empty());
        assert_eq!((h.total, h.can_undo, h.can_redo), (0, false, false));
        assert_eq!(plan.history_error, None);
        assert!(doc(&view, "GFP/broken.gfp").version.is_some());

        let mut version = cad_plan::store::version_of(text);
        for i in 0..40 {
            let command = Command::SetWall {
                floor: "1F".into(),
                name: "W1".into(),
                thickness: Some(121.0 + f64::from(i)),
                kind: None,
            };
            crate::plan_edit::adopt(tmp.path(), "GFP/plan.gfp", &version, &command).unwrap();
            version = cad_plan::store::version_of(
                &std::fs::read_to_string(gfp.join("plan.gfp")).unwrap(),
            );
        }
        let view = gather(tmp.path());
        let plan = doc(&view, "GFP/plan.gfp");
        assert_eq!(plan.version.as_deref(), Some(version.as_str()));
        let h = plan.history.as_ref().unwrap();
        assert_eq!(h.total, 41);
        assert!(h.can_undo && !h.can_redo && !h.external_change);
        assert!(
            h.entries.len() <= HISTORY_WINDOW && h.entries.len() < 41,
            "{}",
            h.entries.len()
        );
        assert_eq!(h.entries[h.head].version, version);
        assert_eq!(h.head, h.entries.len() - 1);
        assert!(h.entries[h.head].label.contains("thickness=160"));

        crate::plan_edit::undo(tmp.path(), "GFP/plan.gfp", &version).unwrap();
        let view = gather(tmp.path());
        let h = doc(&view, "GFP/plan.gfp").history.unwrap();
        assert!(h.can_undo && h.can_redo);
        assert_eq!(h.head, h.entries.len() - 2);
        assert!(h.entries[h.head].label.contains("thickness=159"));

        std::fs::write(gfp.join("plan.gfp"), text).unwrap();
        let view = gather(tmp.path());
        let h = doc(&view, "GFP/plan.gfp").history.unwrap();
        assert!(h.external_change && h.can_undo && !h.can_redo);

        std::fs::write(gfp.join("plan.history/index.kdl"), "broken {").unwrap();
        let view = gather(tmp.path());
        let plan = doc(&view, "GFP/plan.gfp");
        assert!(plan.history.is_none());
        assert!(plan.history_error.as_deref().is_some_and(|e| !e.is_empty()));
        assert!(plan.report.is_some());
        let js = to_js("p1", &view, 42);
        assert!(js.contains("\"version\"") && js.contains("\"history_error\""));
    }

    #[test]
    fn reads_the_report_and_exports_of_each_document() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir(&gfp).unwrap();
        let valid = include_str!("../../../../crates/cad/cad-plan/tests/fixtures/room-use.gfp");
        std::fs::write(gfp.join("plan.gfp"), valid).unwrap();
        std::fs::write(gfp.join("plan.pdf"), b"%PDF").unwrap();
        std::fs::write(gfp.join("plan.dxf"), b"0\nSECTION").unwrap();
        std::fs::write(gfp.join("other.pdf"), b"%PDF").unwrap();
        std::fs::write(
            gfp.join("broken.gfp"),
            "gfp version=1\nbuilding \"x\" { floor \"1F\" {",
        )
        .unwrap();
        let view = gather(tmp.path());
        assert_eq!(view.error, None);
        let plan = view
            .documents
            .iter()
            .find(|d| d.path == "GFP/plan.gfp")
            .unwrap();
        let report = plan.report.as_ref().expect("検証結果");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.floors[0].rooms[0].name, "Patch");
        assert_eq!(report.floors[0].rooms[0].area_m2, 6.0);
        assert!(
            !report.floors[0].rooms[0].floor_area,
            "void は床面積に入らない"
        );
        assert_eq!(plan.parse_error, None);
        let exports: Vec<(&str, &str)> = plan
            .exports
            .iter()
            .map(|e| (e.kind.as_str(), e.path.as_str()))
            .collect();
        assert_eq!(
            exports,
            vec![("dxf", "GFP/plan.dxf"), ("pdf", "GFP/plan.pdf")]
        );
        assert!(plan.exports.iter().all(|e| e.mtime_ms > 0 && e.size > 0));
        let broken = view
            .documents
            .iter()
            .find(|d| d.path == "GFP/broken.gfp")
            .unwrap();
        assert!(broken.report.is_none());
        assert!(
            broken.parse_error.as_deref().is_some_and(|e| !e.is_empty()),
            "読めない文書は理由を持つ"
        );
        assert!(broken.exports.is_empty());
        let js = to_js("p1", &view, 42);
        assert!(
            js.contains("\"report\"")
                && js.contains("\"parse_error\"")
                && js.contains("\"exports\"")
        );
    }

    #[test]
    fn a_sheet_belongs_to_the_longest_matching_document() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir_all(&gfp).unwrap();
        std::fs::write(gfp.join("plan.gfp"), "gfp version=1").unwrap();
        std::fs::write(gfp.join("plan-before-parapet.gfp"), "gfp version=1").unwrap();
        std::fs::write(gfp.join("plan-1F.svg"), "<svg>1F</svg>").unwrap();
        std::fs::write(gfp.join("plan-before-parapet-1F.svg"), "<svg>old</svg>").unwrap();
        std::fs::write(gfp.join("plan-展開-LDK.svg"), "<svg>LDK</svg>").unwrap();

        let view = gather(tmp.path());
        let floors = |path: &str| -> Vec<String> {
            let doc = view.documents.iter().find(|d| d.path == path).unwrap();
            doc.sheets.iter().map(|s| s.floor.clone()).collect()
        };
        assert_eq!(floors("GFP/plan.gfp"), ["1F", "展開-LDK"]);
        assert_eq!(floors("GFP/plan-before-parapet.gfp"), ["1F"]);
    }

    #[test]
    fn no_gfp_dir_is_empty_not_error() {
        let tmp = tempfile::tempdir().unwrap();
        let view = gather(tmp.path());
        assert!(view.documents.is_empty() && view.error.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_svg_is_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let gfp = tmp.path().join("GFP");
        std::fs::create_dir_all(&gfp).unwrap();
        std::fs::write(gfp.join("plan.gfp"), "gfp version=1").unwrap();
        let outside = tmp.path().join("secret.svg");
        std::fs::write(&outside, "<svg>secret</svg>").unwrap();
        std::os::unix::fs::symlink(&outside, gfp.join("plan-1F.svg")).unwrap();
        let view = gather(tmp.path());
        assert!(view.documents[0].sheets.is_empty(), "symlink は読まない");
    }

    #[test]
    fn js_carries_project_id_and_view() {
        let view = PlanView {
            documents: vec![PlanDocument {
                path: "GFP/plan.gfp".into(),
                mtime_ms: 1,
                sheets: vec![PlanSheet {
                    floor: "1F".into(),
                    path: "GFP/plan-1F.svg".into(),
                    mtime_ms: 2,
                    svg: "<svg/>".into(),
                    geometry: None,
                    stale: false,
                }],
                report: None,
                parse_error: None,
                exports: vec![],
                orbit: None,
                floors: vec![],
                version: None,
                history: None,
                history_error: None,
            }],
            error: None,
            sketch_state: None,
        };
        let js = to_js("p1", &view, 42);
        assert!(js.starts_with("window.dispatchEvent(new CustomEvent(\"gfp:plan\",{detail:"));
        let detail: serde_json::Value = serde_json::from_str(
            js.trim_start_matches("window.dispatchEvent(new CustomEvent(\"gfp:plan\",{detail:")
                .trim_end_matches("}));"),
        )
        .unwrap();
        assert_eq!(detail["project_id"], "p1");
        assert_eq!(detail["view"]["documents"][0]["sheets"][0]["floor"], "1F");
        assert_eq!(detail["seq"], 42);
    }

    #[test]
    fn gathering_numbers_only_increase() {
        let first = next_seq();
        let second = next_seq();
        assert!(second > first);
    }

    #[tokio::test]
    async fn the_number_is_taken_before_reading_starts() {
        let (seq, inside) = numbered(async { next_seq() }).await;
        assert!(seq < inside, "seq={seq} inside={inside}");
    }
}
