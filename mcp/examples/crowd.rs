//! How a host bears many players who do things. No AI is asked, and no server but one of its own is used:
//!
//! cargo run --profile quick -p lohko-mcp --example crowd -- FOLDER [PEOPLE,PEOPLE…] [SECONDS]
//!
//! It starts a host for the world in FOLDER, on this computer alone. For each number of people it lets that many in,
//! who walk about, turn, jump, and press what the game has keys for, each by numbers of their own that are the same
//! in every run. Then it tells what the host works, and after how long two others see each other jump.
//! For what browsers do, see page/crowd.ts in the games.
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use lohko_mcp::{
    player::{Body, Goal, Join},
    rpc::Role,
};
use serde_json::json;

const CODE: &str = "a-crowd-of-players-comes-in";

/// Ends with this program.
struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Host {
    /// Seconds of all its threads until now, and megabytes.
    fn works(&self) -> (f64, f64) {
        let read = |name: &str| fs::read_to_string(format!("/proc/{}/{name}", self.0.id()));
        let (stat, status) = (read("stat").unwrap(), read("status").unwrap());
        let all: Vec<&str> = stat.rsplit(") ").next().unwrap().split(' ').collect();
        let ticks: f64 = all[11..13].iter().map(|n| n.parse::<f64>().unwrap()).sum();
        let memory = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
        let memory = memory.and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok());
        (ticks / 100.0, memory.unwrap_or(0.0) / 1024.0)
    }
}

fn come(link: &str, n: usize) -> Result<Body, String> {
    let mut body = Body::join(&Join {
        link: link.into(),
        name: format!("Walker {n}"),
        card: format!("{}", 13_000_000 + n % 5),
        chat: None,
        key: None,
        session: None,
        blind: false,
    })?;
    body.ready(Duration::from_secs(60))?;
    Ok(body)
}

/// The same numbers in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % most
    }
}

/// Does one thing after another until it is over.
fn play(body: &mut Body, dice: &mut Dice, over: &AtomicBool) -> usize {
    let home = body.own().map_or([0.0; 3], |(_, at)| at);
    let keys: Vec<String> = body.app().map_or(Vec::new(), |app| {
        let all = app.package().actions.iter().filter(|a| !a.axis);
        // To travel or go back would take them away from the others.
        let stays = |a: &&lohko_app::Action| !["map", "home", "menu"].contains(&a.name.as_str());
        all.filter(stays).map(|a| a.name.clone()).collect()
    });
    let mut done = 0;
    while !over.load(Ordering::Relaxed) {
        let mut far = |most: f64| (dice.below(2001) as f64 / 1000.0 - 1.0) * most;
        let (x, z) = (far(25.0), far(25.0));
        match dice.below(5) {
            0 | 1 => {
                body.go(Goal::Spot([home[0] + x, home[2] + z]), 1.0, false, None);
                body.pass_until(Instant::now() + Duration::from_secs(4), |b| {
                    !b.is_going() || over.load(Ordering::Relaxed)
                });
            }
            2 => {
                let by = json!({"ahead": 1, "side": x / 25.0, "hold": ["jump"], "seconds": 1});
                let _ = body.call("move", &by);
            }
            _ if keys.is_empty() => body.pass_for(Duration::from_millis(300)),
            _ => {
                let key = &keys[dice.below(keys.len())];
                body.press(key, Duration::from_millis(400));
            }
        }
        done += 1;
    }
    body.stop();
    done
}

/// How long it takes until the second one sees that the first one jumps.
fn answer(two: &mut [Body; 2]) -> Option<Duration> {
    let [one, other] = two;
    let number = one.number();
    let high = |b: &Body| {
        b.others()
            .iter()
            .find(|o| o.number == number)
            .map(|o| o.at[1])
    };
    for _ in 0..20 {
        one.pass_for(Duration::from_millis(20));
        other.pass_for(Duration::from_millis(20));
    }
    let ground = high(other)?;
    let from = Instant::now();
    one.press("jump", Duration::ZERO);
    while from.elapsed() < Duration::from_secs(5) {
        one.pass();
        other.pass();
        if high(other)? > ground + 0.05 {
            return Some(from.elapsed());
        }
        thread::sleep(Duration::from_millis(2));
    }
    None
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().ok_or("which FOLDER?")?;
    let counts = args.get(1).map_or("1,8,16,32", String::as_str);
    let counts: Result<Vec<usize>, _> = counts.split(',').map(str::parse).collect();
    let counts = counts.map_err(|e| e.to_string())?;
    let time = args.get(2).map_or(Ok(10), |t| t.parse::<u64>());
    let time = Duration::from_secs(time.map_err(|e| e.to_string())?);
    let program = std::env::var("LOHKO_HOST").map_err(|_| "LOHKO_HOST names the host's program")?;

    let mut host = Command::new(program);
    host.args([folder, "127.0.0.1:0", "--invitation", CODE]);
    let host = host.stdin(Stdio::null()).stdout(Stdio::piped()).spawn();
    let mut host = Host(host.map_err(|e| format!("the host doesn't start: {e}"))?);
    let mut lines = BufReader::new(host.0.stdout.take().unwrap()).lines();
    let link = lines.by_ref().map_while(Result::ok).find_map(|line| {
        let at = line.find("ws://")?;
        let link = line[at..].split_whitespace().next()?;
        Some(link.trim_end_matches(['.', ',']).to_owned())
    });
    let link = link.ok_or("the host gave no link")?;
    // Nobody reads on otherwise, and it would stop.
    thread::spawn(move || lines.for_each(drop));

    let mut two = [come(&link, 1000)?, come(&link, 1001)?];
    println!(
        "people  in  actions/s  host: cores   MB   a jump is seen after ms (middle, worst of 9)"
    );
    for count in counts {
        let (over, inside, acts) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let all: Vec<_> = (0..count.saturating_sub(2))
            .map(|n| {
                let (link, over, inside, acts) =
                    (link.clone(), over.clone(), inside.clone(), acts.clone());
                thread::spawn(move || -> Result<(), String> {
                    thread::sleep(Duration::from_millis(150) * n as u32);
                    let mut body = come(&link, n)?;
                    inside.fetch_add(1, Ordering::SeqCst);
                    let done = play(&mut body, &mut Dice(n as u64 + 1), &over);
                    acts.fetch_add(done, Ordering::SeqCst);
                    body.leave();
                    Ok(())
                })
            })
            .collect();
        let end = Instant::now() + Duration::from_secs(60);
        while inside.load(Ordering::SeqCst) < all.len() && Instant::now() < end {
            two.iter_mut().for_each(|b| _ = b.pass());
            thread::sleep(Duration::from_millis(10));
        }
        let (from, (worked, _)) = (Instant::now(), host.works());
        let mut seen: Vec<u128> = Vec::new();
        while from.elapsed() < time {
            if seen.len() < 9 {
                seen.push(answer(&mut two).map_or(9999, |d| d.as_millis()));
            }
            two.iter_mut()
                .for_each(|b| b.pass_for(Duration::from_millis(100)));
        }
        let (passed, (now, memory)) = (from.elapsed().as_secs_f64(), host.works());
        let there = inside.load(Ordering::SeqCst) + 2;
        over.store(true, Ordering::SeqCst);
        let failed: Vec<String> = all
            .into_iter()
            .filter_map(|t| t.join().map_or(Some("it broke".into()), Result::err))
            .collect();
        seen.sort_unstable();
        let (middle, worst) = (seen[seen.len() / 2], seen[seen.len() - 1]);
        println!(
            "{count:6} {there:3} {:10.1} {:12.2} {memory:5.0}   {middle} {worst}",
            acts.load(Ordering::SeqCst) as f64 / passed,
            (now - worked) / passed,
        );
        for why in failed.iter().take(3) {
            println!("        one could not play: {why}");
        }
    }
    Ok(())
}
