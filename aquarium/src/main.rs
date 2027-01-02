use std::{env, fs, process::ExitCode};

use lohko_aquarium::{
    Cause, LEVELS, Stage,
    function::{Lone, Net, SAID, SAYS, World},
    land,
    life::Way,
    picture::Picture,
    tank::Tank,
    teach::{School, Settings, skill, weights},
};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let number = |name: &str, or: u32| flag(name).and_then(|v| v.parse().ok()).unwrap_or(or);
    match args.first().map(String::as_str) {
        Some("run") => run(&args, &flag, &number),
        Some("teach") => teach(&flag, &number),
        Some("make") => make(&args, &flag, &number),
        Some("ask") => ask(&flag, &number),
        _ => {
            eprintln!("aquarium teach [--out FILE] [--tanks N] [--most STEPS] [--log FILE]");
            eprintln!(
                "aquarium make [--seed N] [--stage NAME] [--net FILE] [--steps N] [--set name=value] [--out FOLDER]"
            );
            eprintln!(
                "aquarium run [--seed N] [--stage NAME] [--steps N] [--every N] [--set name=value] [--out FOLDER]"
            );
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn cause(args: &[String], seed: u32, stage: Stage) -> Cause {
    let mut cause = Cause::drawn(seed, stage);
    for pair in args.windows(2).filter(|p| p[0] == "--set") {
        let Some((name, value)) = pair[1].split_once('=') else {
            panic!("--set takes name=value");
        };
        let value = value.parse().expect("a number");
        assert!(
            cause.set(name, value),
            "nothing is called {name}: {:?}",
            Cause::NAMES
        );
    }
    cause
}

pub fn line(tank: &Tank) -> String {
    let c = tank.count();
    let ways: Vec<String> = (0..4)
        .map(|n| format!("{} {}", c.ways[n], Way::NAMES[n]))
        .collect();
    format!(
        "step {:5}  life {:5} ({})  kinds {:4}  mass {:7} food {:7} waste {:7}  matter {}",
        tank.tick,
        c.life,
        ways.join(", "),
        c.kinds,
        c.mass,
        c.food,
        c.waste,
        tank.matter()
    )
}

fn run(
    args: &[String],
    flag: &impl Fn(&str) -> Option<String>,
    number: &impl Fn(&str, u32) -> u32,
) {
    let seed = number("--seed", 1);
    let stage = flag("--stage").map_or(Stage::Beasts, |s| Stage::named(&s).expect("a stage"));
    let (steps, every) = (number("--steps", 400), number("--every", 100));
    let cause = cause(args, seed, stage);
    println!("{cause:?}");
    let mut tank = land::grown(seed, cause, 0);
    let out = flag("--out");
    let mut shots = Vec::new();
    loop {
        if tank.tick.is_multiple_of(every) {
            println!("{}", line(&tank));
            if out.is_some() {
                shots.push(tank.picture(360, 0));
            }
        }
        if tank.tick >= steps {
            break;
        }
        tank.step();
    }
    let c = tank.count();
    println!("traits {:?}", c.traits.map(|t| (t * 10.0).round() / 10.0));
    if let Some(out) = out {
        fs::create_dir_all(&out).unwrap();
        let file = format!("{out}/run-{seed}.png");
        fs::write(&file, Picture::row(&shots).png()).unwrap();
        println!("{file}");
    }
}

fn teach(flag: &impl Fn(&str) -> Option<String>, number: &impl Fn(&str, u32) -> u32) {
    let mut settings = Settings::default();
    settings.tanks = number("--tanks", settings.tanks);
    settings.most = number("--most", settings.most);
    let mut school = School::new(number("--seed", 1), settings);
    let mut log = format!("{settings:?}\n");
    let say = |log: &mut String, line: String| {
        println!("{line}");
        log.push_str(&line);
        log.push('\n');
    };
    let mut reports = Vec::new();
    for stage in Stage::ALL {
        let mut lines = Vec::new();
        let report = school.teach(stage, |step, skill, rate| {
            let line = format!(
                "  {:6} step {step:5}  skill {skill:.4}  rate {rate}",
                stage.name()
            );
            println!("{line}");
            lines.push(line);
        });
        log.push_str(&lines.join("\n"));
        log.push('\n');
        say(
            &mut log,
            format!(
                "{} taught down to level {} in {} steps and {:.0} s: skill {:.3} ({})",
                stage.name(),
                stage.depth(),
                report.steps,
                report.seconds,
                report.skill,
                report.why
            ),
        );
        reports.push(report);
    }
    say(
        &mut log,
        "\nAt the end, on tanks that it did not learn from, all five levels:".into(),
    );
    let weights = weights();
    for stage in Stage::ALL {
        let (of_all, miss) = school.ask(stage, LEVELS);
        let plain = &school.plain[stage as usize];
        let own = lohko_aquarium::teach::plain(&school.asked[stage as usize], true);
        // Of each that it says, how much of what the layers leave open it gets right.
        let each: Vec<String> = (0..SAID)
            .filter(|n| [0, 1, 2, 3, 11, 12, 14].contains(n))
            .map(|n| {
                let sum = |m: &lohko_aquarium::teach::Miss| {
                    (1..=LEVELS).map(|l| m.levels[l][n]).sum::<f64>()
                };
                let (m, p) = (sum(&miss), sum(plain));
                if p * f64::from(weights[n]) < 1e-9 {
                    format!("{} -", SAYS[n])
                } else {
                    format!("{} {:.2}", SAYS[n], 1.0 - m / p)
                }
            })
            .collect();
        let within = skill(&miss, &own, LEVELS);
        say(
            &mut log,
            format!(
                "{:6} skill {of_all:.3}, within layers {within:.3}  ({})",
                stage.name(),
                each.join(", ")
            ),
        );
    }
    let out = flag("--out").unwrap_or_else(|| "world.bin".into());
    fs::write(&out, school.net.bytes()).unwrap();
    println!("{out}");
    if let Some(file) = flag("--log") {
        fs::write(file, log).unwrap();
    }
}

fn make(
    args: &[String],
    flag: &impl Fn(&str) -> Option<String>,
    number: &impl Fn(&str, u32) -> u32,
) {
    let seed = number("--seed", 1);
    let stage = flag("--stage").map_or(Stage::Beasts, |s| Stage::named(&s).expect("a stage"));
    let cause = cause(args, seed, stage);
    let net = match flag("--net") {
        Some(file) => Net::read(&fs::read(file).unwrap()).expect("the numbers of a world function"),
        None => Net::taught(),
    };
    let world = World {
        net: &net,
        seed,
        cause,
    };
    let levels = world.levels(LEVELS);
    let mut made = world.tank_of(&levels[LEVELS]);
    let grown = land::grown(seed, cause, land::AGE);
    println!("{cause:?}");
    println!("made   {}", line(&made));
    println!("grown  {}", line(&grown));
    let mut lone = Lone::new(World {
        net: &net,
        seed,
        cause,
    });
    lone.said(LEVELS, [16, 16, 16]);
    println!(
        "one cell alone took {} cells, and the whole tank {}",
        lone.made(),
        (1..=LEVELS).map(|l| 1usize << (3 * l)).sum::<usize>()
    );
    let Some(out) = flag("--out") else { return };
    fs::create_dir_all(&out).unwrap();
    let wide = 300;
    let mut shots: Vec<Picture> = (1..=LEVELS).map(|l| levels[l].picture(wide, 0)).collect();
    shots.push(made.picture(wide, 0));
    shots.push(grown.picture(wide, 0));
    let file = format!("{out}/make-{}-{seed}.png", stage.name());
    fs::write(&file, Picture::row(&shots).png()).unwrap();
    println!("{file}");
    let steps = number("--steps", 0);
    if steps > 0 {
        let mut shots = vec![made.picture(wide, 0)];
        for n in 1..=steps {
            made.step();
            if n.is_multiple_of((steps / 4).max(1)) {
                println!("made   {}", line(&made));
                shots.push(made.picture(wide, 0));
            }
        }
        let file = format!("{out}/on-{}-{seed}.png", stage.name());
        fs::write(&file, Picture::row(&shots).png()).unwrap();
        println!("{file}");
    }
}

/// How well a function knows tanks that it never learned from: by stage, by level, and by what it
/// says.
fn ask(flag: &impl Fn(&str) -> Option<String>, number: &impl Fn(&str, u32) -> u32) {
    use lohko_aquarium::teach::{Lesson, lessons, lessons_at_once, plain};
    let net = match flag("--net") {
        Some(file) => Net::read(&fs::read(file).unwrap()).expect("the numbers of a world function"),
        None => Net::taught(),
    };
    let shown = [0, 1, 2, 3, 11, 12, 13, 14];
    let names: Vec<String> = shown.iter().map(|n| format!("{:>6}", SAYS[*n])).collect();
    for stage in Stage::ALL {
        let asked = lessons(
            stage,
            1_000_000 * (stage as u32 + 1) + 500_000,
            number("--tanks", 32),
        );
        let batch: Vec<&Lesson> = asked.iter().collect();
        let (miss, _) = lessons_at_once(&net, &batch, LEVELS, false);
        let (all, own) = (plain(&asked, false), plain(&asked, true));
        println!(
            "\n{}: skill {:.3}, within layers {:.3}",
            stage.name(),
            skill(&miss, &all, LEVELS),
            skill(&miss, &own, LEVELS)
        );
        println!("  level  {}", names.join(" "));
        for level in 1..=LEVELS {
            let each: Vec<String> = shown
                .iter()
                .map(|n| {
                    let (m, p) = (miss.levels[level][*n], all.levels[level][*n]);
                    if p < 1e-9 {
                        "     -".into()
                    } else {
                        format!("{:6.2}", 1.0 - m / p)
                    }
                })
                .collect();
            println!("  {level:5}  {}", each.join(" "));
        }
    }
}
