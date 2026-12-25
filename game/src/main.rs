//! The window of the game, with gamepads, keys and what is written on the screen. In a browser
//! `web` takes the place of the window.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::main()
}

mod hands;
// A page has only the courses in the sky: land grows on a thread of its own.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod scene;
mod screen;
#[cfg(not(target_arch = "wasm32"))]
mod speaker;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        error::Error,
        ffi::CString,
        fs,
        num::NonZeroU32,
        path::{Path, PathBuf},
        sync::Arc,
    };

    use atom_demo::now_ms;
    use atom_game::{
        play::{Control, Game, MOST, Phase},
        ship::Ship,
        sim::STEP,
        sound::{self, Mixer},
        split::{self, Views},
        synth::RATE,
        view::Eye,
    };
    use atom_render::draw::Renderer;
    use egui_glow::EguiGlow;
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
        event::{ElementState, WindowEvent},
        event_loop::{ActiveEventLoop, EventLoop},
        keyboard::{KeyCode, PhysicalKey},
        raw_window_handle::HasWindowHandle,
        window::{Fullscreen, Window, WindowId},
    };

    use crate::{
        hands::Hands,
        scene::{Kind, Scene},
        screen,
        speaker::Speaker,
    };

    /// Seconds between two savings of the ship.
    const SAVES: f32 = 60.0;

    const HELP: &str = "\
A marble race for up to six on one screen.

  --world             courses in the hills, woods and deserts of a big world
  --roam              no race: roll through that world wherever you like
  --ship              no race: live on a ship, steer it over the sea and go ashore
  --new               with --ship: begin another ship, and keep the old one in ship.old
  --rich              with --ship: know and have everything, to try things out; not saved
  --classic           the course that is always the same
  --seed N            begin with this course; every race has the next one
  --bots N            begin with N players that play by themselves
  --fullscreen        fill the screen
  --screenshot FILE   let the bots race for a while, write a PNG and exit
  --wav FILE          the same, but write what it sounds like
  --after SECONDS     how long (default 10)
  --mute              begin without sound
  --no-music          begin without music

The camera has all marbles in sight. The right stick turns it and moves it up and down, LT zooms
in and LB out, and pressing the right stick puts it back. Keys: J L turn, I K up and down,
U O zoom, H back.
Gamepads: A joins. The left stick or D-pad rolls, A hops, X, RB or RT dashes. Menu starts, and
View leaves.
On the ship B attaches to the panel or the treadwheel and lets go. Ashore it digs what lies in
heaps, and coming aboard unloads it. Y opens the menu: make things, build on the ship, change the
chassis, sail elsewhere. In it the stick chooses, A does it and B closes. While building, the
stick moves the part, X changes its height, A puts it there and B goes back. With thrusters, A
and X at the panel rise and sink. With a transmitter and an antenna the Radio tab sends out robots,
steers them from afar, and takes over those of others. The ship is saved every minute and at the end.
Two can play on the keyboard, and join with any of their keys:
  WASD roll, Space hops, left Shift dashes, E attaches or digs,
       Tab opens the menu, Q leaves
  arrows roll, right Ctrl or the key left of right Shift hops, right Shift dashes,
  the key left of that attaches or digs, the one before it opens the menu, Backspace leaves
Enter starts, B adds a bot and N takes one away, C goes to another course, R starts over,
M mutes, T turns the music off or on, F11 fills the screen, Esc quits.";

    #[derive(Default)]
    struct Options {
        kind: Kind,
        seed: Option<u32>,
        bots: usize,
        fullscreen: bool,
        screenshot: Option<PathBuf>,
        wav: Option<PathBuf>,
        mute: bool,
        no_music: bool,
        new: bool,
        rich: bool,
        after: Option<f32>,
    }

    impl Options {
        fn parse() -> Result<Option<Self>, Box<dyn Error>> {
            let mut options = Self::default();
            let mut args = std::env::args().skip(1);
            while let Some(arg) = args.next() {
                let mut value = || args.next().ok_or(format!("{arg} needs a value"));
                match arg.as_str() {
                    "--world" => options.kind = Kind::World,
                    "--roam" => options.kind = Kind::Roam,
                    "--ship" => options.kind = Kind::Ship,
                    "--classic" => options.kind = Kind::Classic,
                    "--seed" => options.seed = Some(value()?.parse()?),
                    "--bots" => options.bots = value()?.parse()?,
                    "--fullscreen" => options.fullscreen = true,
                    "--screenshot" => options.screenshot = Some(value()?.into()),
                    "--wav" => options.wav = Some(value()?.into()),
                    "--new" => options.new = true,
                    "--rich" => options.rich = true,
                    "--mute" => options.mute = true,
                    "--no-music" => options.no_music = true,
                    "--after" => options.after = Some(value()?.parse()?),
                    "--help" | "-h" => return Ok(None),
                    _ => return Err(format!("unknown option {arg}; see --help").into()),
                }
            }
            Ok(Some(options))
        }
    }

    pub fn main() -> Result<(), Box<dyn Error>> {
        let Some(options) = Options::parse()? else {
            println!("{HELP}");
            return Ok(());
        };
        let mut game = Game::new();
        // Another one every time, with a number that can be told to others.
        let seed = options.seed.unwrap_or_else(|| {
            let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            since.map_or(1, |t| (t.as_secs() % 10_000) as u32)
        });
        // Pictures and trials leave the ship of the players alone.
        let keeps = options.kind == Kind::Ship
            && !options.rich
            && options.screenshot.is_none()
            && options.wav.is_none();
        let saves = keeps.then(saved).flatten();
        let mut seed = seed;
        if let Some(file) = saves.as_ref().filter(|f| f.exists()) {
            if options.new {
                fs::rename(file, file.with_extension("old"))?;
            } else if options.seed.is_some() {
                return Err("there is a saved ship; begin another with --new".into());
            } else {
                let (at, ship) = unkeep(file)
                    .map_err(|e| format!("{}: {e}; begin another with --new", file.display()))?;
                (seed, game.ship) = (at, Some(ship));
            }
        }
        if options.rich {
            let mut ship = Ship::default();
            ship.rules.grow_rich();
            game.ship = Some(ship);
        }
        let scene = Scene::new(options.kind, seed, &mut game);
        (0..options.bots.min(MOST)).for_each(|_| _ = game.join(true));
        if let Some(file) = &options.wav {
            game.ready = true;
            game.be_patient();
            let mut mixer = Mixer::new();
            mixer.plays = !options.no_music;
            return record(game, mixer, file, options.after.unwrap_or(10.0));
        }
        let speaker = || {
            let speaker = Speaker::new(options.mute);
            speaker.mixer().plays = !options.no_music;
            speaker
        };
        let mut shell = Shell {
            // A picture needs no sound.
            speaker: options.screenshot.is_none().then(speaker),
            scene,
            views: Views::new(&game, 16.0 / 9.0),
            saves,
            unsaved: 0.0,
            game,
            hands: Hands::new(),
            options,
            state: None,
            error: None,
            last_frame: now_ms(),
        };
        EventLoop::new()?.run_app(&mut shell)?;
        shell.save();
        shell.error.map_or(Ok(()), Err)
    }

    /// Let the bots race, and write what is heard.
    fn record(
        mut game: Game,
        mut mixer: Mixer,
        file: &Path,
        seconds: f32,
    ) -> Result<(), Box<dyn Error>> {
        let aspect = 16.0 / 9.0;
        let mut eye = Eye::new(&game, aspect);
        game.start();
        let mut all = Vec::new();
        let mut samples = vec![0.0; 2 * (RATE as f32 * STEP).round() as usize];
        for _ in 0..(seconds / STEP) as u32 {
            game.step(&[Control::default(); MOST]);
            eye.follow(&game, aspect, STEP);
            sound::hear(&mut game, std::slice::from_ref(&eye), aspect, &mut mixer);
            mixer.fill(&mut samples);
            let whole = samples.iter().map(|v| (v * 32767.0) as i16);
            all.extend(whole.flat_map(i16::to_le_bytes));
        }
        // Two channels of two bytes.
        let size = all.len() as u32;
        let mut head = Vec::new();
        head.extend(b"RIFF");
        head.extend((36 + size).to_le_bytes());
        head.extend(b"WAVEfmt ");
        head.extend(16u32.to_le_bytes());
        head.extend([1u16, 2].map(u16::to_le_bytes).concat());
        head.extend([RATE, RATE * 4].map(u32::to_le_bytes).concat());
        head.extend([4u16, 16].map(u16::to_le_bytes).concat());
        head.extend(b"data");
        head.extend(size.to_le_bytes());
        fs::write(file, [head, all].concat())?;
        Ok(())
    }

    /// Where the ship is kept between games.
    fn saved() -> Option<PathBuf> {
        let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let data = set("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.or_else(|| Some(PathBuf::from(set("HOME")?).join(".local/share")));
        Some(data?.join("atom-game/ship.txt"))
    }

    /// The number of its shore, and then all of the ship.
    fn keep(file: &Path, seed: u32, ship: &Ship) -> std::io::Result<()> {
        fs::create_dir_all(file.parent().expect("it is in a folder"))?;
        // Never half a ship, whatever happens meanwhile.
        let new = file.with_extension("new");
        fs::write(&new, format!("{seed}\n{}", ship.rules.save()))?;
        fs::rename(new, file)
    }

    fn unkeep(file: &Path) -> Result<(u32, Ship), Box<dyn Error>> {
        let text = fs::read_to_string(file)?;
        let (seed, ship) = text.split_once('\n').ok_or("it is empty")?;
        Ok((seed.parse()?, Ship::loaded(ship)?))
    }

    struct State {
        // Dropped in this order: GL objects before the window.
        renderer: Renderer,
        gl: Arc<glow::Context>,
        egui: EguiGlow,
        surface: Surface<WindowSurface>,
        context: PossiblyCurrentContext,
        window: Window,
    }

    struct Shell {
        options: Options,
        game: Game,
        scene: Scene,
        views: Views,
        /// Where the ship is kept, if it is.
        saves: Option<PathBuf>,
        /// Seconds since it was.
        unsaved: f32,
        hands: Hands,
        speaker: Option<Speaker>,
        state: Option<State>,
        error: Option<Box<dyn Error>>,
        last_frame: f64,
    }

    impl Shell {
        fn open(&self, event_loop: &ActiveEventLoop) -> Result<State, Box<dyn Error>> {
            let full = self
                .options
                .fullscreen
                .then_some(Fullscreen::Borderless(None));
            let attributes = Window::default_attributes()
                .with_title("ATOM marbles")
                .with_visible(self.options.screenshot.is_none())
                .with_fullscreen(full)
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
            let shared = Arc::new(gl());
            Ok(State {
                renderer: Renderer::new(gl())?,
                egui: EguiGlow::new(event_loop, shared.clone(), None, None, true),
                gl: shared,
                surface,
                context,
                window,
            })
        }

        /// Draw the game as it is, with all that is written over it.
        fn paint(&mut self, whole: bool) {
            let Some(state) = &mut self.state else { return };
            let size = state.window.inner_size();
            let aspect = size.width as f32 / size.height.max(1) as f32;
            let eyes = &self.views.eyes;
            self.scene
                .update(&mut self.game, eyes, whole, &mut state.renderer);
            let tiles = split::tiles(eyes.len());
            let mut views = Vec::new();
            for (i, (eye, tile)) in eyes.iter().zip(tiles).enumerate() {
                let aspect = aspect * tile.size.x / tile.size.y;
                let pass = self.scene.pass(i, eye, aspect);
                // Whole pixels, with none left out between two.
                let whole = glam::Vec2::new(size.width as f32, size.height as f32);
                let low = (tile.corner * whole).round();
                let high = ((tile.corner + tile.size) * whole).round();
                let [x, y] = low.to_array().map(|v| v as i32);
                let [w, h] = (high - low).to_array().map(|v| v as i32);
                state.renderer.draw_at(&pass, [x, y, w, h], 1.0);
                views.push((tile, eye.who, eye.place(), eye.view_projection(aspect)));
            }
            let (game, hands, name) = (&self.game, &self.hands, self.scene.name());
            state.egui.run(&state.window, |context| {
                screen::draw(context, (game, &name), hands, &views);
            });
            state.egui.paint(&state.window);
        }

        fn frame(&mut self) -> Result<(), Box<dyn Error>> {
            let Some(state) = &self.state else {
                return Ok(());
            };
            let now = now_ms();
            let seconds = ((now - self.last_frame) / 1e3).min(0.1) as f32;
            self.last_frame = now;
            let focused = state.window.has_focus();
            let size = state.window.inner_size();
            let mut controls = self.hands.read(&mut self.game, focused);
            self.views.look(self.hands.look, &self.game, seconds);
            for (i, control) in controls.iter_mut().enumerate() {
                control.go = self.views.eyes[self.views.of(&self.game, i)].turned(control.go);
            }
            if self.game.go(&controls, seconds) {
                self.hands.done();
            }
            let aspect = size.width as f32 / size.height.max(1) as f32;
            if std::mem::take(&mut self.game.again) {
                self.change();
            }
            if std::mem::take(&mut self.game.sails) {
                self.sail();
            }
            self.unsaved += seconds;
            if self.unsaved > SAVES {
                self.save();
            }
            self.views.follow(&self.game, aspect, seconds);
            if let Some(speaker) = &self.speaker {
                sound::hear(
                    &mut self.game,
                    &self.views.eyes,
                    aspect,
                    &mut speaker.mixer(),
                );
            }
            self.paint(false);
            if let Some(state) = &self.state {
                state.window.pre_present_notify();
                state.surface.swap_buffers(&state.context)?;
                state.window.request_redraw();
            }
            Ok(())
        }

        /// Go to the next course.
        fn change(&mut self) {
            let Some(state) = &mut self.state else { return };
            self.scene.next(&mut self.game, &mut state.renderer);
            self.arrive();
        }

        /// The ship has gone to another place.
        fn sail(&mut self) {
            let Some(state) = &mut self.state else { return };
            self.scene.reopen(&mut self.game, &mut state.renderer);
            self.arrive();
            self.save();
        }

        fn arrive(&mut self) {
            let Some(state) = &self.state else { return };
            let size = state.window.inner_size();
            let aspect = size.width as f32 / size.height.max(1) as f32;
            self.views = self.views.moved(&self.game, aspect);
        }

        /// Keep the ship for the next time. The game goes on if that fails.
        fn save(&mut self) {
            self.unsaved = 0.0;
            if let (Some(file), Some(ship)) = (&self.saves, &self.game.ship)
                && let Err(error) = keep(file, self.scene.seed, ship)
            {
                eprintln!("The ship could not be saved to {}: {error}", file.display());
            }
        }

        /// Let the bots race, and write a picture.
        fn shoot(&mut self, file: PathBuf) -> Result<(), Box<dyn Error>> {
            self.game.ready = true;
            self.game.be_patient();
            self.game.start();
            let size = self.state.as_ref().ok_or("no window")?.window.inner_size();
            let aspect = size.width as f32 / size.height as f32;
            for _ in 0..(self.options.after.unwrap_or(10.0) / STEP) as u32 {
                self.game.step(&[Control::default(); MOST]);
                self.views.follow(&self.game, aspect, STEP);
            }
            // The fonts come with the first frame.
            self.paint(true);
            self.paint(true);
            let (width, height) = (size.width as usize, size.height as usize);
            let mut pixels = vec![0; width * height * 4];
            let state = self.state.as_ref().ok_or("no window")?;
            // SAFETY: the buffer has room for all pixels.
            unsafe {
                state.gl.read_pixels(
                    0,
                    0,
                    size.width as i32,
                    size.height as i32,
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

        fn key(&mut self, key: KeyCode, event_loop: &ActiveEventLoop) {
            match key {
                KeyCode::Escape => event_loop.exit(),
                KeyCode::Enter => self.game.start(),
                KeyCode::KeyR => self.game.restart(),
                KeyCode::KeyM => {
                    if let Some(speaker) = &self.speaker {
                        let mut mixer = speaker.mixer();
                        mixer.muted = !mixer.muted;
                    }
                }
                KeyCode::KeyT => {
                    if let Some(speaker) = &self.speaker {
                        let mut mixer = speaker.mixer();
                        mixer.plays = !mixer.plays;
                    }
                }
                // Not by mistake in the middle of a race.
                KeyCode::KeyC
                    if matches!(
                        self.game.phase,
                        Phase::Waiting | Phase::Over | Phase::Roaming
                    ) =>
                {
                    self.change();
                }
                KeyCode::KeyB => _ = self.game.join(true),
                KeyCode::KeyN => {
                    let bot = |i: &usize| self.game.players[*i].is_some_and(|p| p.bot);
                    if let Some(i) = (0..MOST).rev().find(bot) {
                        self.game.leave(i);
                    }
                }
                KeyCode::F11 => {
                    if let Some(State { window, .. }) = &self.state {
                        let full = match window.fullscreen() {
                            Some(_) => None,
                            None => Some(Fullscreen::Borderless(None)),
                        };
                        window.set_fullscreen(full);
                    }
                }
                _ => {}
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
                if let Some(file) = self.options.screenshot.take() {
                    self.shoot(file)?;
                    event_loop.exit();
                }
                Ok(())
            });
            if let Err(error) = result {
                self.error = Some(error);
                event_loop.exit();
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if let Some(State { egui, window, .. }) = &mut self.state {
                // For its size and scale. Nothing on the screen takes keys or clicks.
                _ = egui.on_window_event(window, &event);
            }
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
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if let PhysicalKey::Code(key) = event.physical_key
                        && !event.repeat
                    {
                        let down = event.state == ElementState::Pressed;
                        self.hands.key(key, down);
                        if down {
                            self.key(key, event_loop);
                        }
                    }
                }
                WindowEvent::Focused(false) => self.hands.let_go(),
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
