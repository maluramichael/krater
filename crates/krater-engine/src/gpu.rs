//! GPU-Zugang: Instanz, Adapter, Device. Ohne passenden Adapter (z. B. in einer SSH-Session)
//! wird einmal mit `force_fallback_adapter` erneut gesucht, das wird auf stderr gemeldet.
//! `KRATER_FORCE_FALLBACK=1` überspringt die GPU und nimmt gleich den Fallback-Adapter (zum Prüfen).

use std::fmt;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// `true`, wenn nur der Fallback-Adapter (Software) gefunden wurde.
    pub fallback: bool,
}

#[derive(Debug)]
pub struct GpuError(pub String);

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GpuError {}

pub fn new_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

impl Gpu {
    /// Sucht einen Adapter (passend zur Surface, falls angegeben) und öffnet das Device.
    pub fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self, GpuError> {
        let (adapter, fallback) = pollster::block_on(request_adapter(&instance, surface))?;
        let info = adapter.get_info();
        eprintln!(
            "krater: GPU {} ({:?}, {:?}){}",
            info.name,
            info.backend,
            info.device_type,
            if fallback { " [Fallback-Adapter]" } else { "" }
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("krater"),
            // Texturgröße vom Adapter: `downlevel_defaults` erlaubt nur 2048, ein breites Fenster braucht mehr.
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| GpuError(format!("Device konnte nicht geöffnet werden: {e}")))?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            fallback,
        })
    }
}

async fn request_adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<(wgpu::Adapter, bool), GpuError> {
    let forced = std::env::var("KRATER_FORCE_FALLBACK").is_ok_and(|v| v == "1");
    let mut options = wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: forced,
        compatible_surface: surface,
        ..Default::default()
    };
    match instance.request_adapter(&options).await {
        Ok(adapter) => Ok((adapter, forced)),
        Err(e) if forced => Err(GpuError(format!("kein Fallback-Adapter: {e}"))),
        Err(first) => {
            eprintln!("krater: kein GPU-Adapter ({first}), versuche force_fallback_adapter");
            options.force_fallback_adapter = true;
            instance
                .request_adapter(&options)
                .await
                .map(|a| (a, true))
                .map_err(|e| GpuError(format!("auch kein Fallback-Adapter: {e}")))
        }
    }
}
