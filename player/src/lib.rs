//! Opens an app from its folder in a window, with keys, gamepads and sound. Another program can lay
//! a [`Tool`] over it.

#[cfg(not(target_arch = "wasm32"))]
mod tool;

#[cfg(not(target_arch = "wasm32"))]
pub use {
    glow,
    native::main,
    tool::{Start, Tool, Wish},
    winit,
};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        collections::{BTreeMap, BTreeSet},
        error::Error,
        ffi::CString,
        fs,
        io::{IsTerminal, Write},
        net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
        num::NonZeroU32,
        path::{Path, PathBuf},
        process::{Command, ExitCode},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        time::{Duration, Instant},
    };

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
    use lohko_app::{
        AXES, App, Asked, Asking, BUTTONS, Clip, Door, Fault, Files, Guest, Hearing, Here, Key,
        Line, Look, Package, Picture, Point, Session, Shot, Trees, Value, ask_room, open_files,
        read_link, secret, write_save,
    };
    use lohko_pads::gamepads::Gamepads;
    use lohko_render::draw::Renderer;
    use lohko_services::{Crew, Server, Services, Settings};
    use lohko_sound::Mixer;
    use winit::{
        application::ApplicationHandler,
        dpi::{LogicalSize, PhysicalPosition},
        event::{
            DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase,
            WindowEvent,
        },
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        keyboard::{KeyCode, ModifiersState, PhysicalKey},
        raw_window_handle::HasWindowHandle,
        window::{CursorGrabMode, Fullscreen, Window, WindowId},
    };

    use crate::tool::{Start, Tool, Wish};

    const HELP: &str = "\
lohko-player FOLDER [--save FILE] [--host ADDRESS [--invitation TEXT]]
            [--docs FOLDER] [--rooms SERVER]
lohko-player --join INVITATION|SERVER [--sign-in] [--name NAME] [--card TEXT]
            [--allow NAME] [--services FILE]
            [--fullscreen] [--mute] [--pace] [--classic-light] [--fps max|RATE] [--detail PART] [--people COUNT] [--screenshot FILE [--after SECONDS] [--bench-light]]

Opens an app in a window. --host lets people on other machines come in, as 0.0.0.0:7777, and
--join goes to such a host. --save goes on from that file if it is there, and writes it at the end
and whenever the app asks. An invitation is what a host says, or the link of a room on a server.
A server alone, as https://play.example.org, is for the world that is always open there, and with
--sign-in you are yourself there: you sign in once in your browser, which lasts for hours. --card
is what the app should know of you, such as the number of your look.
--host https://play.example.org opens it through a server instead: you sign in there in your
browser, the app stays on this machine, and friends come in from anywhere by a link. When an app
lets others in by itself, it goes through the server of --rooms or the `server` in its app.toml, and
without one is open to your own network. --docs is where your own files are, and --allow lets the app use a
folder there that it asks for, or speech, voice or mind. With what these are done is in --services,
or else in ~/.config/lohko/host.toml. --people shares the screen as if so many had a gamepad.

With --pace, F8 compares world lighting at detail 0.8 or higher.
Drag to look around, and turn the wheel to come closer. F11 fills the screen, F10 turns the sound
off and on, and Escape quits, unless the app uses that key. With voice, F9 turns the microphone on
and off. It is off at first, and the title of the window tells which. Tab goes to the first button
or field on the screen, and Escape back from there.";

    const RATE: u32 = 48_000;
    const STEP: f64 = 1.0 / 60.0;
    /// One that was stopped for long, or draws slowly, doesn't try to catch up with all of it.
    const BEHIND: f64 = 0.25;
    /// Steps that a new world gets before a tool stops it.
    const YOUNG: u32 = 900;
    /// How long one picture waits for more of them.
    const HURRY: Duration = Duration::from_millis(20);
    /// Milliseconds of each picture that go into making more of the land.
    const MAKING: f64 = 4.0;
    /// How often gamepads are asked while nothing else happens.
    const ASKED: Duration = Duration::from_millis(16);

    #[derive(Default)]
    struct Options {
        folder: PathBuf,
        fullscreen: bool,
        mute: bool,
        save: Option<PathBuf>,
        host: Option<String>,
        invitation: Option<String>,
        join: Option<String>,
        rooms: Option<String>,
        /// Is it opened to others at the start, through that server?
        opens: bool,
        name: String,
        card: String,
        signs: bool,
        screenshot: Option<PathBuf>,
        after: f64,
        /// Does it tell how evenly it draws?
        pace: bool,
        classic_light: bool,
        bench_light: bool,
        /// None follows the display, zero runs uncapped.
        interval: Option<Duration>,
        /// How much of what is far is drawn finely: 1 is all of it.
        detail: Option<f64>,
        docs: Option<PathBuf>,
        services: Option<PathBuf>,
        allow: Vec<String>,
        people: usize,
    }

    fn options(help: &str) -> Result<Options, String> {
        let mut all = Options::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--fullscreen" => all.fullscreen = true,
                "--mute" => all.mute = true,
                "--fps" => {
                    let rate = value()?;
                    all.interval = Some(if rate == "max" {
                        Duration::ZERO
                    } else {
                        let hz = rate
                            .parse::<NonZeroU32>()
                            .map_err(|_| "--fps needs max or a positive frame rate")?;
                        Duration::from_secs_f64(1.0 / f64::from(hz.get()))
                    });
                }
                "--bench-light" => all.bench_light = true,
                "--classic-light" => all.classic_light = true,
                "--pace" => all.pace = true,
                "--detail" => {
                    let text = value()?;
                    let part = text.parse().ok().filter(|p| (0.1..=1.0).contains(p));
                    all.detail = Some(part.ok_or(format!("{text}: from 0.1 to 1?"))?);
                }
                "--save" => all.save = Some(value()?.into()),
                "--host" => match value()? {
                    server if server.starts_with("https://") => {
                        all.rooms = Some(server);
                        all.opens = true;
                    }
                    at => all.host = Some(at),
                },
                "--invitation" => all.invitation = Some(value()?),
                "--join" => all.join = Some(value()?),
                "--rooms" => all.rooms = Some(value()?),
                "--name" => all.name = value()?,
                "--card" => all.card = value()?,
                "--sign-in" => all.signs = true,
                "--screenshot" => all.screenshot = Some(value()?.into()),
                "--docs" => all.docs = Some(value()?.into()),
                "--services" => all.services = Some(value()?.into()),
                "--allow" => all.allow.push(value()?),
                "--people" => {
                    let text = value()?;
                    all.people = text.parse().map_err(|_| format!("{text}: how many?"))?;
                }
                "--after" => {
                    let text = value()?;
                    all.after = text.parse().map_err(|_| format!("{text}: seconds?"))?;
                }
                _ if arg.starts_with('-') || all.folder != Path::new("") => {
                    return Err(help.into());
                }
                _ => all.folder = arg.into(),
            }
        }
        if (all.folder == Path::new("")) != all.join.is_some() {
            return Err(help.into());
        }
        if all.bench_light && (all.screenshot.is_none() || all.detail.is_some_and(|v| v < 0.8)) {
            return Err("--bench-light needs --screenshot FILE and detail of at least 0.8".into());
        }
        if all.signs && all.join.is_none() {
            return Err("--sign-in is for --join".into());
        }
        if all.card.len() > 256 {
            return Err("--card has at most 256 bytes".into());
        }
        Ok(all)
    }

    /// Does all that the arguments of the program say.
    pub fn main(tool: Option<Box<dyn Tool>>) -> ExitCode {
        match run(tool) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        }
    }

    fn lines(faults: Vec<Fault>) -> String {
        let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
        lines.join("\n")
    }

    /// The app of some files, as it was saved or as it begins.
    fn begin(files: &(Files, Vec<Files>), save: Option<&Path>) -> Result<App, Box<dyn Error>> {
        let package = Package::load(files.0.clone(), files.1.clone()).map_err(lines)?;
        package.notes.iter().for_each(|note| eprintln!("{note}"));
        Ok(match save {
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
        })
    }

    fn run(tool: Option<Box<dyn Tool>>) -> Result<(), Box<dyn Error>> {
        let own = tool.as_ref().map(|t| format!("{}\n\n{HELP}", t.help()));
        let options = options(own.as_deref().unwrap_or(HELP))?;
        let mut way = Way::None;
        let mut invitation = None;
        let mut title = "Lohko".to_owned();
        let services = Services::new(Settings::load(options.services.as_deref())?)?;
        let crew;
        let mut session = if let Some(link) = &options.join {
            let server = link.starts_with("https://").then(|| {
                let end = link[8..].find('/').map_or(link.len(), |at| at + 8);
                &link[..end]
            });
            let server = server.map(|at| services.server(at)).transpose()?;
            let link = match &server {
                Some(server) if !link.contains('#') => server.world()?,
                _ => link.clone(),
            };
            let (address, code) = read_link(&link)?;
            let signed = match &server {
                Some(server) if options.signs => Some(sign_in(server, &address)?),
                None if options.signs => return Err("only a server https://… signs you in".into()),
                _ => None,
            };
            way = Way::Line(Line::signed(&address, signed.as_deref())?);
            invitation = Some(link);
            crew = Crew::for_guest(services, &options.allow);
            let mut session = Session::guest(Guest::new(&code, &options.name, &secret()));
            if !options.card.is_empty() {
                session.introduce(&options.name, &options.card);
            }
            session
        } else {
            let files = open_files(&options.folder).map_err(lines)?;
            let save = options.save.as_deref().filter(|f| f.exists());
            let mut app = begin(&files, save)?;
            title.clone_from(&app.package().manifest.name);
            let docs = options.docs.as_deref();
            crew = Crew::for_app(&mut app, services, docs, &options.allow)?;
            if let Some(at) = &options.host {
                let code = options.invitation.clone().unwrap_or_else(secret);
                let door = Door::open(at).map_err(|e| format!("{at}: {e}"))?;
                println!("The invitation is ws://{}/#{code}", door.at());
                let mut at = door.at();
                if at.ip().is_unspecified() {
                    at.set_ip(address());
                }
                invitation = Some(format!("ws://{at}/#{code}"));
                way = Way::Door(door);
                Session::host(app, files, &code)?
            } else {
                Session::alone(app)
            }
        };
        let keys = session.sit("keys", "Keyboard");
        let mouse = session.sit("mouse", "Mouse");
        // The first gamepad belongs to the person at the keys, and each further one brings a person.
        if options.people > 1 {
            for _ in 0..options.people {
                session.sit("gamepad", "Nobody's gamepad");
            }
        }
        let mut mixer = Mixer::new(RATE);
        mixer.muted = options.mute;
        let mixer = Arc::new(Mutex::new(mixer));
        if options.screenshot.is_none() {
            let shared = mixer.clone();
            lohko_sound::speak(&title, RATE, move |out| lock(&shared).fill(out));
        }
        let mut shell = Shell {
            title,
            session,
            way,
            crew,
            told: false,
            keys,
            mouse,
            pressed: BTreeSet::new(),
            grabbed: false,
            quits: false,
            invitation,
            asked: None,
            turned: 0.0,
            focused: true,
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
            held: None,
            dragging: false,
            finger: None,
            modifiers: ModifiersState::empty(),
            copied: Copied::default(),
            behind: 0.0,
            young: 0,
            before: Instant::now(),
            deferred: false,
            began: Instant::now(),
            trees: Trees::grow(),
            moves: false,
            pace: (options.pace && options.screenshot.is_none()).then(Pace::new),
            options,
            state: None,
            desk: tool.map(|tool| Desk {
                tool,
                open: false,
                known: false,
            }),
            error: None,
        };
        EventLoop::new()?.run_app(&mut shell)?;
        shell.save();
        if shell.asked.take().is_some() {
            // So the server hears that it is over, and friends don't wait for us.
            std::thread::sleep(Duration::from_millis(200));
        }
        shell.error.map_or(Ok(()), Err)
    }

    /// The login of the person at a server: the one from before, or a new one by their browser.
    fn sign_in(server: &Server, address: &str) -> Result<String, Box<dyn Error>> {
        let place = address.split('/').nth(2).unwrap_or_default();
        let named = place.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "-");
        let file = data().map(|folder| folder.join("logins").join(named));
        let before = file.as_ref().and_then(|f| fs::read_to_string(f).ok());
        if let Some(session) = before
            && let Some(name) = server.whose(&session)?
        {
            println!("You are signed in as {name}.");
            return Ok(session);
        }
        if !std::io::stdin().is_terminal() {
            return Err("start it once in a terminal, to sign in".into());
        }
        let began = server.begin()?;
        println!("Sign in with Kota in your browser:\n{}", began.page);
        // Without a browser here, they can open the page themselves.
        let _ = show(&began.page);
        let (session, name) = server.finish(&began, |words| {
            print!("{words}");
            let mut line = String::new();
            let read = std::io::stdout().flush();
            let read = read.and_then(|()| std::io::stdin().read_line(&mut line));
            match read.map_err(|e| e.to_string())? {
                0 => Err("nobody signed in".into()),
                _ => Ok(line),
            }
        })?;
        println!("You are signed in as {name}.");
        if let Some(file) = file
            && let Err(why) = hide(&file, &session)
        {
            eprintln!("The login is not kept: {why}");
        }
        Ok(session)
    }

    /// Writes what only the person may read.
    fn hide(file: &Path, text: &str) -> std::io::Result<()> {
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
        let new = file.with_extension("new");
        // One that was left there may be open to others.
        let _ = fs::remove_file(&new);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&new)?.write_all(text.as_bytes())?;
        fs::rename(new, file)
    }

    /// Of this machine, as others near it reach it. Nothing is sent to find out.
    fn address() -> IpAddr {
        let found = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
            socket.connect("192.0.2.1:9")?;
            socket.local_addr()
        });
        found.map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |at| at.ip())
    }

    /// Shows a page in the browser of the person.
    fn show(page: &str) -> std::io::Result<()> {
        let mut open = if cfg!(windows) {
            let mut open = Command::new("rundll32");
            open.arg("url.dll,FileProtocolHandler");
            open
        } else if cfg!(target_os = "macos") {
            Command::new("open")
        } else {
            Command::new("xdg-open")
        };
        let mut child = open.arg(page).spawn()?;
        // Some of them stay until the browser ends.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Where what belongs to the person is.
    fn data() -> Option<PathBuf> {
        let folder = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share"));
        let windows = || std::env::var_os("APPDATA").map(PathBuf::from);
        Some(folder.or_else(home).or_else(windows)?.join("lohko"))
    }

    fn keep(file: &Path, value: &Value) -> Result<(), Box<dyn Error>> {
        fs::create_dir_all(file.parent().ok_or("it has no folder")?)?;
        // Never half of it.
        let new = file.with_extension("new");
        fs::write(&new, serde_json::to_vec(value)?)?;
        Ok(fs::rename(new, file)?)
    }

    fn lock(mixer: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
        // A panic elsewhere leaves nothing half done that would matter here.
        mixer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    struct State {
        // Dropped in this order: what is in the graphics card before the window.
        picture: Picture,
        gl: Arc<glow::Context>,
        surface: Surface<WindowSurface>,
        context: PossiblyCurrentContext,
        window: Window,
    }

    struct Pad {
        device: Option<i64>,
        was: Vec<f64>,
    }

    /// What was copied, also in other windows. Without a desktop, only here.
    #[derive(Default)]
    struct Copied {
        system: Option<arboard::Clipboard>,
        own: String,
    }

    impl Copied {
        fn system(&mut self) -> Option<&mut arboard::Clipboard> {
            if self.system.is_none() {
                self.system = arboard::Clipboard::new().ok();
            }
            self.system.as_mut()
        }
    }

    impl Clip for Copied {
        fn get(&mut self) -> Option<String> {
            let text = self.system().and_then(|c| c.get_text().ok());
            Some(text.unwrap_or_else(|| self.own.clone()))
        }

        fn set(&mut self, text: String) {
            self.own.clone_from(&text);
            if let Some(system) = self.system() {
                let _ = system.set_text(text);
            }
        }
    }

    /// To other machines.
    enum Way {
        None,
        Door(Door),
        Line(Line),
    }

    struct Desk {
        tool: Box<dyn Tool>,
        /// Is it in use? If not, the app has the window, and the tool keeps what was done.
        open: bool,
        /// Was it ever?
        known: bool,
    }

    struct Shell {
        title: String,
        options: Options,
        session: Session,
        way: Way,
        crew: Crew,
        /// Does the title say which app it is, and are the keys written down?
        told: bool,
        keys: Option<i64>,
        mouse: Option<i64>,
        /// The buttons of the mouse that the app knows to be down.
        pressed: BTreeSet<&'static str>,
        /// Does the window hold the mouse, without a pointer?
        grabbed: bool,
        quits: bool,
        /// For others, if they can come in.
        invitation: Option<String>,
        /// Someone here opens the world through a server, or has done so. It ends with this.
        asked: Option<(i64, Asking)>,
        /// Notches of the wheel that the app doesn't know yet.
        turned: f64,
        focused: bool,
        pads: BTreeMap<u32, Pad>,
        gamepads: Gamepads,
        hearing: Hearing,
        mixer: Arc<Mutex<Mixer>>,
        look: Look,
        pointer: Option<(f64, f64)>,
        /// Where the pointer was before the tool held it.
        held: Option<(f64, f64)>,
        dragging: bool,
        /// The first finger on the glass.
        finger: Option<u64>,
        modifiers: ModifiersState,
        copied: Copied,
        /// Seconds that the app still has to take steps for.
        behind: f64,
        /// So many steps the world still goes on while a tool is open, as apps make theirs then.
        young: u32,
        before: Instant,
        deferred: bool,
        began: Instant,
        /// For the land, if there is one.
        trees: Trees,
        /// Does the picture move by itself?
        moves: bool,
        pace: Option<Pace>,
        state: Option<State>,
        desk: Option<Desk>,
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
            let swap = if self.options.interval.is_some() {
                SwapInterval::DontWait
            } else {
                SwapInterval::Wait(NonZeroU32::MIN)
            };
            if let Err(why) = surface.set_swap_interval(&context, swap)
                && self.options.interval.is_some()
            {
                eprintln!("The display may still limit the frame rate: {why}");
            }
            let mut picture = Picture::new(Renderer::new(gl())?);
            picture.ease = self.options.detail.unwrap_or(1.0);
            picture.effects.world_light = !self.options.classic_light;
            picture.making = Some(MAKING);
            Ok(State {
                picture,
                gl: Arc::new(gl()),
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
                    self.session.rise(device);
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
                    device: self.session.sit("gamepad", "Gamepad"),
                    was: vec![0.0; now.len()],
                });
                let Some(device) = own.device else { continue };
                for ((name, new), old) in names.zip(&now).zip(&own.was) {
                    if new != old {
                        self.session.feel(device, name, *new);
                    }
                }
                own.was = now;
            }
        }

        fn frame(&mut self) -> Result<(), Box<dyn Error>> {
            self.ask();
            self.trees.take();
            let now = Instant::now();
            let passed = now.duration_since(self.before).as_secs_f64();
            self.before = now;
            self.behind = (self.behind + passed).min(BEHIND);
            let mut laps = Laps::new(now);
            self.tend()?;
            laps.lap(0);
            // While a tool is open, the world stands still, unless others are in it.
            let desk = self.desk.as_ref().filter(|d| d.open);
            let still = desk.is_some_and(|d| !d.tool.plays()) && self.young == 0;
            let stands = still && !matches!(self.way, Way::Door(_));
            while self.young > 0 && now.elapsed() < HURRY && self.session.awake() {
                self.session.step();
                self.young -= 1;
            }
            if stands {
                self.behind = 0.0;
            }
            while self.behind >= STEP && self.session.awake() {
                self.session.step();
                self.behind -= STEP;
                laps.steps += 1;
            }
            laps.lap(1);
            if !self.session.awake() {
                self.behind = 0.0;
            }
            self.crew.tend(&mut self.session);
            self.obey()?;
            self.enter();
            self.tend()?;
            self.tell();
            laps.lap(2);
            let wants = self.session.app_mut().is_some_and(|app| {
                app.take_log().iter().for_each(|line| eprintln!("{line}"));
                // Nothing here can shake a gamepad yet.
                app.take_rumbles();
                app.wants_save()
            });
            if wants {
                self.save();
            }
            let wishes = self.work();
            let Some(state) = &mut self.state else {
                return Ok(());
            };
            let part = if stands { 1.0 } else { self.behind / STEP };
            let between = self.session.between(part);
            let Some(app) = self.session.app_mut() else {
                return Ok(());
            };
            let eye = state.picture.eye(self.look);
            lock(&self.mixer).set(self.hearing.listen(app, eye.as_ref()));
            laps.lap(3);
            let seconds = self.began.elapsed().as_secs_f32() % 3600.0;
            let shot = shot(&state.window, self.look, between, seconds);
            self.moves = self.session.draw(&mut state.picture, &shot);
            state
                .picture
                .trouble()
                .iter()
                .for_each(|t| eprintln!("{t}"));
            if let Some(desk) = self.desk.as_mut().filter(|d| d.open) {
                desk.tool.paint(&state.window);
            }
            laps.lap(4);
            state.surface.swap_buffers(&state.context)?;
            laps.lap(5);
            let pending = state.picture.pending();
            if let Some(pace) = &mut self.pace {
                pace.note(passed, &laps, pending, self.options.interval);
            }
            wishes.into_iter().for_each(|wish| self.grant(wish));
            Ok(())
        }

        /// Lets the tool work, if it is open.
        fn work(&mut self) -> Vec<Wish> {
            let Some(state) = &mut self.state else {
                return Vec::new();
            };
            state.picture.gaze = None;
            let Some(desk) = self.desk.as_mut().filter(|d| d.open) else {
                return Vec::new();
            };
            let Some(app) = self.session.app_mut() else {
                return Vec::new();
            };
            let (wishes, gaze) = desk.tool.work(&state.window, app);
            state.picture.gaze = Some(gaze);
            wishes
        }

        /// Between the app and the tool.
        fn switch(&mut self, event_loop: &ActiveEventLoop) {
            if self.desk.is_none() {
                return;
            }
            if matches!(self.way, Way::Line(_)) {
                eprintln!("only the host can change this world");
                return;
            }
            self.rest();
            if let (Some(desk), Some(state), Some(app)) =
                (&mut self.desk, &self.state, self.session.app())
            {
                if !desk.known {
                    desk.tool.start(Start {
                        event_loop,
                        gl: state.gl.clone(),
                        app,
                        save: self.options.save.as_deref(),
                        services: self.options.services.as_deref(),
                    });
                    desk.known = true;
                }
                desk.open = !desk.open;
            }
            self.redraw();
        }

        fn grant(&mut self, wish: Wish) {
            let Some(desk) = &mut self.desk else { return };
            match wish {
                Wish::Save(file) => {
                    let Some(app) = self.session.app() else {
                        return;
                    };
                    let folder = file.parent().map_or(Ok(()), fs::create_dir_all);
                    let done = folder.and_then(|()| write_save(&file, app));
                    let done = done.map_err(|why| format!("{}: {why}", file.display()));
                    desk.tool.saved(done.map(|()| file));
                }
                Wish::Open(file) => {
                    if let Err(why) = self.reopen(file)
                        && let Some(desk) = &mut self.desk
                    {
                        desk.tool.failed(&why.to_string());
                    }
                }
                Wish::Leave => {
                    desk.open = false;
                    self.rest();
                }
                Wish::Quit => {
                    // Who doesn't want the changes doesn't want them in the usual file either.
                    if desk.tool.changed() {
                        self.options.save = None;
                    }
                    self.quits = true;
                }
            }
        }

        /// Goes on in another world of the same app, or in a new one.
        fn reopen(&mut self, file: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
            if !matches!(self.way, Way::None) {
                return Err("others are in this world".into());
            }
            let files = open_files(&self.options.folder).map_err(lines)?;
            let mut app = begin(&files, file.as_deref())?;
            let services = Services::new(Settings::load(self.options.services.as_deref())?)?;
            let docs = self.options.docs.as_deref();
            self.crew = Crew::for_app(&mut app, services, docs, &self.options.allow)?;
            self.young = if file.is_none() { YOUNG } else { 0 };
            if let Some(desk) = &mut self.desk {
                desk.tool.opened(&app, file);
            }
            // The usual file is of the world that was there.
            self.options.save = None;
            self.settle(Session::alone(app));
            Ok(())
        }

        /// Lets go of all that is held.
        fn rest(&mut self) {
            self.let_go();
            // Keys that go up now are not told, so all are let go.
            if let Some(keys) = self.keys.take() {
                self.session.rise(keys);
                self.keys = self.session.sit("keys", "Keyboard");
            }
            self.dragging = false;
            self.session.screen().away();
            self.redraw();
        }

        /// The window closes, unless the tool has something to ask first.
        fn quit(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(desk) = self.desk.as_mut().filter(|d| d.known)
                && !desk.tool.may_quit()
            {
                desk.open = true;
                self.redraw();
                return;
            }
            event_loop.exit();
        }

        /// Takes what came from other machines, and sends what is for them.
        fn tend(&mut self) -> Result<(), String> {
            match &mut self.way {
                Way::None => Ok(()),
                Way::Door(door) => {
                    door.tend(&mut self.session);
                    Ok(())
                }
                Way::Line(line) => line.tend(&mut self.session),
            }
        }

        /// Does what scripts want of this machine.
        fn obey(&mut self) -> Result<(), Box<dyn Error>> {
            for (person, what, value) in self.session.orders() {
                let mut rest = match value {
                    Value::List(list) => list.into_iter(),
                    _ => continue,
                };
                let first = rest.next();
                let text = first.as_ref().and_then(Value::text).unwrap_or_default();
                match what.as_str() {
                    "quit" => self.quits = true,
                    "copy" => Clip::set(&mut self.copied, text.to_owned()),
                    "full" => {
                        self.fill(first == Some(Value::Flag(true)));
                        self.tell_here(person);
                    }
                    "keep" => {
                        if let (Some(file), Some(value)) = (self.kept(), first)
                            && let Err(why) = keep(&file, &value)
                        {
                            eprintln!("{}: {why}", file.display());
                        }
                    }
                    "recall" => self.tell_here(person),
                    "host" if self.server().is_some() => self.ask_room(person),
                    "host" => {
                        if let Err(why) = self.share() {
                            self.session
                                .tell_machine(person, "failed", why.as_str().into());
                        }
                        self.tell_here(person);
                    }
                    "join" => {
                        let name = rest.next();
                        let name = name.as_ref().and_then(Value::text).unwrap_or_default();
                        if let Err(why) = self.go(text, name) {
                            self.session
                                .tell_machine(person, "failed", why.as_str().into());
                        }
                        // It is another app now.
                        break;
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        /// The server through which others come in, if there is one.
        fn server(&self) -> Option<String> {
            let own = || self.session.app()?.package().manifest.server.clone();
            self.options.rooms.clone().or_else(own)
        }

        /// Asks the server to let others come. The person signs in there, in their browser.
        fn ask_room(&mut self, person: i64) {
            let app = self.session.app().map(|app| &app.package().manifest);
            let asked = match (app, self.server()) {
                (Some(app), Some(server)) if matches!(self.way, Way::None) => {
                    ask_room(&server, app)
                }
                _ => Err("this world can't be opened to others".into()),
            };
            match asked {
                Ok(asked) => self.asked = Some((person, asked)),
                Err(why) => self.say(person, &why),
            }
        }

        /// Tells a person here, and whoever has started the program.
        fn say(&mut self, person: i64, words: &str) {
            eprintln!("{words}");
            self.session.tell_machine(person, "failed", words.into());
        }

        /// Opens the world as soon as the server has a link for it, and closes it with that.
        fn enter(&mut self) {
            while let Some((person, asked)) = &mut self.asked {
                let person = *person;
                if let (Way::Door(_), Some(app)) = (&self.way, self.session.app()) {
                    asked.tell(app);
                }
                let Ok(news) = asked.try_recv() else {
                    return;
                };
                match news {
                    Asked::Open(page, code) => {
                        let words = match show(&page) {
                            Ok(()) => format!(
                                "Sign in with Kota in your browser, and open the game there. The code is {code}."
                            ),
                            Err(_) => format!("Open this in a browser: {page} The code is {code}."),
                        };
                        self.say(person, &words);
                    }
                    Asked::Invite(link, places) => match self.open_by(&link, places) {
                        Ok(()) => {
                            println!("Others come in by {link}");
                            self.session.tell_machine(
                                person,
                                "failed",
                                "Your world is open now.".into(),
                            );
                            self.tell_here(person);
                        }
                        Err(why) => {
                            self.asked = None;
                            self.say(person, &why);
                        }
                    },
                    Asked::Failed(why) => {
                        self.asked = None;
                        if matches!(self.way, Way::Door(_)) {
                            self.way = Way::None;
                            self.session.shut();
                            self.invitation = None;
                        }
                        self.say(person, &why);
                        self.tell_here(person);
                    }
                }
            }
        }

        /// Others come in by this link, which may be another one than before.
        fn open_by(&mut self, link: &str, places: i64) -> Result<(), String> {
            let (_, code) = read_link(link)?;
            if !matches!(self.way, Way::Door(_)) {
                let door = self.asked.as_mut().and_then(|(_, asked)| asked.door());
                let door = door.ok_or("it is shared already")?;
                let files = open_files(&self.options.folder);
                let files = files.map_err(|_| "its files can't be read any more")?;
                let app = self.session.app_mut().ok_or("there is no world")?;
                app.limit_room(places)?;
                self.session.share(files, &code)?;
                self.way = Way::Door(door);
            }
            self.invitation = Some(link.to_owned());
            Ok(())
        }

        fn tell_here(&mut self, person: i64) {
            let read = |file: PathBuf| serde_json::from_slice(&fs::read(file).ok()?).ok();
            let full = self.state.as_ref().map(|s| s.window.fullscreen().is_some());
            let mut can = vec!["copy", "full", "join", "quit"];
            let shared = self
                .session
                .app()
                .is_some_and(|a| a.package().manifest.shared);
            if shared && matches!(self.way, Way::None) {
                can.push("host");
                if self.server().is_some() {
                    can.push("rooms");
                }
            }
            let here = Here {
                kept: self.kept().and_then(read),
                can,
                full: full.unwrap_or(false),
                invitation: self.invitation.clone(),
            };
            self.session.tell_here(person, here);
        }

        /// Where the choices of a person for this app are.
        fn kept(&self) -> Option<PathBuf> {
            let id = &self.session.app()?.package().manifest.id;
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
            // The app may come from someone else.
            if id.is_empty() || id.len() > 64 || !id.chars().all(plain) {
                return None;
            }
            Some(data()?.join("settings").join(format!("{id}.json")))
        }

        /// Lets others in from now on.
        fn share(&mut self) -> Result<(), String> {
            if !matches!(self.way, Way::None) {
                return Err("it is shared already".into());
            }
            let files = open_files(&self.options.folder);
            let files = files.map_err(|_| "its files can't be read any more")?;
            let code = secret();
            // The usual door, or any that is free.
            let door = Door::open("0.0.0.0:7777").or_else(|_| Door::open("0.0.0.0:0"));
            let door = door.map_err(|why| why.to_string())?;
            self.session.share(files, &code)?;
            let at = SocketAddr::new(address(), door.at().port());
            self.invitation = Some(format!("ws://{at}/#{code}"));
            self.way = Way::Door(door);
            Ok(())
        }

        /// To the world of someone else, instead of this one.
        fn go(&mut self, link: &str, name: &str) -> Result<(), String> {
            let (address, code) = read_link(link.trim())?;
            let line = Line::to(&address).map_err(|why| why.to_string())?;
            self.save();
            let name: String = name.chars().take(30).collect();
            let guest = Session::guest(Guest::new(&code, &name, &secret()));
            self.way = Way::Line(line);
            self.invitation = Some(link.trim().to_owned());
            self.asked = None;
            // What was saved of the other app isn't of this one.
            self.options.save = None;
            if let Some(mut desk) = self.desk.take().filter(|d| d.known) {
                desk.tool.close();
            }
            self.settle(guest);
            Ok(())
        }

        /// The window is of another session from now on.
        fn settle(&mut self, session: Session) {
            self.session = session;
            self.hearing = Hearing::default();
            if let Some(state) = &mut self.state {
                state.picture.clear();
            }
            self.told = false;
            self.pressed.clear();
            self.keys = self.session.sit("keys", "Keyboard");
            self.mouse = self.session.sit("mouse", "Mouse");
            // They are asked again, and sit down there.
            self.pads.clear();
        }

        fn fill(&self, full: bool) {
            if let Some(State { window, .. }) = &self.state {
                window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
            }
        }

        /// Once the app is known: what it is, and what its keys do.
        fn tell(&mut self) {
            let Some(app) = self.session.app().filter(|_| !self.told) else {
                return;
            };
            self.told = true;
            let package = app.package();
            println!("{} {}", package.manifest.name, package.manifest.version);
            for action in &package.actions {
                let pad = action.pad.iter().map(|p| format!("gamepad {p}"));
                let mouse = action.mouse.iter().map(|m| format!("mouse {m}"));
                let keys = action.keys.iter().cloned();
                let ways: Vec<String> = keys.chain(mouse).chain(pad).collect();
                println!("  {}: {}", action.hint, ways.join(", "));
            }
            self.title = package.manifest.name.clone();
            if self.options.allow.iter().any(|name| name == "voice") {
                println!("  Let others hear you, or no longer: F9");
            }
            self.entitle();
        }

        /// The title always tells whether others hear the person.
        fn entitle(&self) {
            let Some(state) = &self.state else { return };
            let has = self.options.allow.iter().any(|name| name == "voice");
            let title = match (has, self.crew.speaks()) {
                (false, _) => self.title.clone(),
                (true, false) => format!("{} (microphone off, F9)", self.title),
                (true, true) => format!("{} (MICROPHONE ON, F9)", self.title),
            };
            state.window.set_title(&title);
        }

        /// The app goes on if that fails.
        fn save(&self) {
            if let (Some(file), Some(app)) = (&self.options.save, self.session.app())
                && let Err(error) = write_save(file, app)
            {
                eprintln!("{}: {error}", file.display());
            }
        }

        fn shoot(&mut self, file: &Path) -> Result<(), Box<dyn Error>> {
            for _ in 0..(self.options.after / STEP) as u32 {
                self.tend()?;
                self.session.step();
                // Others need time as well.
                if !matches!(self.way, Way::None) {
                    std::thread::sleep(Duration::from_secs_f64(STEP));
                }
            }
            self.frame()?;
            if self.desk.is_some() {
                // Its panels know their sizes after a few of them.
                (0..4).try_for_each(|_| self.frame())?;
            }
            let state = self.state.as_mut().ok_or("no window")?;
            let size = state.window.inner_size();
            let whole = (size.width as i32, size.height as i32);
            self.session.app().ok_or("the host doesn't answer")?;
            let shot = shot(&state.window, self.look, 0.0, 0.0);
            state.picture.whole = true;
            self.session.draw(&mut state.picture, &shot);
            if self.options.bench_light {
                // Same camera, geometry, animation time and weather. Complete
                // GPU work before timing the next sample. No buffer swaps.
                let enabled = state.picture.effects.world_light;
                // The initial still loaded every chunk. Resume normal incremental
                // drawing so we do not regenerate the entire sky every frame.
                state.picture.whole = false;
                let mut times = [Vec::new(), Vec::new()];
                for i in 0..68 {
                    for mode in [i % 2, 1 - i % 2] {
                        state.picture.effects.world_light = mode != 0;
                        let start = Instant::now();
                        self.session.draw(&mut state.picture, &shot);
                        // SAFETY: the window's context is current throughout shoot.
                        unsafe { state.gl.finish() };
                        if i >= 8 {
                            times[mode].push(start.elapsed().as_secs_f64() * 1000.);
                        }
                    }
                }
                for (name, mut ms) in ["classic", "world"].into_iter().zip(times) {
                    ms.sort_by(f64::total_cmp);
                    let in_time = ms.iter().filter(|&&v| v <= 1000. / 60.).count();
                    eprintln!(
                        "{name} (draw + GPU, no swap): median {:.2} ms, p95 {:.2} ms, {in_time}/60 within 16.67 ms",
                        ms[29], ms[56]
                    );
                }
                state.picture.effects.world_light = enabled;
                state.picture.whole = true;
                self.session.draw(&mut state.picture, &shot);
            }
            state
                .picture
                .trouble()
                .iter()
                .for_each(|t| eprintln!("{t}"));
            if let Some(desk) = self.desk.as_mut().filter(|d| d.open) {
                self.session
                    .app_mut()
                    .map(|app| desk.tool.work(&state.window, app));
                desk.tool.paint(&state.window);
            }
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

        /// Holds the mouse or lets it go, as the app wants now.
        fn grab(&mut self) {
            let desk = self.desk.as_ref().filter(|d| d.open);
            let tooled = desk.is_some();
            let wanted = desk.map_or_else(|| self.session.grabs(), |d| d.tool.holds_mouse());
            let wanted = self.focused && wanted;
            let Some(State { window, .. }) = &self.state else {
                return;
            };
            if wanted == self.grabbed {
                return;
            }
            self.grabbed = wanted;
            let done = if wanted {
                // Not all systems can lock it. In the window it moves as well.
                let locked = window.set_cursor_grab(CursorGrabMode::Locked);
                locked.or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
            } else {
                window.set_cursor_grab(CursorGrabMode::None)
            };
            if let Err(why) = done {
                eprintln!("the mouse can't be held: {why}");
            }
            window.set_cursor_visible(!wanted);
            if tooled {
                if wanted {
                    self.held = self.pointer;
                } else if let Some((x, y)) = self.held.take() {
                    // Where it was when one began to look around.
                    _ = window.set_cursor_position(PhysicalPosition::new(x, y));
                }
            }
            self.dragging = false;
            self.let_go();
            if wanted {
                self.session.screen().away();
            }
        }

        fn click(&mut self, button: &'static str, down: bool) {
            let changed = if down {
                self.pressed.insert(button)
            } else {
                self.pressed.remove(button)
            };
            if let Some(mouse) = self.mouse.filter(|_| changed) {
                self.session.feel(mouse, button, f64::from(u8::from(down)));
            }
        }

        fn let_go(&mut self) {
            for button in std::mem::take(&mut self.pressed) {
                if let Some(mouse) = self.mouse {
                    self.session.feel(mouse, button, 0.0);
                }
            }
        }

        fn key(&mut self, key: KeyCode, down: bool, event_loop: &ActiveEventLoop) {
            match key {
                KeyCode::Escape if !self.session.escapes() => self.quit(event_loop),
                KeyCode::F4 if down => self.switch(event_loop),
                KeyCode::F8 if self.options.pace => {
                    if down && let Some(state) = self.state.as_mut() {
                        let light = &mut state.picture.effects.world_light;
                        *light = !*light;
                        println!("World lighting requested: {}", *light);
                    }
                }
                KeyCode::F9 if down => {
                    self.crew.speak(!self.crew.speaks());
                    self.entitle();
                }
                KeyCode::F10 if down => {
                    let mut mixer = lock(&self.mixer);
                    mixer.muted = !mixer.muted;
                }
                KeyCode::F11 if down => {
                    let full = self.state.as_ref().map(|s| s.window.fullscreen().is_some());
                    self.fill(full == Some(false));
                }
                _ => {
                    if let Some(keys) = self.keys {
                        // They are named as in browsers.
                        self.session
                            .feel(keys, &format!("{key:?}"), f64::from(u8::from(down)));
                    }
                }
            }
        }

        /// Where the mouse or a finger is, in points. True if the 2D tree or a camera of the app has
        /// something there. A mouse that goes down elsewhere than in the 2D tree is a button too.
        fn point(&mut self, at: (f64, f64), how: Point, touch: bool) -> bool {
            let sharp = self.state.as_ref().map_or(1.0, |s| s.window.scale_factor());
            let at = [(at.0 / sharp) as f32, (at.1 / sharp) as f32];
            let mut own = self.session.point(at, how, touch);
            if !own && !touch && how == Point::Down {
                self.click("mouse-left", true);
            }
            if let Some(state) = self.state.as_ref().filter(|_| !own) {
                let size = state.window.inner_size();
                let part = |v: f32, whole: u32| f64::from(v) * sharp / f64::from(whole.max(1));
                let at = [part(at[0], size.width), part(at[1], size.height)];
                own = self.session.aim(&state.picture, at, how);
            }
            if self.session.screen().stale() {
                self.redraw();
            }
            own
        }

        fn turn(&mut self, yaw: f64, pitch: f64, far: f64) {
            self.look.yaw += yaw as f32;
            self.look.pitch = (self.look.pitch + pitch as f32).clamp(-0.3, 1.5);
            self.look.far = (self.look.far * far as f32).clamp(1.2, 12.0);
        }

        /// Gives what happens in the window to the tool. True if it is not for the app then.
        fn tooled(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) -> bool {
            let (Some(desk), Some(state)) = (self.desk.as_mut().filter(|d| d.open), &self.state)
            else {
                return false;
            };
            if let WindowEvent::KeyboardInput { event: key, .. } = event
                && key.state == ElementState::Pressed
                && !key.repeat
                && let PhysicalKey::Code(code @ (KeyCode::F4 | KeyCode::F10 | KeyCode::F11)) =
                    key.physical_key
            {
                self.key(code, true, event_loop);
                return true;
            }
            desk.tool.hear(&state.window, event);
            if let WindowEvent::CursorMoved { position, .. } = event
                && !self.grabbed
            {
                self.pointer = Some((position.x, position.y));
            }
            matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::Touch(_)
            )
        }

        fn redraw(&self) {
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
    }

    /// What one picture spent its time on, in milliseconds.
    struct Laps {
        last: Instant,
        each: [f64; 6],
        steps: u32,
    }

    impl Laps {
        const NAMES: [&str; 6] = ["line", "steps", "tasks", "sound", "draw", "show"];

        fn new(last: Instant) -> Self {
            let each = [0.0; 6];
            Self {
                last,
                each,
                steps: 0,
            }
        }

        fn lap(&mut self, what: usize) {
            let now = Instant::now();
            self.each[what] += now.duration_since(self.last).as_secs_f64() * 1000.0;
            self.last = now;
        }

        fn words(&self) -> String {
            let each = Self::NAMES.iter().zip(self.each);
            let each: Vec<_> = each.map(|(n, ms)| format!("{n} {ms:.1}")).collect();
            each.join(", ")
        }
    }

    /// How evenly pictures come. It tells of that every few seconds.
    struct Pace {
        since: Instant,
        /// Seconds between pictures.
        gaps: Vec<f64>,
        all: Laps,
        /// The picture that took longest.
        worst: (f64, String),
    }

    impl Pace {
        const EVERY: f64 = 5.0;

        fn new() -> Self {
            Self {
                since: Instant::now(),
                gaps: Vec::new(),
                all: Laps::new(Instant::now()),
                worst: (0.0, String::new()),
            }
        }

        fn note(&mut self, passed: f64, laps: &Laps, pending: usize, interval: Option<Duration>) {
            self.gaps.push(passed);
            let mut long = 0.0;
            for (all, one) in self.all.each.iter_mut().zip(laps.each) {
                *all += one;
                long += one;
            }
            self.all.steps += laps.steps;
            if long > self.worst.0 {
                self.worst = (long, format!("{}, {} steps", laps.words(), laps.steps));
            }
            let time = self.since.elapsed().as_secs_f64();
            if time < Self::EVERY {
                return;
            }
            self.gaps.sort_by(f64::total_cmp);
            let count = self.gaps.len();
            let gap = |part: f64| self.gaps[((count - 1) as f64 * part) as usize] * 1000.0;
            let target = interval
                .filter(|gap| !gap.is_zero())
                .map_or(STEP, |gap| gap.as_secs_f64());
            let late = self.gaps.iter().filter(|g| **g > 1.5 * target).count();
            self.all
                .each
                .iter_mut()
                .for_each(|all| *all /= count as f64);
            eprintln!(
                "pace: {:.0} pictures a second, {late} of {count} late; ms between them: half {:.1}, \
                 most {:.1}, longest {:.1}. Each: {}; {:.0} steps a second. Longest: {:.0}: {}. Land \
                 to make: {pending}",
                count as f64 / time,
                gap(0.5),
                gap(0.95),
                gap(1.0),
                self.all.words(),
                f64::from(self.all.steps) / time,
                self.worst.0,
                self.worst.1,
            );
            *self = Self::new();
        }
    }

    fn shot(window: &Window, look: Look, between: f64, seconds: f32) -> Shot {
        let size = window.inner_size();
        Shot {
            size: (size.width as i32, size.height as i32),
            sharp: window.scale_factor() as f32,
            look,
            between,
            seconds,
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
                if self.desk.is_some() {
                    self.switch(event_loop);
                    let saved = self.options.save.as_deref().is_some_and(Path::exists);
                    if !saved && self.desk.as_ref().is_some_and(|d| d.open) {
                        self.young = YOUNG;
                    }
                }
                if std::mem::take(&mut self.options.opens) {
                    self.ask_room(self.session.first());
                }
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
            self.grab();
            if let Err(why) = self.tend() {
                self.error = Some(why.into());
                event_loop.exit();
            }
            self.enter();
            let tooled = self.desk.as_ref().is_some_and(|d| d.open);
            if self.deferred
                || tooled
                || self.session.awake()
                || self.moves
                || self.session.screen().stale()
            {
                if let Some(interval) = self.options.interval
                    && self.before.elapsed() < interval
                {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(self.before + interval));
                    return;
                }
                self.redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                event_loop.set_control_flow(ControlFlow::wait_duration(ASKED));
            }
        }

        fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
            if let Some(desk) = self.desk.as_mut().filter(|d| d.open) {
                if let (DeviceEvent::MouseMotion { delta: (x, y) }, true) = (event, self.grabbed) {
                    let sharp = self.state.as_ref().map_or(1.0, |s| s.window.scale_factor());
                    desk.tool.motion(x / sharp, y / sharp);
                }
                return;
            }
            if let (DeviceEvent::MouseMotion { delta: (x, y) }, true, Some(mouse)) =
                (event, self.grabbed, self.mouse)
            {
                for (control, far) in [("mouse-x", x), ("mouse-y", -y)] {
                    if far != 0.0 {
                        self.session.feel(mouse, control, far);
                    }
                }
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if self.tooled(event_loop, &event) {
                return;
            }
            match event {
                WindowEvent::CloseRequested => self.quit(event_loop),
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
                WindowEvent::ModifiersChanged(now) => self.modifiers = now.state(),
                WindowEvent::KeyboardInput { event, .. } => {
                    let PhysicalKey::Code(code) = event.physical_key else {
                        return;
                    };
                    let down = event.state == ElementState::Pressed;
                    let name = format!("{code:?}");
                    let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
                    let key = Key {
                        code: &name,
                        text: event.text.as_deref(),
                        shift: self.modifiers.shift_key(),
                        // On some keyboards, AltGr looks like Ctrl and Alt.
                        ctrl: ctrl && !self.modifiers.alt_key(),
                    };
                    let keys = self.keys.unwrap_or_default();
                    let own = down && self.session.key(keys, &key, &mut self.copied, true);
                    if !own && !event.repeat {
                        self.key(code, down, event_loop);
                    }
                    self.redraw();
                }
                WindowEvent::Focused(true) => self.focused = true,
                WindowEvent::Focused(false) => {
                    self.focused = false;
                    self.rest();
                }
                WindowEvent::CursorLeft { .. } if !self.dragging => {
                    self.session.screen().away();
                    self.redraw();
                }
                WindowEvent::Touch(touch) => {
                    let at = (touch.location.x, touch.location.y);
                    let how = match touch.phase {
                        TouchPhase::Started if self.finger.is_none() => {
                            self.finger = Some(touch.id);
                            Point::Down
                        }
                        _ if self.finger != Some(touch.id) => return,
                        TouchPhase::Moved => Point::Move,
                        TouchPhase::Ended => {
                            self.finger = None;
                            Point::Up
                        }
                        _ => {
                            self.finger = None;
                            self.session.screen().away();
                            return;
                        }
                    };
                    let own = self.point(at, how, true);
                    match how {
                        Point::Down => self.dragging = !own,
                        Point::Up => self.dragging = false,
                        Point::Move => {
                            if let (true, Some(old)) = (self.dragging, self.pointer) {
                                self.turn((old.0 - at.0) * 0.008, (at.1 - old.1) * 0.008, 1.0);
                            }
                        }
                    }
                    self.pointer = Some(at);
                    self.redraw();
                }
                WindowEvent::MouseInput { state, button, .. }
                    if self.grabbed || button != MouseButton::Left =>
                {
                    let down = state == ElementState::Pressed;
                    let name = match button {
                        MouseButton::Left => "mouse-left",
                        MouseButton::Right => "mouse-right",
                        MouseButton::Middle => "mouse-middle",
                        MouseButton::Back => "mouse-back",
                        MouseButton::Forward => "mouse-forward",
                        MouseButton::Other(_) => return,
                    };
                    // Who uses the 2D tree doesn't do anything in the world.
                    if !down || !self.session.busy() {
                        self.click(name, down);
                    }
                    self.redraw();
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => {
                    let down = state == ElementState::Pressed;
                    if !down {
                        self.click("mouse-left", false);
                    }
                    let how = if down { Point::Down } else { Point::Up };
                    let own = self.pointer.is_some_and(|at| self.point(at, how, false));
                    self.dragging = down && !own;
                }
                WindowEvent::CursorMoved { .. } if self.grabbed => {}
                WindowEvent::CursorMoved { position, .. } => {
                    let now = (position.x, position.y);
                    if let (true, Some(old)) = (self.dragging, self.pointer) {
                        self.turn((old.0 - now.0) * 0.008, (now.1 - old.1) * 0.008, 1.0);
                        self.redraw();
                    } else {
                        self.point(now, Point::Move, false);
                    }
                    self.pointer = Some(now);
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let up = match delta {
                        MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                        MouseScrollDelta::PixelDelta(by) => by.y / 60.0,
                    };
                    let sharp = self.state.as_ref().map_or(1.0, |s| s.window.scale_factor());
                    let at = self.pointer.unwrap_or_default();
                    let at = [(at.0 / sharp) as f32, (at.1 / sharp) as f32];
                    if self.grabbed || !self.session.wheel(at, up as f32 * -48.0) {
                        // Fingers on a pad turn it a little many times.
                        if self.turned * up < 0.0 {
                            self.turned = 0.0;
                        }
                        self.turned += up;
                        let name = if self.turned > 0.0 {
                            "mouse-wheel-up"
                        } else {
                            "mouse-wheel-down"
                        };
                        if let Some(mouse) = self.mouse.filter(|_| self.turned.abs() >= 0.6) {
                            self.turned = 0.0;
                            self.session.feel(mouse, name, 1.0);
                            self.session.feel(mouse, name, 0.0);
                        }
                        self.turn(0.0, 0.0, (-0.12 * up).exp());
                    }
                    self.redraw();
                }
                WindowEvent::RedrawRequested => {
                    // Input can also request a frame before the next deadline.
                    self.deferred = self
                        .options
                        .interval
                        .is_some_and(|gap| self.before.elapsed() < gap);
                    if self.deferred {
                        return;
                    }
                    if let Err(error) = self.frame() {
                        self.error = Some(error);
                        event_loop.exit();
                    }
                    if self.quits {
                        event_loop.exit();
                    }
                }
                _ => {}
            }
        }
    }
}
