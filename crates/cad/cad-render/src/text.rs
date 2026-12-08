use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use lyon_tessellation::path::Path;
use lyon_tessellation::path::math::point;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::scene::{Rgba, TextRun};

const FAMILIES: [&str; 7] = [
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Yu Gothic UI",
    "Yu Gothic",
    "Meiryo",
    "Noto Sans CJK JP",
    "Noto Sans JP",
];

const TOLERANCE: f32 = 0.002;

#[derive(Clone)]
pub struct Font {
    data: Arc<Vec<u8>>,
    index: u32,
    pub family: String,
}

impl Font {
    pub fn system() -> Option<Self> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let named = FAMILIES.iter().map(|n| fontdb::Family::Name(n));
        for family in named.chain([fontdb::Family::SansSerif]) {
            let query = fontdb::Query {
                families: &[family],
                ..fontdb::Query::default()
            };
            let Some(id) = db.query(&query) else {
                continue;
            };
            let name = db
                .face(id)
                .and_then(|f| f.families.first().map(|(n, _)| n.clone()))
                .unwrap_or_default();
            if let Some(font) = db
                .with_face_data(id, |data, index| {
                    Self::from_data(data.to_vec(), index, name.clone())
                })
                .flatten()
            {
                return Some(font);
            }
        }
        None
    }

    pub fn from_data(data: Vec<u8>, index: u32, family: String) -> Option<Self> {
        Face::parse(&data, index).ok()?;
        Some(Self {
            data: Arc::new(data),
            index,
            family,
        })
    }

    fn face(&self) -> Face<'_> {
        Face::parse(&self.data, self.index).expect("フォントは読み込み時に検査済み")
    }
}

/// 文字 1 つの置き場所。`place` は 原点 x, y (mm)、大きさ (mm)、回転（ラジアン、画面で時計回りが正）。
// GPU へそのまま送る並び（f32 だけ、すき間なし）。
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GlyphInstance {
    pub place: [f32; 4],
    pub color: Rgba,
}

/// これまでに出てきた文字の、輪郭の三角形。頂点は em 単位で y 上向き。
/// 文字が増えても、前に渡した index の範囲は変わらない（末尾に足すだけ）。
#[derive(Default)]
pub struct GlyphMeshes {
    by_char: HashMap<char, u32>,
    advances: Vec<f32>,
    ranges: Vec<Range<u32>>,
    pub vertices: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl GlyphMeshes {
    fn glyph(&mut self, face: &Face<'_>, c: char) -> u32 {
        if let Some(i) = self.by_char.get(&c) {
            return *i;
        }
        let upem = face.units_per_em() as f32;
        let id = face.glyph_index(c).unwrap_or(GlyphId(0));
        let start = self.indices.len() as u32;
        let mut sink = Sink {
            builder: Path::builder(),
            scale: 1.0 / upem,
            open: false,
        };
        face.outline_glyph(id, &mut sink);
        if sink.open {
            sink.builder.end(true);
        }
        let path = sink.builder.build();
        let base = self.vertices.len() as u32;
        let mut buffers: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
        let ok = FillTessellator::new().tessellate_path(
            &path,
            &FillOptions::tolerance(TOLERANCE).with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| {
                [v.position().x, v.position().y]
            }),
        );
        if ok.is_ok() {
            self.vertices.extend(buffers.vertices);
            self.indices
                .extend(buffers.indices.into_iter().map(|i| base + i));
        }
        let index = self.ranges.len() as u32;
        self.by_char.insert(c, index);
        self.advances
            .push(face.glyph_hor_advance(id).unwrap_or(0) as f32 / upem);
        self.ranges.push(start..self.indices.len() as u32);
        index
    }

    pub fn range(&self, glyph: u32) -> Range<u32> {
        self.ranges[glyph as usize].clone()
    }

    pub fn layout(&mut self, font: &Font, run: &TextRun) -> Vec<(u32, GlyphInstance)> {
        let face = font.face();
        let glyphs: Vec<u32> = run.text.chars().map(|c| self.glyph(&face, c)).collect();
        let width: f32 = glyphs.iter().map(|g| self.advances[*g as usize]).sum();
        let angle = run.rotation_deg.to_radians();
        let (cos, sin) = (angle.cos(), angle.sin());
        let mut pen = if run.anchor_middle { -width / 2.0 } else { 0.0 };
        let mut out = Vec::with_capacity(glyphs.len());
        for glyph in glyphs {
            let dx = pen * run.size;
            out.push((
                glyph,
                GlyphInstance {
                    place: [run.at[0] + dx * cos, run.at[1] + dx * sin, run.size, angle],
                    color: run.color,
                },
            ));
            pen += self.advances[glyph as usize];
        }
        out
    }
}

struct Sink {
    builder: lyon_tessellation::path::path::Builder,
    scale: f32,
    open: bool,
}

impl OutlineBuilder for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open {
            self.builder.end(true);
        }
        self.builder.begin(point(x * self.scale, y * self.scale));
        self.open = true;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.builder.line_to(point(x * self.scale, y * self.scale));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let s = self.scale;
        self.builder
            .quadratic_bezier_to(point(x1 * s, y1 * s), point(x * s, y * s));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let s = self.scale;
        self.builder.cubic_bezier_to(
            point(x1 * s, y1 * s),
            point(x2 * s, y2 * s),
            point(x * s, y * s),
        );
    }
    fn close(&mut self) {
        if self.open {
            self.builder.end(true);
            self.open = false;
        }
    }
}
