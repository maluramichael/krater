//! Headless: Szene offscreen ins Low-Res-Ziel rendern, zurücklesen, als PNG schreiben. Dazu ein
//! Benchmark für die Frame-Zeit mit Blit in ein Offscreen-Ziel in Fenstergröße (z. B. 1080p).
//! Braucht kein Fenster und läuft auch in SSH-Sessions (notfalls auf dem Fallback-Adapter).

use crate::assets::RenderAssets;
use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::gpu::{Gpu, GpuError, new_instance};
use crate::render::{Blitter, FrameExtras, SceneRenderer, blit_viewport};
use crate::scene::Scene;
use std::path::Path;
use std::time::{Duration, Instant};

/// Zeilenlänge in Bytes beim Kopieren Textur nach Puffer, aufgerundet auf `COPY_BYTES_PER_ROW_ALIGNMENT`.
pub fn padded_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    unpadded.div_ceil(align) * align
}

/// Entfernt das Zeilen-Padding: aus `height` Zeilen zu `padded` Bytes werden dichte RGBA-Zeilen.
pub fn unpad_rows(data: &[u8], width: u32, height: u32, padded: u32) -> Vec<u8> {
    let row = (width * 4) as usize;
    let mut out = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        let start = y * padded as usize;
        out.extend_from_slice(&data[start..start + row]);
    }
    out
}

/// Ergebnis eines Screenshots mit Messwerten.
#[derive(Debug, Clone)]
pub struct ShotReport {
    pub width: u32,
    pub height: u32,
    pub adapter: String,
    pub fallback: bool,
    /// Zeit für Rendern plus Zurücklesen (ohne GPU-Start und PNG-Schreiben).
    pub render_time: Duration,
}

fn renderer(
    gpu: &Gpu,
    scene: &Scene,
    assets: &RenderAssets,
    res: RenderResolution,
    dither: bool,
    extras: &FrameExtras,
) -> SceneRenderer {
    let mut r = SceneRenderer::new(&gpu.device, &gpu.queue, res, assets);
    for (key, mesh) in &scene.meshes {
        r.upload(&gpu.device, *key, mesh);
    }
    r.set_lighting(scene.lighting.clone());
    r.set_dither(dither);
    r.set_extras(&gpu.device, &gpu.queue, extras);
    r
}

/// Liest eine Rgba8-Textur in Low-Res-Größe als dichte RGBA-Bytes zurück (wartet auf die GPU).
pub fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    res: RenderResolution,
) -> Result<Vec<u8>, GpuError> {
    let padded = padded_bytes_per_row(res.width);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("shot-readback"),
        size: padded as u64 * res.height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(res.height),
            },
        },
        wgpu::Extent3d {
            width: res.width,
            height: res.height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| GpuError(format!("GPU-Wartezeit fehlgeschlagen: {e}")))?;
    rx.recv()
        .map_err(|e| GpuError(format!("Readback-Kanal: {e}")))?
        .map_err(|e| GpuError(format!("Readback fehlgeschlagen: {e}")))?;
    let pixels = {
        let view = readback
            .get_mapped_range(..)
            .map_err(|e| GpuError(format!("Readback nicht lesbar: {e}")))?;
        unpad_rows(&view, res.width, res.height, padded)
    };
    readback.unmap();
    Ok(pixels)
}

/// Rendert das Low-Res-Bild und liest es als dichte RGBA-Bytes zurück.
pub fn render_rgba(
    scene: &Scene,
    assets: &RenderAssets,
    camera: &FlyCamera,
    res: RenderResolution,
    dither: bool,
    extras: &FrameExtras,
) -> Result<(Vec<u8>, ShotReport), GpuError> {
    let gpu = Gpu::new(new_instance(), None)?;
    let r = renderer(&gpu, scene, assets, res, dither, extras);

    let start = Instant::now();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    r.draw(&gpu.queue, &mut encoder, camera);
    gpu.queue.submit([encoder.finish()]);
    let pixels = read_texture(&gpu.device, &gpu.queue, r.color_texture(), res)?;
    let report = ShotReport {
        width: res.width,
        height: res.height,
        adapter: gpu.adapter.get_info().name,
        fallback: gpu.fallback,
        render_time: start.elapsed(),
    };
    Ok((pixels, report))
}

/// Rendert und speichert ein PNG in Low-Res-Größe nach `out`.
pub fn render_png(
    scene: &Scene,
    assets: &RenderAssets,
    camera: &FlyCamera,
    res: RenderResolution,
    dither: bool,
    extras: &FrameExtras,
    out: &Path,
) -> Result<ShotReport, GpuError> {
    let (pixels, report) = render_rgba(scene, assets, camera, res, dither, extras)?;
    let img = image::RgbaImage::from_raw(res.width, res.height, pixels)
        .ok_or_else(|| GpuError("Pixelpuffer hat falsche Größe".into()))?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| GpuError(format!("{}: {e}", dir.display())))?;
    }
    img.save(out)
        .map_err(|e| GpuError(format!("PNG {} nicht geschrieben: {e}", out.display())))?;
    Ok(report)
}

/// Messwerte des Benchmarks in Millisekunden.
#[derive(Debug, Clone)]
pub struct BenchReport {
    pub frames: u32,
    pub window: (u32, u32),
    pub avg_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
    pub adapter: String,
}

/// Rendert `frames` Bilder komplett (Szene, Palette, Blit in ein Ziel der Größe `window`) und
/// wartet nach jedem auf die GPU. Gemessen wird die Wandzeit pro Bild, ohne VSync.
pub fn bench(
    scene: &Scene,
    assets: &RenderAssets,
    camera: &FlyCamera,
    res: RenderResolution,
    dither: bool,
    frames: u32,
    window: (u32, u32),
) -> Result<BenchReport, GpuError> {
    let gpu = Gpu::new(new_instance(), None)?;
    let r = renderer(&gpu, scene, assets, res, dither, &FrameExtras::default());
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-window"),
        size: wgpu::Extent3d {
            width: window.0,
            height: window.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let blitter = Blitter::new(&gpu.device, format, r.color_view());
    let viewport = blit_viewport(res, window.0, window.1);

    let mut times = Vec::with_capacity(frames as usize);
    // Ein Aufwärmbild, damit Pipeline-Erzeugung und erste Uploads nicht mitzählen.
    for i in 0..=frames {
        let t = Instant::now();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        r.draw(&gpu.queue, &mut encoder, camera);
        blitter.draw(&mut encoder, &view, viewport);
        gpu.queue.submit([encoder.finish()]);
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| GpuError(format!("GPU-Wartezeit fehlgeschlagen: {e}")))?;
        if i > 0 {
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let n = times.len().max(1) as f64;
    Ok(BenchReport {
        frames,
        window,
        avg_ms: times.iter().sum::<f64>() / n,
        min_ms: times.iter().copied().fold(f64::INFINITY, f64::min),
        max_ms: times.iter().copied().fold(0.0, f64::max),
        adapter: gpu.adapter.get_info().name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighting::Lighting;
    use std::collections::HashSet;

    #[test]
    fn padding_rounds_up_to_256() {
        assert_eq!(padded_bytes_per_row(480), 2048);
        assert_eq!(padded_bytes_per_row(64), 256);
        assert_eq!(padded_bytes_per_row(65), 512);
    }

    #[test]
    fn unpad_keeps_only_pixel_bytes() {
        // 2x2 Pixel, Zeilen auf 12 Bytes aufgefüllt (Füllbytes 0xEE).
        let data = [
            1, 2, 3, 4, 5, 6, 7, 8, 0xEE, 0xEE, 0xEE, 0xEE, //
            9, 10, 11, 12, 13, 14, 15, 16, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let out = unpad_rows(&data, 2, 2, 12);
        assert_eq!(out, (1..=16).collect::<Vec<u8>>());
    }

    /// Ende-zu-Ende auf der GPU: Jedes Pixel des fertigen Bilds ist eine Palettenfarbe, mit und ohne
    /// Dithering. Ohne GPU-Adapter (auch kein Fallback) wird der Test übersprungen.
    #[test]
    fn rendered_image_uses_only_palette_colors() {
        let assets = RenderAssets::load(&crate::assets::assets_dir()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/test.ron");
        let map = crate::map::Map::load(&path).unwrap();
        let (meshes, _) = crate::meshing::mesh_world(&crate::bake::bake(&map));
        let mut lighting = map.lighting();
        lighting.sun_color = Lighting::outdoor().sun_color;
        let scene = Scene {
            meshes,
            lighting,
            camera: map.start_camera(),
            world: None,
            entities: Vec::new(),
            name: "test".into(),
        };
        let pal: HashSet<[u8; 3]> = assets.palette.iter().copied().collect();
        let res = RenderResolution { width: 160, height: 90 };
        for dither in [false, true] {
            let (px, _) = match render_rgba(&scene, &assets, &scene.camera, res, dither, &FrameExtras::default()) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("übersprungen, keine GPU: {e}");
                    return;
                }
            };
            let colors: HashSet<[u8; 3]> = px.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
            assert!(colors.len() > 4, "Bild ist fast einfarbig");
            for c in colors {
                assert!(pal.contains(&c), "{c:?} ist keine Palettenfarbe (dither {dither})");
            }
        }
    }
}
