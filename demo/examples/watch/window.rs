use std::time::{Duration, Instant};

use super::{Demo, Result, SIZE, world};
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

struct View {
    demo: Demo,
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    window: Window,
    studio: bool,
    cursor: Option<PhysicalPosition<f64>>,
    dragging: bool,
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
        let demo = Demo::new(gl)?;
        let start = Instant::now();
        Ok(Self {
            demo,
            context,
            surface,
            window,
            studio: true,
            cursor: None,
            dragging: false,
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
            self.window
                .set_title(&format!("Lohko | Watch | {fps:.1} fps"));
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
    view: Option<View>,
    rate: Option<u32>,
    frames: Option<u32>,
    result: Result<()>,
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.view.is_none() {
            match View::open(events) {
                Ok(v) => self.view = Some(v),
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
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                view.dragging = state == ElementState::Pressed;
                if view.dragging {
                    view.demo.orbit();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(last) = view.cursor.replace(position)
                    && view.dragging
                {
                    let scale = view.window.scale_factor();
                    view.demo.orbit().drag(
                        ((position.x - last.x) / scale) as f32,
                        ((position.y - last.y) / scale) as f32,
                    );
                }
            }
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => {
                view.cursor = None;
                view.dragging = false;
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
                        view.dragging = false;
                        view.demo.orbit = Some(super::Orbit::side());
                    }
                    PhysicalKey::Code(KeyCode::KeyR) => {
                        view.dragging = false;
                        view.demo.orbit = None;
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

pub fn run(rate: Option<u32>, frames: Option<u32>) -> Result<()> {
    let mut shell = Shell {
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
