//! Opens an app from its folder in a window, with keys, gamepads and sound.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    native::main()
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        collections::BTreeMap,
        error::Error,
        ffi::CString,
        fs,
        num::NonZeroU32,
        path::{Path, PathBuf},
        process::ExitCode,
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        time::{Duration, Instant},
    };

    use atom_app::{AXES, App, BUTTONS, Fault, Hearing, Look, Picture, Seats, open_folder};
    use atom_demo::gamepads::Gamepads;
    use atom_render::draw::Renderer;
    use atom_sound::Mixer;
    use glow::HasContext;
    use glutin::{
        config::{ConfigTemplateBuilder, GlConfig},
        context::{
            ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext,
            Version,
        },
        display::{GetGlDisplay, GlDisplay},
        surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface},
    };
    use glutin_winit::DisplayBuilder;
    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize,
        event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        keyboard::{KeyCode, PhysicalKey},
        raw_window_handle::HasWindowHandle,
        window::{Fullscreen, Window, WindowId},
    };

    const HELP: &str = "\
atom-player FOLDER [--fullscreen] [--mute] [--save FILE] [--screenshot FILE [--after SECONDS]]

Opens an app in a window. --save goes on from that file if it is there, and writes it at the end
and whenever the app asks. Drag to look around, and turn the wheel to come closer. F11 fills the
screen, F10 turns the sound off and on, and Escape quits.";

    const RATE: u32 = 48_000;
    const STEP: f64 = 1.0 / 60.0;
    /// One that was stopped for long, or draws slowly, doesn't try to catch up with all of it.
    const BEHIND: f64 = 0.25;
    /// How often gamepads are asked while nothing else happens.
    const ASKED: Duration = Duration::from_millis(16);

    #[derive(Default)]
    struct Options {
        folder: PathBuf,
        fullscreen: bool,
        mute: bool,
        save: Option<PathBuf>,
        screenshot: Option<PathBuf>,
        after: f64,
    }

    fn options() -> Result<Options, String> {
        let mut all = Options::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--fullscreen" => all.fullscreen = true,
                "--mute" => all.mute = true,
                "--save" => all.save = Some(value()?.into()),
                "--screenshot" => all.screenshot = Some(value()?.into()),
                "--after" => {
                    let text = value()?;
                    all.after = text.parse().map_err(|_| format!("{text}: seconds?"))?;
                }
                _ if arg.starts_with('-') || all.folder != Path::new("") => {
                    return Err(HELP.into());
                }
                _ => all.folder = arg.into(),
            }
        }
        if all.folder == Path::new("") {
            return Err(HELP.into());
        }
        Ok(all)
    }

    pub fn main() -> ExitCode {
        match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        }
    }

    fn run() -> Result<(), Box<dyn Error>> {
        let options = options()?;
        let lines = |faults: Vec<Fault>| {
            let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
            lines.join("\n")
        };
        let package = open_folder(&options.folder).map_err(lines)?;
        package.notes.iter().for_each(|note| eprintln!("{note}"));
        println!("{} {}", package.manifest.name, package.manifest.version);
        for action in &package.actions {
            let pad = action.pad.iter().map(|p| format!("gamepad {p}"));
            let ways: Vec<String> = action.keys.iter().cloned().chain(pad).collect();
            println!("  {}: {}", action.hint, ways.join(", "));
        }
        let title = package.manifest.name.clone();
        let saved = options.save.as_ref().filter(|f| f.exists());
        let mut app = match saved {
            Some(file) => {
                let text = fs::read_to_string(file)?;
                let named = |f| format!("{}: {}", file.display(), lines(f));
                App::open(package, &text).map_err(named)?
            }
            None => {
                let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let chance = since.map_or(1, |t| t.as_nanos() as u64);
                App::start(package, chance).map_err(lines)?
            }
        };
        let mut seats = Seats::default();
        let keys = seats.sit(&mut app, "keys", "Keyboard");
        let mut mixer = Mixer::new(RATE);
        mixer.muted = options.mute;
        let mixer = Arc::new(Mutex::new(mixer));
        if options.screenshot.is_none() {
            let shared = mixer.clone();
            atom_sound::speak(&title, RATE, move |out| lock(&shared).fill(out));
        }
        let mut shell = Shell {
            title,
            app,
            seats,
            keys,
            pads: BTreeMap::new(),
            gamepads: Gamepads::new(),
            hearing: Hearing::default(),
            mixer,
            look: Look {
                yaw: 0.6,
                pitch: 0.4,
                far: 2.8,
            },
            pointer: None,
            dragging: false,
            behind: 0.0,
            before: Instant::now(),
            began: Instant::now(),
            moves: false,
            options,
            state: None,
            error: None,
        };
        EventLoop::new()?.run_app(&mut shell)?;
        shell.save();
        shell.error.map_or(Ok(()), Err)
    }

    fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
        // A panic elsewhere leaves nothing half done that would matter here.
        mixer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    struct State {
        // Dropped in this order: what is in the graphics card before the window.
        picture: Picture,
        gl: glow::Context,
        surface: Surface<WindowSurface>,
        context: PossiblyCurrentContext,
        window: Window,
    }

    struct Pad {
        device: Option<i64>,
        was: Vec<f64>,
    }

    struct Shell {
        title: String,
        options: Options,
        app: App,
        seats: Seats,
        keys: Option<i64>,
        pads: BTreeMap<u32, Pad>,
        gamepads: Gamepads,
        hearing: Hearing,
        mixer: Arc<Mutex<Mixer>>,
        look: Look,
        pointer: Option<(f64, f64)>,
        dragging: bool,
        /// Seconds that the app still has to take steps for.
        behind: f64,
        before: Instant,
        began: Instant,
        /// Does the picture move by itself?
        moves: bool,
        state: Option<State>,
        error: Option<Box<dyn Error>>,
    }

    impl Shell {
        fn open(&self, event_loop: &ActiveEventLoop) -> Result<State, Box<dyn Error>> {
            let full = self.options.fullscreen;
            let attributes = Window::default_attributes()
                .with_title(&self.title)
                .with_visible(self.options.screenshot.is_none())
                .with_fullscreen(full.then_some(Fullscreen::Borderless(None)))
                .with_inner_size(LogicalSize::new(1280, 720));
            let template = ConfigTemplateBuilder::new().with_depth_size(24);
            let (window, config) = DisplayBuilder::new()
                .with_window_attributes(Some(attributes))
                .build(event_loop, template, |configs| {
                    let samples = |c: &glutin::config::Config| match c.num_samples() {
                        n @ 0..=4 => n,
                        _ => 0,
                    };
                    configs
                        .max_by_key(samples)
                        .expect("no OpenGL configuration")
                })?;
            let window = window.ok_or("no window")?;
            let handle = window.window_handle()?.as_raw();
            let display = config.display();
            let attributes = ContextAttributesBuilder::new()
                .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
                .build(Some(handle));
            let size = window.inner_size();
            let [width, height] =
                [size.width, size.height].map(|v| NonZeroU32::new(v.max(1)).unwrap());
            let surface_attributes =
                SurfaceAttributesBuilder::<WindowSurface>::new().build(handle, width, height);
            // SAFETY: the window outlives the surface and context in `State`.
            let (surface, context) = unsafe {
                let context = display.create_context(&config, &attributes)?;
                let surface = display.create_window_surface(&config, &surface_attributes)?;
                let context = context.make_current(&surface)?;
                (surface, context)
            };
            // SAFETY: the context is current.
            let gl = || unsafe {
                glow::Context::from_loader_function(|name| {
                    display.get_proc_address(&CString::new(name).unwrap())
                })
            };
            let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::MIN));
            Ok(State {
                picture: Picture::new(Renderer::new(gl())?),
                gl: gl(),
                surface,
                context,
                window,
            })
        }

        /// Gives what has changed on the gamepads to the app.
        fn ask(&mut self) {
            let there = self.gamepads.each();
            let gone: Vec<u32> = self.pads.keys().copied().collect();
            for number in gone {
                if !there.iter().any(|(n, _)| *n == number)
                    && let Some(device) = self.pads.remove(&number).and_then(|p| p.device)
                {
                    self.seats.rise(&mut self.app, device);
                }
            }
            for (number, pad) in there {
                let names = BUTTONS.iter().chain(&AXES);
                // Down is positive on a stick, as browsers have it, and up is in apps.
                let sticks = pad.sticks.iter().enumerate();
                let sticks = sticks.map(|(i, v)| if i % 2 == 1 { -v } else { *v });
                let now = pad.buttons.iter().copied().chain(sticks);
                let now: Vec<f64> = now.map(f64::from).collect();
                let own = self.pads.entry(number).or_insert_with(|| Pad {
                    device: self.seats.sit(&mut self.app, "gamepad", "Gamepad"),
                    was: vec![0.0; now.len()],
                });
                let Some(device) = own.device else { continue };
                for ((name, new), old) in names.zip(&now).zip(&own.was) {
                    if new != old {
                        self.app.feel(device, name, *new);
                    }
                }
                own.was = now;
            }
        }

        fn frame(&mut self) -> Result<(), Box<dyn Error>> {
            self.ask();
            let now = Instant::now();
            let passed = now.duration_since(self.before).as_secs_f64();
            self.before = now;
            self.behind = (self.behind + passed).min(BEHIND);
            while self.behind >= STEP && self.app.awake() {
                self.app.step();
                self.behind -= STEP;
            }
            if !self.app.awake() {
                self.behind = 0.0;
            }
            self.app
                .take_log()
                .iter()
                .for_each(|line| eprintln!("{line}"));
            // Nothing here can shake a gamepad yet.
            self.app.take_rumbles();
            if self.app.wants_save() {
                self.save();
            }
            let Some(state) = &mut self.state else {
                return Ok(());
            };
            let eye = state.picture.eye(self.look);
            let scene = self.hearing.listen(&mut self.app, eye.as_ref());
            lock(&self.mixer).set(scene);
            let size = state.window.inner_size();
            let size = (size.width as i32, size.height as i32);
            let between = self.behind / STEP;
            let seconds = self.began.elapsed().as_secs_f32() % 3600.0;
            self.moves = state
                .picture
                .draw(&self.app, size, self.look, between, seconds);
            state.window.pre_present_notify();
            state.surface.swap_buffers(&state.context)?;
            Ok(())
        }

        /// The app goes on if that fails.
        fn save(&self) {
            let Some(file) = &self.options.save else {
                return;
            };
            // Never half a save, whatever happens meanwhile.
            let new = file.with_extension("new");
            let done = fs::write(&new, self.app.save()).and_then(|()| fs::rename(new, file));
            if let Err(error) = done {
                eprintln!("{}: {error}", file.display());
            }
        }

        fn shoot(&mut self, file: &Path) -> Result<(), Box<dyn Error>> {
            for _ in 0..(self.options.after / STEP) as u32 {
                self.app.step();
            }
            self.frame()?;
            let state = self.state.as_mut().ok_or("no window")?;
            let size = state.window.inner_size();
            let whole = (size.width as i32, size.height as i32);
            state.picture.draw(&self.app, whole, self.look, 0.0, 0.0);
            let (width, height) = (size.width as usize, size.height as usize);
            let mut pixels = vec![0; width * height * 4];
            // SAFETY: the buffer has room for all pixels.
            unsafe {
                state.gl.read_pixels(
                    0,
                    0,
                    whole.0,
                    whole.1,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(&mut pixels)),
                );
            }
            pixels.chunks_mut(4).for_each(|p| p[3] = 255);
            let rows: Vec<u8> = pixels.chunks(width * 4).rev().flatten().copied().collect();
            let file = std::io::BufWriter::new(fs::File::create(file)?);
            let mut encoder = png::Encoder::new(file, size.width, size.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header()?.write_image_data(&rows)?;
            Ok(())
        }

        fn key(&mut self, key: KeyCode, down: bool, event_loop: &ActiveEventLoop) {
            match key {
                KeyCode::Escape => event_loop.exit(),
                KeyCode::F10 if down => {
                    let mut mixer = lock(&self.mixer);
                    mixer.muted = !mixer.muted;
                }
                KeyCode::F11 if down => {
                    if let Some(State { window, .. }) = &self.state {
                        let full = match window.fullscreen() {
                            Some(_) => None,
                            None => Some(Fullscreen::Borderless(None)),
                        };
                        window.set_fullscreen(full);
                    }
                }
                _ => {
                    if let Some(keys) = self.keys {
                        // They are named as in browsers.
                        self.app
                            .feel(keys, &format!("{key:?}"), f64::from(u8::from(down)));
                    }
                }
            }
        }

        fn turn(&mut self, yaw: f64, pitch: f64, far: f64) {
            self.look.yaw += yaw as f32;
            self.look.pitch = (self.look.pitch + pitch as f32).clamp(-0.3, 1.5);
            self.look.far = (self.look.far * far as f32).clamp(1.2, 12.0);
        }

        fn redraw(&self) {
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
    }

    impl ApplicationHandler for Shell {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.state.is_some() {
                return;
            }
            let result = self.open(event_loop).and_then(|state| {
                state.window.request_redraw();
                self.state = Some(state);
                if let Some(file) = self.options.screenshot.clone() {
                    self.shoot(&file)?;
                    event_loop.exit();
                }
                Ok(())
            });
            if let Err(error) = result {
                self.error = Some(error);
                event_loop.exit();
            }
        }

        /// While the app sleeps, only gamepads are asked, and nothing is drawn.
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            self.ask();
            if self.app.awake() || self.moves {
                self.redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::wait_duration(ASKED));
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => {
                    if let (Some(state), Some(w), Some(h)) = (
                        &self.state,
                        NonZeroU32::new(size.width),
                        NonZeroU32::new(size.height),
                    ) {
                        state.surface.resize(&state.context, w, h);
                    }
                    self.redraw();
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if let PhysicalKey::Code(key) = event.physical_key
                        && !event.repeat
                    {
                        let down = event.state == ElementState::Pressed;
                        self.key(key, down, event_loop);
                        self.redraw();
                    }
                }
                WindowEvent::Focused(false) => {
                    // Keys that go up now are not told, so all are let go.
                    if let Some(keys) = self.keys.take() {
                        self.seats.rise(&mut self.app, keys);
                        self.keys = self.seats.sit(&mut self.app, "keys", "Keyboard");
                    }
                    self.dragging = false;
                    self.redraw();
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => {
                    self.dragging = state == ElementState::Pressed;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    let now = (position.x, position.y);
                    if let (true, Some(old)) = (self.dragging, self.pointer) {
                        self.turn((old.0 - now.0) * 0.008, (now.1 - old.1) * 0.008, 1.0);
                        self.redraw();
                    }
                    self.pointer = Some(now);
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let up = match delta {
                        MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                        MouseScrollDelta::PixelDelta(by) => by.y / 60.0,
                    };
                    self.turn(0.0, 0.0, (-0.12 * up).exp());
                    self.redraw();
                }
                WindowEvent::RedrawRequested => {
                    if let Err(error) = self.frame() {
                        self.error = Some(error);
                        event_loop.exit();
                    }
                }
                _ => {}
            }
        }
    }
}
