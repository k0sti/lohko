//! WebSockets between a host and its guests. A thread for each connection only carries bytes, so
//! that nobody waits for anybody else.

use std::{
    collections::BTreeMap,
    io,
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use tungstenite::{
    Error, Message, WebSocket, accept_with_config, client::client_with_config,
    protocol::WebSocketConfig,
};

use crate::Session;

/// How long a thread listens before it looks for something to send.
const TURN: Duration = Duration::from_millis(4);
/// For what should be quick.
const PATIENCE: Duration = Duration::from_secs(5);
/// After so long without a word the other side is asked, and after three times as long given up.
const QUIET: Duration = Duration::from_secs(5);
/// Messages that wait for a slow connection. After more, it is closed.
const MOST_WAITING: usize = 2000;
/// Connections at once.
const MOST: usize = 300;
/// Bytes in a message to a host, and to a guest.
const LARGEST: [usize; 2] = [1 << 20, 128 << 20];

enum Event {
    Came(SyncSender<Arc<[u8]>>),
    Said(Vec<u8>),
    Left,
}

type Events = SyncSender<(u32, Event)>;

fn settings(largest: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(16 << 10)
        .max_message_size(Some(largest))
        .max_frame_size(Some(largest))
}

/// Carries bytes both ways until one side has enough, or `most` goes by three times without a word.
fn carry(
    socket: &mut WebSocket<TcpStream>,
    out: &Receiver<Arc<[u8]>>,
    say: &dyn Fn(Vec<u8>) -> bool,
    most: Duration,
) -> Result<(), Error> {
    let stream = socket.get_ref();
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TURN))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let (mut heard, mut asked) = (Instant::now(), false);
    loop {
        let begun = Instant::now();
        loop {
            match out.try_recv() {
                Ok(bytes) => socket.write(Message::binary(bytes.to_vec()))?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    socket.close(None)?;
                    return socket.flush();
                }
            }
        }
        socket.flush()?;
        // Nobody was listening while something large was sent.
        heard += begun.elapsed();
        match socket.read() {
            Ok(message) => {
                (heard, asked) = (Instant::now(), false);
                if let Message::Binary(bytes) = message
                    && !say(bytes.to_vec())
                {
                    return Ok(());
                }
            }
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error),
        }
        let quiet = heard.elapsed();
        if quiet > most * 3 {
            return Ok(());
        }
        if quiet > most && !asked {
            asked = true;
            socket.write(Message::Ping(Default::default()))?;
        }
    }
}

/// Where guests come in.
pub struct Door {
    at: SocketAddr,
    events: Receiver<(u32, Event)>,
    out: BTreeMap<u32, SyncSender<Arc<[u8]>>>,
}

impl Door {
    /// Such as `0.0.0.0:7777` for all who can reach this machine.
    pub fn open(at: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(at)?;
        let at = listener.local_addr()?;
        let (tell, events) = sync_channel(4096);
        thread::spawn(move || {
            let there = Arc::new(AtomicUsize::new(0));
            let mut number = 0;
            loop {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if there.load(Ordering::Relaxed) >= MOST {
                    continue;
                }
                there.fetch_add(1, Ordering::Relaxed);
                number += 1;
                let (tell, there) = (tell.clone(), there.clone());
                thread::spawn(move || {
                    // Whatever goes wrong here, only this connection ends.
                    let _ = welcome(stream, number, &tell);
                    there.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Self {
            at,
            events,
            out: BTreeMap::new(),
        })
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    /// Takes what guests have said to the host, and sends what it has for them.
    pub fn tend(&mut self, session: &mut Session) {
        let Some((host, app)) = session.as_host() else {
            return;
        };
        for (link, event) in self.events.try_iter() {
            match event {
                Event::Came(out) => {
                    if host.came(link) {
                        self.out.insert(link, out);
                    }
                }
                Event::Said(bytes) => {
                    if self.out.contains_key(&link) && host.hear(app, link, &bytes).is_err() {
                        host.drop_link(app, link);
                    }
                }
                Event::Left => {
                    host.left(app, link);
                    self.out.remove(&link);
                }
            }
        }
        for (link, bytes) in host.take_out() {
            let sent = self.out.get(&link).map(|out| out.try_send(bytes));
            if let Some(Err(_)) = sent {
                host.drop_link(app, link);
            }
        }
        for link in host.take_dropped() {
            self.out.remove(&link);
        }
    }
}

fn welcome(stream: TcpStream, number: u32, tell: &Events) -> Result<(), Error> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let settings = settings(LARGEST[0]);
    let Ok(mut socket) = accept_with_config(stream, Some(settings)) else {
        return Ok(());
    };
    let (out, waiting) = sync_channel(MOST_WAITING);
    if tell.send((number, Event::Came(out))).is_err() {
        return Ok(());
    }
    let say = |bytes| tell.send((number, Event::Said(bytes))).is_ok();
    let done = carry(&mut socket, &waiting, &say, QUIET);
    let _ = tell.send((number, Event::Left));
    done
}

/// The way of a guest to its host. It is made anew whenever it breaks.
pub struct Line {
    events: Receiver<(u32, Event)>,
    out: Option<SyncSender<Arc<[u8]>>>,
    /// Is there a connection?
    pub connected: bool,
}

impl Line {
    /// To an address such as `ws://192.168.1.5:7777`.
    pub fn to(address: &str) -> Result<Self, String> {
        let plain = address.strip_prefix("ws://");
        let plain = plain.ok_or("an address begins with ws://")?;
        let place = plain.split('/').next().unwrap_or_default().to_owned();
        let place = if place.contains(':') {
            place
        } else {
            format!("{place}:80")
        };
        let address = address.to_owned();
        let (tell, events) = sync_channel(4096);
        thread::spawn(move || {
            loop {
                let _ = call(&address, &place, &tell);
                // The other side of the channel is gone when the guest is.
                if tell.send((0, Event::Left)).is_err() {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        Ok(Self {
            events,
            out: None,
            connected: false,
        })
    }

    /// Takes what the host has said to the guest, and sends what that has for it. An error is why
    /// the host doesn't let it in.
    pub fn tend(&mut self, session: &mut Session) -> Result<(), String> {
        let Some(guest) = session.as_guest() else {
            return Ok(());
        };
        for (_, event) in self.events.try_iter() {
            match event {
                Event::Came(out) => {
                    guest.connected();
                    (self.out, self.connected) = (Some(out), true);
                }
                Event::Said(bytes) => guest.hear(&bytes)?,
                Event::Left => {
                    guest.lost();
                    (self.out, self.connected) = (None, false);
                }
            }
        }
        let out = guest.take_out();
        if let Some(line) = &self.out
            && !out.into_iter().all(|bytes| line.try_send(bytes).is_ok())
        {
            guest.lost();
            (self.out, self.connected) = (None, false);
        }
        Ok(())
    }
}

fn call(address: &str, place: &str, tell: &Events) -> Result<(), Error> {
    let mut last = Err(Error::ConnectionClosed);
    for at in place.to_socket_addrs()? {
        match TcpStream::connect_timeout(&at, PATIENCE) {
            Ok(stream) => {
                last = Ok(stream);
                break;
            }
            Err(error) => last = Err(error.into()),
        }
    }
    let stream = last?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let settings = settings(LARGEST[1]);
    let Ok((mut socket, _)) = client_with_config(address, stream, Some(settings)) else {
        return Ok(());
    };
    let (out, waiting) = sync_channel(MOST_WAITING);
    if tell.send((0, Event::Came(out))).is_err() {
        return Ok(());
    }
    let say = |bytes| tell.send((0, Event::Said(bytes))).is_ok();
    carry(&mut socket, &waiting, &say, QUIET)
}

/// Letters by chance that nobody can guess.
pub fn secret() -> String {
    // Without those that look like others.
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz23456789-";
    let mut bytes = [0; 20];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    let letter = |b: &u8| char::from(LETTERS[usize::from(b % 31)]);
    bytes.iter().map(letter).collect()
}

/// What a host gives to those who may come in: `ws://ADDRESS/#INVITATION`.
pub fn read_link(link: &str) -> Result<(&str, &str), String> {
    let parts = link.split_once('#').filter(|(a, _)| a.starts_with("ws"));
    parts.ok_or_else(|| "an invitation looks like ws://192.168.1.5:7777/#letters".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_host_waits_for_one_that_takes_long_to_read() {
        const SIZE: usize = 40 << 20;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let far = thread::spawn(move || {
            let stream = TcpStream::connect(at).unwrap();
            let (mut socket, _) = tungstenite::client(format!("ws://{at}"), stream).unwrap();
            // Longer than the host waits for a word.
            let mut part = vec![0; 1 << 20];
            let mut left = SIZE;
            while left > 0 {
                left = left.saturating_sub(socket.get_mut().read(&mut part).unwrap());
                thread::sleep(Duration::from_millis(20));
            }
            socket.send(Message::binary(vec![7])).unwrap();
            thread::sleep(Duration::from_millis(300));
        });
        let (stream, _) = listener.accept().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let (out, waiting) = sync_channel(1);
        out.send(vec![0; SIZE].into()).unwrap();
        let said = std::cell::RefCell::new(Vec::new());
        let say = |bytes| {
            said.borrow_mut().push(bytes);
            false
        };
        carry(&mut socket, &waiting, &say, Duration::from_millis(100)).unwrap();
        assert_eq!(*said.borrow(), [vec![7]]);
        far.join().unwrap();
    }
}
