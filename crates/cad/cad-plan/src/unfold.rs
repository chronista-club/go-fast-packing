use std::fmt::Write as _;

use crate::check::{Points, points};
use crate::elev::mm;
use crate::geom::{Pt, collinear_interval, on_segment, same_pt, signed_area};
use crate::model::{Floor, Plan, Room, Wall};

const EPS: f64 = 1.0;

pub(crate) struct RingEdge<'a> {
    a: Pt,
    u: (f64, f64),
    walls: Vec<(&'a Wall, f64, f64)>,
    half: f64,
}

pub(crate) struct InnerRing<'a> {
    pub(crate) edges: Vec<RingEdge<'a>>,
    pub(crate) pts: Vec<Pt>,
    pub(crate) core_area: f64,
    notes: Vec<(usize, String)>,
}

impl InnerRing<'_> {
    pub(crate) fn area(&self) -> f64 {
        signed_area(&self.pts).abs()
    }

    pub(crate) fn width(&self, i: usize) -> f64 {
        let n = self.pts.len();
        dot(sub(self.pts[(i + 1) % n], self.pts[i]), self.edges[i].u)
    }
}

fn sub(a: Pt, b: Pt) -> (f64, f64) {
    (a.x - b.x, a.y - b.y)
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn between_on_line(p: Pt, a: Pt, b: Pt) -> bool {
    let len = a.dist(b);
    if len < 1e-9 {
        return false;
    }
    let u = ((b.x - a.x) / len, (b.y - a.y) / len);
    let ap = sub(p, a);
    cross(u, ap).abs() <= EPS && dot(ap, u) > 0.0 && dot(ap, u) < len
}

pub(crate) fn inner_ring<'a>(
    plan: &'a Plan,
    floor: &'a Floor,
    room: &Room,
) -> Result<InnerRing<'a>, String> {
    let table = points(plan, floor);
    let mut pts = Vec::new();
    for c in &room.corners {
        pts.push(
            table
                .resolve(c)
                .ok_or_else(|| format!("部屋 {} の点 {c} が解決できない", room.name))?,
        );
    }
    loop {
        let n = pts.len();
        let drop = (0..n).find(|&i| {
            let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            same_pt(cur, next) || between_on_line(cur, prev, next)
        });
        match drop {
            Some(i) if n > 3 => {
                pts.remove(i);
            }
            _ => break,
        }
    }
    if pts.len() < 3 {
        return Err(format!("部屋 {} の輪が 3 点に満たない", room.name));
    }
    let core_area = signed_area(&pts);
    if core_area > 0.0 {
        pts.reverse();
    }
    let n = pts.len();

    let mut edges = Vec::with_capacity(n);
    let mut offsets = Vec::with_capacity(n);
    let mut notes = Vec::new();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let len = a.dist(b);
        let u = ((b.x - a.x) / len, (b.y - a.y) / len);
        let mut walls = Vec::new();
        for w in &floor.walls {
            let (Some(wf), Some(wt)) = (table.resolve(&w.from), table.resolve(&w.to)) else {
                continue;
            };
            if let Some((t0, t1)) = collinear_interval(wf, wt, a, b) {
                let (t0, t1) = (t0.max(0.0), t1.min(len));
                if t1 - t0 > EPS {
                    walls.push((w, t0, t1));
                }
            }
        }
        let main = walls
            .iter()
            .max_by(|x, y| (x.2 - x.1).total_cmp(&(y.2 - y.1)))
            .map(|(w, _, _)| *w);
        let thickness = main.map(|w| w.thickness.0).unwrap_or(0.0);
        if let Some(m) = main
            && walls
                .iter()
                .any(|(w, _, _)| (w.thickness.0 - thickness).abs() >= EPS)
        {
            let each: Vec<String> = walls
                .iter()
                .map(|(w, _, _)| format!("{} {}", w.name, mm(w.thickness.0)))
                .collect();
            notes.push((
                i,
                format!(
                    "壁の厚さが辺の途中で変わる ({}) — 内法は {} の {} で取った",
                    each.join(" / "),
                    m.name,
                    mm(thickness)
                ),
            ));
        }
        let inward = (u.1, -u.0);
        offsets.push(Pt::new(
            a.x + inward.0 * thickness / 2.0,
            a.y + inward.1 * thickness / 2.0,
        ));
        edges.push(RingEdge {
            a,
            u,
            walls,
            half: thickness / 2.0,
        });
    }

    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let j = (i + n - 1) % n;
        let (q1, u1) = (offsets[j], edges[j].u);
        let (q2, u2) = (offsets[i], edges[i].u);
        let den = cross(u1, u2);
        inner.push(if den.abs() < 1e-9 {
            q2
        } else {
            let s = cross(sub(q2, q1), u2) / den;
            Pt::new(q1.x + u1.0 * s, q1.y + u1.1 * s)
        });
    }
    let ring = InnerRing {
        edges,
        pts: inner,
        core_area: core_area.abs(),
        notes,
    };
    for i in 0..n {
        if ring.width(i) <= EPS {
            return Err(format!(
                "部屋 {} の辺 {} つ目が壁の厚さで潰れる (内法の面が無い)",
                room.name,
                i + 1
            ));
        }
    }
    Ok(ring)
}

fn footprints(floor: &Floor, table: &Points<'_>) -> Vec<[Pt; 4]> {
    let segs: Vec<(Pt, Pt, f64)> = floor
        .walls
        .iter()
        .filter_map(|w| {
            Some((
                table.resolve(&w.from)?,
                table.resolve(&w.to)?,
                w.thickness.0,
            ))
        })
        .collect();
    let mut out = Vec::with_capacity(segs.len());
    for (k, &(p, q, t)) in segs.iter().enumerate() {
        let len = p.dist(q);
        if len < EPS {
            continue;
        }
        let u = ((q.x - p.x) / len, (q.y - p.y) / len);
        let cap = |end: Pt| {
            segs.iter()
                .enumerate()
                .filter(|(j, (a, b, _))| *j != k && on_segment(end, *a, *b))
                .map(|(_, (_, _, t2))| t2 / 2.0)
                .fold(0.0, f64::max)
        };
        let (cp, cq) = (cap(p), cap(q));
        let (a, b) = (
            Pt::new(p.x - u.0 * cp, p.y - u.1 * cp),
            Pt::new(q.x + u.0 * cq, q.y + u.1 * cq),
        );
        let n = (-u.1 * t / 2.0, u.0 * t / 2.0);
        out.push([
            Pt::new(a.x + n.0, a.y + n.1),
            Pt::new(b.x + n.0, b.y + n.1),
            Pt::new(b.x - n.0, b.y - n.1),
            Pt::new(a.x - n.0, a.y - n.1),
        ]);
    }
    out
}

fn band_span(poly: &[(f64, f64)], lo: f64, hi: f64) -> Option<(f64, f64)> {
    fn clip(pts: &[(f64, f64)], inside: impl Fn(f64) -> bool, at: f64) -> Vec<(f64, f64)> {
        let mut out = Vec::new();
        for i in 0..pts.len() {
            let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
            if inside(p.1) {
                out.push(p);
            }
            if inside(p.1) != inside(q.1) {
                let s = (at - p.1) / (q.1 - p.1);
                out.push((p.0 + (q.0 - p.0) * s, at));
            }
        }
        out
    }
    let pts = clip(poly, |n| n >= lo, lo);
    let pts = clip(&pts, |n| n <= hi, hi);
    if pts.is_empty() {
        return None;
    }
    let t0 = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let t1 = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    Some((t0, t1))
}

#[derive(Debug, Clone)]
pub struct Unfolded {
    pub block: String,
    pub faces: Vec<(String, f64)>,
    pub inner_area_mm2: f64,
    pub notes: Vec<String>,
}

fn facing(u: (f64, f64)) -> &'static str {
    let out = (-u.1, u.0);
    let deg = out.1.atan2(out.0).to_degrees();
    const NAMES: [&str; 8] = ["東", "北東", "北", "北西", "西", "南西", "南", "南東"];
    let k = (((deg + 22.5).rem_euclid(360.0)) / 45.0).floor() as usize % 8;
    NAMES[k]
}

fn off_north(u: (f64, f64)) -> f64 {
    let out = (-u.1, u.0);
    let deg = out.1.atan2(out.0).to_degrees();
    let d = (deg - 90.0).rem_euclid(360.0);
    d.min(360.0 - d)
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 {
        format!("{}", r.round() + 0.0)
    } else {
        format!("{r:.1}")
    }
}

fn door_kind(kind: Option<&str>) -> String {
    match kind.map(str::trim) {
        None | Some("") => "ドア".into(),
        Some(k) => match k.to_ascii_lowercase().as_str() {
            "sliding" => "引き戸".into(),
            "swing" | "hinged" => "開き戸".into(),
            "pocket" => "引込み戸".into(),
            "folding" => "折れ戸".into(),
            _ => k.into(),
        },
    }
}

fn window_kind(kind: Option<&str>) -> String {
    match kind.map(str::trim) {
        None | Some("") => "窓".into(),
        Some(k) => match k.to_ascii_lowercase().as_str() {
            "sliding" => "引違い窓".into(),
            "fixed" | "fix" => "FIX 窓".into(),
            "casement" => "縦すべり出し窓".into(),
            "awning" => "横すべり出し窓".into(),
            "hung" | "double-hung" => "上げ下げ窓".into(),
            _ => k.into(),
        },
    }
}

struct Placed {
    s0: f64,
    s1: f64,
    attrs: String,
    name: String,
}

pub fn unfold(
    plan: &Plan,
    floor_name: &str,
    room_name: &str,
    height: f64,
) -> Result<Unfolded, String> {
    let floors = &plan.building.floors;
    let floor = floors
        .iter()
        .find(|f| f.name == floor_name)
        .ok_or_else(|| {
            let names: Vec<&str> = floors.iter().map(|f| f.name.as_str()).collect();
            format!(
                "階 {floor_name:?} が文書に無い (ある階: {})",
                names.join(", ")
            )
        })?;
    let room = floor
        .rooms
        .iter()
        .find(|r| r.name == room_name)
        .ok_or_else(|| {
            let names: Vec<&str> = floor.rooms.iter().map(|r| r.name.as_str()).collect();
            format!(
                "階 {floor_name} に部屋 {room_name:?} が無い (ある部屋: {})",
                names.join(", ")
            )
        })?;
    if height.is_nan() || height <= 0.0 {
        return Err(format!(
            "天井高 (height) は 0 より大きい値 (今 {height})。平面に無いので、利用者に聞くか矩計図・仕上表から読む"
        ));
    }
    let ring = inner_ring(plan, floor, room)?;
    let n = ring.edges.len();
    let table = points(plan, floor);
    let prints = footprints(floor, &table);

    let start = (0..n)
        .min_by(|&i, &j| {
            off_north(ring.edges[i].u)
                .total_cmp(&off_north(ring.edges[j].u))
                .then(i.cmp(&j))
        })
        .unwrap_or(0);
    let order: Vec<usize> = (0..n).map(|k| (start + k) % n).collect();
    let mut names: Vec<String> = order
        .iter()
        .map(|&i| facing(ring.edges[i].u).to_string())
        .collect();
    let dup: Vec<String> = names
        .iter()
        .filter(|nm| names.iter().filter(|o| o == nm).count() > 1)
        .cloned()
        .collect();
    let mut count = std::collections::HashMap::<String, usize>::new();
    for nm in names.iter_mut() {
        if dup.contains(nm) {
            let c = count.entry(nm.clone()).or_insert(0);
            *c += 1;
            *nm = format!("{nm}{c}");
        }
    }

    let mut block = String::new();
    let _ = writeln!(
        block,
        "elevation {} height={} source={} room={} {{",
        q(room_name),
        num(height),
        q(&format!("平面 {floor_name}")),
        q(room_name)
    );
    let mut faces = Vec::new();
    let mut notes = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let fname = &names[k];
        let e = &ring.edges[i];
        let p0 = ring.pts[i];
        let width = ring.width(i).round();
        let shift = dot(sub(p0, e.a), e.u);
        for (at, note) in &ring.notes {
            if *at == i {
                notes.push(format!("{fname}: {note}"));
            }
        }

        let mut placed: Vec<Placed> = Vec::new();
        let mut place = |name: &str, center: Pt, w: f64, attrs: String, notes: &mut Vec<String>| {
            let s = dot(sub(center, p0), e.u);
            let (s0, s1) = (s - w / 2.0, s + w / 2.0);
            if s1 <= EPS || s0 >= width - EPS {
                return;
            }
            let (c0, c1) = (s0.round().max(0.0), s1.round().min(width));
            let cut = (c0 - s0) + (s1 - c1);
            if cut > EPS {
                notes.push(format!(
                    "{fname}: {name} が隅で {} mm 切れる (内法の面に収まる幅 {} で描いた)",
                    mm(cut.round()),
                    mm((c1 - c0).round())
                ));
            }
            placed.push(Placed {
                s0: c0,
                s1: c1,
                attrs,
                name: name.to_string(),
            });
        };
        for (w, _, _) in &e.walls {
            let (Some(wf), Some(wt)) = (table.resolve(&w.from), table.resolve(&w.to)) else {
                continue;
            };
            let wl = wf.dist(wt);
            let along = |at: f64| {
                Pt::new(
                    wf.x + (wt.x - wf.x) * at / wl,
                    wf.y + (wt.y - wf.y) * at / wl,
                )
            };
            for d in floor.doors.iter().filter(|d| d.wall == w.name) {
                let attrs = format!(
                    "height={} kind={}",
                    num(d.height.0),
                    q(&door_kind(d.kind.as_deref()))
                );
                place(&d.name, along(d.at.0), d.width.0, attrs, &mut notes);
            }
            for win in floor.windows.iter().filter(|x| x.wall == w.name) {
                let sill = win.sill.map(|s| s.0).unwrap_or(0.0);
                let mut attrs = format!("height={}", num(win.height.0));
                if sill > 0.0 {
                    let _ = write!(attrs, " sill={}", num(sill));
                }
                let _ = write!(attrs, " kind={}", q(&window_kind(win.kind.as_deref())));
                place(&win.name, along(win.at.0), win.width.0, attrs, &mut notes);
            }
        }

        let (t_lo, t_hi) = (shift, shift + width);
        let inward = (e.u.1, -e.u.0);
        let mut covered: Vec<(f64, f64)> = prints
            .iter()
            .filter_map(|fp| {
                let local: Vec<(f64, f64)> = fp
                    .iter()
                    .map(|p| {
                        let d = sub(*p, e.a);
                        (dot(d, e.u), dot(d, inward))
                    })
                    .collect();
                band_span(&local, -EPS, e.half + EPS)
            })
            .collect();
        covered.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut gaps = Vec::new();
        let mut cur = t_lo;
        for (t0, t1) in covered {
            if t0 > cur + EPS {
                gaps.push((cur, t0));
            }
            cur = f64::max(cur, t1);
        }
        if t_hi > cur + EPS {
            gaps.push((cur, t_hi));
        }
        let gap_spans: Vec<(f64, f64)> = gaps
            .into_iter()
            .map(|(t0, t1)| {
                (
                    (t0 - shift).round().max(0.0),
                    (t1 - shift).round().min(width),
                )
            })
            .filter(|(s0, s1)| s1 - s0 > EPS)
            .collect();
        let many = gap_spans.len() > 1;
        for (j, (s0, s1)) in gap_spans.into_iter().enumerate() {
            let name = if many {
                format!("壁なし{}", j + 1)
            } else {
                "壁なし".to_string()
            };
            placed.push(Placed {
                s0,
                s1,
                attrs: format!("height={} kind=\"壁なし\" keep=#true", num(height)),
                name,
            });
        }

        placed.sort_by(|x, y| x.s0.total_cmp(&y.s0));
        let mut segs: Vec<f64> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut last = 0.0;
        for p in &placed {
            if p.s0 < last - EPS {
                return Err(format!(
                    "{room_name} {fname}: {} が他の開口と重なる (平面の開口の位置を確かめる)",
                    p.name
                ));
            }
            let s0 = if p.s0 - last <= EPS { last } else { p.s0 };
            if s0 > last {
                segs.push(s0 - last);
            }
            let s1 = if width - p.s1 <= EPS { width } else { p.s1 };
            segs.push(s1 - s0);
            lines.push(format!(
                "opening {} span={} {}",
                q(&p.name),
                segs.len(),
                p.attrs
            ));
            last = s1;
        }
        if width - last > EPS {
            segs.push(width - last);
        }

        if lines.is_empty() {
            let _ = writeln!(block, "    face {} width={}", q(fname), num(width));
        } else {
            let chain: Vec<String> = segs.iter().map(|v| num(*v)).collect();
            let _ = writeln!(block, "    face {} width={} {{", q(fname), num(width));
            let _ = writeln!(block, "        chain {}", chain.join(" "));
            for l in &lines {
                let _ = writeln!(block, "        {l}");
            }
            let _ = writeln!(block, "    }}");
        }
        faces.push((fname.clone(), width));
    }
    block.push_str("}\n");

    Ok(Unfolded {
        block,
        faces,
        inner_area_mm2: ring.area(),
        notes,
    })
}

pub(crate) fn check_links(
    plan: &Plan,
    floor: &Floor,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    for elev in &floor.elevations {
        let Some(rn) = &elev.room else { continue };
        let en = &elev.name;
        let Some(room) = floor.rooms.iter().find(|r| &r.name == rn) else {
            errors.push(format!(
                "展開図 {en} の room {rn:?} が階 {} に無い (平面の部屋の名前を書く。実測だけなら room を外す)",
                floor.name
            ));
            continue;
        };
        let Ok(ring) = inner_ring(plan, floor, room) else {
            continue;
        };
        let mut plan_w: Vec<f64> = (0..ring.edges.len()).map(|i| ring.width(i)).collect();
        let a = crate::elev::analyze(floor, elev);
        let mut elev_w: Vec<f64> = a
            .faces
            .iter()
            .filter_map(|f| f.geom.as_ref().map(|g| g.width))
            .collect();
        plan_w.sort_by(f64::total_cmp);
        elev_w.sort_by(f64::total_cmp);
        let same = plan_w.len() == elev_w.len()
            && plan_w.iter().zip(&elev_w).all(|(p, e)| (p - e).abs() < EPS);
        if !same {
            let show = |ws: &[f64]| {
                ws.iter()
                    .map(|w| mm((w * 10.0).round() / 10.0))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            warnings.push(format!(
                "展開図 {en}: 面の幅 ({}) が平面の部屋 {rn} の内法 ({}) と違う — 平面を直したなら plan_unfold を replace=true でやり直す。現地で測って直したなら room を外す",
                show(&elev_w),
                show(&plan_w)
            ));
        }
    }
}
