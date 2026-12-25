//! What ATOM changes in Koto.

use koto::{
    prelude::*,
    runtime::{allow, left},
};

fn run(script: &str) -> Result<String, String> {
    allow(100_000);
    let settings = KotoSettings {
        vm_settings: KotoVmSettings {
            sources: Some(Box::new(|name| {
                let text = match name {
                    "count" => "export at = {n: 0}\nat.n += 1",
                    "round" => "import round\nexport x = 1",
                    _ => return None,
                };
                Some((format!("scripts/{name}.koto"), text.into()))
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut koto = Koto::with_settings(settings);
    let value = koto.compile_and_run(script).map_err(|e| e.to_string())?;
    koto.value_to_string(value).map_err(|e| e.to_string())
}

fn fails(script: &str, why: &str) {
    let error = run(script).unwrap_err();
    assert!(error.starts_with(why), "{script}: {error}");
}

#[test]
fn steps_are_counted() {
    allow(1000);
    let error = Koto::default().compile_and_run("loop\n  x = 1");
    assert!(error.unwrap_err().to_string().starts_with("too many steps"));
    assert_eq!(left(), 0);
    fails(
        "try\n  loop\n    x = 1\ncatch e\n  'caught'",
        "too many steps",
    );
}

#[test]
fn endless_calls_are_errors() {
    fails("f = || 1 + f()\nf()", "too many calls");
    fails(
        "f = |x| (1,).each(|y| f y).consume()\nf 1",
        "too many calls",
    );
    fails("f = |x| [2, 1].sort(|y| f y)\nf 1", "too many calls");
    fails("x = {@display: || '{self}'}\n'{x}'", "too many calls");
    // And afterwards all is as before.
    assert_eq!(run("1 + 1").unwrap(), "2");
}

#[test]
fn modules_come_from_the_host() {
    assert_eq!(run("import count\nx = import count\nx.at.n").unwrap(), "1");
    fails("import round", "recursive import");
    // tests/here.koto exists.
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    std::env::set_current_dir(folder).unwrap();
    assert!(std::path::Path::new("here.koto").exists());
    fails("import here", "there is no script 'here'");
}

#[test]
fn numbers_are_the_same_everywhere() {
    let same = |script: &str, value: f64| {
        assert_eq!(run(script).unwrap().parse::<f64>().unwrap(), value);
    };
    same("1.sin()", libm::sin(1.0));
    same("2 ^ 0.3", libm::pow(2.0, 0.3));
    same("3.ln()", libm::log(3.0));
}

#[test]
fn odd_numbers_end_nothing() {
    let least = "(-9223372036854775807 - 1)";
    assert_eq!(run("x = 1\nx %= 0\nx.is_nan()").unwrap(), "true");
    assert_eq!(run("(1 % 0).is_nan()").unwrap(), "true");
    run(&format!("{least} % -1")).unwrap();
    run(&format!("{least}.abs()")).unwrap();
    run("9223372036854775807 + 1").unwrap();
}
