use std::time::{Duration, Instant};

use super::{Demo, Result, SIZE, world};
use glam::Vec2;
use glutin::{
    config::ConfigTemplateBuilder,
    context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext, Version},
    display::GetGlDisplay,
    prelude::*,
    surface::{Surface, SwapInterval, WindowSurface},
};
use glutin_winit::{DisplayBuilder, GlWindow};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    raw_window_handle::HasWindowHandle,
    window::{Window, WindowId},
};

// The watch is analytic. Skip missed ticks in one step and keep deadlines
// anchored to the start, even when a frame takes longer than its budget.
fn tick(elapsed: Duration, rate: u32) -> (f32, Duration) {
    let frame = elapsed.as_nanos() * rate as u128 / 1_000_000_000;
    let next = ((frame + 1) * 1_000_000_000).div_ceil(rate as u128);
    (
        frame as f32 / rate as f32,
        Duration::from_nanos(next as u64),
    )
}

enum Drag {
    Orbit,
    Pan,
    Cut,
    Swipe(Vec2),
    Paint(Option<Vec2>),
}

struct View {
    demo: Demo,
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    window: Window,
    studio: bool,
    cursor: Option<PhysicalPosition<f64>>,
    dragging: Option<(MouseButton, Drag)>,
    shift: bool,
    start: Instant,
    next: Instant,
    drawn: u32,
    sample: (Instant, u32),
}

impl View {
    fn open(events: &ActiveEventLoop) -> Result<Self> {
        let attrs = Window::default_attributes()
            .with_title("Lohko | Watch")
            .with_inner_size(PhysicalSize::new(SIZE.0 as u32, SIZE.1 as u32));
        let template = ConfigTemplateBuilder::new().with_depth_size(24);
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(events, template, |configs| {
                configs
                    .max_by_key(|c| match c.num_samples() {
                        n @ 1..=4 => n,
                        _ => 0,
                    })
                    .expect("no GL configuration")
            })?;
        let window = window.ok_or("no window")?;
        let display = config.display();
        let attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .build(Some(window.window_handle()?.as_raw()));
        let surface = window.build_surface_attributes(Default::default())?;
        // SAFETY: the window outlives the surface and its current context.
        let (context, surface, gl) = unsafe {
            let surface = display.create_window_surface(&config, &surface)?;
            let context = display
                .create_context(&config, &attributes)?
                .make_current(&surface)?;
            let gl =
                glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name));
            (context, surface, gl)
        };
        // One clock: the requested rate, or as fast as the driver allows.
        if let Err(error) = surface.set_swap_interval(&context, SwapInterval::DontWait) {
            eprintln!("Driver controls presentation: {error}");
        }
        let demo = Demo::new(gl, true)?;
        let start = Instant::now();
        Ok(Self {
            demo,
            context,
            surface,
            window,
            studio: true,
            cursor: None,
            dragging: None,
            shift: false,
            start,
            next: start,
            drawn: 0,
            sample: (start, 0),
        })
    }

    fn draw(&mut self, rate: Option<u32>) -> Result<()> {
        let now = Instant::now();
        if now < self.next {
            return Ok(());
        }
        let elapsed = now - self.start;
        let time = match rate {
            Some(hz) => {
                let (seconds, next) = tick(elapsed, hz);
                self.next = self.start + next;
                seconds
            }
            None => elapsed.as_secs_f32(),
        };
        let size = self.window.inner_size();
        let size = (size.width as i32, size.height as i32);
        let pass = self.demo.frame(size, time);
        self.demo.renderer.draw(&pass, size, 1.);
        self.window.pre_present_notify();
        self.surface.swap_buffers(&self.context)?;
        self.drawn += 1;
        let (since, frames) = self.sample;
        let end = Instant::now();
        if end - since >= Duration::from_secs(1) {
            let fps = (self.drawn - frames) as f32 / (end - since).as_secs_f32();
            let tool = if self.demo.ad {
                "Live ad"
            } else if self.demo.pose.torch {
                "Torch on • left drag to engrave • T to orbit"
            } else {
                "Right drag to cut • Shift + swipe • X section • G gears • E open • T torch"
            };
            let shading = match &self.demo.watch {
                super::Watch::Native(watch) if watch.voxels => "B surface | ",
                super::Watch::Native(watch) if watch.flat_shading() => {
                    "B cubes • Flat • N for smooth | "
                }
                super::Watch::Native(_) => "B cubes • Smooth • N for flat | ",
                _ => "",
            };
            let grid = match &self.demo.watch {
                super::Watch::Native(watch) if watch.voxels && watch.grid => {
                    "Cube wires • V solid | "
                }
                super::Watch::Native(watch) if watch.voxels => "Solid voxels • V wires | ",
                super::Watch::Native(watch) if watch.grid => "Grid on • V to hide | ",
                super::Watch::Native(_) => "V grid | ",
                _ => "",
            };
            let morph = match &self.demo.watch {
                super::Watch::Native(watch) if watch.morph => "H morph on | ",
                super::Watch::Native(_) => "H morph | ",
                _ => "",
            };
            self.window.set_title(&format!(
                "Lohko | {fps:.1} fps | {grid}{morph}{shading}{tool}"
            ));
            self.sample = (end, self.drawn);
        }
        Ok(())
    }

    fn visible(&self) -> bool {
        let size = self.window.inner_size();
        size.width > 0 && size.height > 0
    }
}

struct Shell {
    mode: String,
    voxels: bool,
    grid: bool,
    view: Option<View>,
    rate: Option<u32>,
    frames: Option<u32>,
    result: Result<()>,
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.view.is_none() {
            match View::open(events) {
                Ok(mut v) => {
                    super::preset(&mut v.demo, &self.mode);
                    if self.voxels {
                        v.demo.toggle_voxels();
                    }
                    if self.grid {
                        v.demo.toggle_grid();
                    }
                    if v.demo.ad {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default();
                        v.demo.start_hour = (now.as_secs_f64() / 3600.).rem_euclid(24.);
                    }
                    self.view = Some(v)
                }
                Err(err) => {
                    self.result = Err(err);
                    events.exit();
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(view) = &self.view else {
            return;
        };
        if !view.visible() {
            events.set_control_flow(ControlFlow::Wait);
        } else if Instant::now() < view.next {
            events.set_control_flow(ControlFlow::WaitUntil(view.next));
        } else {
            events.set_control_flow(ControlFlow::Wait);
            view.window.request_redraw();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::ModifiersChanged(mods) => view.shift = mods.state().shift_key(),
            WindowEvent::MouseInput { button, state, .. } if !view.demo.ad => {
                if state == ElementState::Pressed {
                    let drag = match button {
                        MouseButton::Left if view.shift => Drag::Swipe(Vec2::ZERO),
                        MouseButton::Left if view.demo.pose.torch => {
                            let point = view.demo.pose.tip;
                            if let Some(at) = point {
                                view.demo
                                    .watch
                                    .burn(at, at, view.demo.time, view.demo.pose.cut);
                            }
                            Drag::Paint(point)
                        }
                        MouseButton::Left => Drag::Orbit,
                        MouseButton::Middle => Drag::Pan,
                        MouseButton::Right => {
                            view.demo.slide = false;
                            Drag::Cut
                        }
                        _ => return,
                    };
                    view.demo.orbit();
                    view.dragging = Some((button, drag));
                } else if view.dragging.as_ref().is_some_and(|(b, _)| *b == button)
                    && let Some((_, Drag::Swipe(delta))) = view.dragging.take()
                {
                    view.demo.swipe(delta);
                }
            }
            WindowEvent::CursorMoved { position, .. } if !view.demo.ad => {
                let size = view.window.inner_size();
                let height = size.height.max(1) as f32;
                let uv = Vec2::new(
                    position.x as f32 / size.width.max(1) as f32,
                    1. - position.y as f32 / height,
                );
                let d = &mut view.demo;
                if d.pose.torch {
                    d.pose.tip = d.point(uv);
                }
                if let Some(last) = view.cursor.replace(position)
                    && let Some((_, drag)) = &mut view.dragging
                {
                    let delta =
                        Vec2::new((position.x - last.x) as f32, (position.y - last.y) as f32);
                    let logical = delta / view.window.scale_factor() as f32;
                    match drag {
                        Drag::Orbit => d.orbit().drag(logical.x, logical.y),
                        Drag::Pan => d.orbit().pan(delta, height),
                        Drag::Swipe(moved) => *moved += logical,
                        Drag::Cut => {
                            d.pose.cut = (d.pose.cut
                                + delta.x * 0.62 * d.orbit().camera.distance / height)
                                .clamp(world::OPEN, world::CLOSED)
                        }
                        Drag::Paint(last) => {
                            if let Some(at) = d.pose.tip {
                                d.watch.burn(last.unwrap_or(at), at, d.time, d.pose.cut);
                            }
                            *last = d.pose.tip;
                        }
                    }
                }
            }
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => {
                view.cursor = None;
                view.dragging = None;
                view.demo.pose.tip = None;
                view.shift = false;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.y / (40. * view.window.scale_factor())) as f32
                    }
                };
                if steps != 0. {
                    view.demo.orbit().zoom(steps);
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                let renderer = &mut view.demo.renderer;
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Escape) => events.exit(),
                    PhysicalKey::Code(KeyCode::KeyE) => {
                        view.dragging = None;
                        view.demo.lift(!view.demo.open);
                    }
                    PhysicalKey::Code(KeyCode::KeyX) => {
                        view.dragging = None;
                        view.demo.section();
                    }
                    PhysicalKey::Code(KeyCode::KeyG) => {
                        view.dragging = None;
                        view.demo.gears();
                    }
                    PhysicalKey::Code(KeyCode::KeyT) => {
                        view.dragging = None;
                        view.demo.orbit();
                        view.demo.pose.torch = !view.demo.pose.torch;
                        view.demo.pose.tip = None;
                    }
                    PhysicalKey::Code(KeyCode::KeyR) => {
                        view.dragging = None;
                        view.demo.ad = false;
                        view.demo.reset();
                    }
                    PhysicalKey::Code(KeyCode::KeyH) => view.demo.toggle_morph(),
                    PhysicalKey::Code(KeyCode::KeyB) => view.demo.toggle_voxels(),
                    PhysicalKey::Code(KeyCode::KeyV) => view.demo.toggle_grid(),
                    PhysicalKey::Code(KeyCode::KeyN) => {
                        if let super::Watch::Native(watch) = &mut view.demo.watch {
                            watch.toggle_normals(renderer);
                        }
                    }
                    PhysicalKey::Code(KeyCode::KeyF) => {
                        if let super::Watch::Native(watch) = &mut view.demo.watch {
                            watch.toggle_finish(renderer);
                        }
                    }
                    PhysicalKey::Code(KeyCode::KeyM) => {
                        renderer.mirror = renderer.mirror.is_none().then_some(world::MIRROR)
                    }
                    PhysicalKey::Code(KeyCode::KeyS) => {
                        view.studio = !view.studio;
                        self.result = renderer.set_studio(view.studio).map_err(Into::into);
                    }
                    _ => {}
                }
            }
            WindowEvent::Resized(_) => view.window.resize_surface(&view.surface, &view.context),
            WindowEvent::RedrawRequested if view.visible() => {
                self.result = view.draw(self.rate);
                if self.frames == Some(view.drawn) {
                    println!(
                        "{} frames in {:.3} s",
                        view.drawn,
                        view.start.elapsed().as_secs_f64()
                    );
                    events.exit();
                }
            }
            _ => {}
        }
        if self.result.is_err() {
            events.exit();
        }
    }
}

pub fn run(
    rate: Option<u32>,
    frames: Option<u32>,
    mode: String,
    voxels: bool,
    grid: bool,
) -> Result<()> {
    let mut shell = Shell {
        mode,
        voxels,
        grid,
        view: None,
        rate,
        frames,
        result: Ok(()),
    };
    EventLoop::new()?.run_app(&mut shell)?;
    shell.result
}

#[test]
fn deadlines_do_not_drift_or_catch_up_in_bursts() {
    let (_, first) = tick(Duration::ZERO, 60);
    assert_eq!(first, Duration::from_nanos(16_666_667));
    assert_eq!(tick(first, 60).0, 1. / 60.);
    let (time, next) = tick(Duration::from_millis(995), 60);
    assert_eq!(time, 59. / 60.);
    assert_eq!(next, Duration::from_secs(1));
}
