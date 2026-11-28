//! Renderer: Szene ins Low-Res-Ziel (Standard 480x270), danach Nearest-Upscale aufs Fenster.
//!
//! Der Szenen-Pass kennt kein Fenster. So nutzen Fensterbetrieb und `--shot` denselben Weg.

use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::mesh::{Mesh, Vertex};
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// Farbformat des Low-Res-Ziels. sRGB, damit die Bytes direkt als PNG taugen.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Himmel und Nebel, lineares RGB.
pub const SKY_COLOR: [f32; 3] = [0.32, 0.36, 0.42];
pub const FOG_START_M: f32 = 35.0;
pub const FOG_END_M: f32 = 120.0;
pub const AMBIENT: f32 = 0.35;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light: [f32; 4],
    fog_color: [f32; 4],
    fog_range: [f32; 4],
}

pub struct SceneRenderer {
    res: RenderResolution,
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    meshes: HashMap<IVec3, GpuMesh>,
}

/// Ein hochgeladenes Mesh (Chunk oder ganze Testszene).
struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device, res: RenderResolution) -> Self {
        let size = wgpu::Extent3d {
            width: res.width,
            height: res.height,
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lowres-color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lowres-depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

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
            label: Some("globals-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals-bind"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene-layout"),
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
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Uint32],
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
                targets: &[Some(COLOR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            res,
            color_view: color.create_view(&Default::default()),
            color,
            depth_view: depth.create_view(&Default::default()),
            pipeline,
            globals,
            globals_bind,
            meshes: HashMap::new(),
        }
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

    /// Anzahl hochgeladener Meshes.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    pub fn resolution(&self) -> RenderResolution {
        self.res
    }

    pub fn color_texture(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color_view
    }

    /// Zeichnet die Szene aus Sicht von `camera` ins Low-Res-Ziel.
    pub fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, camera: &FlyCamera) {
        let aspect = self.res.width as f32 / self.res.height as f32;
        let light = Vec3::new(0.4, 1.0, 0.3).normalize();
        let g = Globals {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            camera_pos: camera.position.extend(1.0).to_array(),
            light: light.extend(AMBIENT).to_array(),
            fog_color: [SKY_COLOR[0], SKY_COLOR[1], SKY_COLOR[2], 1.0],
            fog_range: [FOG_START_M, FOG_END_M, 0.0, 0.0],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: SKY_COLOR[0] as f64,
                        g: SKY_COLOR[1] as f64,
                        b: SKY_COLOR[2] as f64,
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
        pass.set_bind_group(0, &self.globals_bind, &[]);
        for m in self.meshes.values() {
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.index_count, 0, 0..1);
        }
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

/// Zeichnet das Low-Res-Ziel mit Nearest-Filter in ein Fensterbild.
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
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
            label: Some("blit-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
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
                entry_point: Some("fs_main"),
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
    fn globals_layout_matches_shader() {
        // mat4 + vier vec4 = 128 Bytes, Vielfaches von 16 wie für Uniforms nötig.
        assert_eq!(std::mem::size_of::<Globals>(), 128);
    }
}
