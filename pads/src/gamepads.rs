//! Gamepads for native apps, straight from the Linux kernel, so that nothing has to be
//! installed. Other systems have none here; the web page has them everywhere.

#[cfg(target_os = "linux")]
pub use linux::Gamepads;

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
pub struct Gamepads;

#[cfg(not(target_os = "linux"))]
impl Gamepads {
    pub fn new() -> Self {
        Self
    }

    pub fn read(&mut self, _: &mut crate::pad::Pads) {}

    pub fn each(&mut self) -> Vec<(u32, crate::pad::Pad)> {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::HashSet,
        fs, io,
        os::unix::fs::MetadataExt,
        path::PathBuf,
        sync::mpsc::{Receiver, Sender, channel},
        thread,
        time::Duration,
    };

    use crate::pad::{Pad, Pads, button};
    use evdev::{AbsoluteAxisCode as Axis, Device, KeyCode as Key};

    /// Between looks for new gamepads.
    const PAUSE: Duration = Duration::from_secs(1);
    /// Makers whose drivers name X and Y by their place. Others go by the letters of an
    /// Xbox gamepad, where the kernel has north and west the other way round.
    const BY_PLACE: [u16; 2] = [0x054c, 0x057e]; // Sony, Nintendo

    pub struct Gamepads {
        found: Receiver<Device>,
        /// With their numbers.
        open: Vec<(u32, Device)>,
        next: u32,
    }

    impl Default for Gamepads {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Gamepads {
        pub fn new() -> Self {
            let (to, found) = channel();
            // Opening and closing devices can take longer than a frame.
            thread::spawn(move || seek(&to));
            Self {
                found,
                open: Vec::new(),
                next: 0,
            }
        }

        /// Give the state of all of them.
        pub fn read(&mut self, pads: &mut Pads) {
            self.each().iter().for_each(|(_, pad)| pads.hear(pad));
        }

        /// The state of each, with a number that it keeps until it is unplugged.
        pub fn each(&mut self) -> Vec<(u32, Pad)> {
            for device in self.found.try_iter() {
                self.open.push((self.next, device));
                self.next += 1;
            }
            let mut pads = Vec::new();
            self.open.retain(|(number, device)| match state(device) {
                Ok(pad) => {
                    pads.push((*number, pad));
                    true
                }
                // Unplugged.
                Err(_) => false,
            });
            pads
        }
    }

    /// Send gamepads as they are plugged in, until nobody listens.
    fn seek(to: &Sender<Device>) {
        let mut seen = HashSet::new();
        loop {
            // By inode too, as another device may get the same name.
            let there: HashSet<(PathBuf, u64)> = fs::read_dir("/dev/input")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().as_encoded_bytes().starts_with(b"event"))
                .filter_map(|e| Some((e.path(), e.metadata().ok()?.ino())))
                .collect();
            seen.retain(|s| there.contains(s));
            for new in there {
                if seen.contains(&new) {
                    continue;
                }
                // The right to open a new one can come a little later: then try again.
                let Ok(device) = Device::open(&new.0) else {
                    continue;
                };
                seen.insert(new);
                if is_gamepad(&device) && to.send(device).is_err() {
                    return;
                }
            }
            thread::sleep(PAUSE);
        }
    }

    fn has(device: &Device, axis: Axis) -> bool {
        device
            .supported_absolute_axes()
            .is_some_and(|a| a.contains(axis))
    }

    fn is_gamepad(device: &Device) -> bool {
        let buttons = device.supported_keys();
        buttons.is_some_and(|b| b.contains(Key::BTN_SOUTH)) && has(device, Axis::ABS_X)
    }

    /// See <https://docs.kernel.org/input/gamepad.html>.
    fn state(device: &Device) -> io::Result<Pad> {
        let keys = device.get_key_state()?;
        let axes = device.get_abs_state()?;
        // From 0 to 1. None if there is no such axis.
        let share = |axis: Axis| {
            let a = &axes[axis.0 as usize];
            let (low, high) = (a.minimum as f32, a.maximum as f32);
            (has(device, axis) && high > low).then(|| (a.value as f32 - low) / (high - low))
        };
        let tilt = |axis| share(axis).map_or(0.0, |s| 2.0 * s - 1.0);
        let key = |key| keys.contains(key) as u8 as f32;

        // Some over Bluetooth have the right stick where others have the triggers.
        let (right, triggers) = if has(device, Axis::ABS_RX) {
            ([Axis::ABS_RX, Axis::ABS_RY], [Axis::ABS_Z, Axis::ABS_RZ])
        } else {
            (
                [Axis::ABS_Z, Axis::ABS_RZ],
                [Axis::ABS_BRAKE, Axis::ABS_GAS],
            )
        };
        let [x, y] = match BY_PLACE.contains(&device.input_id().vendor()) {
            true => [Key::BTN_WEST, Key::BTN_NORTH],
            false => [Key::BTN_NORTH, Key::BTN_WEST],
        };
        let hat = [Axis::ABS_HAT0X, Axis::ABS_HAT0Y].map(tilt);

        let mut buttons = [0.0; button::COUNT];
        for (place, value) in [
            (button::A, key(Key::BTN_SOUTH)),
            (button::B, key(Key::BTN_EAST)),
            (button::X, key(x)),
            (button::Y, key(y)),
            (button::LB, key(Key::BTN_TL)),
            (button::RB, key(Key::BTN_TR)),
            // Not all triggers know how far they are pulled.
            (button::LT, share(triggers[0]).unwrap_or(key(Key::BTN_TL2))),
            (button::RT, share(triggers[1]).unwrap_or(key(Key::BTN_TR2))),
            (button::VIEW, key(Key::BTN_SELECT)),
            (button::MENU, key(Key::BTN_START)),
            (button::LEFT_STICK, key(Key::BTN_THUMBL)),
            (button::RIGHT_STICK, key(Key::BTN_THUMBR)),
            (button::UP, key(Key::BTN_DPAD_UP).max(-hat[1])),
            (button::DOWN, key(Key::BTN_DPAD_DOWN).max(hat[1])),
            (button::LEFT, key(Key::BTN_DPAD_LEFT).max(-hat[0])),
            (button::RIGHT, key(Key::BTN_DPAD_RIGHT).max(hat[0])),
        ] {
            buttons[place] = value;
        }
        Ok(Pad {
            sticks: [
                tilt(Axis::ABS_X),
                tilt(Axis::ABS_Y),
                tilt(right[0]),
                tilt(right[1]),
            ],
            buttons,
        })
    }

    #[cfg(test)]
    mod tests {
        use evdev::{
            AbsInfo, AbsoluteAxisEvent, AttributeSet, BusType, InputId, KeyEvent, UinputAbsSetup,
            uinput::VirtualDevice,
        };

        use super::*;

        const WAIT: Duration = Duration::from_millis(1500);

        /// Like an Xbox gamepad to the kernel.
        fn plug_in(vendor: u16) -> io::Result<VirtualDevice> {
            let keys: AttributeSet<Key> = [Key::BTN_SOUTH, Key::BTN_NORTH, Key::BTN_WEST]
                .into_iter()
                .collect();
            let mut builder = VirtualDevice::builder()?
                .name("Lohko test gamepad")
                .input_id(InputId::new(BusType::BUS_USB, vendor, 1, 1))
                .with_keys(&keys)?;
            for (axis, low, high) in [
                (Axis::ABS_X, -32768, 32767),
                (Axis::ABS_Y, -32768, 32767),
                (Axis::ABS_RX, -32768, 32767),
                (Axis::ABS_RY, -32768, 32767),
                (Axis::ABS_Z, 0, 255),
                (Axis::ABS_RZ, 0, 255),
                (Axis::ABS_HAT0X, -1, 1),
                (Axis::ABS_HAT0Y, -1, 1),
            ] {
                let info = AbsInfo::new(0, low, high, 0, 0, 0);
                builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, info))?;
            }
            builder.build()
        }

        #[test]
        #[ignore = "makes a virtual gamepad, which needs /dev/uinput"]
        fn plugged_in_and_out() {
            let mut gamepads = Gamepads::new();
            let mut wish = || {
                let mut pads = Pads::default();
                gamepads.read(&mut pads);
                pads.take()
            };
            for vendor in [0x045e, BY_PLACE[0]] {
                let mut device = plug_in(vendor).unwrap();
                thread::sleep(WAIT);
                let y = match vendor {
                    0x045e => Key::BTN_WEST,
                    _ => Key::BTN_NORTH,
                };
                device
                    .emit(&[
                        *AbsoluteAxisEvent::new(Axis::ABS_Y, -32768),
                        *AbsoluteAxisEvent::new(Axis::ABS_RX, 32767),
                        *AbsoluteAxisEvent::new(Axis::ABS_RZ, 255),
                        *AbsoluteAxisEvent::new(Axis::ABS_HAT0Y, -1),
                        *KeyEvent::new(y, 1),
                    ])
                    .unwrap();
                let asked = wish();
                assert!(asked.direction.z > 0.99, "{asked:?}");
                assert!(asked.direction.y > 0.99, "{asked:?}");
                assert!(asked.turn.x > 600.0 && asked.zoom > 0.0, "{asked:?}");
                assert!(asked.mode && !asked.throw, "{asked:?}");
                drop(device);
                thread::sleep(WAIT);
                assert_eq!(wish(), Default::default());
            }
        }
    }
}
