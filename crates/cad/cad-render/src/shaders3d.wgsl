// 建築 3D レンダラ用 WGSL シェーダ
// - 3 モード: WhiteModel (0.0) / ArchitecturalPbr スタディ (1.0) / PhotorealPersp 写実パース (2.0)
// - Shadow Map (3x3 PCF / 16-tap Vogel Disk ソフトシャドウ)
// - 物理ベース空ドーム + 環境反射 IBL + プロシージャル建築マテリアル（mm ワールド座標基準）
// - 建築エッジ線 + Fresnel 透過反射ガラス

struct Frame3dUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    // xyz = camera world pos (mm), w = style (0.0 = WhiteModel, 1.0 = Study, 2.0 = PhotorealPersp)
    camera_pos: vec4<f32>,
    // xyz = normalized direction toward sun, w = sun intensity
    sun_dir: vec4<f32>,
    // rgb = sun color (linear), w = dark_bg (0.0 or 1.0)
    sun_color: vec4<f32>,
    // rgb = sky hemisphere color (linear), w = 1.0 / shadow_map_size
    sky_color: vec4<f32>,
    // rgb = ground bounce color (linear), w = edge depth bias
    ground_color: vec4<f32>,
    // x = ambient_strength, y = shadow_strength, z = exposure, w = evening_warmth (0..1)
    ambient_params: vec4<f32>,
    // xyz = building bounds center (mm), w = building radius (mm)
    scene_center: vec4<f32>,
    // x = night_factor (0..1), y = true_elevation_deg, z = interior_glow (0..1), w = sun_disk_vis (0..1)
    atmosphere: vec4<f32>,
    // ライブマテリアル（部位別: rgb = sRGB color, w = finish_id / x=rough, y=grain, z=scale, w=metallic）
    ext_color: vec4<f32>,
    ext_params: vec4<f32>,
    int_color: vec4<f32>,
    int_params: vec4<f32>,
    floor_color: vec4<f32>,
    floor_params: vec4<f32>,
    frame_color: vec4<f32>,
    frame_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Frame3dUniform;

@group(0) @binding(1)
var shadow_map: texture_depth_2d;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

struct MeshIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) material: vec4<f32>,
};

struct MeshOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) material: vec4<f32>,
};

struct EdgeIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct EdgeOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

const PI: f32 = 3.14159265359;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// --- 決定論プロシージャルノイズ ---

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn value_noise_2d(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u2 = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u2.x), mix(c, d, u2.x), u2.y);
}

fn fbm2(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 3; i = i + 1) {
        v = v + amp * value_noise_2d(q);
        q = q * 2.07 + vec2<f32>(17.3, 31.7);
        amp = amp * 0.5;
    }
    return v;
}

// --- 物理ベース空評価（空ドーム・IBL 反射・ガラス映り込みで共有） ---

fn eval_sky(dir: vec3<f32>, include_sun_disk: bool) -> vec3<f32> {
    let d = normalize(dir);
    let l = normalize(u.sun_dir.xyz);
    let sun_elev = clamp(l.z, 0.0, 1.0);
    let up = clamp(d.z, 0.0, 1.0);

    // 太陽高度に応じた天頂色と地平線色（昼 → 茜空/薄明 → 紺碧の夜空）
    let evening = u.ambient_params.w;
    let night = u.atmosphere.x;
    let disk_vis = u.atmosphere.w;

    let zenith_day = vec3<f32>(0.16, 0.36, 0.72);
    let horizon_day = vec3<f32>(0.76, 0.85, 0.94);
    let zenith_eve = vec3<f32>(0.10, 0.16, 0.38);
    let horizon_eve = vec3<f32>(0.96, 0.56, 0.34);
    let zenith_night = vec3<f32>(0.012, 0.022, 0.062);
    let horizon_night = vec3<f32>(0.048, 0.068, 0.132);

    let zenith = mix(mix(zenith_day, zenith_eve, evening), zenith_night, night);
    let horizon = mix(mix(horizon_day, horizon_eve, evening), horizon_night, night);

    // Rayleigh 高度グラデーション
    let t = pow(up, 0.48);
    var sky = mix(horizon, zenith, t);

    // 地平線付近の薄い大気ヘイズ（夜間は都市の淡いスカイグロー）
    let haze = exp(-abs(d.z) * 10.0);
    sky = mix(sky, horizon * 1.06, haze * mix(0.45, 0.25, night));

    // Mie 太陽散乱グロー（地平線下は残照のみ残し、完全な夜では消す）
    let cos_theta = max(dot(d, l), 0.0);
    let mie_strength = max(disk_vis, evening * 0.45) * (1.0 - night * 0.85);
    let mie_wide = pow(cos_theta, 6.0) * (0.28 + 0.35 * evening);
    let mie_tight = pow(cos_theta, 64.0) * 0.65 * disk_vis;
    sky = sky + u.sun_color.rgb * (mie_wide + mie_tight) * (0.6 + 0.4 * sun_elev) * mie_strength;

    if include_sun_disk && disk_vis > 0.001 {
        let disk = smoothstep(0.9992, 0.99985, cos_theta);
        sky = sky + u.sun_color.rgb * disk * 5.0 * disk_vis;
    }

    // 夜間の上空に控えめな星空（決定論的セルハッシュ）
    if include_sun_disk && night > 0.25 && d.z > 0.06 {
        let star_uv = d.xy / max(d.z + 0.35, 0.35) * 92.0;
        let cell = floor(star_uv);
        let local = fract(star_uv) - 0.5;
        let rnd = hash21(cell);
        if rnd > 0.986 {
            let dist = length(local);
            let sparkle = 1.0 - smoothstep(0.03, 0.22, dist);
            let fade = smoothstep(0.25, 0.85, night) * smoothstep(0.06, 0.32, d.z);
            let star_tint = mix(vec3<f32>(0.85, 0.90, 1.0), vec3<f32>(1.0, 0.92, 0.80), fract(rnd * 73.1));
            sky = sky + star_tint * sparkle * fade * 0.95;
        }
    }

    // 地平線下は落ち着いた外構グラウンド色へ自然フェード
    let below = 1.0 - smoothstep(-0.18, 0.02, d.z);
    let earth = mix(horizon * 0.55, u.ground_color.rgb * 0.75, clamp(-d.z * 3.0, 0.0, 1.0));
    return mix(sky, earth, below);
}

// --- 物理空ドームパス（フルスクリーントライアングル） ---

@vertex
fn sky_vs(@builtin(vertex_index) vid: u32) -> SkyOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = pos[vid];
    var out: SkyOut;
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.ndc = p;
    return out;
}

@fragment
fn sky_fs(in: SkyOut) -> @location(0) vec4<f32> {
    let far_clip = vec4<f32>(in.ndc.x, in.ndc.y, 1.0, 1.0);
    let near_clip = vec4<f32>(in.ndc.x, in.ndc.y, 0.0, 1.0);
    let far_w = u.inv_view_proj * far_clip;
    let near_w = u.inv_view_proj * near_clip;
    let far_sign = select(-1.0, 1.0, far_w.w >= 0.0);
    let near_sign = select(-1.0, 1.0, near_w.w >= 0.0);
    let p_far = far_w.xyz / max(abs(far_w.w), 1e-6) * far_sign;
    let p_near = near_w.xyz / max(abs(near_w.w), 1e-6) * near_sign;
    let ray_dir = normalize(p_far - p_near);
    let linear_sky = eval_sky(ray_dir, true) * u.ambient_params.z;
    let srgb = linear_to_srgb(aces_tonemap(linear_sky));
    return vec4<f32>(srgb, 1.0);
}

// --- Shadow Map パス ---

@vertex
fn shadow_vs(in: MeshIn) -> @builtin(position) vec4<f32> {
    return u.light_view_proj * vec4<f32>(in.position, 1.0);
}

// --- メインメッシュ頂点 ---

@vertex
fn mesh_vs(in: MeshIn) -> MeshOut {
    var out: MeshOut;
    out.clip_pos = u.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = in.normal;
    out.color = in.color;
    out.material = in.material;
    return out;
}

// 16-tap Vogel Disk ソフトシャドウ（PhotorealPersp 用・uniform control flow 維持）
fn sample_shadow(world_pos: vec3<f32>, normal: vec3<f32>, ndotl: f32, is_photoreal: bool) -> f32 {
    let normal_bias = mix(28.0, 10.0, ndotl);
    let biased_pos = world_pos + normal * normal_bias;
    let light_clip = u.light_view_proj * vec4<f32>(biased_pos, 1.0);
    let ndc = light_clip.xyz / max(light_clip.w, 1e-6);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let in_bounds = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    let clamped_uv = clamp(uv, vec2<f32>(0.002), vec2<f32>(0.998));
    let compare_depth = clamp(ndc.z - 0.0005, 0.0, 1.0);
    let texel = u.sky_color.w;

    // 16 サンプルを常に uniform に実行し、写実モードでは広め半径・模型モードでは締まった半径で PCF
    let radius = select(1.15, 2.6, is_photoreal) * texel;
    let golden_angle = 2.39996323;
    var sum = 0.0;
    for (var i = 0; i < 16; i = i + 1) {
        let fi = f32(i);
        let r = sqrt((fi + 0.5) / 16.0) * radius;
        let theta = fi * golden_angle;
        let off = vec2<f32>(cos(theta), sin(theta)) * r;
        sum = sum + textureSampleCompare(
            shadow_map,
            shadow_sampler,
            clamp(clamped_uv + off, vec2<f32>(0.0), vec2<f32>(1.0)),
            compare_depth,
        );
    }
    let pcf = sum / 16.0;
    return select(1.0, pcf, in_bounds);
}

// --- プロシージャル建築マテリアル（PhotorealPersp 用） ---

struct MatSample {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    metallic: f32,
    ao: f32,
    emissive: vec3<f32>,
};

fn triplanar_uv(p: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let an = abs(n);
    if an.z >= an.x && an.z >= an.y {
        return p.xy;
    } else if an.x >= an.y {
        return vec2<f32>(p.y, p.z);
    }
    return vec2<f32>(p.x, p.z);
}

fn eval_photoreal_material(
    world_pos: vec3<f32>,
    n_in: vec3<f32>,
    base_albedo: vec3<f32>,
    base_rough: f32,
    base_metal: f32,
    base_ao: f32,
    mat_id: i32,
) -> MatSample {
    var m: MatSample;
    m.albedo = base_albedo;
    m.normal = n_in;
    m.roughness = base_rough;
    m.metallic = base_metal;
    m.ao = base_ao;
    m.emissive = vec3<f32>(0.0);

    let uv_mm = triplanar_uv(world_pos, n_in);

    if mat_id == 1 {
        // 外壁（ライブ調整対応：左官スタッコ / RC打放し / 縦ガルバ / 横目地・タイル）
        let ext_base = srgb_to_linear(u.ext_color.rgb);
        let finish_id = i32(round(u.ext_color.w));
        let rough_in = clamp(u.ext_params.x, 0.10, 0.98);
        let grain_in = clamp(u.ext_params.y, 0.0, 1.0);
        let scale_in = clamp(u.ext_params.z, 0.25, 3.0);
        let metal_in = clamp(u.ext_params.w, 0.0, 0.95);

        let up_ref = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n_in.z) > 0.9);
        let tangent = normalize(cross(up_ref, n_in));
        let bitangent = normalize(cross(n_in, tangent));
        let suv = uv_mm * scale_in;

        if finish_id == 1 {
            // RC 打放しコンクリート（900×1800mm 型枠目地 + Pコン穴 + 骨材ムラ）
            let panel_x = fract(suv.x / 1800.0);
            let panel_y = fract(suv.y / 900.0);
            let seam_x = smoothstep(0.0, 0.008, panel_x) * smoothstep(0.0, 0.008, 1.0 - panel_x);
            let seam_y = smoothstep(0.0, 0.014, panel_y) * smoothstep(0.0, 0.014, 1.0 - panel_y);
            let seam = seam_x * seam_y;
            // パネル内 3×2 の Pコン穴
            let px = fract(panel_x * 3.0) - 0.5;
            let py = fract(panel_y * 2.0) - 0.5;
            let pcon_d = length(vec2<f32>(px * 600.0, py * 450.0));
            let pcon = smoothstep(18.0, 28.0, pcon_d);
            let blotch = fbm2(suv * 0.0018);
            let micro = value_noise_2d(suv * 0.045);
            let tone = mix(1.0 - 0.14 * grain_in, 1.0 + 0.10 * grain_in, blotch)
                * mix(1.0 - 0.05 * grain_in, 1.0 + 0.05 * grain_in, micro);
            let joint_dark = mix(1.0 - 0.36 * grain_in, 1.0, seam * mix(0.62, 1.0, pcon));
            m.albedo = ext_base * tone * joint_dark;
            m.roughness = clamp(rough_in + (1.0 - seam) * 0.12 + (micro - 0.5) * 0.10, 0.12, 0.98);
            m.metallic = metal_in;
            m.ao = base_ao * mix(0.74, 1.0, seam * mix(0.75, 1.0, pcon));
            let fine2 = value_noise_2d(suv * 0.045 + vec2<f32>(1.7, 0.0));
            let fine3 = value_noise_2d(suv * 0.045 + vec2<f32>(0.0, 1.7));
            let bump = tangent * ((micro - fine2) * 0.22 * grain_in)
                + bitangent * ((micro - fine3) * 0.22 * grain_in);
            m.normal = normalize(n_in + bump);
        } else if finish_id == 2 {
            // 縦ガルバリウム鋼板（120mm 縦リブ＋金属光沢）
            let rib_phase = fract(suv.x / 120.0);
            let rib = smoothstep(0.0, 0.12, rib_phase) * smoothstep(0.0, 0.12, 1.0 - rib_phase);
            let slope = sin(rib_phase * 2.0 * PI) * 0.32 * grain_in;
            let micro = value_noise_2d(vec2<f32>(suv.x * 0.04, suv.y * 0.005));
            m.albedo = ext_base * mix(1.0 - 0.24 * grain_in, 1.0 + 0.06 * grain_in, rib) * mix(0.96, 1.04, micro);
            m.roughness = clamp(rough_in + (1.0 - rib) * 0.15, 0.10, 0.96);
            m.metallic = metal_in;
            m.ao = base_ao * mix(1.0 - 0.28 * grain_in, 1.0, rib);
            m.normal = normalize(n_in + tangent * slope);
        } else if finish_id == 3 {
            // 横サイディング / レンガ・タイル目地（220mm 段＋千鳥目地）
            let row = floor(suv.y / 220.0);
            let stagger = (row - floor(row * 0.5) * 2.0) * 0.5;
            let lx = fract(suv.x / 660.0 + stagger);
            let ly = fract(suv.y / 220.0);
            let seam_y = smoothstep(0.0, 0.045, ly) * smoothstep(0.0, 0.045, 1.0 - ly);
            let seam_x = smoothstep(0.0, 0.018, lx) * smoothstep(0.0, 0.018, 1.0 - lx);
            let seam = seam_x * seam_y;
            let tile_id = hash21(vec2<f32>(floor(suv.x / 660.0 + stagger), row));
            let tone = mix(1.0 - 0.10 * grain_in, 1.0 + 0.10 * grain_in, tile_id);
            let groove = mix(1.0 - 0.42 * grain_in, 1.0, seam);
            m.albedo = ext_base * tone * groove;
            m.roughness = clamp(rough_in + (1.0 - seam) * 0.22, 0.12, 0.98);
            m.metallic = metal_in;
            m.ao = base_ao * mix(1.0 - 0.30 * grain_in, 1.0, seam);
            let step_n = (smoothstep(0.0, 0.08, ly) - smoothstep(0.92, 1.0, ly)) * 0.26 * grain_in;
            m.normal = normalize(n_in + bitangent * step_n);
        } else {
            // 左官スタッコ / ジョリパット仕上げ
            let coarse = fbm2(suv * 0.0014);
            let fine = value_noise_2d(suv * 0.055);
            let fine2 = value_noise_2d(suv * 0.055 + vec2<f32>(1.7, 0.0));
            let fine3 = value_noise_2d(suv * 0.055 + vec2<f32>(0.0, 1.7));
            let tint = mix(1.0 - 0.14 * grain_in, 1.0 + 0.10 * grain_in, coarse)
                * mix(1.0 - 0.07 * grain_in, 1.0 + 0.07 * grain_in, fine);
            m.albedo = ext_base * tint;
            m.roughness = clamp(rough_in + (fine - 0.5) * 0.20 * grain_in, 0.12, 0.98);
            m.metallic = metal_in;
            let bump_amp = 0.36 * grain_in;
            let bump = tangent * ((fine - fine2) * bump_amp) + bitangent * ((fine - fine3) * bump_amp);
            m.normal = normalize(n_in + bump);
        }
    } else if mat_id == 2 {
        // 内壁（ライブ調整対応）
        let int_base = srgb_to_linear(u.int_color.rgb);
        let grain_in = clamp(u.int_params.y, 0.0, 1.0);
        let scale_in = clamp(u.int_params.z, 0.25, 3.0);
        let weave = value_noise_2d(uv_mm * 0.08 * scale_in) * 0.08 * grain_in;
        m.albedo = int_base * (1.0 - 0.04 * grain_in + weave);
        m.roughness = clamp(u.int_params.x, 0.12, 0.98);
        m.metallic = clamp(u.int_params.w, 0.0, 0.95);
        let glow = u.atmosphere.z;
        m.emissive = vec3<f32>(1.0, 0.73, 0.40) * glow * 0.48;
    } else if mat_id == 3 {
        // フローリング（ライブ調整対応：150mm × 900mm プランク）
        let fl_base = srgb_to_linear(u.floor_color.rgb);
        let rough_in = clamp(u.floor_params.x, 0.12, 0.98);
        let grain_in = clamp(u.floor_params.y, 0.0, 1.0);
        let scale_in = clamp(u.floor_params.z, 0.25, 3.0);
        let plank_w = 150.0 / scale_in;
        let plank_l = 900.0 / scale_in;
        let row_idx = floor(world_pos.y / plank_w);
        let stagger = hash21(vec2<f32>(row_idx, 13.7)) * plank_l;
        let px = world_pos.x + stagger;
        let col_idx = floor(px / plank_l);
        let local_x = fract(px / plank_l);
        let local_y = fract(world_pos.y / plank_w);

        let seam_y = smoothstep(0.0, 0.032, local_y) * smoothstep(0.0, 0.032, 1.0 - local_y);
        let seam_x = smoothstep(0.0, 0.008, local_x) * smoothstep(0.0, 0.008, 1.0 - local_x);
        let seam = seam_x * seam_y;

        let plank_seed = hash21(vec2<f32>(col_idx * 7.1, row_idx * 19.3));
        let grain_coord = vec2<f32>(px * 0.0045 * scale_in, world_pos.y * 0.055 * scale_in + plank_seed * 11.0);
        let grain = sin(grain_coord.y * 6.0 + fbm2(grain_coord) * 5.0) * 0.5 + 0.5;
        let tone = mix(1.0 - 0.26 * grain_in, 1.0 + 0.22 * grain_in, plank_seed)
            * mix(1.0 - 0.16 * grain_in, 1.0 + 0.14 * grain_in, grain);
        m.albedo = fl_base * tone * mix(1.0 - 0.52 * grain_in, 1.0, seam);
        m.roughness = clamp(rough_in + (plank_seed - 0.5) * 0.16 + (1.0 - seam) * 0.35, 0.12, 0.96);
        m.metallic = clamp(u.floor_params.w, 0.0, 0.95);
        m.ao = base_ao * mix(0.65, 1.0, seam);
        let glow = u.atmosphere.z;
        m.emissive = vec3<f32>(1.0, 0.70, 0.36) * glow * 0.28;
    } else if mat_id == 4 {
        // 水回り 300mm セラミックタイル
        let tile = 300.0;
        let lx = fract(world_pos.x / tile);
        let ly = fract(world_pos.y / tile);
        let grout = smoothstep(0.0, 0.025, lx)
            * smoothstep(0.0, 0.025, 1.0 - lx)
            * smoothstep(0.0, 0.025, ly)
            * smoothstep(0.0, 0.025, 1.0 - ly);
        let id = floor(world_pos.xy / tile);
        let var_c = mix(0.95, 1.04, hash21(id));
        m.albedo = mix(base_albedo * 0.55, base_albedo * var_c, grout);
        m.roughness = mix(0.88, 0.20, grout);
        m.emissive = vec3<f32>(1.0, 0.80, 0.56) * u.atmosphere.z * 0.22;
    } else if mat_id == 5 {
        // 畳（900mm × 1800mm + イグサ織目）
        let lx = fract(world_pos.x / 900.0);
        let ly = fract(world_pos.y / 1800.0);
        let heri = smoothstep(0.0, 0.025, lx) * smoothstep(0.0, 0.025, 1.0 - lx);
        let weave = sin(world_pos.x * 0.9) * 0.04 + (fbm2(world_pos.xy * 0.02) - 0.5) * 0.06;
        let rush = base_albedo * (1.0 + weave);
        m.albedo = mix(vec3<f32>(0.08, 0.12, 0.09), rush, heri);
        m.roughness = 0.82;
        m.emissive = vec3<f32>(1.0, 0.74, 0.42) * u.atmosphere.z * 0.26;
    } else if mat_id == 6 {
        // バルコニー・ポーチ大判石タイル（600mm）
        let stone = 600.0;
        let lx = fract(world_pos.x / stone);
        let ly = fract(world_pos.y / stone);
        let seam = smoothstep(0.0, 0.016, lx)
            * smoothstep(0.0, 0.016, 1.0 - lx)
            * smoothstep(0.0, 0.016, ly)
            * smoothstep(0.0, 0.016, 1.0 - ly);
        let speckle = fbm2(world_pos.xy * 0.008);
        m.albedo = base_albedo * mix(0.88, 1.08, speckle) * mix(0.55, 1.0, seam);
        m.roughness = clamp(0.62 + (speckle - 0.5) * 0.22, 0.42, 0.88);
    } else if mat_id == 7 {
        // 木製ドア（縦木目サテン仕上げ）
        let g = sin(uv_mm.x * 0.14 + fbm2(vec2<f32>(uv_mm.x * 0.03, uv_mm.y * 0.004)) * 4.5) * 0.5 + 0.5;
        m.albedo = base_albedo * mix(0.84, 1.12, g);
        m.roughness = mix(0.36, 0.48, g);
    } else if mat_id == 8 {
        // ブラッシュド・アルマイトサッシ（ライブ調整対応）
        let fr_base = srgb_to_linear(u.frame_color.rgb);
        let grain_in = clamp(u.frame_params.y, 0.0, 1.0);
        let brush = value_noise_2d(vec2<f32>(uv_mm.x * 0.02, uv_mm.y * 0.25));
        m.albedo = fr_base * mix(1.0 - 0.12 * grain_in, 1.0 + 0.12 * grain_in, brush);
        m.roughness = clamp(u.frame_params.x, 0.10, 0.96);
        m.metallic = clamp(u.frame_params.w, 0.0, 0.95);
    } else if mat_id == 9 {
        // 外構敷地地盤（コンクリート / 砕石粒状＋遠景フェード）
        let macro_n = fbm2(world_pos.xy * 0.0005);
        let micro_n = value_noise_2d(world_pos.xy * 0.012);
        let paving = base_albedo * mix(0.88, 1.08, macro_n) * mix(0.95, 1.05, micro_n);
        m.albedo = paving;
        m.roughness = clamp(0.84 + (micro_n - 0.5) * 0.12, 0.72, 0.96);
    }

    return m;
}

@fragment
fn mesh_fs(in: MeshOut) -> @location(0) vec4<f32> {
    let is_photoreal = u.camera_pos.w >= 1.5;
    let n_raw = normalize(in.normal);
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let l = normalize(u.sun_dir.xyz);

    let base_albedo = srgb_to_linear(in.color.rgb);
    let base_rough = clamp(in.material.x, 0.08, 0.98);
    let base_metal = clamp(in.material.y, 0.0, 1.0);
    let base_ao = clamp(in.material.z, 0.35, 1.0);
    let mat_id = i32(round(in.material.w));

    var mat: MatSample;
    if is_photoreal {
        mat = eval_photoreal_material(
            in.world_pos,
            n_raw,
            base_albedo,
            base_rough,
            base_metal,
            base_ao,
            mat_id,
        );
    } else {
        mat.albedo = base_albedo;
        mat.normal = n_raw;
        mat.roughness = base_rough;
        mat.metallic = base_metal;
        mat.ao = base_ao;
        mat.emissive = vec3<f32>(0.0);
        // スタディモード（1.0）でもライブ調整した部位カラー・粗さ・メタリックを即反映
        if u.camera_pos.w >= 0.5 {
            if mat_id == 1 {
                mat.albedo = srgb_to_linear(u.ext_color.rgb);
                mat.roughness = clamp(u.ext_params.x, 0.10, 0.98);
                mat.metallic = clamp(u.ext_params.w, 0.0, 0.95);
            } else if mat_id == 2 {
                mat.albedo = srgb_to_linear(u.int_color.rgb);
                mat.roughness = clamp(u.int_params.x, 0.10, 0.98);
                mat.metallic = clamp(u.int_params.w, 0.0, 0.95);
            } else if mat_id == 3 {
                mat.albedo = srgb_to_linear(u.floor_color.rgb);
                mat.roughness = clamp(u.floor_params.x, 0.10, 0.98);
                mat.metallic = clamp(u.floor_params.w, 0.0, 0.95);
            } else if mat_id == 8 {
                mat.albedo = srgb_to_linear(u.frame_color.rgb);
                mat.roughness = clamp(u.frame_params.x, 0.10, 0.98);
                mat.metallic = clamp(u.frame_params.w, 0.0, 0.95);
            }
        }
    }

    let n = mat.normal;
    let h_raw = v + l;
    let h = select(n, normalize(h_raw), dot(h_raw, h_raw) > 1e-8);
    let ndotl = max(dot(n, l), 0.0);
    let ndotv = clamp(dot(n, v), 0.001, 1.0);
    let ndoth = max(dot(n, h), 0.0);
    let hdotv = clamp(dot(h, v), 0.0, 1.0);

    // Cook-Torrance GGX
    let a = mat.roughness * mat.roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let ndf = a2 / max(PI * denom * denom, 1e-5);

    let k = (mat.roughness + 1.0) * (mat.roughness + 1.0) / 8.0;
    let g1v = ndotv / (ndotv * (1.0 - k) + k);
    let g1l = ndotl / (ndotl * (1.0 - k) + k);
    let geom = g1v * g1l;

    let f0 = mix(vec3<f32>(0.04), mat.albedo, mat.metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - hdotv, 0.0, 1.0), 5.0);

    let spec = (ndf * geom * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - mat.metallic);

    let raw_shadow = sample_shadow(in.world_pos, n_raw, ndotl, is_photoreal);
    let shadow_strength = u.ambient_params.y;
    let shadow = mix(1.0 - shadow_strength, 1.0, raw_shadow);

    let sun_radiance = u.sun_color.rgb * u.sun_dir.w;
    let direct = (kd * mat.albedo / PI + spec) * sun_radiance * ndotl * shadow;

    // 空・地盤の半球アンビエント + 建築模型らしい接地接触 AO
    let hemi = clamp(n.z * 0.5 + 0.5, 0.0, 1.0);
    let contact_ao = mix(0.84, 1.0, clamp(in.world_pos.z / 360.0, 0.0, 1.0));
    let ao = mat.ao * contact_ao;
    let ambient_light = mix(u.ground_color.rgb, u.sky_color.rgb, hemi) * u.ambient_params.x;

    let fill_dir = normalize(vec3<f32>(-l.x, -l.y, 0.45));
    let fill_ndotl = max(dot(n, fill_dir), 0.0);
    let back_fill = u.sky_color.rgb * 0.14 * fill_ndotl * mat.albedo;

    // 写実パース時は環境空 IBL 鏡面反射をラフネスに応じてブレンド
    var ibl_spec = vec3<f32>(0.0);
    if is_photoreal {
        let refl_dir = reflect(-v, n);
        let env_sky = eval_sky(refl_dir, false);
        let f_env = f0 + (max(vec3<f32>(1.0 - mat.roughness), f0) - f0) * pow(clamp(1.0 - ndotv, 0.0, 1.0), 4.0);
        ibl_spec = env_sky * f_env * (1.0 - mat.roughness * 0.72) * 0.55;
    }

    var linear_rgb = (direct + ambient_light * mat.albedo * ao + back_fill + ibl_spec + mat.emissive)
        * u.ambient_params.z;

    // 写実パース時は遠方の地盤を大気ヘイズに自然に溶け込ませる
    if is_photoreal && mat_id == 9 {
        let dist_from_bldg = length(in.world_pos.xy - u.scene_center.xy);
        let fog_start = max(u.scene_center.w * 2.2, 12000.0);
        let fog_end = max(u.scene_center.w * 7.5, 42000.0);
        let fog_t = smoothstep(fog_start, fog_end, dist_from_bldg);
        let horiz_sky = eval_sky(normalize(vec3<f32>(-v.x, -v.y, 0.01)), false) * u.ambient_params.z;
        linear_rgb = mix(linear_rgb, horiz_sky, fog_t);
    }

    let mapped = aces_tonemap(linear_rgb);
    let srgb = linear_to_srgb(mapped);
    return vec4<f32>(srgb, 1.0);
}

@fragment
fn glass_fs(in: MeshOut) -> @location(0) vec4<f32> {
    let is_photoreal = u.camera_pos.w >= 1.5;
    let n = normalize(in.normal);
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let l = normalize(u.sun_dir.xyz);
    let h_raw = v + l;
    let h = select(n, normalize(h_raw), dot(h_raw, h_raw) > 1e-8);

    // 両面ガラスなので視線側に法線を揃える
    let nf = select(-n, n, dot(n, v) >= 0.0);
    let ndotv = clamp(dot(nf, v), 0.0, 1.0);
    let fresnel = 0.08 + 0.92 * pow(1.0 - ndotv, 4.0);

    let r = reflect(-v, nf);
    var env_color: vec3<f32>;
    if is_photoreal {
        env_color = eval_sky(r, true) * 1.15;
    } else {
        let sky_t = clamp(r.z * 0.5 + 0.5, 0.0, 1.0);
        env_color = mix(u.ground_color.rgb * 0.85, u.sky_color.rgb * 1.35, sky_t);
    }

    let ndoth = max(dot(nf, h), 0.0);
    let glint = pow(ndoth, 110.0) * u.sun_color.rgb * u.sun_dir.w * 1.05;

    let tint = srgb_to_linear(in.color.rgb);
    // 夕景〜夜間の写実パースでは窓の奥から暖かい室内照明が溢れ、夜間はガラスの環境反射を抑えて室内を見せる
    let glow = u.atmosphere.z;
    let night = u.atmosphere.x;
    let interior_light = vec3<f32>(1.0, 0.72, 0.36) * glow * select(0.12, 0.62, is_photoreal);
    let refl_weight = fresnel * mix(0.78, 0.34, night);
    let linear_rgb = (mix(tint + interior_light, env_color, refl_weight) + glint * u.atmosphere.w) * u.ambient_params.z;
    let srgb = linear_to_srgb(aces_tonemap(linear_rgb));
    let alpha = clamp(in.color.a + fresnel * mix(0.46, 0.22, night) + glow * 0.14, 0.18, 0.90);
    return vec4<f32>(srgb * alpha, alpha);
}

@vertex
fn edge_vs(in: EdgeIn) -> EdgeOut {
    var out: EdgeOut;
    var clip = u.view_proj * vec4<f32>(in.position, 1.0);
    clip.z = clip.z - u.ground_color.w * clip.w;
    out.clip_pos = clip;
    out.color = in.color;
    return out;
}

@fragment
fn edge_fs(in: EdgeOut) -> @location(0) vec4<f32> {
    let a = clamp(in.color.a, 0.0, 1.0);
    return vec4<f32>(in.color.rgb * a, a);
}
