use crate::scene::{DECKS, Frame, Scene};
use bytemuck::{Pod, Zeroable};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

const TEX_WIDTH: u32 = 2048;
const MAX_QUADS: usize = 32768;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct StripUniform {
    /// Canvas size in CSS pixels, then device pixels per CSS pixel.
    canvas: [f32; 4],
    /// y, height.
    place: [f32; 4],
    /// First column split into whole and fraction, columns per pixel, column count.
    /// One f32 would lose sub-pixel precision after a few minutes of track.
    columns: [f32; 4],
    low: [f32; 4],
    mid: [f32; 4],
    high: [f32; 4],
}

struct Track {
    bind: wgpu::BindGroup,
    count: usize,
}

#[wasm_bindgen]
pub struct View {
    scene: Scene,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    waves: wgpu::RenderPipeline,
    shapes: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: [wgpu::Buffer; DECKS],
    screen: wgpu::Buffer,
    screen_bind: wgpu::BindGroup,
    quads: wgpu::Buffer,
    tracks: [Option<Track>; DECKS],
    dpr: f32,
    backend: String,
}

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
impl View {
    /// Takes over the canvas. `force_webgl` is for machines with a broken WebGPU driver.
    pub async fn create(canvas: HtmlCanvasElement, force_webgl: bool) -> Result<View, JsError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = if force_webgl { wgpu::Backends::GL } else { wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL };
        let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas)).map_err(err)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() })
            .await
            .map_err(err)?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(err)?;
        let mut config = surface.get_default_config(&adapter, 1, 1).ok_or_else(|| err("the canvas cannot be drawn to"))?;
        // Colours are written as sRGB values already.
        config.format = config.format.remove_srgb_suffix();
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                uniform(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let screen_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform(0)] });
        let pipeline = |bind: &wgpu::BindGroupLayout, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &[Some(bind)],
                ..Default::default()
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let waves = pipeline(&layout, "wave_vs", "wave_fs", &[]);
        let shapes = pipeline(
            &screen_layout,
            "quad_vs",
            "quad_fs",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
            })],
        );
        let buffer = |size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniforms = std::array::from_fn(|_| buffer(size_of::<StripUniform>(), wgpu::BufferUsages::UNIFORM));
        let screen = buffer(16, wgpu::BufferUsages::UNIFORM);
        let screen_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: screen.as_entire_binding() }],
        });
        let quads = buffer(MAX_QUADS * 32, wgpu::BufferUsages::VERTEX);
        Ok(View {
            scene: Scene::default(),
            backend: format!("{:?}", adapter.get_info().backend),
            surface,
            config,
            device,
            queue,
            waves,
            shapes,
            layout,
            uniforms,
            screen,
            screen_bind,
            quads,
            tracks: Default::default(),
            dpr: 1.0,
        })
    }

    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// Size in CSS pixels.
    pub fn resize(&mut self, width: f32, height: f32, dpr: f32) {
        let max = self.device.limits().max_texture_dimension_2d;
        (self.scene.width, self.scene.height, self.dpr) = (width.max(1.0), height.max(1.0), dpr);
        self.config.width = ((width * dpr) as u32).clamp(1, max);
        self.config.height = ((height * dpr) as u32).clamp(1, max);
        self.surface.configure(&self.device, &self.config);
    }

    /// Three bytes per column: low, mid, high. An empty slice clears the deck.
    pub fn set_track(&mut self, deck: usize, columns: &[u8]) {
        let count = columns.len() / 3;
        let d = deck.min(DECKS - 1);
        self.scene.set_track(d, count);
        self.tracks[d] = None;
        if count == 0 {
            return;
        }
        let rows = (count as u32).div_ceil(TEX_WIDTH).min(self.device.limits().max_texture_dimension_2d);
        let mut rgba = vec![0u8; (TEX_WIDTH * rows * 4) as usize];
        for (to, from) in rgba.chunks_exact_mut(4).zip(columns.chunks_exact(3)) {
            to[..3].copy_from_slice(from);
        }
        let size = wgpu::Extent3d { width: TEX_WIDTH, height: rows, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            texture.as_image_copy(),
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TEX_WIDTH * 4), rows_per_image: None },
            size,
        );
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms[d].as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())),
                },
            ],
        });
        self.tracks[d] = Some(Track { bind, count: count.min((TEX_WIDTH * rows) as usize) });
    }

    /// Grid as the session sends it, in JSON.
    pub fn set_grid(&mut self, deck: usize, json: &str) -> Result<(), JsError> {
        self.scene.set_grid(deck.min(DECKS - 1), &serde_json::from_str(json).map_err(err)?);
        Ok(())
    }

    pub fn set_cues(&mut self, deck: usize, json: &str) -> Result<(), JsError> {
        self.scene.set_cues(deck.min(DECKS - 1), serde_json::from_str(json).map_err(err)?);
        Ok(())
    }

    /// Pitch of a stopped deck, so its beats have the spacing they will play at.
    pub fn set_idle_rate(&mut self, deck: usize, rate: f64) {
        self.scene.set_idle_rate(deck.min(DECKS - 1), rate);
    }

    /// Colours of the theme, in JSON.
    pub fn set_palette(&mut self, json: &str) -> Result<(), JsError> {
        self.scene.palette = serde_json::from_str(json).map_err(err)?;
        Ok(())
    }

    /// The decks above and below the ruler, both from top to bottom.
    pub fn show(&mut self, above: Vec<usize>, below: Vec<usize>) {
        self.scene.show(&above, &below);
    }

    /// The deck at a height in CSS pixels.
    pub fn deck_at(&self, y: f32) -> usize {
        self.scene.deck_at(y)
    }

    /// Seconds across the canvas.
    pub fn set_zoom(&mut self, seconds: f64) {
        self.scene.zoom = seconds.clamp(1.0, 64.0);
    }

    /// The engine's report; `now` is `performance.now()`.
    pub fn frame(&mut self, json: &str, now: f64) -> Result<(), JsError> {
        let f: Frame = serde_json::from_str(json).map_err(err)?;
        self.scene.frame(&f, now / 1000.0);
        Ok(())
    }

    pub fn time_at(&self, deck: usize, x: f32, now: f64) -> f64 {
        self.scene.time_at(deck.min(DECKS - 1), x, now / 1000.0)
    }

    /// Seconds until the next downbeat all synced tracks share, or -1.
    pub fn next_shared(&self, now: f64) -> f64 {
        self.scene.shared(now / 1000.0, 1).first().copied().unwrap_or(-1.0)
    }

    pub fn draw(&mut self, now: f64) {
        use wgpu::CurrentSurfaceTexture as T;
        let now = now / 1000.0;
        let target = match self.surface.get_current_texture() {
            T::Success(t) | T::Suboptimal(t) => t,
            T::Outdated | T::Lost => return self.surface.configure(&self.device, &self.config),
            _ => return,
        };
        let s = &self.scene;
        let rgba = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
        for d in 0..DECKS {
            let (Some(st), Some(t)) = (s.strip(d, now), &self.tracks[d]) else { continue };
            let whole = st.first.floor();
            let u = StripUniform {
                canvas: [s.width, s.height, self.dpr, 0.0],
                place: [st.y, st.height, 0.0, 0.0],
                columns: [whole as f32, (st.first - whole) as f32, st.per_px as f32, t.count as f32],
                low: rgba(s.palette.low(d)),
                mid: rgba(s.palette.mid),
                high: rgba(s.palette.high),
            };
            self.queue.write_buffer(&self.uniforms[d], 0, bytemuck::bytes_of(&u));
        }
        self.queue.write_buffer(&self.screen, 0, bytemuck::cast_slice(&[s.width, s.height, 0.0, 0.0]));
        let mut data: Vec<f32> = Vec::with_capacity(4096);
        let quads = s.quads(now);
        let count = quads.len().min(MAX_QUADS);
        for q in &quads[..count] {
            data.extend(q.rect);
            data.extend(q.color);
        }
        self.queue.write_buffer(&self.quads, 0, bytemuck::cast_slice(&data));
        let [r, g, b] = s.palette.bg.map(f64::from);
        let view = target.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.waves);
            for (d, t) in self.tracks.iter().enumerate() {
                let (Some(t), Some(_)) = (t, s.strip(d, now)) else { continue };
                pass.set_bind_group(0, &t.bind, &[]);
                pass.draw(0..4, 0..1);
            }
            pass.set_pipeline(&self.shapes);
            pass.set_bind_group(0, &self.screen_bind, &[]);
            pass.set_vertex_buffer(0, self.quads.slice(..));
            pass.draw(0..4, 0..count as u32);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(target);
    }
}
