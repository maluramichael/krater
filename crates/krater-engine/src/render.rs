//! Renderer: Szene ins Low-Res-Ziel (Standard 480x270), Palette im Post-Pass, Nearest-Upscale aufs Fenster.
//!
//! Ablauf pro Bild:
//! 1. Szenen-Pass in ein lineares `Rgba16Float`-Ziel: Triplanar-Texturen aus dem Texture-Array,
//!    Licht pro Eckpunkt, Nebel (`shaders/scene.wgsl`).
//! 2. Post-Pass in ein `Rgba8Unorm`-Ziel: sRGB, optional Bayer-Dithering, nächste Palettenfarbe
//!    (`shaders/post.wgsl`). Das Ziel enthält danach exakt die sRGB-Bytes der Palette.
//! 3. Blit aufs Fenster (oder in ein Offscreen-Ziel) mit Nearest-Filter.
//!
//! Dazu pro Bild [`FrameExtras`]: ein dynamisches Mesh im Weltpass (Projektile, Funken), ein Overlay-Mesh
//! in einem eigenen Pass mit frischer Tiefe (Viewmodel, steckt nie in der Wand), das HUD als Bild, das
//! der Post-Pass nach der Palette einblendet, und zusätzliche Punktlichter (Explosionsblitze).
//!
//! Der Renderer kennt kein Fenster. Fensterbetrieb und `--shot` nutzen denselben Weg.

use crate::assets::RenderAssets;
use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::lighting::{Lighting, MAX_LIGHTS, PointLight};
use crate::mesh::{Mesh, Vertex};
use bytemuck::{Pod, Zeroable};
use glam::IVec3;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// Lineares Szenenbild vor der Palette.
pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Fertiges Low-Res-Bild: sRGB-Bytes der Palette in einem Unorm-Format (keine Umrechnung beim Lesen).
pub const FINAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Eine Texturkachel deckt so viele Meter ab.
pub const TILE_M: f32 = 2.0;
/// Streuung des Ditherings in sRGB-Stufen (0 bis 255).
pub const DITHER_SPREAD: f32 = 20.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    ambient: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    fog_color: [f32; 4],
    params: [f32; 4],
    lights: [[f32; 4]; MAX_LIGHTS * 2],
}

impl Globals {
    fn new(camera: &FlyCamera, aspect: f32, l: &Lighting) -> Self {
        let mut lights = [[0.0; 4]; MAX_LIGHTS * 2];
        let count = l.lights.len().min(MAX_LIGHTS);
        for (i, p) in l.lights.iter().take(count).enumerate() {
            lights[i * 2] = p.position.extend(p.radius).to_array();
            lights[i * 2 + 1] = p.color.extend(0.0).to_array();
        }
        Self {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            camera_pos: camera.position.extend(1.0).to_array(),
            ambient: l.ambient.extend(0.0).to_array(),
            sun_dir: l.sun_direction.normalize_or_zero().extend(0.0).to_array(),
            sun_color: l.sun_color.extend(0.0).to_array(),
            fog_color: l.fog_color.extend(1.0).to_array(),
            params: [l.fog_start, l.fog_end, count as f32, TILE_M],
            lights,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    palette: [[f32; 4]; 64],
    params: [f32; 4],
}

impl PostUniform {
    fn new(palette: &[[u8; 3]; 64], dither: bool) -> Self {
        Self {
            palette: palette.map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, 0.0]),
            params: [if dither { 1.0 } else { 0.0 }, DITHER_SPREAD, 0.0, 0.0],
        }
    }
}

/// Was pro Bild zur Welt dazukommt.
#[derive(Debug, Clone, Default)]
pub struct FrameExtras {
    /// In der Welt, von Wänden verdeckt.
    pub dynamic: Mesh,
    /// Vor allem anderen (Viewmodel).
    pub overlay: Mesh,
    /// HUD in interner Auflösung, Pixel mit Alpha über 0,5 überdecken das Bild. Farben aus der Palette.
    pub hud: Option<image::RgbaImage>,
    /// Zusätzliche Punktlichter zu denen der Szene.
    pub lights: Vec<PointLight>,
}

/// Ein hochgeladenes Mesh (Chunk oder ganze Testszene).
struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

fn target(
    device: &wgpu::Device,
    label: &str,
    res: RenderResolution,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: res.width,
            height: res.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32, dim: wgpu::TextureViewDimension, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

fn nearest_sampler(device: &wgpu::Device, address: wgpu::AddressMode) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("nearest"),
        address_mode_u: address,
        address_mode_v: address,
        address_mode_w: address,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    })
}

/// Lädt die Texturen als `texture_2d_array` (sRGB, ein Layer pro Textur).
fn texture_array(device: &wgpu::Device, queue: &wgpu::Queue, assets: &RenderAssets) -> wgpu::TextureView {
    let size = crate::assets::TEXTURE_SIZE;
    let layers = assets.textures.len() as u32;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("textures"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, img) in assets.textures.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: i as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            img.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * 4),
                rows_per_image: Some(size),
            },
            wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
        );
    }
    tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub struct SceneRenderer {
    res: RenderResolution,
    scene_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    final_tex: wgpu::Texture,
    final_view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    scene_bind: wgpu::BindGroup,
    post_pipeline: wgpu::RenderPipeline,
    post_buf: wgpu::Buffer,
    post_bind: wgpu::BindGroup,
    palette: [[u8; 3]; 64],
    meshes: HashMap<IVec3, GpuMesh>,
    lighting: Lighting,
    dither: bool,
    dynamic: Option<GpuMesh>,
    overlay: Option<GpuMesh>,
    extra_lights: Vec<PointLight>,
    hud_tex: wgpu::Texture,
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, res: RenderResolution, assets: &RenderAssets) -> Self {
        use wgpu::TextureUsages as U;
        let scene_tex = target(
            device,
            "scene-linear",
            res,
            SCENE_FORMAT,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        );
        let depth = target(device, "scene-depth", res, DEPTH_FORMAT, U::RENDER_ATTACHMENT);
        let final_tex = target(
            device,
            "lowres-final",
            res,
            FINAL_FORMAT,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC,
        );
        let scene_view = scene_tex.create_view(&Default::default());

        // Szenen-Pipeline
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/scene.wgsl").into()),
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(1, wgpu::TextureViewDimension::D2Array, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let textures = texture_array(device, queue, assets);
        let sampler = nearest_sampler(device, wgpu::AddressMode::Repeat);
        let scene_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene-bind"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&textures),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Uint32, 4 => Float32
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(SCENE_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        // Post-Pipeline
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let post_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("post"),
            contents: bytemuck::bytes_of(&PostUniform::new(&assets.palette, false)),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, wgpu::TextureViewDimension::D2, false),
                texture_entry(2, wgpu::TextureViewDimension::D2, false),
            ],
        });
        let hud_tex = target(device, "hud", res, FINAL_FORMAT, U::TEXTURE_BINDING | U::COPY_DST);
        let hud_view = hud_tex.create_view(&Default::default());
        let post_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post-bind"),
            layout: &post_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: post_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&hud_view),
                },
            ],
        });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post-pipeline-layout"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post"),
            layout: Some(&post_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(FINAL_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            res,
            scene_view,
            depth_view: depth.create_view(&Default::default()),
            final_view: final_tex.create_view(&Default::default()),
            final_tex,
            pipeline,
            globals,
            scene_bind,
            post_pipeline,
            post_buf,
            post_bind,
            palette: assets.palette,
            meshes: HashMap::new(),
            lighting: Lighting::outdoor(),
            dither: false,
            dynamic: None,
            overlay: None,
            extra_lights: Vec::new(),
            hud_tex,
        }
    }

    fn gpu_mesh(device: &wgpu::Device, mesh: &Mesh) -> Option<GpuMesh> {
        if mesh.is_empty() {
            return None;
        }
        Some(GpuMesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("frame-vertices"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("frame-indices"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: mesh.indices.len() as u32,
        })
    }

    /// Setzt die Extras für die nächsten Bilder (Meshes, HUD, Lichter). Ohne HUD wird es geleert.
    pub fn set_extras(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, extras: &FrameExtras) {
        self.dynamic = Self::gpu_mesh(device, &extras.dynamic);
        self.overlay = Self::gpu_mesh(device, &extras.overlay);
        self.extra_lights = extras.lights.clone();
        let (w, h) = (self.res.width, self.res.height);
        let empty;
        let pixels: &[u8] = match &extras.hud {
            Some(img) if img.dimensions() == (w, h) => img.as_raw(),
            _ => {
                empty = vec![0u8; (w * h * 4) as usize];
                &empty
            }
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.hud_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Lädt das Mesh für `key` hoch und ersetzt ein vorhandenes. Ein leeres Mesh entfernt den Eintrag.
    pub fn upload(&mut self, device: &wgpu::Device, key: IVec3, mesh: &Mesh) {
        if mesh.is_empty() {
            self.meshes.remove(&key);
            return;
        }
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("chunk-vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("chunk-indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.meshes.insert(
            key,
            GpuMesh {
                vertices,
                indices,
                index_count: mesh.indices.len() as u32,
            },
        );
    }

    /// Alle Chunk-Meshes entfernen (Neustart der Karte).
    pub fn clear_meshes(&mut self) {
        self.meshes.clear();
    }

    /// Anzahl hochgeladener Meshes.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.lighting = lighting;
    }

    pub fn set_dither(&mut self, on: bool) {
        self.dither = on;
    }

    pub fn dither(&self) -> bool {
        self.dither
    }

    pub fn resolution(&self) -> RenderResolution {
        self.res
    }

    /// Fertiges Low-Res-Bild (`FINAL_FORMAT`, sRGB-Bytes der Palette).
    pub fn color_texture(&self) -> &wgpu::Texture {
        &self.final_tex
    }

    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.final_view
    }

    /// Zeichnet die Szene aus Sicht von `camera` und quantisiert sie ins fertige Low-Res-Bild.
    pub fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, camera: &FlyCamera) {
        let aspect = self.res.width as f32 / self.res.height as f32;
        let lighting = if self.extra_lights.is_empty() {
            std::borrow::Cow::Borrowed(&self.lighting)
        } else {
            let mut l = self.lighting.clone();
            l.lights.extend(self.extra_lights.iter().copied());
            std::borrow::Cow::Owned(l)
        };
        let g = Globals::new(camera, aspect, &lighting);
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        queue.write_buffer(
            &self.post_buf,
            0,
            bytemuck::bytes_of(&PostUniform::new(&self.palette, self.dither)),
        );

        let fog = self.lighting.fog_color;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: fog.x as f64,
                            g: fog.y as f64,
                            b: fog.z as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.scene_bind, &[]);
            for m in self.meshes.values().chain(self.dynamic.iter()) {
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.index_count, 0, 0..1);
            }
        }
        if let Some(m) = &self.overlay {
            // Eigener Pass: Farbe behalten, Tiefe neu, damit das Viewmodel nie in der Wand steckt.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.scene_bind, &[]);
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.index_count, 0, 0..1);
        }
        let mut post = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("post"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.final_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        post.set_pipeline(&self.post_pipeline);
        post.set_bind_group(0, &self.post_bind, &[]);
        post.draw(0..3, 0..1);
    }
}

/// Rechteck `[x, y, w, h]` in Fensterpixeln, in das das Low-Res-Bild gezeichnet wird.
/// Passt das Bild mindestens einmal hinein, wird ganzzahlig skaliert und zentriert (scharfe Pixel),
/// sonst seitenverhältnistreu verkleinert.
pub fn blit_viewport(res: RenderResolution, window_width: u32, window_height: u32) -> [f32; 4] {
    let (ww, wh) = (window_width as f32, window_height as f32);
    let (w, h) = if window_width >= res.width && window_height >= res.height {
        let s = res.integer_scale(window_width, window_height);
        ((res.width * s) as f32, (res.height * s) as f32)
    } else {
        let s = (ww / res.width as f32).min(wh / res.height as f32);
        (
            (res.width as f32 * s).floor().max(1.0),
            (res.height as f32 * s).floor().max(1.0),
        )
    };
    [((ww - w) * 0.5).floor(), ((wh - h) * 0.5).floor(), w, h]
}

/// Zeichnet das fertige Low-Res-Bild mit Nearest-Filter in ein Fensterbild. Bei einem sRGB-Ziel
/// werden die Paletten-Bytes vorher linear umgerechnet, sonst unverändert übernommen.
pub struct Blitter {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
}

impl Blitter {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, source: &wgpu::TextureView) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blit.wgsl").into()),
        });
        let sampler = nearest_sampler(device, wgpu::AddressMode::ClampToEdge);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit-layout"),
            entries: &[
                texture_entry(0, wgpu::TextureViewDimension::D2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit-bind"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let entry = if target_format.is_srgb() { "fs_decode" } else { "fs_raw" };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(target_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, bind }
    }

    /// Löscht `target` schwarz und zeichnet das Low-Res-Bild in `viewport` (siehe [`blit_viewport`]).
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, viewport: [f32; 4]) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = viewport;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighting::PointLight;
    use glam::Vec3;

    #[test]
    fn viewport_integer_scale_centered() {
        let r = RenderResolution::default();
        assert_eq!(blit_viewport(r, 1920, 1080), [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(blit_viewport(r, 1280, 720), [160.0, 90.0, 960.0, 540.0]);
        assert_eq!(blit_viewport(r, 2560, 1440), [80.0, 45.0, 2400.0, 1350.0]);
    }

    #[test]
    fn viewport_shrinks_small_windows_and_stays_inside() {
        let r = RenderResolution::default();
        let [x, y, w, h] = blit_viewport(r, 240, 200);
        assert_eq!((w, h), (240.0, 135.0));
        assert!(x >= 0.0 && y >= 0.0 && x + w <= 240.0 && y + h <= 200.0);
    }

    #[test]
    fn uniform_layouts_match_shaders() {
        // scene.wgsl: mat4 + sechs vec4 + 32 vec4 Lichter. post.wgsl: 64 Farben + params.
        assert_eq!(std::mem::size_of::<Globals>(), 64 + 6 * 16 + 32 * 16);
        assert_eq!(std::mem::size_of::<PostUniform>(), 65 * 16);
    }

    #[test]
    fn globals_pack_lights_and_cap_at_sixteen() {
        let mut l = Lighting::outdoor();
        for i in 0..20 {
            l.lights.push(PointLight {
                position: Vec3::new(i as f32, 2.0, 3.0),
                color: Vec3::new(1.0, 0.5, 0.25),
                radius: 6.0,
            });
        }
        let g = Globals::new(&FlyCamera::default(), 16.0 / 9.0, &l);
        assert_eq!(g.params[2], MAX_LIGHTS as f32);
        assert_eq!(g.params[3], TILE_M);
        assert_eq!(g.lights[2], [1.0, 2.0, 3.0, 6.0]);
        assert_eq!(g.lights[3], [1.0, 0.5, 0.25, 0.0]);
        let sun = Vec3::from_slice(&g.sun_dir[..3]);
        assert!((sun.length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn post_uniform_carries_palette_and_dither_switch() {
        let mut pal = [[0u8; 3]; 64];
        pal[5] = [10, 20, 30];
        assert_eq!(PostUniform::new(&pal, true).palette[5], [10.0, 20.0, 30.0, 0.0]);
        assert_eq!(PostUniform::new(&pal, true).params[0], 1.0);
        assert_eq!(PostUniform::new(&pal, false).params[0], 0.0);
    }
}
