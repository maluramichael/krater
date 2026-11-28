//! Headless-Screenshot: Szene offscreen ins Low-Res-Ziel rendern, zurücklesen, als PNG schreiben.
//! Braucht kein Fenster und läuft auch in SSH-Sessions (notfalls auf dem Fallback-Adapter).

use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::gpu::{Gpu, GpuError, new_instance};
use crate::mesh::ChunkMeshes;
use crate::render::SceneRenderer;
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

/// Rendert `meshes` aus `camera` und speichert ein PNG in Low-Res-Größe nach `out`.
pub fn render_png(
    meshes: &ChunkMeshes,
    camera: &FlyCamera,
    res: RenderResolution,
    out: &Path,
) -> Result<ShotReport, GpuError> {
    let gpu = Gpu::new(new_instance(), None)?;
    let mut scene = SceneRenderer::new(&gpu.device, res);
    for (key, mesh) in meshes {
        scene.upload(&gpu.device, *key, mesh);
    }

    let padded = padded_bytes_per_row(res.width);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("shot-readback"),
        size: padded as u64 * res.height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let start = Instant::now();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    scene.draw(&gpu.queue, &mut encoder, camera);
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: scene.color_texture(),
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
    gpu.queue.submit([encoder.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |r| {
        let _ = tx.send(r);
    });
    gpu.device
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
    let render_time = start.elapsed();

    let img = image::RgbaImage::from_raw(res.width, res.height, pixels)
        .ok_or_else(|| GpuError("Pixelpuffer hat falsche Größe".into()))?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| GpuError(format!("{}: {e}", dir.display())))?;
    }
    img.save(out)
        .map_err(|e| GpuError(format!("PNG {} nicht geschrieben: {e}", out.display())))?;

    Ok(ShotReport {
        width: res.width,
        height: res.height,
        adapter: gpu.adapter.get_info().name,
        fallback: gpu.fallback,
        render_time,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
