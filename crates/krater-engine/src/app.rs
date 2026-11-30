//! Fensterbetrieb: winit-Fenster, wgpu-Surface, Fly-Kamera über der Szene.
//!
//! Steuerung: Linksklick fängt die Maus, danach feuert die linke Maustaste, die rechte zündet alle
//! Haftladungen. 1 bis 4 oder Mausrad wählen die Waffe. WASD laufen, Leertaste springen, C oder Strg
//! ducken, Shift sprinten. F1 schaltet auf die Fly-Kamera (Debug, Leertaste hoch, C runter, Shift
//! schneller) und zurück, F2 schaltet das Dithering, F3 die FPS-Anzeige, F11 Vollbild. E sprengt einen
//! 2-m-Krater an der Blickposition, Q einen 4-m-Krater. Escape beendet.
//! Mit `Options::demo` steuert das Skript aus `demo` Kamera und Waffen 30 s lang, misst Bildzeiten und
//! speichert Screenshots, danach schließt das Fenster.
//! Spiel und Waffen laufen im festen 60-Hz-Takt, die Kamera wird zwischen den Ticks interpoliert.

use crate::assets::RenderAssets;
use crate::audio::Audio;
use crate::camera::FlyCamera;
use crate::config::RenderResolution;
use crate::demo::{self, Phase};
use crate::game::{Game, GameInput};
use crate::gpu::{Gpu, new_instance};
use crate::player::{EYE_STANDING, FixedStep, Player, PlayerInput};
use crate::records;
use crate::render::{Blitter, SceneRenderer, blit_viewport};
use crate::scene::{REMESH_BUDGET, Scene};
use crate::weapons::{WeaponInput, WeaponKind};
use glam::Vec3;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

const FLY_SPEED: f32 = 8.0;
const FAST_FACTOR: f32 = 4.0;
const MOUSE_DEG_PER_PIXEL: f32 = 0.12;

/// Schalter für den Fensterbetrieb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub dither: bool,
    /// `false` zeigt Bilder ohne Warten auf den Bildschirm an (zum Messen der fps).
    pub vsync: bool,
    /// Demo-Lauf, Screenshots in diesen Ordner.
    pub demo: Option<PathBuf>,
}

/// Laufender Demo-Lauf im Fenster.
struct DemoRun {
    dir: PathBuf,
    start_yaw: f32,
    next_shot: usize,
    stats: demo::Stats,
    /// Nach einem Screenshot (Readback wartet auf die GPU) das nächste Bild nicht mitzählen.
    skip_frame: bool,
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
    /// Spiel mit Welt, Spieler und Waffen; ohne Welt gibt es nur die Fly-Kamera.
    game: Option<Game>,
    /// Ton, `None` ohne Audiogerät oder ohne Sounddateien.
    audio: Option<Audio>,
    craters: u32,
    palette: [[u8; 3]; 64],
    /// Linke Maustaste gehalten (bei gefangener Maus).
    fire: bool,
    /// Bis zum nächsten Tick gesammelt: Zünden, Waffenwahl, Mausrad.
    pending: WeaponInput,
    /// Augenpunkt vor dem letzten Tick, für die Interpolation.
    prev_eye: Vec3,
    step: FixedStep,
    fly: bool,
    last_frame: Instant,
    fps_window: Instant,
    fps_frames: u32,
    /// Zuletzt gemessene fps, für F3.
    fps: f32,
    show_fps: bool,
    demo: Option<DemoRun>,
    /// Demo fertig: Fenster schließen.
    done: bool,
    /// Zeit dieses Laufs schon mit der Bestzeit verglichen.
    recorded: bool,
}

impl State {
    fn new(
        event_loop: &ActiveEventLoop,
        scene_data: &Scene,
        assets: &RenderAssets,
        res: RenderResolution,
        options: &Options,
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
            .get_default_config(
                &gpu.adapter,
                fit(&gpu.device, size.width),
                fit(&gpu.device, size.height),
            )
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
        // Die Welt gehört ab hier dem Fenster (veränderbar für Krater); geteilt wird sie sonst nicht.
        let mut game = scene_data.new_game();
        if let Some(g) = game.as_mut().filter(|_| options.demo.is_none()) {
            g.best = records::default_path().and_then(|p| records::best(&p, &scene_data.name));
        }
        let demo = match (&options.demo, game.as_mut()) {
            (Some(dir), Some(g)) => {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                demo::prepare(g);
                Some(DemoRun {
                    dir: dir.clone(),
                    start_yaw: scene_data.camera.yaw,
                    next_shot: 0,
                    stats: demo::Stats::default(),
                    skip_frame: true,
                })
            }
            (Some(_), None) => return Err("--demo braucht eine Karte mit Welt".into()),
            _ => None,
        };
        let audio = match Audio::new(&crate::assets::assets_dir().join("sounds")) {
            Ok(a) => Some(a),
            Err(e) => {
                eprintln!("krater: ohne Ton ({e})");
                None
            }
        };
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
            game,
            audio,
            craters: 0,
            palette: assets.palette,
            fire: false,
            pending: WeaponInput::default(),
            prev_eye: scene_data.spawn_player().eye(),
            step: FixedStep::default(),
            fly: scene_data.world.is_none(),
            last_frame: now,
            fps_window: now,
            fps_frames: 0,
            fps: 0.0,
            show_fps: false,
            demo,
            done: false,
            recorded: false,
        })
    }

    /// Karte neu laden: frische Welt, Spieler am Spawn, alle Meshes neu. Die Bestzeit bleibt.
    fn restart(&mut self, scene_data: &Scene, camera: &mut FlyCamera) {
        if self.demo.is_some() {
            return;
        }
        let best = self.game.as_ref().and_then(|g| g.best);
        self.scene.clear_meshes();
        for (key, mesh) in &scene_data.meshes {
            self.scene.upload(&self.gpu.device, *key, mesh);
        }
        self.game = scene_data.new_game();
        if let Some(g) = self.game.as_mut() {
            g.best = best;
            g.notify("NEUSTART");
        }
        *camera = scene_data.camera;
        self.prev_eye = scene_data.spawn_player().eye();
        self.step = FixedStep::default();
        self.fire = false;
        self.pending = WeaponInput::default();
        self.recorded = false;
    }

    /// Sind alle Ziele gefallen, die Zeit einmal mit der Bestzeit vergleichen und speichern.
    fn record_finish(&mut self, map: &str) {
        if self.recorded || self.demo.is_some() {
            return;
        }
        let Some(game) = self.game.as_mut() else {
            return;
        };
        let Some(time) = game.finished else {
            return;
        };
        self.recorded = true;
        let Some(path) = records::default_path() else {
            return;
        };
        match records::submit(&path, map, time) {
            Ok((best, new)) => {
                game.best = Some(best);
                if new {
                    game.notice = Some((format!("NEUE BESTZEIT {}", crate::objectives::clock(best)), 8.0));
                }
            }
            Err(e) => eprintln!("krater: Bestzeit {}: {e}", path.display()),
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            self.config.width = fit(&self.gpu.device, size.width);
            self.config.height = fit(&self.gpu.device, size.height);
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
        let Some(game) = self.game.as_mut() else {
            return;
        };
        self.fly = !self.fly;
        if !self.fly {
            game.player = Player::new(camera.position - Vec3::Y * EYE_STANDING);
            self.prev_eye = game.player.eye();
            self.step = FixedStep::default();
        }
    }

    /// Krater an der Blickposition: Sichtstrahl bis 200 m, getroffene Stelle sprengen.
    fn blast(&mut self, camera: &FlyCamera, radius: f32) {
        let Some(game) = self.game.as_mut() else {
            return;
        };
        let Some(hit) = game.world.raycast(camera.position, camera.forward(), 200.0) else {
            return;
        };
        self.craters += 1;
        game.carve(hit, radius, 1_000_000 + self.craters);
    }

    /// Im Demo-Lauf zu den Zeitpunkten aus `demo::SHOTS` das Low-Res-Bild speichern.
    fn demo_shot(&mut self) {
        let (Some(d), Some(g)) = (self.demo.as_mut(), self.game.as_ref()) else {
            return;
        };
        let Some(&at) = demo::SHOTS.get(d.next_shot) else {
            return;
        };
        if g.time() < at {
            return;
        }
        d.next_shot += 1;
        d.skip_frame = true;
        let res = self.scene.resolution();
        let path = d
            .dir
            .join(format!("demo-{}-{}.png", d.next_shot, Phase::at(g.time()).name()));
        let saved = crate::shot::read_texture(&self.gpu.device, &self.gpu.queue, self.scene.color_texture(), res)
            .map_err(|e| e.to_string())
            .and_then(|px| {
                image::RgbaImage::from_raw(res.width, res.height, px)
                    .ok_or_else(|| "Bildgröße passt nicht".to_string())?
                    .save(&path)
                    .map_err(|e| e.to_string())
            });
        match saved {
            Ok(()) => println!("krater: {} geschrieben", path.display()),
            Err(e) => eprintln!("krater: Screenshot {}: {e}", path.display()),
        }
    }

    /// Neu-Meshen im Zeitbudget und hochladen.
    fn remesh_step(&mut self) {
        let Some(game) = self.game.as_mut() else {
            return;
        };
        if game.remesh.is_empty() {
            return;
        }
        for (key, mesh) in game.remesh.process(&game.world, REMESH_BUDGET) {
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
        let mut input = GameInput {
            player: PlayerInput {
                forward: axis(KeyCode::KeyW, KeyCode::KeyS),
                right: axis(KeyCode::KeyD, KeyCode::KeyA),
                jump: key(KeyCode::Space),
                crouch: down,
                sprint: key(KeyCode::ShiftLeft),
                yaw: camera.yaw,
            },
            pitch: camera.pitch,
            weapon: WeaponInput {
                fire: self.fire,
                ..self.pending
            },
        };
        if let (Some(d), Some(game)) = (self.demo.as_mut(), self.game.as_ref()) {
            let phase = Phase::at(game.time());
            if !std::mem::take(&mut d.skip_frame) {
                d.stats.frame(phase, dt * 1000.0);
            }
            input = demo::step(game.time(), d.start_yaw);
            camera.yaw = input.player.yaw;
            camera.pitch = input.pitch;
            if game.time() >= demo::DEMO_SECONDS && !self.done {
                println!(
                    "krater: Demo {} s auf {}",
                    demo::DEMO_SECONDS,
                    self.gpu.adapter.get_info().name
                );
                for line in d.stats.report() {
                    println!("krater:   {line}");
                }
                self.done = true;
            }
        }
        match (self.game.as_mut(), self.fly) {
            (Some(game), false) => {
                for _ in 0..self.step.advance(dt) {
                    if let Some(d) = &self.demo {
                        input = demo::step(game.time(), d.start_yaw);
                    }
                    self.prev_eye = game.player.eye();
                    game.tick(&input, None);
                    // Einmalige Eingaben (Zünden, Wahl, Mausrad) nur im ersten Tick.
                    self.pending = WeaponInput::default();
                    input.weapon = WeaponInput {
                        fire: self.fire,
                        ..Default::default()
                    };
                }
                camera.position = self.prev_eye.lerp(game.player.eye(), self.step.alpha());
            }
            (game, _) => {
                if let Some(game) = game {
                    for _ in 0..self.step.advance(dt) {
                        game.tick(&input, Some(camera));
                        self.pending = WeaponInput::default();
                        input.weapon = WeaponInput {
                            fire: self.fire,
                            ..Default::default()
                        };
                    }
                }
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

        if let Some(game) = self.game.as_mut() {
            let sounds = game.take_sounds();
            if let Some(audio) = self.audio.as_mut() {
                audio.set_listener(camera.position, camera.yaw, camera.pitch);
                audio.play(&sounds);
                audio.drill(game.weapons.drilling().then(|| camera.position + camera.forward()));
            }
        }

        self.fps_frames += 1;
        let elapsed = now - self.fps_window;
        if elapsed >= Duration::from_secs(1) {
            let fps = self.fps_frames as f32 / elapsed.as_secs_f32();
            self.fps = fps;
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
            if let Some(g) = self.game.as_ref().filter(|g| !g.remesh.is_empty()) {
                self.window
                    .set_title(&format!("{}  remesh {}", self.window.title(), g.remesh.len()));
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
        let remesh = Instant::now();
        self.remesh_step();
        if let (Some(d), Some(g)) = (self.demo.as_mut(), self.game.as_ref()) {
            d.stats
                .remesh(Phase::at(g.time()), remesh.elapsed().as_secs_f32() * 1000.0);
        }
        let camera = &self.game.as_ref().map_or(*camera, |g| g.shaken(camera));
        if let Some(game) = &self.game {
            let size = (self.scene.resolution().width, self.scene.resolution().height);
            let mut extras = game.extras(camera, true, size, &self.palette);
            if self.show_fps
                && let Some(hud) = extras.hud.as_mut()
            {
                let text = format!("{:.0} FPS", self.fps);
                crate::font::draw_text(hud, 4, 4, &text, self.palette[3 * 8 + 7], self.palette[6 * 8]);
            }
            self.scene.set_extras(&self.gpu.device, &self.gpu.queue, &extras);
        }
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.scene.draw(&self.gpu.queue, &mut encoder, camera);
        let viewport = blit_viewport(self.scene.resolution(), self.config.width, self.config.height);
        self.blitter.draw(&mut encoder, &view, viewport);
        self.gpu.queue.submit([encoder.finish()]);
        self.demo_shot();
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(event_loop, &self.scene, &self.assets, self.res, &self.options) {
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
                state.fire = false;
                state.set_grab(false);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !state.grabbed => state.set_grab(true),
            WindowEvent::MouseInput { state: s, button, .. } if state.grabbed => match (button, s) {
                (MouseButton::Left, ElementState::Pressed) => state.fire = true,
                (MouseButton::Left, ElementState::Released) => state.fire = false,
                (MouseButton::Right, ElementState::Pressed) => state.pending.detonate = true,
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                if steps.abs() >= 0.5 {
                    state.pending.cycle -= steps.signum() as i32;
                }
            }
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
                        let pick = match code {
                            KeyCode::Digit1 => Some(WeaponKind::Sturmgewehr),
                            KeyCode::Digit2 => Some(WeaponKind::Raketenwerfer),
                            KeyCode::Digit3 => Some(WeaponKind::Haftladung),
                            KeyCode::Digit4 => Some(WeaponKind::Bohrer),
                            _ => None,
                        };
                        if pick.is_some() {
                            state.pending.select = pick;
                        }
                        if code == KeyCode::F1 && !event.repeat {
                            state.toggle_fly(&self.camera);
                        }
                        if code == KeyCode::F2 && !event.repeat {
                            let on = !state.scene.dither();
                            state.scene.set_dither(on);
                        }
                        if code == KeyCode::KeyR && !event.repeat {
                            state.restart(&self.scene, &mut self.camera);
                        }
                        if code == KeyCode::F3 && !event.repeat {
                            state.show_fps = !state.show_fps;
                        }
                        if code == KeyCode::F11 && !event.repeat {
                            let full = state.window.fullscreen().is_some();
                            state
                                .window
                                .set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
                        }
                        if code == KeyCode::Escape && !event.repeat {
                            event_loop.exit();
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
                state.record_finish(&self.scene.name);
                state.render(&self.camera);
                if state.done {
                    event_loop.exit();
                }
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

/// Fensterseite für die Surface: mindestens 1, höchstens die größte Texturseite des Devices. Ist das
/// Fenster größer (schwacher Adapter, Software-Fallback), skaliert das System das Bild, statt dass
/// `Surface::configure` abbricht.
fn fit(device: &wgpu::Device, side: u32) -> u32 {
    side.clamp(1, device.limits().max_texture_dimension_2d)
}
