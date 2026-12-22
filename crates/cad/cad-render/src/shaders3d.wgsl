// 建築 3D レンダラ用 WGSL シェーダ（Shadow Map + Cook-Torrance PBR + 建築エッジ + ガラス Fresnel）

struct Frame3dUniform {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    // xyz = camera world pos (mm), w = style (0.0 = WhiteModel, 1.0 = ArchitecturalPbr)
    camera_pos: vec4<f32>,
    // xyz = normalized direction toward sun, w = sun intensity
    sun_dir: vec4<f32>,
    // rgb = sun color (linear), w = dark_bg (0.0 or 1.0)
    sun_color: vec4<f32>,
    // rgb = sky hemisphere color (linear), w = 1.0 / shadow_map_size
    sky_color: vec4<f32>,
    // rgb = ground bounce color (linear), w = edge depth bias
    ground_color: vec4<f32>,
    // x = ambient_strength, y = shadow_strength, z = exposure, w = unused
    ambient_params: vec4<f32>,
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

@vertex
fn shadow_vs(in: MeshIn) -> @builtin(position) vec4<f32> {
    return u.light_view_proj * vec4<f32>(in.position, 1.0);
}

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

fn sample_shadow_pcf(world_pos: vec3<f32>, normal: vec3<f32>, ndotl: f32) -> f32 {
    // 法線方向オフセットで壁面・サッシのシャドウアクネを防止
    let normal_bias = mix(28.0, 10.0, ndotl);
    let biased_pos = world_pos + normal * normal_bias;
    let light_clip = u.light_view_proj * vec4<f32>(biased_pos, 1.0);
    let ndc = light_clip.xyz / max(light_clip.w, 1e-6);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let in_bounds = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    let clamped_uv = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let compare_depth = clamp(ndc.z - 0.0005, 0.0, 1.0);
    let texel = u.sky_color.w;

    // 3x3 PCF（uniform control flow を維持するため範囲外判定はサンプル後に適用）
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let off = vec2<f32>(f32(x), f32(y)) * texel;
            sum = sum + textureSampleCompare(
                shadow_map,
                shadow_sampler,
                clamp(clamped_uv + off, vec2<f32>(0.0), vec2<f32>(1.0)),
                compare_depth,
            );
        }
    }
    let pcf = sum / 9.0;
    return select(1.0, pcf, in_bounds);
}

@fragment
fn mesh_fs(in: MeshOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let l = normalize(u.sun_dir.xyz);
    let h = normalize(v + l);

    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.001);
    let ndoth = max(dot(n, h), 0.0);
    let hdotv = max(dot(h, v), 0.0);

    let albedo = srgb_to_linear(in.color.rgb);
    let roughness = clamp(in.material.x, 0.08, 0.98);
    let metallic = clamp(in.material.y, 0.0, 1.0);
    let ao_hint = clamp(in.material.z, 0.35, 1.0);

    // Cook-Torrance GGX
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let ndf = a2 / max(PI * denom * denom, 1e-5);

    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let g1v = ndotv / (ndotv * (1.0 - k) + k);
    let g1l = ndotl / (ndotl * (1.0 - k) + k);
    let geom = g1v * g1l;

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - hdotv, 5.0);

    let spec = (ndf * geom * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
    let kd = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);

    let raw_shadow = sample_shadow_pcf(in.world_pos, n, ndotl);
    let shadow_strength = u.ambient_params.y;
    let shadow = mix(1.0 - shadow_strength, 1.0, raw_shadow);

    let sun_radiance = u.sun_color.rgb * u.sun_dir.w;
    let direct = (kd * albedo / PI + spec) * sun_radiance * ndotl * shadow;

    // 空・地盤の半球アンビエント + 建築模型らしい接地接触 AO
    let hemi = clamp(n.z * 0.5 + 0.5, 0.0, 1.0);
    let contact_ao = mix(0.86, 1.0, clamp(in.world_pos.z / 320.0, 0.0, 1.0));
    let ao = ao_hint * contact_ao;
    let ambient_light = mix(u.ground_color.rgb, u.sky_color.rgb, hemi) * u.ambient_params.x;
    // 影側でも壁の面差が潰れないよう背面フィルを薄く入れる
    let fill_dir = normalize(vec3<f32>(-l.x, -l.y, 0.45));
    let fill_ndotl = max(dot(n, fill_dir), 0.0);
    let back_fill = u.sky_color.rgb * 0.14 * fill_ndotl * albedo;

    let ambient = ambient_light * albedo * ao + back_fill;
    let linear_rgb = (direct + ambient) * u.ambient_params.z;
    let mapped = aces_tonemap(linear_rgb);
    let srgb = linear_to_srgb(mapped);
    return vec4<f32>(srgb, 1.0);
}

@fragment
fn glass_fs(in: MeshOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let l = normalize(u.sun_dir.xyz);
    let h = normalize(v + l);

    // 両面ガラスなので視線側に法線を揃える
    let nf = select(-n, n, dot(n, v) >= 0.0);
    let ndotv = clamp(dot(nf, v), 0.0, 1.0);
    let fresnel = 0.08 + 0.92 * pow(1.0 - ndotv, 4.0);

    let r = reflect(-v, nf);
    let sky_t = clamp(r.z * 0.5 + 0.5, 0.0, 1.0);
    let env_color = mix(u.ground_color.rgb * 0.85, u.sky_color.rgb * 1.35, sky_t);

    let ndoth = max(dot(nf, h), 0.0);
    let glint = pow(ndoth, 96.0) * u.sun_color.rgb * u.sun_dir.w * 0.85;

    let tint = srgb_to_linear(in.color.rgb);
    let linear_rgb = mix(tint, env_color, fresnel * 0.72) + glint;
    let srgb = linear_to_srgb(aces_tonemap(linear_rgb));
    let alpha = clamp(in.color.a + fresnel * 0.42, 0.16, 0.88);
    // PREMULTIPLIED_ALPHA_BLENDING 用
    return vec4<f32>(srgb * alpha, alpha);
}

@vertex
fn edge_vs(in: EdgeIn) -> EdgeOut {
    var out: EdgeOut;
    var clip = u.view_proj * vec4<f32>(in.position, 1.0);
    // 面と完全に重なるエッジ線の Z-fighting を防ぐため手前へ微小バイアス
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
