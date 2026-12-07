//! 窓の面に描くための準備と、1 フレームの段取り。面そのもの（Mac なら CAMetalLayer）は呼び出し側が用意する。

#[cfg(target_os = "macos")]
use crate::gpu::Renderer;
use crate::gpu::SAMPLE_COUNT;

/// 窓の面と、その大きさに合わせた多サンプルの描画先。
pub struct SurfaceTarget {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    msaa: wgpu::TextureView,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// 面の 1 辺の大きさの上限（物理 px）。GPU が作れる画像の大きさで決まる。
    max_side: u32,
}

/// 面の大きさを、1 以上、上限以下に収める。上限を超える大きさの面は作れない（作ろうとすると GPU の検査で止まる）。
fn fit_side(side: u32, max_side: u32) -> u32 {
    side.clamp(1, max_side.max(1))
}

fn msaa_view(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

impl SurfaceTarget {
    /// CAMetalLayer に描く準備をし、同じ GPU を使う描画器と組で返す。GPU を使えなければ None。
    ///
    /// # Safety
    /// `layer` は有効な CAMetalLayer で、返した `SurfaceTarget` より長く生きること。
    #[cfg(target_os = "macos")]
    pub unsafe fn from_core_animation_layer(
        layer: *mut std::ffi::c_void,
        width: u32,
        height: u32,
    ) -> Option<(Self, Renderer)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        // SAFETY: 呼び出し側が、layer が有効で十分に長く生きることを約束している。
        let surface = unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
                .ok()?
        };
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        // 画像の大きさの上限は、この GPU が出せる値まで使う（既定の 8192 だと、大きな画面を 2 枚またぐ窓で足りない）。
        let max_side = adapter.limits().max_texture_dimension_2d;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cad-render"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: max_side,
                ..wgpu::Limits::default()
            },
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::default(),
        }))
        .ok()?;
        // WebView の色と同じ値をそのまま書けるよう、sRGB 変換をしない形式を選ぶ。
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| *f == wgpu::TextureFormat::Bgra8Unorm)
            .or_else(|| caps.formats.first().copied())?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: fit_side(width, max_side),
            height: fit_side(height, max_side),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let renderer = Renderer::new(device.clone(), queue.clone(), format);
        Some((
            Self {
                msaa: msaa_view(&device, &config),
                surface,
                config,
                device,
                queue,
                max_side,
            },
            renderer,
        ))
    }

    /// 面の大きさ（物理 px）。
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// 面の大きさを変える。GPU が作れる大きさを超える分は切り詰める。
    /// 切り詰めた面は、layer の大きさに引き伸ばして出されるので、絵の位置と大きさがずれる（layer の既定の振る舞い）。
    /// 上限は GPU によって違う（wgpu の Metal では 1 辺 8192〜32768 px）。窓がそこまで大きくなることは、ふつう無い。
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (
            fit_side(width, self.max_side),
            fit_side(height, self.max_side),
        );
        if (width, height) == self.size() {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.msaa = msaa_view(&self.device, &self.config);
    }

    /// 1 フレーム描いて画面に出す。全体を `clear` の色（sRGB の値）で消してから、`draw` が render pass に描く。
    /// 面を取れなかったとき（隠れているなど）は描かずに false を返す。
    pub fn frame(&mut self, clear: [f64; 3], draw: impl FnOnce(&mut wgpu::RenderPass<'_>)) -> bool {
        use wgpu::CurrentSurfaceTexture as T;
        let frame = match self.surface.get_current_texture() {
            T::Success(t) | T::Suboptimal(t) => t,
            T::Outdated | T::Lost => {
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    T::Success(t) | T::Suboptimal(t) => t,
                    _ => return false,
                }
            }
            _ => return false,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa,
                    resolve_target: Some(&view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0],
                            g: clear[1],
                            b: clear[2],
                            a: 1.0,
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
            draw(&mut pass);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::fit_side;

    #[test]
    fn a_side_is_kept_between_one_and_the_limit() {
        assert_eq!(fit_side(0, 8192), 1);
        assert_eq!(fit_side(2560, 8192), 2560);
        assert_eq!(fit_side(8192, 8192), 8192);
        assert_eq!(fit_side(20_000, 8192), 8192);
        // 上限が分からない（0）ときも、1 は確保する。
        assert_eq!(fit_side(100, 0), 1);
    }
}
