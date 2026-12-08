#[cfg(target_os = "macos")]
pub mod host;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cad_render::camera::Camera;
use cad_render::gpu::Viewport;
use cad_render::scene::Geometry;
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct Scene {
    pub key: String,
    pub geometry: Arc<Geometry>,
}

impl Scene {
    pub fn from_list(list: &cad_plan::display_list::DisplayList) -> Option<Self> {
        let drawing = cad_render::adapter::drawing(list).ok()?;
        let geometry = cad_render::scene::build(&drawing);
        Some(Self {
            key: key_of(&geometry),
            geometry: Arc::new(geometry),
        })
    }
}

fn key_of(geometry: &Geometry) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut floats = |values: &[f32]| {
        for v in values {
            hash.update(v.to_le_bytes());
        }
    };
    floats(&geometry.size);
    for v in &geometry.fill_vertices {
        floats(&v.position);
        floats(&v.color);
    }
    for l in &geometry.lines {
        floats(&l.from);
        floats(&l.to);
        floats(&[l.width, l.round[0], l.round[1]]);
        floats(&l.color);
    }
    for t in &geometry.texts {
        floats(&t.at);
        floats(&[
            t.size,
            t.rotation_deg,
            f32::from(u8::from(t.anchor_middle)),
            t.layer as f32,
        ]);
        floats(&t.color);
    }
    for i in &geometry.fill_indices {
        hash.update(i.to_le_bytes());
    }
    for t in &geometry.texts {
        hash.update((t.text.len() as u32).to_le_bytes());
        hash.update(t.text.as_bytes());
    }
    for b in &geometry.batches {
        for edge in [
            b.fill_indices.start,
            b.fill_indices.end,
            b.lines.start,
            b.lines.end,
            b.texts.start,
            b.texts.end,
        ] {
            hash.update(edge.to_le_bytes());
        }
    }
    hash.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 置いておく図の数の上限。これを超えたら、長く使っていないものから捨てる。
pub const CAPACITY: usize = 64;

#[derive(Default)]
pub struct Scenes {
    inner: Mutex<Stored>,
}

/// 鍵から図を引く表と、入れた順（古いものから捨てるため）。
#[derive(Default)]
struct Stored {
    by_key: HashMap<String, Arc<Geometry>>,
    order: VecDeque<String>,
}

impl Stored {
    fn touch(&mut self, key: &str) {
        if let Some(at) = self.order.iter().position(|k| k == key) {
            self.order.remove(at);
        }
        self.order.push_back(key.to_string());
    }
}

impl Scenes {
    /// 図を入れる。上限を超えたら、いちばん長く使っていない図から捨てる。
    /// 入れ直すのも、引くのも「使った」に数える。画面が今見ている図は、指示のたびに引かれるので捨てられない。
    pub fn insert(&self, scene: &Scene) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .by_key
            .insert(scene.key.clone(), scene.geometry.clone());
        inner.touch(&scene.key);
        while inner.order.len() > CAPACITY {
            if let Some(old) = inner.order.pop_front() {
                inner.by_key.remove(&old);
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<Arc<Geometry>> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let found = inner.by_key.get(key).cloned();
        if found.is_some() {
            inner.touch(key);
        }
        found
    }
}

pub fn scenes() -> &'static Scenes {
    static SCENES: OnceLock<Scenes> = OnceLock::new();
    SCENES.get_or_init(Scenes::default)
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
}

pub fn register<'a>(found: impl IntoIterator<Item = &'a Scene>) {
    for scene in found {
        scenes().insert(scene);
    }
}

pub fn status_js(enabled: bool) -> String {
    crate::appearance_window::event_js("gfp:plan-gpu", &serde_json::json!({ "enabled": enabled }))
}

pub fn requested() -> bool {
    cfg!(target_os = "macos") && std::env::var("GFP_PLAN_RENDER").is_ok_and(|v| v == "gpu")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Command {
    Query,
    Show(Show),
    Hide,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Show {
    pub key: String,
    pub rect: [f64; 4],
    pub dpr: f64,
    pub center: [f64; 2],
    pub zoom: f64,
    pub background: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub viewport: Viewport,
    pub camera: Camera,
}

pub fn frame(show: &Show, surface: (u32, u32)) -> Option<Frame> {
    let scale = show.zoom * show.dpr;
    let numbers = [show.dpr, scale, show.center[0], show.center[1]];
    if show.rect.iter().chain(&numbers).any(|v| !v.is_finite()) || scale <= 0.0 {
        return None;
    }
    let [x, y, w, h] = show.rect;
    let (left, top) = ((x * show.dpr).round(), (y * show.dpr).round());
    let (right, bottom) = (((x + w) * show.dpr).round(), ((y + h) * show.dpr).round());
    let (x0, y0) = (left.max(0.0), top.max(0.0));
    let (x1, y1) = (right.min(surface.0 as f64), bottom.min(surface.1 as f64));
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return None;
    }
    let shift = [
        ((x0 + x1) - (left + right)) / 2.0 / scale,
        ((y0 + y1) - (top + bottom)) / 2.0 / scale,
    ];
    Some(Frame {
        viewport: Viewport {
            x: x0 as u32,
            y: y0 as u32,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        },
        camera: Camera {
            center: [
                (show.center[0] + shift[0]) as f32,
                (show.center[1] + shift[1]) as f32,
            ],
            px_per_mm: scale as f32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_plan::display_list::{Command as ListCommand, Draw, Layer, Shape, SvgMetadata};

    fn sample_list(floor: &str) -> cad_plan::display_list::DisplayList {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/cad/cad-plan/tests/fixtures/display-details.gfp"
        ))
        .unwrap();
        let plan = cad_plan::parse(&text).unwrap();
        cad_plan::display_list::floor_display_list(&plan, floor, None).unwrap()
    }

    fn show(rect: [f64; 4]) -> Show {
        Show {
            key: "k".into(),
            rect,
            dpr: 2.0,
            center: [5000.0, 4000.0],
            zoom: 0.05,
            background: [255, 255, 255],
        }
    }

    #[test]
    fn the_same_drawing_gets_the_same_key_and_another_floor_a_different_one() {
        let a = Scene::from_list(&sample_list("1F")).unwrap();
        let again = Scene::from_list(&sample_list("1F")).unwrap();
        let other = Scene::from_list(&sample_list("2F")).unwrap();
        assert_eq!(a.key, again.key);
        assert_ne!(a.key, other.key);
        assert!(!a.geometry.lines.is_empty());
    }

    #[test]
    fn a_drawing_that_cannot_be_drawn_yet_gives_no_scene() {
        let mut list = sample_list("1F");
        list.commands.push(ListCommand::Draw(Draw {
            layer: Layer::Underlay,
            source: None,
            shape: Shape::Image {
                at: [0.0, 0.0],
                size: [100.0, 100.0],
                png: vec![],
            },
            style: vec![],
            svg_metadata: SvgMetadata::default(),
        }));
        assert!(Scene::from_list(&list).is_none());
    }

    #[test]
    fn scenes_are_found_by_key_and_the_oldest_are_dropped_beyond_capacity() {
        let scenes = Scenes::default();
        let base = Scene::from_list(&sample_list("1F")).unwrap();
        scenes.insert(&base);
        assert!(scenes.get(&base.key).is_some());
        assert!(scenes.get("無い鍵").is_none());
        scenes.insert(&base);
        for i in 0..CAPACITY - 1 {
            scenes.insert(&Scene {
                key: format!("k{i}"),
                geometry: base.geometry.clone(),
            });
        }
        assert!(scenes.get(&base.key).is_some());
        scenes.insert(&Scene {
            key: "あふれ".into(),
            geometry: base.geometry.clone(),
        });
        assert!(scenes.get("k0").is_none(), "長く使っていない図が捨てられる");
        assert!(scenes.get(&base.key).is_some(), "引いたばかりの図は残る");
        assert!(scenes.get("あふれ").is_some());
        scenes.insert(&Scene {
            key: "k1".into(),
            geometry: base.geometry.clone(),
        });
        scenes.insert(&Scene {
            key: "あふれ 2".into(),
            geometry: base.geometry.clone(),
        });
        assert!(scenes.get("k1").is_some(), "入れ直した図は残る");
        assert!(scenes.get("k2").is_none());
    }

    #[test]
    fn commands_are_read_from_the_page_message() {
        let query: Command = serde_json::from_str(r#"{"op":"query"}"#).unwrap();
        assert_eq!(query, Command::Query);
        let hide: Command = serde_json::from_str(r#"{"op":"hide"}"#).unwrap();
        assert_eq!(hide, Command::Hide);
        let shown: Command = serde_json::from_str(
            r#"{"op":"show","key":"abc","rect":[10,20,300,200],"dpr":2,"center":[1,2],"zoom":0.05,"background":[1,2,3]}"#,
        )
        .unwrap();
        assert_eq!(
            shown,
            Command::Show(Show {
                key: "abc".into(),
                rect: [10.0, 20.0, 300.0, 200.0],
                dpr: 2.0,
                center: [1.0, 2.0],
                zoom: 0.05,
                background: [1, 2, 3],
            })
        );
        assert!(serde_json::from_str::<Command>(r#"{"op":"show","key":"abc"}"#).is_err());
    }

    #[test]
    fn the_page_message_carries_the_command_and_the_answer_names_the_event() {
        use crate::auth::IpcMessage;
        assert!(matches!(
            IpcMessage::parse(r#"{"kind":"plan_gpu","cmd":{"op":"query"}}"#),
            Some(IpcMessage::PlanGpu {
                cmd: Command::Query
            })
        ));
        assert!(matches!(
            IpcMessage::parse(
                r#"{"kind":"plan_gpu","cmd":{"op":"show","key":"k","rect":[0,0,10,10],"dpr":2,"center":[0,0],"zoom":1,"background":[0,0,0]}}"#
            ),
            Some(IpcMessage::PlanGpu {
                cmd: Command::Show(_)
            })
        ));
        assert!(IpcMessage::parse(r#"{"kind":"plan_gpu","cmd":{"op":"draw"}}"#).is_none());
        let no = status_js(false);
        assert!(no.contains(r#"CustomEvent("gfp:plan-gpu""#), "{no}");
        assert!(
            no.contains(r#""enabled":false"#) && !no.contains(r#""enabled":true"#),
            "{no}"
        );
        let yes = status_js(true);
        assert!(
            yes.contains(r#""enabled":true"#) && !yes.contains(r#""enabled":false"#),
            "{yes}"
        );
        assert!(!active());
    }

    #[test]
    fn the_key_changes_with_the_text_and_with_the_colors() {
        let base = Scene::from_list(&sample_list("1F")).unwrap();
        let geometry = || (*base.geometry).clone();
        assert_eq!(key_of(&geometry()), base.key);
        let mut changed = geometry();
        changed.texts[0].text = "#".repeat(changed.texts[0].text.len());
        assert_ne!(changed.texts[0].text, base.geometry.texts[0].text);
        assert_ne!(key_of(&changed), base.key);
        let mut changed = geometry();
        changed.texts[0].text.push('x');
        assert_ne!(key_of(&changed), base.key);
        let mut changed = geometry();
        changed.texts[0].layer += 1;
        assert_ne!(key_of(&changed), base.key);
        let mut changed = geometry();
        changed.texts[0].color[0] += 0.25;
        assert_ne!(key_of(&changed), base.key);
        let mut changed = geometry();
        changed.lines[0].color[1] += 0.25;
        assert_ne!(key_of(&changed), base.key);
        let mut changed = geometry();
        changed.fill_vertices[0].color[2] += 0.25;
        assert_ne!(key_of(&changed), base.key);
    }

    #[test]
    fn a_slot_inside_the_surface_is_drawn_whole() {
        let f = frame(&show([100.0, 50.0, 400.0, 300.0]), (2000, 1200)).unwrap();
        assert_eq!(
            f.viewport,
            Viewport {
                x: 200,
                y: 100,
                width: 800,
                height: 600
            }
        );
        assert_eq!(f.camera.center, [5000.0, 4000.0]);
        assert!((f.camera.px_per_mm - 0.1).abs() < 1e-6);
    }

    #[test]
    fn a_slot_that_sticks_out_draws_only_the_visible_part_without_moving_the_drawing() {
        let f = frame(&show([-100.0, 50.0, 400.0, 300.0]), (2000, 1200)).unwrap();
        assert_eq!(
            f.viewport,
            Viewport {
                x: 0,
                y: 100,
                width: 600,
                height: 600
            }
        );
        assert_eq!(f.camera.center, [6000.0, 4000.0]);
    }

    #[test]
    fn a_slot_outside_the_surface_or_without_size_draws_nothing() {
        assert!(frame(&show([3000.0, 0.0, 400.0, 300.0]), (2000, 1200)).is_none());
        assert!(frame(&show([0.0, 0.0, 0.0, 300.0]), (2000, 1200)).is_none());
        let mut bad = show([0.0, 0.0, 400.0, 300.0]);
        bad.zoom = 0.0;
        assert!(frame(&bad, (2000, 1200)).is_none());
        bad.zoom = f64::NAN;
        assert!(frame(&bad, (2000, 1200)).is_none());
    }
}
