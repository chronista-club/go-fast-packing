use std::ops::Range;

use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::scene::{FillVertex, Geometry, LineSegment};
use crate::text::{Font, GlyphInstance, GlyphMeshes};

pub const SAMPLE_COUNT: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

struct Batch {
    fill_indices: Range<u32>,
    lines: Range<u32>,
    glyph_draws: Vec<(Range<u32>, Range<u32>)>,
}

pub struct Uploaded {
    fill_vertices: wgpu::Buffer,
    fill_indices: wgpu::Buffer,
    lines: wgpu::Buffer,
    glyphs: wgpu::Buffer,
    batches: Vec<Batch>,
    font_generation: u64,
    pub size: [f32; 2],
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    fill: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    glyph: wgpu::RenderPipeline,
    font: Option<Font>,
    meshes: GlyphMeshes,
    glyph_vertices: wgpu::Buffer,
    glyph_indices: wgpu::Buffer,
    uploaded_glyph_indices: usize,
    font_generation: u64,
}

fn buffer<T: bytemuck::NoUninit>(
    device: &wgpu::Device,
    label: &str,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    // wgpu はサイズ 0 のバッファを作れないため最小 1 要素分を確保する。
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

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera"),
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
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cad-render"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cad-render"),
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });
        let pipeline =
            |label: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers,
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState {
                        count: SAMPLE_COUNT,
                        mask: !0,
                        alpha_to_coverage_enabled: false,
                    },
                    multiview_mask: None,
                    cache: None,
                })
            };
        let fill = pipeline(
            "fill",
            "fill_vs",
            "fill_fs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<FillVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
            })],
        );
        let line = pipeline(
            "line",
            "line_vs",
            "line_fs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<LineSegment>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
            })],
        );
        let glyph = pipeline(
            "glyph",
            "glyph_vs",
            "fill_fs",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GlyphInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4],
                }),
            ],
        );
        let glyph_vertices =
            buffer::<[f32; 2]>(&device, "glyph vertices", &[], wgpu::BufferUsages::VERTEX);
        let glyph_indices = buffer::<u32>(&device, "glyph indices", &[], wgpu::BufferUsages::INDEX);
        Self {
            device,
            queue,
            camera,
            camera_group,
            fill,
            line,
            glyph,
            font: None,
            meshes: GlyphMeshes::default(),
            glyph_vertices,
            glyph_indices,
            uploaded_glyph_indices: 0,
            font_generation: 0,
        }
    }

    pub fn set_font(&mut self, font: Font) {
        self.font = Some(font);
        self.meshes = GlyphMeshes::default();
        self.uploaded_glyph_indices = usize::MAX;
        self.font_generation += 1;
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn upload(&mut self, geometry: &Geometry) -> Uploaded {
        let mut glyphs: Vec<GlyphInstance> = Vec::new();
        let mut batches = Vec::with_capacity(geometry.batches.len());
        for batch in &geometry.batches {
            let mut placed: Vec<(u32, u32, GlyphInstance)> = Vec::new();
            if let Some(font) = &self.font {
                for run in &geometry.texts[batch.texts.start as usize..batch.texts.end as usize] {
                    placed.extend(
                        self.meshes
                            .layout(font, run)
                            .into_iter()
                            .map(|(glyph, instance)| (run.layer, glyph, instance)),
                    );
                }
            }
            placed.sort_by_key(|(layer, glyph, _)| (*layer, *glyph));
            let mut glyph_draws: Vec<(Range<u32>, Range<u32>)> = Vec::new();
            let mut last = None;
            for (layer, glyph, instance) in placed {
                let at = glyphs.len() as u32;
                glyphs.push(instance);
                match glyph_draws.last_mut() {
                    Some((_, instances)) if last == Some((layer, glyph)) => instances.end = at + 1,
                    _ => {
                        let indices = self.meshes.range(glyph);
                        if !indices.is_empty() {
                            glyph_draws.push((indices, at..at + 1));
                            last = Some((layer, glyph));
                        } else {
                            last = None;
                        }
                    }
                }
            }
            batches.push(Batch {
                fill_indices: batch.fill_indices.clone(),
                lines: batch.lines.clone(),
                glyph_draws,
            });
        }
        if self.meshes.indices.len() != self.uploaded_glyph_indices {
            self.glyph_vertices = buffer(
                &self.device,
                "glyph vertices",
                &self.meshes.vertices,
                wgpu::BufferUsages::VERTEX,
            );
            self.glyph_indices = buffer(
                &self.device,
                "glyph indices",
                &self.meshes.indices,
                wgpu::BufferUsages::INDEX,
            );
            self.uploaded_glyph_indices = self.meshes.indices.len();
        }
        Uploaded {
            fill_vertices: buffer(
                &self.device,
                "fill vertices",
                &geometry.fill_vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            fill_indices: buffer(
                &self.device,
                "fill indices",
                &geometry.fill_indices,
                wgpu::BufferUsages::INDEX,
            ),
            lines: buffer(
                &self.device,
                "lines",
                &geometry.lines,
                wgpu::BufferUsages::VERTEX,
            ),
            glyphs: buffer(&self.device, "glyphs", &glyphs, wgpu::BufferUsages::VERTEX),
            batches,
            font_generation: self.font_generation,
            size: geometry.size,
        }
    }

    // 共有 camera uniform は submit 時に反映されるため、異なるカメラで複数回描く場合は submit を分ける。
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        uploaded: &Uploaded,
        camera: Camera,
        viewport: Viewport,
    ) {
        let uniform = [
            camera.center[0],
            camera.center[1],
            camera.px_per_mm,
            0.0,
            viewport.width as f32,
            viewport.height as f32,
            0.0,
            0.0,
        ];
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::cast_slice(&uniform));
        pass.set_viewport(
            viewport.x as f32,
            viewport.y as f32,
            viewport.width as f32,
            viewport.height as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(viewport.x, viewport.y, viewport.width, viewport.height);
        pass.set_bind_group(0, &self.camera_group, &[]);
        for batch in &uploaded.batches {
            if !batch.fill_indices.is_empty() {
                pass.set_pipeline(&self.fill);
                pass.set_vertex_buffer(0, uploaded.fill_vertices.slice(..));
                pass.set_index_buffer(uploaded.fill_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(batch.fill_indices.clone(), 0, 0..1);
            }
            if !batch.lines.is_empty() {
                pass.set_pipeline(&self.line);
                pass.set_vertex_buffer(0, uploaded.lines.slice(..));
                pass.draw(0..6, batch.lines.clone());
            }
            if !batch.glyph_draws.is_empty() && uploaded.font_generation == self.font_generation {
                pass.set_pipeline(&self.glyph);
                pass.set_vertex_buffer(0, self.glyph_vertices.slice(..));
                pass.set_vertex_buffer(1, uploaded.glyphs.slice(..));
                pass.set_index_buffer(self.glyph_indices.slice(..), wgpu::IndexFormat::Uint32);
                for (indices, instances) in &batch.glyph_draws {
                    pass.draw_indexed(indices.clone(), 0, instances.clone());
                }
            }
        }
    }
}

pub fn headless() -> Option<(wgpu::Device, wgpu::Queue)> {
    if wgpu::Instance::enabled_backend_features().is_empty() {
        return None;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cad-render headless"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::default(),
    }))
    .ok()
}

pub const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub fn render_to_rgba(
    renderer: &Renderer,
    uploaded: &Uploaded,
    camera: Camera,
    width: u32,
    height: u32,
    clear: [f64; 4],
) -> Vec<u8> {
    let device = renderer.device();
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = |label: &str, sample_count: u32, usage: wgpu::TextureUsages| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage,
            view_formats: &[],
        })
    };
    let msaa = texture("msaa", SAMPLE_COUNT, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let resolved = texture(
        "resolved",
        1,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let msaa_view = msaa.create_view(&wgpu::TextureViewDescriptor::default());
    let resolved_view = resolved.create_view(&wgpu::TextureViewDescriptor::default());

    let row = width * 4;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &msaa_view,
                resolve_target: Some(&resolved_view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear[0],
                        g: clear[1],
                        b: clear[2],
                        a: clear[3],
                    }),
                    store: wgpu::StoreOp::Discard,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.draw(
            &mut pass,
            uploaded,
            camera,
            Viewport {
                x: 0,
                y: 0,
                width,
                height,
            },
        );
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &resolved,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    renderer.queue().submit(std::iter::once(encoder.finish()));

    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mapped = slice
        .get_mapped_range()
        .expect("読み戻しの buffer を読めない");
    let mut out = Vec::with_capacity((row * height) as usize);
    for y in 0..height {
        let start = (y * padded) as usize;
        out.extend_from_slice(&mapped[start..start + row as usize]);
    }
    out
}
