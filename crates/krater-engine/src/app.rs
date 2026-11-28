//! Fensterbetrieb: winit-Fenster, wgpu-Surface, Fly-Kamera über der Szene.
//!
//! Steuerung: Linksklick fängt die Maus, WASD laufen, Leertaste springen, C oder Strg ducken,
//! Shift sprinten. F1 schaltet auf die Fly-Kamera (Debug, Leertaste hoch, C runter, Shift schneller)
//! und zurück, F2 schaltet das Dithering. E sprengt einen 2-m-Krater an der Blickposition, Q einen 4-m-Krater. Escape gibt die Maus frei, ein zweites Escape beendet.
//! Der Spieler läuft im festen 60-Hz-Takt, die Kamera wird zwischen den Ticks interpoliert.

use crate::assets::RenderAssets;
use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::crater::RemeshQueue;
use crate::gpu::{Gpu, new_instance};
use crate::player::{EYE_STANDING, FixedStep, Player, PlayerInput, TICK};
use crate::render::{Blitter, SceneRenderer, blit_viewport};
use crate::scene::{REMESH_BUDGET, Scene};
use crate::world::World;
use glam::Vec3;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

const FLY_SPEED: f32 = 8.0;
const FAST_FACTOR: f32 = 4.0;
const MOUSE_DEG_PER_PIXEL: f32 = 0.12;

/// Schalter für den Fensterbetrieb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub dither: bool,
    /// `false` zeigt Bilder ohne Warten auf den Bildschirm an (zum Messen der fps).
    pub vsync: bool,
}

/// Öffnet das Fenster und läuft, bis es geschlossen wird. Die Kamera startet bei `scene.camera`.
pub fn run(
    scene: Scene,
    assets: RenderAssets,
    res: RenderResolution,
    options: Options,
) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        camera: scene.camera,
        scene,
        assets,
        res,
        options,
        state: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    match app.error {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}

struct App {
    scene: Scene,
    assets: RenderAssets,
    camera: FlyCamera,
    res: RenderResolution,
    options: Options,
    state: Option<State>,
    error: Option<String>,
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    scene: SceneRenderer,
    blitter: Blitter,
    keys: HashSet<KeyCode>,
    grabbed: bool,
    /// Welt für den Spieler; ohne Welt gibt es nur die Fly-Kamera.
    world: Option<World>,
    remesh: RemeshQueue,
    craters: u32,
    player: Player,
    /// Augenpunkt vor dem letzten Tick, für die Interpolation.
    prev_eye: Vec3,
    step: FixedStep,
    fly: bool,
    last_frame: Instant,
    fps_window: Instant,
    fps_frames: u32,
}

impl State {
    fn new(
        event_loop: &ActiveEventLoop,
        scene_data: &Scene,
        assets: &RenderAssets,
        res: RenderResolution,
        options: Options,
    ) -> Result<Self, String> {
        let attrs = Window::default_attributes()
            .with_title("krater")
            .with_inner_size(PhysicalSize::new(res.width * 3, res.height * 3));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = new_instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = Gpu::new(instance, Some(&surface)).map_err(|e| e.to_string())?;

        let size = window.inner_size();
        let caps = surface.get_capabilities(&gpu.adapter);
        // Ohne sRGB bevorzugt: Das Low-Res-Bild enthält schon die sRGB-Bytes der Palette.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or("Surface passt zu keinem Format des Adapters")?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("Surface wird vom Adapter nicht unterstützt")?;
        config.format = format;
        config.present_mode = if options.vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        surface.configure(&gpu.device, &config);

        let mut scene = SceneRenderer::new(&gpu.device, &gpu.queue, res, assets);
        for (key, mesh) in &scene_data.meshes {
            scene.upload(&gpu.device, *key, mesh);
        }
        scene.set_lighting(scene_data.lighting.clone());
        scene.set_dither(options.dither);
        let blitter = Blitter::new(&gpu.device, format, scene.color_view());
        let player = scene_data.spawn_player();
        let now = Instant::now();
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            scene,
            blitter,
            keys: HashSet::new(),
            grabbed: false,
            // Die Welt gehört ab hier dem Fenster (veränderbar für Krater); geteilt wird sie sonst nicht.
            world: scene_data.world.as_ref().map(|w| (**w).clone()),
            remesh: RemeshQueue::default(),
            craters: 0,
            prev_eye: player.eye(),
            player,
            step: FixedStep::default(),
            fly: scene_data.world.is_none(),
            last_frame: now,
            fps_window: now,
            fps_frames: 0,
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    fn set_grab(&mut self, grab: bool) {
        if grab {
            let ok = self
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok();
            self.window.set_cursor_visible(!ok);
            self.grabbed = ok;
        } else {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
            self.window.set_cursor_visible(true);
            self.grabbed = false;
        }
    }

    /// F1: zwischen Gehen und Fly-Kamera wechseln. Beim Zurückwechseln landet der Spieler unter der Kamera.
    fn toggle_fly(&mut self, camera: &FlyCamera) {
        if self.world.is_none() {
            return;
        }
        self.fly = !self.fly;
        if !self.fly {
            self.player = Player::new(camera.position - Vec3::Y * EYE_STANDING);
            self.prev_eye = self.player.eye();
            self.step = FixedStep::default();
        }
    }

    /// Krater an der Blickposition: Sichtstrahl bis 200 m, getroffene Stelle sprengen.
    fn blast(&mut self, camera: &FlyCamera, radius: f32) {
        let Some(world) = self.world.as_mut() else {
            return;
        };
        let Some(hit) = world.raycast(camera.position, camera.forward(), 200.0) else {
            return;
        };
        self.craters += 1;
        let r = world.carve(hit, radius, self.craters);
        self.remesh.push(r.dirty);
    }

    /// Neu-Meshen im Zeitbudget und hochladen.
    fn remesh_step(&mut self) {
        let Some(world) = self.world.as_ref() else {
            return;
        };
        if self.remesh.is_empty() {
            return;
        }
        for (key, mesh) in self.remesh.process(world, REMESH_BUDGET) {
            self.scene.upload(&self.gpu.device, key, &mesh);
        }
    }

    fn update(&mut self, camera: &mut FlyCamera) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.25);
        self.last_frame = now;

        let key = |k: KeyCode| self.keys.contains(&k);
        let axis = |pos: KeyCode, neg: KeyCode| key(pos) as i32 as f32 - key(neg) as i32 as f32;
        let down = key(KeyCode::KeyC) || key(KeyCode::ControlLeft);
        match (&self.world, self.fly) {
            (Some(world), false) => {
                let input = PlayerInput {
                    forward: axis(KeyCode::KeyW, KeyCode::KeyS),
                    right: axis(KeyCode::KeyD, KeyCode::KeyA),
                    jump: key(KeyCode::Space),
                    crouch: down,
                    sprint: key(KeyCode::ShiftLeft),
                    yaw: camera.yaw,
                };
                for _ in 0..self.step.advance(dt) {
                    self.prev_eye = self.player.eye();
                    self.player.tick(world, &input, TICK);
                }
                camera.position = self.prev_eye.lerp(self.player.eye(), self.step.alpha());
            }
            _ => {
                let local = Vec3::new(
                    axis(KeyCode::KeyD, KeyCode::KeyA),
                    key(KeyCode::Space) as i32 as f32 - down as i32 as f32,
                    axis(KeyCode::KeyW, KeyCode::KeyS),
                );
                let speed = if key(KeyCode::ShiftLeft) {
                    FLY_SPEED * FAST_FACTOR
                } else {
                    FLY_SPEED
                };
                camera.fly(local, speed, dt);
            }
        }

        self.fps_frames += 1;
        let elapsed = now - self.fps_window;
        if elapsed >= Duration::from_secs(1) {
            let fps = self.fps_frames as f32 / elapsed.as_secs_f32();
            let p = camera.position;
            self.window.set_title(&format!(
                "krater  {fps:.0} fps  {:.2} ms  {}  cam {:.1},{:.1},{:.1},{:.0},{:.0}{}",
                1000.0 / fps.max(1e-3),
                if self.fly { "fliegen" } else { "gehen" },
                p.x,
                p.y,
                p.z,
                camera.yaw,
                camera.pitch,
                if self.scene.dither() { "  dither" } else { "" }
            ));
            if !self.remesh.is_empty() {
                self.window
                    .set_title(&format!("{}  remesh {}", self.window.title(), self.remesh.len()));
            }
            self.fps_frames = 0;
            self.fps_window = now;
        }
    }

    fn render(&mut self, camera: &FlyCamera) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                self.surface.configure(&self.gpu.device, &self.config);
                f
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        self.remesh_step();
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.scene.draw(&self.gpu.queue, &mut encoder, camera);
        let viewport = blit_viewport(self.scene.resolution(), self.config.width, self.config.height);
        self.blitter.draw(&mut encoder, &view, viewport);
        self.gpu.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(event_loop, &self.scene, &self.assets, self.res, self.options) {
            Ok(s) => self.state = Some(s),
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.resize(size),
            WindowEvent::Focused(false) => {
                state.keys.clear();
                state.set_grab(false);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !state.grabbed => state.set_grab(true),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                match event.state {
                    ElementState::Pressed => {
                        if code == KeyCode::KeyE && !event.repeat {
                            state.blast(&self.camera, 2.0);
                        }
                        if code == KeyCode::KeyQ && !event.repeat {
                            state.blast(&self.camera, 4.0);
                        }
                        if code == KeyCode::F1 && !event.repeat {
                            state.toggle_fly(&self.camera);
                        }
                        if code == KeyCode::F2 && !event.repeat {
                            let on = !state.scene.dither();
                            state.scene.set_dither(on);
                        }
                        if code == KeyCode::Escape && !event.repeat {
                            if state.grabbed {
                                state.set_grab(false);
                            } else {
                                event_loop.exit();
                            }
                        }
                        state.keys.insert(code);
                    }
                    ElementState::Released => {
                        state.keys.remove(&code);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                state.update(&mut self.camera);
                state.render(&self.camera);
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (self.state.as_ref(), event)
            && state.grabbed
        {
            self.camera
                .apply_mouse(delta.0 as f32, delta.1 as f32, MOUSE_DEG_PER_PIXEL);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_ref() {
            state.window.request_redraw();
        }
    }
}
