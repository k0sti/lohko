//! Native OpenGL shell: window, offscreen images and benchmarks.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::main()
}

#[cfg(not(target_arch = "wasm32"))]
mod cards;
#[cfg(not(target_arch = "wasm32"))]
mod forms;
#[cfg(not(target_arch = "wasm32"))]
mod guide;
#[cfg(not(target_arch = "wasm32"))]
mod panel;
#[cfg(not(target_arch = "wasm32"))]
mod rules;
#[cfg(not(target_arch = "wasm32"))]
mod wall;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        collections::HashSet,
        error::Error,
        ffi::CString,
        fs,
        num::NonZeroU32,
        path::{Path, PathBuf},
        process::Command,
        sync::Mutex,
        thread,
    };

    use glam::Vec3;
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
    use lohko_demo::{
        app::{App, Mode, Settings},
        bench::{self, Measurement},
        drawn::Map,
        grow::recipe::Recipe,
        now_ms,
        params::TABLE,
        scene::Scene,
        testbed::{self, Check, Outcome},
    };
    use lohko_pads::gamepads::Gamepads;
    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize,
        event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
        event_loop::{ActiveEventLoop, EventLoop},
        keyboard::{KeyCode, PhysicalKey},
        raw_window_handle::HasWindowHandle,
        window::{Window, WindowId},
    };

    const HELP: &str = "\
Lohko demo. Without options, opens a window.

  --scene NAME        terrain, sierpinski, world, shapes, form or huge (default)
  --depth N           finest LOD built, 1-9 (default 7)
  --lod N             finest LOD drawn (default: depth)
  --detail N          split cells nearer than N cell sizes; 0 = all (default 96)
  --set KEY=VALUE     change a parameter of the huge scene; may repeat
  --form TEXT         show a grown form: LIKE:SEED,KEY=VALUE,... as the panel gives it
  --mode NAME         fly (default), walk, or cube: only a cube of the huge scene
  --cube N            the same with a cube of two to N metres, 5 to 22
  --things N          drop a heap of N things before the camera
  --plant NAME:FORM   grow a plant of the huge scene, such as oak, from another form
  --tint              colour by LOD
  --outlines          show the edges of cells
  --smooth N          0 for plain voxels to 1 for dual contouring (default 1)
  --no-plants         hide plants
  --no-walls          hide the walls between LODs
  --world FILE        open a world of Kota (IOWORLD1) instead of a scene
  --map FILE          let the huge scene follow a map (lohko-land/2 or 3)
  --look X,Z,ABOVE,YAW,PITCH   place the camera of the huge scene or the world
  --screenshot FILE   write a PNG and exit
  --pixels FILE       write raw RGBA rows and exit
  --size WxH          size of those images (default 1280x720)
  --testbed           open with the testbed: what Lohko is, shown and checked
  --function          open with the functions that make the land or the form
  --test DIR          run all of the testbed, write its pictures and results, and exit
  --bench             run all benchmarks and exit
  --bench-cpu         run those that need no display and exit
  --json FILE         also write benchmark results as JSON

Keys: 1-6 scene, Up/Down LOD, Left/Right detail, T tint, O cell edges,
V voxels or smooth, P plants, L walls between LODs, R spin, Esc quit. Drag turns, wheel zooms. In the huge scene WASD flies,
Space and C go up and down, Shift is faster; speed grows with altitude. In the others they move
the point that the camera turns around.
F1 hides or shows the debug panel, F2 the testbed (Page Up and Down turn its screens),
F3 the functions that make the land or the form, G goes to the ground.
B throws something, X takes away all that was thrown.
M goes from flying to walking and to a cube of the huge scene. Walking, Space jumps; WASD
moves the cube, a drag turns it.

Gamepad (natively on Linux only): the left stick moves and the right one looks. The triggers go
down and up, A rises or jumps, LB or a pressed left stick is faster. X or RB throws, View takes
away all that was thrown, B goes to the ground, Y is M. The D-pad zooms, except when flying.";

    use crate::{
        forms,
        panel::{self, Panel},
        wall,
    };

    #[derive(Default)]
    struct Options {
        settings: Settings,
        screenshot: Option<PathBuf>,
        pixels: Option<PathBuf>,
        size: Option<(i32, i32)>,
        testbed: bool,
        function: bool,
        test: Option<PathBuf>,
        /// Which of the pictures of the test to draw: this one of so many parts.
        part: Option<[usize; 2]>,
        bench: bool,
        bench_cpu: bool,
        json: Option<PathBuf>,
        look: Option<[f64; 5]>,
        things: usize,
        world: Option<PathBuf>,
        map: Option<PathBuf>,
    }

    impl Options {
        fn offscreen(&self) -> bool {
            self.bench || self.test.is_some() || self.screenshot.is_some() || self.pixels.is_some()
        }

        fn parse() -> Result<Option<Self>, Box<dyn Error>> {
            let mut options = Self::default();
            let mut lod = None;
            let mut args = std::env::args().skip(1);
            while let Some(arg) = args.next() {
                let mut value = || args.next().ok_or(format!("{arg} needs a value"));
                match arg.as_str() {
                    "--scene" => {
                        options.settings.scene =
                            Scene::from_name(&value()?).ok_or("unknown scene")?
                    }
                    "--depth" => options.settings.depth = value()?.parse()?,
                    "--lod" => lod = Some(value()?.parse()?),
                    "--detail" => options.settings.detail = value()?.parse()?,
                    "--look" => {
                        let numbers: Vec<f64> = value()?
                            .split(',')
                            .map(str::parse)
                            .collect::<Result<_, _>>()?;
                        let look = numbers
                            .try_into()
                            .map_err(|_| "--look needs five numbers")?;
                        options.look = Some(look);
                    }
                    "--set" => {
                        let value = value()?;
                        let (key, value) = value.split_once('=').ok_or("--set needs KEY=VALUE")?;
                        options.settings.params.set_by_key(key, value.parse()?)?;
                    }
                    "--form" => {
                        options.settings.scene = Scene::Form;
                        options.settings.recipe = Recipe::parse(&value()?)?;
                    }
                    "--mode" => {
                        let name = value()?;
                        let mode = Mode::from_name(&name).ok_or(format!("no mode {name}"))?;
                        options.settings.mode = mode;
                    }
                    "--cube" => {
                        options.settings.mode = Mode::Cube;
                        options.settings.cube = value()?.parse()?;
                    }
                    "--things" => options.things = value()?.parse()?,
                    "--plant" => options.settings.forms.read(&value()?)?,
                    "--map" => options.map = Some(value()?.into()),
                    "--world" => options.world = Some(value()?.into()),
                    "--tint" => options.settings.tint_lod = true,
                    "--outlines" => options.settings.outlines = true,
                    "--smooth" => options.settings.smooth = value()?.parse()?,
                    "--no-plants" => options.settings.plants = false,
                    "--no-walls" => options.settings.walls = false,
                    "--screenshot" => options.screenshot = Some(value()?.into()),
                    "--pixels" => options.pixels = Some(value()?.into()),
                    "--size" => {
                        let value = value()?;
                        let (w, h) = value.split_once('x').ok_or("--size needs WxH")?;
                        let size: (i32, i32) = (w.parse()?, h.parse()?);
                        if size.0 < 1 || size.1 < 1 {
                            return Err("--size must be positive".into());
                        }
                        options.size = Some(size);
                    }
                    "--testbed" => options.testbed = true,
                    "--function" => options.function = true,
                    "--test" => options.test = Some(value()?.into()),
                    // For `--test` itself, which shares its pictures among processes.
                    "--part" => {
                        let value = value()?;
                        let (part, of) = value.split_once('/').ok_or("--part needs N/OF")?;
                        let part: [usize; 2] = [part.parse()?, of.parse()?];
                        if part[0] >= part[1] {
                            return Err("--part needs N less than OF".into());
                        }
                        options.part = Some(part);
                    }
                    "--bench" => options.bench = true,
                    "--bench-cpu" => options.bench_cpu = true,
                    "--json" => options.json = Some(value()?.into()),
                    "--help" | "-h" => return Ok(None),
                    _ => return Err(format!("unknown option {arg}; see --help").into()),
                }
            }
            let settings = &mut options.settings;
            if !(1..=lohko_demo::app::MAX_DEPTH).contains(&settings.depth) {
                return Err("--depth must be 1 to 9".into());
            }
            settings.max_lod = lod.unwrap_or(settings.depth).min(settings.depth);
            Ok(Some(options))
        }
    }

    pub fn main() -> Result<(), Box<dyn Error>> {
        let Some(options) = Options::parse()? else {
            println!(
                "{HELP}\n\nParameters for --set:\n  {:<14} 0 to 2 (default 1): a bar of the terrain spectrum. N is 1, 2, 4 ... 524288 m\n  {:<14} N to have that bar alone, 0 for all",
                "wave-N", "solo"
            );
            for i in &TABLE {
                println!(
                    "  {:<14} {} to {} (default {}): {}",
                    i.key, i.min, i.max, i.default, i.hint
                );
            }
            return Ok(());
        };
        if options.bench_cpu {
            return report(&run_cpu(), "no GPU cases", &options);
        }
        let event_loop = EventLoop::new()?;
        let mut shell = Shell {
            options,
            state: None,
            error: None,
            dragging: false,
            spin: false,
            held: HashSet::new(),
            last_frame: now_ms(),
            cursor: (0.0, 0.0),
            frames: 0,
            frames_since: now_ms(),
            fps: 0.0,
        };
        event_loop.run_app(&mut shell)?;
        shell.error.map_or(Ok(()), Err)
    }

    fn run_cpu() -> Vec<Measurement> {
        bench::CPU
            .iter()
            .map(|case| {
                let m = case();
                eprintln!("  {}", m.name);
                m
            })
            .collect()
    }

    fn report(
        results: &[Measurement],
        renderer: &str,
        options: &Options,
    ) -> Result<(), Box<dyn Error>> {
        println!("{renderer}");
        println!(
            "{:<28} {:>10} {:>10} {:>12} {:>12}",
            "case", "median ms", "min ms", "items", "M items/s"
        );
        for m in results {
            println!(
                "{:<28} {:>10.3} {:>10.3} {:>12} {:>12.1}  {}",
                m.name,
                m.ms,
                m.min_ms,
                m.items,
                m.items as f64 / m.ms / 1e3,
                m.unit
            );
        }
        if let Some(path) = &options.json {
            let cases: Vec<_> = results.iter().map(Measurement::json).collect();
            fs::write(
                path,
                format!(
                    "{{\"renderer\":{renderer:?},\"cases\":[\n{}\n]}}\n",
                    cases.join(",\n")
                ),
            )?;
        }
        Ok(())
    }

    fn write_png(path: &Path, mut pixels: Vec<u8>, size: (i32, i32)) -> Result<(), Box<dyn Error>> {
        let file = std::io::BufWriter::new(fs::File::create(path)?);
        let mut encoder = png::Encoder::new(file, size.0 as u32, size.1 as u32);
        encoder.set_color(png::ColorType::Rgba);
        pixels.chunks_mut(4).for_each(|p| p[3] = 255);
        encoder.write_header()?.write_image_data(&pixels)?;
        Ok(())
    }

    /// Checks of the native app alone.
    const OWN: &[Check] = &[
        Check {
            says: "Bars of the spectrum follow the pointer in the native window.",
            run: panel::bars_follow_the_pointer,
        },
        Check {
            says: "The native panel grows, changes and searches for forms.",
            run: forms::panel_grows_forms,
        },
        Check {
            says: "The native wall offers trees, and others like the one that is chosen.",
            run: wall::wall_offers_others,
        },
    ];

    /// A result, told and as JSON.
    fn row(outcome: &Outcome, ms: f64, says: &str) -> (bool, String) {
        let (ok, said) = match outcome {
            Ok(said) => (true, said),
            Err(said) => (false, said),
        };
        println!(
            "{} {ms:>6.0} ms  {says}  ({said})",
            if ok { "ok  " } else { "FAIL" }
        );
        let json = format!("{{\"says\":{says:?},\"ok\":{ok},\"said\":{said:?},\"ms\":{ms:.0}}}");
        (ok, json)
    }

    /// The number of a picture, whether it is good, and more of it as JSON.
    type Drawn = (usize, bool, String);

    /// Every picture whose number has this remainder.
    fn pictures(
        app: &mut App,
        folder: &Path,
        [part, of]: [usize; 2],
    ) -> Result<Vec<Drawn>, Box<dyn Error>> {
        let mut rows = Vec::new();
        for (i, (_, says, view)) in testbed::views().enumerate().skip(part).step_by(of) {
            let start = now_ms();
            let (pixels, outcome) = testbed::picture(app, view)?;
            let (ok, json) = row(&outcome, now_ms() - start, says);
            rows.push((i, ok, json));
            fs::write(folder.join(format!("{i}.rgba")), &pixels)?;
            write_png(&folder.join(format!("{i}.png")), pixels, testbed::SIZE)?;
        }
        Ok(rows)
    }

    /// Where a process leaves its results for the first one: a line for each picture.
    fn part_file(folder: &Path, part: usize) -> PathBuf {
        folder.join(format!("part-{part}"))
    }

    fn test_part(app: &mut App, folder: &Path, part: [usize; 2]) -> Result<(), Box<dyn Error>> {
        let lines = pictures(app, folder, part)?;
        let lines = lines
            .iter()
            .map(|(i, ok, json)| format!("{i} {ok} {json}\n"));
        fs::write(part_file(folder, part[0]), lines.collect::<String>())?;
        Ok(())
    }

    /// Run the testbed: checks on threads, and meanwhile pictures here and in processes of their
    /// own, as each needs a thread that draws. Leaves `N.png`, `N.rgba` and `native.json` in the
    /// folder.
    fn test(app: &mut App, folder: &Path) -> Result<(), Box<dyn Error>> {
        fs::create_dir_all(folder)?;
        let all: Vec<_> = testbed::SCREENS
            .iter()
            .flat_map(|s| s.checks)
            .chain(OWN)
            .collect();
        let of = thread::available_parallelism().map_or(1, |n| (n.get() / 3).clamp(1, 10));
        let mut others = Vec::new();
        for part in 1..of {
            let mut other = Command::new(std::env::current_exe()?);
            other.arg("--test").arg(folder);
            others.push(other.args(["--part", &format!("{part}/{of}")]).spawn()?);
        }
        let checks = Mutex::new(vec![(false, String::new()); all.len()]);
        let mut pictures = thread::scope(|scope| {
            scope.spawn(|| {
                testbed::run_checks(OWN, |i, outcome, ms| {
                    checks.lock().unwrap()[i] = row(&outcome, ms, all[i].says);
                });
            });
            pictures(app, folder, [0, of])
        })?;
        for (i, mut other) in others.into_iter().enumerate() {
            if !other.wait()?.success() {
                return Err("a process that drew pictures failed, see above".into());
            }
            let file = part_file(folder, i + 1);
            for line in fs::read_to_string(&file)?.lines() {
                let mut words = line.splitn(3, ' ');
                let mut next = || words.next().ok_or("half a line");
                pictures.push((next()?.parse()?, next()?.parse()?, next()?.to_owned()));
            }
            fs::remove_file(file)?;
        }
        pictures.sort();
        let pictures: Vec<_> = pictures.into_iter().map(|(_, ok, row)| (ok, row)).collect();
        if pictures.len() != testbed::views().count() {
            return Err("some pictures are missing".into());
        }
        let checks = checks.into_inner().unwrap();
        let list = |rows: &[(bool, String)]| {
            let rows: Vec<_> = rows.iter().map(|r| r.1.as_str()).collect();
            rows.join(",\n")
        };
        let json = format!(
            "{{\"renderer\":{:?},\"screens\":{},\"checks\":[\n{}\n],\"pictures\":[\n{}\n]}}\n",
            app.renderer.description(),
            testbed::json(),
            list(&checks),
            list(&pictures)
        );
        fs::write(folder.join("native.json"), json)?;
        let failed = checks.iter().chain(&pictures).filter(|r| !r.0).count();
        if failed > 0 {
            return Err(format!("{failed} failed").into());
        }
        Ok(())
    }

    struct State {
        // Dropped in this order: GL objects before the window.
        app: App,
        /// None when offscreen.
        panel: Option<Panel>,
        /// None when offscreen.
        gamepads: Option<Gamepads>,
        surface: Surface<WindowSurface>,
        context: PossiblyCurrentContext,
        window: Window,
    }

    struct Shell {
        options: Options,
        state: Option<State>,
        error: Option<Box<dyn Error>>,
        dragging: bool,
        spin: bool,
        held: HashSet<KeyCode>,
        last_frame: f64,
        cursor: (f64, f64),
        frames: u32,
        frames_since: f64,
        fps: f64,
    }

    impl Shell {
        fn open(&self, event_loop: &ActiveEventLoop) -> Result<State, Box<dyn Error>> {
            let attributes = Window::default_attributes()
                .with_title("Lohko")
                .with_visible(!self.options.offscreen())
                .with_inner_size(LogicalSize::new(1280, 720));
            let template = ConfigTemplateBuilder::new().with_depth_size(24);
            let (window, config) = DisplayBuilder::new()
                .with_window_attributes(Some(attributes))
                .build(event_loop, template, |configs| {
                    configs
                        .max_by_key(|c| {
                            if c.num_samples() <= 4 {
                                c.num_samples()
                            } else {
                                0
                            }
                        })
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
            let mut app = App::new(gl(), self.options.settings)?;
            if let Some(path) = &self.options.map {
                app.follow(Map::read(&fs::read(path)?).ok_or("this is not a map")?);
            }
            if let Some(path) = &self.options.world {
                app.open(&fs::read(path)?)?;
            }
            if let Some([x, z, above, yaw, pitch]) = self.options.look {
                app.look(x, z, above, yaw as f32, pitch as f32);
            }
            if self.options.things > 0 {
                app.drop_heap(self.options.things, 4.0);
            }
            let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::MIN));
            let mut panel = (!self.options.offscreen())
                .then(|| Panel::new(event_loop, gl(), &self.options.settings));
            if let (true, Some(panel)) = (self.options.function, &mut panel) {
                panel.open = false;
                panel.cards.open = true;
            }
            if let (true, Some(panel)) = (self.options.testbed, &mut panel) {
                panel.open = false;
                panel.guide.turn(0);
            }
            Ok(State {
                app,
                panel,
                gamepads: (!self.options.offscreen()).then(Gamepads::new),
                surface,
                context,
                window,
            })
        }

        fn offscreen(&self, app: &mut App) -> Result<(), Box<dyn Error>> {
            let size = self.options.size.unwrap_or(bench::FRAME_SIZE);
            if let Some(path) = &self.options.pixels {
                fs::write(path, app.pixels(size)?)?;
            }
            if let Some(path) = &self.options.screenshot {
                write_png(path, app.pixels(size)?, size)?;
                println!("{}", app.status());
            }
            if let Some(folder) = &self.options.test {
                match self.options.part {
                    Some(part) => test_part(app, folder, part)?,
                    None => test(app, folder)?,
                }
            }
            if self.options.bench {
                let mut results = run_cpu();
                for case in bench::GPU {
                    results.push(case(app)?);
                }
                report(&results, &app.renderer.description(), &self.options)?;
            }
            Ok(())
        }

        fn key(&mut self, key: KeyCode, event_loop: &ActiveEventLoop) {
            let Some(state) = &mut self.state else { return };
            let mut s = state.app.settings();
            match key {
                KeyCode::Digit1 => s.scene = Scene::Terrain,
                KeyCode::Digit2 => s.scene = Scene::Sierpinski,
                KeyCode::Digit3 => s.scene = Scene::World,
                KeyCode::Digit4 => {
                    state.app.close();
                    s.scene = Scene::Huge;
                }
                KeyCode::Digit5 => s.scene = Scene::Shapes,
                KeyCode::Digit6 => s.scene = Scene::Form,
                KeyCode::ArrowUp => s.max_lod += 1,
                KeyCode::ArrowDown => s.max_lod = s.max_lod.saturating_sub(1),
                KeyCode::ArrowRight => s.detail += 8.0,
                KeyCode::ArrowLeft => s.detail = (s.detail - 8.0).max(0.0),
                KeyCode::KeyT => s.tint_lod = !s.tint_lod,
                KeyCode::KeyO => s.outlines = !s.outlines,
                KeyCode::KeyV => s.smooth = if s.smooth > 0.0 { 0.0 } else { 1.0 },
                KeyCode::KeyP => s.plants = !s.plants,
                KeyCode::KeyM => s.mode = s.mode.next(),
                KeyCode::KeyL => s.walls = !s.walls,
                KeyCode::KeyR => self.spin = !self.spin,
                KeyCode::KeyG => state.app.land(),
                KeyCode::KeyB => _ = state.app.throw(),
                KeyCode::KeyX => state.app.clear(),
                KeyCode::F1 => {
                    if let Some(panel) = &mut state.panel {
                        panel.open = !panel.open;
                    }
                }
                KeyCode::F3 => {
                    if let Some(Panel { cards, .. }) = &mut state.panel {
                        cards.open = !cards.open;
                    }
                }
                KeyCode::F2 | KeyCode::PageDown | KeyCode::PageUp => {
                    if let Some(Panel { guide, .. }) = &mut state.panel {
                        match key {
                            KeyCode::PageDown => guide.turn(1),
                            KeyCode::PageUp => guide.turn(testbed::SCREENS.len() - 1),
                            _ if guide.open => guide.open = false,
                            _ => guide.turn(0),
                        }
                    }
                }
                KeyCode::Escape => event_loop.exit(),
                _ => {}
            }
            state.app.set(s);
        }

        fn draw(&mut self) -> Result<(), Box<dyn Error>> {
            let Some(state) = &mut self.state else {
                return Ok(());
            };
            if self.spin {
                state.app.drag(1.0, 0.0);
            }
            let seconds = ((now_ms() - self.last_frame) / 1e3).min(0.1) as f32;
            self.last_frame = now_ms();
            let axis = |plus, minus| {
                self.held.contains(&plus) as i32 as f32 - self.held.contains(&minus) as i32 as f32
            };
            let direction = Vec3::new(
                axis(KeyCode::KeyD, KeyCode::KeyA),
                axis(KeyCode::Space, KeyCode::KeyC),
                axis(KeyCode::KeyW, KeyCode::KeyS),
            );
            let boost = if self.held.contains(&KeyCode::ShiftLeft) {
                5.0
            } else {
                1.0
            };
            if let (true, Some(gamepads)) = (state.window.has_focus(), &mut state.gamepads) {
                gamepads.read(&mut state.app.pads);
            }
            state.app.steer(direction * boost, seconds);
            let size = state.window.inner_size();
            state.app.frame((size.width as i32, size.height as i32));
            if let Some(panel) = &mut state.panel {
                panel.draw(&state.window, &mut state.app, self.fps);
            }
            state.window.pre_present_notify();
            state.surface.swap_buffers(&state.context)?;
            self.frames += 1;
            let elapsed = now_ms() - self.frames_since;
            if elapsed > 500.0 {
                self.fps = self.frames as f64 * 1e3 / elapsed;
                let fps = self.fps;
                state
                    .window
                    .set_title(&format!("Lohko | {fps:.0} fps | {}", state.app.status()));
                (self.frames, self.frames_since) = (0, now_ms());
            }
            state.window.request_redraw();
            Ok(())
        }
    }

    impl ApplicationHandler for Shell {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.state.is_some() {
                return;
            }
            let result = self.open(event_loop).and_then(|mut state| {
                if self.options.offscreen() {
                    self.offscreen(&mut state.app)?;
                    event_loop.exit();
                } else {
                    state.window.request_redraw();
                }
                Ok(state)
            });
            match result {
                Ok(state) => self.state = Some(state),
                Err(error) => {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            let taken = self.state.as_mut().is_some_and(|s| {
                let State { panel, window, .. } = s;
                panel.as_mut().is_some_and(|p| p.takes(window, &event))
            });
            // Releases always count, or keys and drags would stick.
            let pressed = match &event {
                WindowEvent::KeyboardInput { event, .. } => event.state == ElementState::Pressed,
                WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
                WindowEvent::MouseWheel { .. } => true,
                _ => false,
            };
            if taken && pressed {
                return;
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
                    if let PhysicalKey::Code(key) = event.physical_key {
                        if event.state == ElementState::Released {
                            self.held.remove(&key);
                        } else {
                            self.held.insert(key);
                            self.key(key, event_loop);
                        }
                    }
                }
                WindowEvent::Focused(false) => self.held.clear(),
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => {
                    self.dragging = state == ElementState::Pressed;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    let (dx, dy) = (position.x - self.cursor.0, position.y - self.cursor.1);
                    self.cursor = (position.x, position.y);
                    if let (true, Some(state)) = (self.dragging, &mut self.state) {
                        state.app.drag(dx as f32, dy as f32);
                    }
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let steps = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                    };
                    if let Some(state) = &mut self.state {
                        state.app.scroll(steps);
                    }
                }
                WindowEvent::RedrawRequested => {
                    if let Err(error) = self.draw() {
                        self.error = Some(error);
                        event_loop.exit();
                    }
                }
                _ => {}
            }
        }
    }
}
