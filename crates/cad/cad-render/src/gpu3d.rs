//! 緻密な建築 3D `wgpu` レンダラ（Shadow Map + 4x MSAA PBR + 建築エッジ + 透過ガラス）。

use std::cell::RefCell;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::gpu::SAMPLE_COUNT;
use crate::scene3d::{
    Camera3d, EdgeVertex, Materials3dUniform, MeshVertex, Render3dStyle, Scene3d, SunLight,
};

pub const SHADOW_MAP_SIZE: u32 = 2048;

#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Frame3dUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_color: [f32; 4],
    ground_color: [f32; 4],
    ambient_params: [f32; 4],
    scene_center: [f32; 4],
    // 大気・夜景制御: [night_factor, true_elevation_deg, interior_glow, sun_disk_vis]
    atmosphere: [f32; 4],
    // ライブマテリアル（部位別: [srgb.r, srgb.g, srgb.b, finish_id] / [roughness, grain, scale, metallic]）
    ext_color: [f32; 4],
    ext_params: [f32; 4],
    int_color: [f32; 4],
    int_params: [f32; 4],
    floor_color: [f32; 4],
    floor_params: [f32; 4],
    frame_color: [f32; 4],
    frame_params: [f32; 4],
}

pub struct Uploaded3d {
    opaque_vertices: wgpu::Buffer,
    opaque_indices: wgpu::Buffer,
    opaque_index_count: u32,
    glass_vertices: wgpu::Buffer,
    glass_indices: wgpu::Buffer,
    glass_index_count: u32,
    edge_vertices: wgpu::Buffer,
    edge_vertex_count: u32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

pub struct Render3dParams {
    pub camera: Camera3d,
    pub sun: SunLight,
    pub style: Render3dStyle,
    pub materials: Materials3dUniform,
    pub dark_bg: bool,
    pub clear: [f64; 4],
    pub width: u32,
    pub height: u32,
}

struct OffscreenTargets {
    width: u32,
    height: u32,
    padded_row: u32,
    _msaa_color: wgpu::Texture,
    msaa_color_view: wgpu::TextureView,
    resolved_color: wgpu::Texture,
    resolved_color_view: wgpu::TextureView,
    _msaa_depth: wgpu::Texture,
    msaa_depth_view: wgpu::TextureView,
    readback: wgpu::Buffer,
}

pub struct Renderer3d {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    uniform: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    shadow_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    opaque_pipeline: wgpu::RenderPipeline,
    glass_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    targets: RefCell<Option<OffscreenTargets>>,
}

fn buffer<T: bytemuck::NoUninit>(
    device: &wgpu::Device,
    label: &str,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    if data.is_empty() {
        return device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: std::mem::size_of::<T>().max(4) as u64,
            usage,
            mapped_at_creation: false,
        });
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage,
    })
}

const MESH_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x3,
    2 => Float32x4,
    3 => Float32x4
];

const EDGE_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x4
];

fn mesh_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<MeshVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &MESH_ATTRS,
    }
}

fn edge_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<EdgeVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &EDGE_ATTRS,
    }
}

impl Renderer3d {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cad-render-3d uniform"),
            size: std::mem::size_of::<Frame3dUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cad-render-3d shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cad-render-3d shadow sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cad-render-3d bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cad-render-3d bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cad-render-3d shadow bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cad-render-3d shadow bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cad-render-3d"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders3d.wgsl").into()),
        });

        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cad-render-3d main layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cad-render-3d shadow layout"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad-render-3d shadow"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("shadow_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout())],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad-render-3d sky"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("sky_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("sky_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let opaque_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad-render-3d opaque"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("mesh_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("mesh_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let glass_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad-render-3d glass"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("mesh_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(mesh_vertex_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("glass_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let edge_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad-render-3d edge"),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("edge_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(edge_vertex_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("edge_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        Self {
            device,
            queue,
            format,
            uniform,
            shadow_view,
            bind_group,
            shadow_bind_group,
            shadow_pipeline,
            sky_pipeline,
            opaque_pipeline,
            glass_pipeline,
            edge_pipeline,
            targets: RefCell::new(None),
        }
    }

    fn create_targets(&self, width: u32, height: u32) -> OffscreenTargets {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let make_color = |label: &str, sample_count: u32, usage: wgpu::TextureUsages| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage,
                view_formats: &[],
            })
        };
        let msaa_color = make_color(
            "3d msaa color",
            SAMPLE_COUNT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let resolved_color = make_color(
            "3d resolved color",
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let msaa_depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d msaa depth"),
            size,
            mip_level_count: 1,
            sample_count: SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let msaa_color_view = msaa_color.create_view(&wgpu::TextureViewDescriptor::default());
        let resolved_color_view =
            resolved_color.create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_depth_view = msaa_depth.create_view(&wgpu::TextureViewDescriptor::default());
        let row = width * 4;
        let padded_row =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3d readback"),
            size: (padded_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        OffscreenTargets {
            width,
            height,
            padded_row,
            _msaa_color: msaa_color,
            msaa_color_view,
            resolved_color,
            resolved_color_view,
            _msaa_depth: msaa_depth,
            msaa_depth_view,
            readback,
        }
    }

    pub fn upload(&self, scene: &Scene3d) -> Uploaded3d {
        let (bounds_min, bounds_max) = scene.safe_bounds();
        Uploaded3d {
            opaque_vertices: buffer(
                &self.device,
                "3d opaque vertices",
                &scene.opaque_vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            opaque_indices: buffer(
                &self.device,
                "3d opaque indices",
                &scene.opaque_indices,
                wgpu::BufferUsages::INDEX,
            ),
            opaque_index_count: scene.opaque_indices.len() as u32,
            glass_vertices: buffer(
                &self.device,
                "3d glass vertices",
                &scene.glass_vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            glass_indices: buffer(
                &self.device,
                "3d glass indices",
                &scene.glass_indices,
                wgpu::BufferUsages::INDEX,
            ),
            glass_index_count: scene.glass_indices.len() as u32,
            edge_vertices: buffer(
                &self.device,
                "3d edge vertices",
                &scene.edge_vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            edge_vertex_count: scene.edge_vertices.len() as u32,
            bounds_min,
            bounds_max,
        }
    }

    pub fn render_to_rgba(&self, uploaded: &Uploaded3d, params: &Render3dParams) -> Vec<u8> {
        let width = params.width.clamp(1, 4096);
        let height = params.height.clamp(1, 4096);
        let aspect = width as f32 / height as f32;
        let view_proj = params.camera.view_proj(aspect);
        let inv_view_proj = params.camera.sky_inv_view_proj(aspect);
        let light_view_proj = params
            .sun
            .light_view_proj(uploaded.bounds_min, uploaded.bounds_max);
        let eye = params.camera.eye();
        let sun_dir = params.sun.direction_to_sun();

        let (sky_rgb, ground_rgb, ambient_strength, shadow_strength, exposure) =
            match (params.style, params.dark_bg) {
                (Render3dStyle::WhiteModel, false) => {
                    ([0.72, 0.80, 0.92], [0.42, 0.40, 0.37], 0.78, 0.52, 1.08)
                }
                (Render3dStyle::WhiteModel, true) => {
                    ([0.56, 0.66, 0.82], [0.24, 0.24, 0.26], 0.66, 0.58, 1.02)
                }
                (Render3dStyle::ArchitecturalPbr, false) => {
                    ([0.62, 0.78, 0.98], [0.34, 0.31, 0.26], 0.72, 0.62, 1.10)
                }
                (Render3dStyle::ArchitecturalPbr, true) => {
                    ([0.50, 0.64, 0.84], [0.22, 0.21, 0.20], 0.62, 0.66, 1.06)
                }
                (Render3dStyle::PhotorealPersp, _) => {
                    ([0.58, 0.76, 0.98], [0.32, 0.29, 0.24], 0.76, 0.70, 1.14)
                }
            };

        let [evening_warmth, night_factor, interior_glow, sun_disk_vis] =
            params.sun.atmosphere_factors();
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t.clamp(0.0, 1.0);
        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                lerp(a[0], b[0], t),
                lerp(a[1], b[1], t),
                lerp(a[2], b[2], t),
            ]
        };
        // 夜間は月明かりブルーのアンビエントへ落とし、室内灯のコントラストを際立たせる
        let (sky_rgb, ground_rgb, ambient_strength, sun_intensity) =
            if params.style == Render3dStyle::PhotorealPersp {
                (
                    lerp3(sky_rgb, [0.10, 0.16, 0.30], night_factor),
                    lerp3(ground_rgb, [0.05, 0.07, 0.12], night_factor),
                    lerp(ambient_strength, 0.34, night_factor),
                    params.sun.intensity * lerp(1.0, 0.28, night_factor),
                )
            } else {
                (
                    lerp3(sky_rgb, [0.24, 0.32, 0.48], night_factor * 0.65),
                    lerp3(ground_rgb, [0.12, 0.14, 0.18], night_factor * 0.65),
                    lerp(ambient_strength, 0.50, night_factor * 0.65),
                    params.sun.intensity * lerp(1.0, 0.45, night_factor),
                )
            };
        let cx = (uploaded.bounds_min[0] + uploaded.bounds_max[0]) * 0.5;
        let cy = (uploaded.bounds_min[1] + uploaded.bounds_max[1]) * 0.5;
        let cz = (uploaded.bounds_min[2] + uploaded.bounds_max[2]) * 0.5;
        let ex = (uploaded.bounds_max[0] - uploaded.bounds_min[0]) * 0.5;
        let ey = (uploaded.bounds_max[1] - uploaded.bounds_min[1]) * 0.5;
        let ez = (uploaded.bounds_max[2] - uploaded.bounds_min[2]) * 0.5;
        let radius = (ex * ex + ey * ey + ez * ez).sqrt().max(2000.0);

        let frame_uniform = Frame3dUniform {
            view_proj,
            inv_view_proj,
            light_view_proj,
            camera_pos: [eye[0], eye[1], eye[2], params.style.shader_mode()],
            sun_dir: [sun_dir[0], sun_dir[1], sun_dir[2], sun_intensity],
            sun_color: [
                params.sun.color[0],
                params.sun.color[1],
                params.sun.color[2],
                if params.dark_bg { 1.0 } else { 0.0 },
            ],
            sky_color: [
                sky_rgb[0],
                sky_rgb[1],
                sky_rgb[2],
                1.0 / SHADOW_MAP_SIZE as f32,
            ],
            ground_color: [
                ground_rgb[0],
                ground_rgb[1],
                ground_rgb[2],
                if params.camera.perspective {
                    0.00025
                } else {
                    0.00004
                },
            ],
            ambient_params: [ambient_strength, shadow_strength, exposure, evening_warmth],
            scene_center: [cx, cy, cz, radius],
            atmosphere: [
                night_factor,
                params.sun.true_elevation_deg,
                interior_glow,
                sun_disk_vis,
            ],
            ext_color: params.materials.exterior.color_finish,
            ext_params: params.materials.exterior.params,
            int_color: params.materials.interior.color_finish,
            int_params: params.materials.interior.params,
            floor_color: params.materials.floor.color_finish,
            floor_params: params.materials.floor.params,
            frame_color: params.materials.frame.color_finish,
            frame_params: params.materials.frame.params,
        };
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame_uniform));

        let mut targets_guard = self.targets.borrow_mut();
        let needs_realloc = targets_guard
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if needs_realloc {
            *targets_guard = Some(self.create_targets(width, height));
        }
        let targets = targets_guard
            .as_ref()
            .expect("offscreen targets just populated");

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let row = width * 4;
        let padded = targets.padded_row;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cad-render-3d encoder"),
            });

        // 1) Shadow Map パス（不透明建築ジオメトリのみ）
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if uploaded.opaque_index_count > 0 {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &self.shadow_bind_group, &[]);
                pass.set_vertex_buffer(0, uploaded.opaque_vertices.slice(..));
                pass.set_index_buffer(uploaded.opaque_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..uploaded.opaque_index_count, 0, 0..1);
            }
        }

        // 2) メイン 4x MSAA パス（不透明 PBR → 建築エッジ線 → 半透明ガラス）
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa_color_view,
                    resolve_target: Some(&targets.resolved_color_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: params.clear[0],
                            g: params.clear[1],
                            b: params.clear[2],
                            a: params.clear[3],
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.msaa_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_bind_group(0, &self.bind_group, &[]);
            if params.style == Render3dStyle::PhotorealPersp {
                pass.set_pipeline(&self.sky_pipeline);
                pass.draw(0..3, 0..1);
            }
            if uploaded.opaque_index_count > 0 {
                pass.set_pipeline(&self.opaque_pipeline);
                pass.set_vertex_buffer(0, uploaded.opaque_vertices.slice(..));
                pass.set_index_buffer(uploaded.opaque_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..uploaded.opaque_index_count, 0, 0..1);
            }
            if uploaded.edge_vertex_count > 0 && params.style != Render3dStyle::PhotorealPersp {
                pass.set_pipeline(&self.edge_pipeline);
                pass.set_vertex_buffer(0, uploaded.edge_vertices.slice(..));
                pass.draw(0..uploaded.edge_vertex_count, 0..1);
            }
            if uploaded.glass_index_count > 0 {
                pass.set_pipeline(&self.glass_pipeline);
                pass.set_vertex_buffer(0, uploaded.glass_vertices.slice(..));
                pass.set_index_buffer(uploaded.glass_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..uploaded.glass_index_count, 0, 0..1);
            }
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.resolved_color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            size,
        );
        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = targets.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let out = {
            let mapped = slice
                .get_mapped_range()
                .expect("3D 読み戻しの buffer を読めない");
            let mut out = Vec::with_capacity((row * height) as usize);
            for y in 0..height {
                let start = (y * padded) as usize;
                out.extend_from_slice(&mapped[start..start + row as usize]);
            }
            out
        };
        targets.readback.unmap();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{OFFSCREEN_FORMAT, headless};
    use crate::scene3d::SunPreset;

    #[test]
    fn renderer3d_renders_non_empty_shaded_image_with_shadows() {
        let Some((device, queue)) = headless() else {
            return;
        };
        let mut scene = Scene3d::default();
        scene.push_prism_box(
            [[0.0, 0.0], [4000.0, 0.0], [4000.0, 200.0], [0.0, 200.0]],
            0.0,
            2600.0,
            [0.92, 0.90, 0.86, 1.0],
            [0.72, 0.0, 1.0, 0.0],
            false,
            Some([0.2, 0.2, 0.22, 0.8]),
        );
        scene.push_window_assembly(
            [1200.0, 100.0],
            [1.0, 0.0],
            [0.0, 1.0],
            1600.0,
            200.0,
            900.0,
            2100.0,
            [0.24, 0.26, 0.30, 1.0],
            [0.60, 0.80, 0.95, 0.38],
            Some([0.12, 0.12, 0.14, 0.7]),
        );
        let (bmin, bmax) = scene.safe_bounds();
        scene.push_ground_and_grid(
            bmin,
            bmax,
            [0.86, 0.85, 0.82, 1.0],
            Some([0.70, 0.70, 0.68, 0.35]),
            false,
        );

        let renderer = Renderer3d::new(device, queue, OFFSCREEN_FORMAT);
        let uploaded = renderer.upload(&scene);
        let cam = Camera3d::fit_bounds(uploaded.bounds_min, uploaded.bounds_max, true);
        let rgba = renderer.render_to_rgba(
            &uploaded,
            &Render3dParams {
                camera: cam,
                sun: SunPreset::Noon.sun(),
                style: Render3dStyle::ArchitecturalPbr,
                materials: Materials3dUniform::default(),
                dark_bg: false,
                clear: [0.95, 0.96, 0.98, 1.0],
                width: 256,
                height: 192,
            },
        );
        assert_eq!(rgba.len(), 256 * 192 * 4);
        // 背景以外のピクセル（建物＋影）が描画されていること
        let non_bg = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] != 242 || px[1] != 245 || px[2] != 250)
            .count();
        assert!(non_bg > 500, "expected shaded 3D pixels, got {non_bg}");
        // 2 フレーム目（オービット回転後）もキャッシュ済みターゲット＋readback の unmap 経由で正常描画できること
        let rgba2 = renderer.render_to_rgba(
            &uploaded,
            &Render3dParams {
                camera: cam.orbit(0.4, 0.1),
                sun: SunPreset::Evening.sun(),
                style: Render3dStyle::WhiteModel,
                materials: Materials3dUniform::default(),
                dark_bg: true,
                clear: [0.1, 0.1, 0.12, 1.0],
                width: 256,
                height: 192,
            },
        );
        assert_eq!(rgba2.len(), 256 * 192 * 4);
        assert_ne!(rgba, rgba2);

        // 3 フレーム目：写実パース（物理空ドーム＋プロシージャル素材＋夕景）
        let rgba3 = renderer.render_to_rgba(
            &uploaded,
            &Render3dParams {
                camera: cam,
                sun: SunPreset::Evening.sun(),
                style: Render3dStyle::PhotorealPersp,
                materials: Materials3dUniform::default(),
                dark_bg: false,
                clear: [0.0, 0.0, 0.0, 1.0],
                width: 256,
                height: 192,
            },
        );
        assert_eq!(rgba3.len(), 256 * 192 * 4);
        assert_ne!(rgba, rgba3);
        // 物理空ドームが描画されるため背景クリア色の黒ピクセルが残らないこと
        let black_px = rgba3
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] == 0 && px[1] == 0 && px[2] == 0)
            .count();
        assert_eq!(black_px, 0, "sky dome should cover entire background");
    }
}
