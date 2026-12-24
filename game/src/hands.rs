//! Who holds what: each gamepad and each half of the keyboard is one player.

use std::collections::{BTreeMap, HashSet};

use atom_demo::{
    gamepads::Gamepads,
    pad::{self, Pad, button},
};
use atom_game::play::{Control, Game, MOST};
use glam::Vec2;
use winit::keyboard::KeyCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// By its number.
    Pad(u32),
    /// By its place in [`KEYS`].
    Keys(usize),
    /// A gamepad that was unplugged. The next one takes over.
    Lost,
}

/// Right, left, ahead, back, hop and dash.
const KEYS: [[KeyCode; 6]; 2] = [
    [
        KeyCode::KeyD,
        KeyCode::KeyA,
        KeyCode::KeyW,
        KeyCode::KeyS,
        KeyCode::Space,
        KeyCode::ShiftLeft,
    ],
    [
        KeyCode::ArrowRight,
        KeyCode::ArrowLeft,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::ControlRight,
        KeyCode::ShiftRight,
    ],
];

/// What someone does with their hands in a frame.
#[derive(Clone, Copy, Default)]
struct Ask {
    control: Control,
    start: bool,
    leave: bool,
}

pub struct Hands {
    gamepads: Gamepads,
    /// The gamepads as they were in the last frame.
    before: BTreeMap<u32, Pad>,
    held: HashSet<KeyCode>,
    /// Went down since the last frame.
    pressed: HashSet<KeyCode>,
    pub holders: [Option<Holder>; MOST],
    /// Buttons that went down but were not used in a step yet.
    waiting: [Control; MOST],
}

fn ask(now: &Pad, before: &Pad) -> Ask {
    let held = |pad: &Pad, b: usize| pad.buttons[b] > 0.5;
    let pressed = |b: usize| held(now, b) && !held(before, b);
    let axis = |plus, minus| held(now, plus) as i8 as f32 - held(now, minus) as i8 as f32;
    let tilt = pad::stick(now.sticks[0], now.sticks[1]);
    let cross = Vec2::new(
        axis(button::RIGHT, button::LEFT),
        axis(button::UP, button::DOWN),
    );
    Ask {
        control: Control {
            go: (Vec2::new(tilt.x, -tilt.y) + cross).clamp_length_max(1.0),
            hop: pressed(button::A),
            dash: [button::X, button::RB, button::RT].into_iter().any(pressed),
        },
        start: pressed(button::MENU),
        leave: pressed(button::VIEW),
    }
}

impl Hands {
    pub fn new() -> Self {
        Self {
            gamepads: Gamepads::new(),
            before: BTreeMap::new(),
            held: HashSet::new(),
            pressed: HashSet::new(),
            holders: [None; MOST],
            waiting: [Control::default(); MOST],
        }
    }

    pub fn key(&mut self, key: KeyCode, down: bool) {
        if down {
            self.held.insert(key);
            self.pressed.insert(key);
        } else {
            self.held.remove(&key);
        }
    }

    pub fn let_go(&mut self) {
        self.held.clear();
        self.pressed.clear();
    }

    fn ask_keys(&self, half: usize) -> Ask {
        let [right, left, ahead, back, hop, dash] = KEYS[half];
        let held = |key| self.held.contains(&key) as i8 as f32;
        let go = Vec2::new(held(right) - held(left), held(ahead) - held(back));
        Ask {
            control: Control {
                go: go.clamp_length_max(1.0),
                hop: self.pressed.contains(&hop),
                dash: self.pressed.contains(&dash),
            },
            ..Ask::default()
        }
    }

    /// What the players ask for. Those who are new join, and those who want to leave do.
    pub fn read(&mut self, game: &mut Game, focused: bool) -> [Control; MOST] {
        let pads: BTreeMap<u32, Pad> = self.gamepads.each().into_iter().collect();
        let mut asks: Vec<(Holder, Ask)> = Vec::new();
        for (number, now) in &pads {
            // One that was held while it was plugged in has pressed nothing.
            let before = self.before.get(number).unwrap_or(now);
            asks.push((Holder::Pad(*number), ask(now, before)));
        }
        for half in 0..KEYS.len() {
            asks.push((Holder::Keys(half), self.ask_keys(half)));
        }
        self.pressed.clear();
        self.before = pads;
        if !focused {
            asks.iter_mut().for_each(|(_, ask)| *ask = Ask::default());
        }
        self.share(game, &asks)
    }

    fn share(&mut self, game: &mut Game, asks: &[(Holder, Ask)]) -> [Control; MOST] {
        for (i, holder) in self.holders.iter_mut().enumerate() {
            // Someone else may have taken the place, as when bots come and go.
            if game.players[i].is_none_or(|p| p.bot) {
                *holder = None;
            }
            if let Some(Holder::Pad(_)) = holder
                && !asks.iter().any(|(who, _)| Some(*who) == *holder)
            {
                *holder = Some(Holder::Lost);
            }
        }
        let mut controls = [Control::default(); MOST];
        for (who, ask) in asks {
            let place = self.holders.iter().position(|h| *h == Some(*who));
            if let Some(i) = place {
                if ask.leave {
                    game.leave(i);
                    self.holders[i] = None;
                    continue;
                }
                let waiting = &mut self.waiting[i];
                waiting.hop |= ask.control.hop;
                waiting.dash |= ask.control.dash;
                controls[i] = Control {
                    go: ask.control.go,
                    ..*waiting
                };
                if ask.start {
                    game.start();
                }
            } else if ask.control.hop || ask.start {
                self.join(game, *who);
            }
        }
        controls
    }

    fn join(&mut self, game: &mut Game, who: Holder) {
        let lost = self.holders.iter().position(|h| *h == Some(Holder::Lost));
        let free = lost.or_else(|| game.join(false)).or_else(|| {
            // People go before bots.
            let bot = (0..MOST)
                .rev()
                .find(|i| game.players[*i].is_some_and(|p| p.bot))?;
            game.leave(bot);
            game.join(false)
        });
        if let Some(i) = free {
            self.holders[i] = Some(who);
            self.waiting[i] = Control::default();
        }
    }

    /// The buttons were used.
    pub fn done(&mut self) {
        self.waiting = [Control::default(); MOST];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressing(numbers: std::ops::Range<u32>, b: usize) -> Vec<(Holder, Ask)> {
        let mut pad = Pad::default();
        pad.buttons[b] = 1.0;
        let ask = ask(&pad, &Pad::default());
        numbers.map(|n| (Holder::Pad(n), ask)).collect()
    }

    #[test]
    fn six_gamepads_are_six_players() {
        let (mut hands, mut game) = (Hands::new(), Game::new());
        hands.share(&mut game, &pressing(0..7, button::A));
        assert_eq!(game.players.iter().flatten().count(), 6);
        assert!((0..6).all(|i| hands.holders[i] == Some(Holder::Pad(i as u32))));
        let mut asks = pressing(0..6, button::X);
        asks[4].1.control.go = Vec2::X;
        let controls = hands.share(&mut game, &asks);
        let right: Vec<_> = (0..6).filter(|i| controls[*i].go == Vec2::X).collect();
        assert_eq!(right, [4]);
        assert!(controls.iter().all(|c| c.dash && !c.hop));
    }

    #[test]
    fn a_new_gamepad_takes_over_from_a_lost_one() {
        let (mut hands, mut game) = (Hands::new(), Game::new());
        hands.share(&mut game, &pressing(0..3, button::A));
        hands.share(&mut game, &pressing(1..3, button::B));
        assert_eq!(hands.holders[0], Some(Holder::Lost));
        hands.share(&mut game, &pressing(1..4, button::A));
        assert_eq!(hands.holders[0], Some(Holder::Pad(3)));
        assert_eq!(game.players.iter().flatten().count(), 3);
    }

    #[test]
    fn people_go_before_bots() {
        let (mut hands, mut game) = (Hands::new(), Game::new());
        (0..MOST).for_each(|_| _ = game.join(true));
        hands.share(&mut game, &pressing(0..1, button::A));
        assert_eq!(game.players.iter().flatten().filter(|p| p.bot).count(), 5);
        hands.share(&mut game, &pressing(0..1, button::VIEW));
        assert_eq!(game.players.iter().flatten().count(), 5);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "makes virtual gamepads, which needs /dev/uinput"]
    fn six_plugged_in_gamepads_play() {
        use evdev::{
            AbsInfo, AbsoluteAxisCode as Axis, AbsoluteAxisEvent, AttributeSet, KeyCode as Key,
            KeyEvent, UinputAbsSetup, uinput::VirtualDevice,
        };
        use std::{thread::sleep, time::Duration};

        let keys: AttributeSet<Key> = [Key::BTN_SOUTH, Key::BTN_START].into_iter().collect();
        let mut devices: Vec<VirtualDevice> = (0..MOST)
            .map(|_| {
                let mut builder = VirtualDevice::builder().unwrap().name("ATOM test gamepad");
                builder = builder.with_keys(&keys).unwrap();
                for axis in [Axis::ABS_X, Axis::ABS_Y, Axis::ABS_RX, Axis::ABS_RY] {
                    let info = AbsInfo::new(0, -32768, 32767, 0, 0, 0);
                    let axis = UinputAbsSetup::new(axis, info);
                    builder = builder.with_absolute_axis(&axis).unwrap();
                }
                builder.build().unwrap()
            })
            .collect();
        let (mut hands, mut game) = (Hands::new(), Game::new());
        sleep(Duration::from_millis(2500));
        hands.read(&mut game, true);
        for device in &mut devices {
            device.emit(&[*KeyEvent::new(Key::BTN_SOUTH, 1)]).unwrap();
        }
        hands.read(&mut game, true);
        assert_eq!(game.players.iter().flatten().count(), MOST);
        // Each one steers its own marble, and nobody else's.
        for (i, device) in devices.iter_mut().enumerate() {
            let full = *AbsoluteAxisEvent::new(Axis::ABS_X, 32767);
            device.emit(&[full]).unwrap();
            let controls = hands.read(&mut game, true);
            let right = controls.iter().filter(|c| c.go.x > 0.99).count();
            assert_eq!(right, i + 1);
        }
        devices[2]
            .emit(&[*KeyEvent::new(Key::BTN_START, 1)])
            .unwrap();
        hands.read(&mut game, true);
        assert!(matches!(game.phase, atom_game::play::Phase::Counting(_)));
    }
}
