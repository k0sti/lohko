//! What Lohko changes in Koto.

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
fn a_function_that_ends_with_a_loop_has_an_end() {
    let script = "
f = |all|
  for x in all
    if x > 1
      return x
g = |all|
  while (size all) > 9
    return 1
h = |x|
  if x > 1
    return 5
[f((1, 2, 3)), f((0, 1)), f(()), g((1,)), h(2), h(1)]
";
    assert_eq!(run(script).unwrap(), "[2, null, null, null, 5, null]");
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

#[test]
fn what_is_in_use_or_huge_ends_nothing() {
    for script in [
        "x = [1]\nx.extend x\nx",
        "x = [1]\nx.swap x\nx",
        "x = {a: 1}\nx.extend x\nx",
        "x = [3, 1, 2]\nx.sort |v|\n  x.clear()\n  v\nx",
        "x = [3, 1, 2]\nx.retain |v|\n  x.clear()\n  true\nx",
        "x = [3, 1, 2]\nx.transform |v|\n  x.clear()\n  v\nx",
        "x = {b: 1, a: 2}\nx.sort |k, v|\n  x.clear()\n  k\nx",
        // Comparing that contradicts itself.
        "x = (0..100).each(|n| {@<: (|o| true), @>: (|o| true)}).to_list()\nx.sort()\n1",
        "[3, 1, 2].iter().step(1000000000).to_list()",
    ] {
        run(script).unwrap_or_else(|e| panic!("{script}: {e}"));
    }
    assert_eq!(run("[3, 1, 2, 1].sort()").unwrap(), "[1, 1, 2, 3]");
    assert_eq!(run("[3, 1, 2].sort |x| -x").unwrap(), "[3, 2, 1]");
    assert_eq!(run("{b: 1, a: 2}.sort()").unwrap(), "{a: 2, b: 1}");
    assert_eq!(run("[1, 2, 1].retain 1").unwrap(), "[1, 1]");
    for script in [
        "iterator.repeat(1).consume()",
        "(0..100000000000000).count()",
        "(0..100000000000000).to_list()",
        "[].extend 0..100000000000000",
        "iterator.repeat(1).step(9000000000).next()\niterator.repeat(1).step(9000000000).next()",
        "[1].resize 9000000000000000000",
        "'xx'.repeat 9000000000000000000",
        "x = 1\n'{x:4000000000}'",
        "x = 'aaaaaaaa'\nloop\n  x = x + x",
        "x = 'aaaaaaaa'\nloop\n  x = '{x}{x}'",
        "x = 'aaaaaaaa'\nloop\n  x = x.replace 'a', x",
        "x = [1]\nloop\n  x.extend x",
        "x = [1]\nloop\n  x = x + x",
    ] {
        fails(script, "too many steps");
    }
    fails("x = 1\n'{x:.100000}'", "a number can be written");
    fails("'abc'.split('').to_list()", "there must be something");
    fails("koto.hash 'abc'", "'hash' not found");
}

#[test]
fn what_is_very_deep_ends_nothing() {
    let deep = |make: &str, then: &str| {
        allow(20_000_000);
        let script = format!("{make}\n{then}");
        _ = Koto::default().compile_and_run(&script).map(drop);
    };
    for make in [
        "x = []\nfor i in 0..300000\n  x = [x]",
        "x = ()\nfor i in 0..300000\n  x = (x,)",
        "x = {}\nfor i in 0..300000\n  x = {x}",
        "x = {}\nfor i in 0..300000\n  x = {@base: x}",
        "x = null\nfor i in 0..300000\n  y = x\n  x = || y",
        "x = (1, 2).iter()\nfor i in 0..300000\n  x = x.skip 0",
    ] {
        for then in [
            "1",
            "'{x}'",
            "koto.deep_copy x",
            "x == koto.copy x",
            "{}.insert x",
            "x.to_list()",
        ] {
            deep(make, then);
        }
    }
    deep("x = []\nx.push x", "koto.deep_copy x");
    deep("x = []\nx.push x\ny = []\ny.push y", "x == y");
    // And afterwards all is as before.
    assert_eq!(run("[[1]] == [[1]]").unwrap(), "true");
}

#[test]
fn nested_calls_leave_the_callers_values_in_place() {
    let script = "
outer = |n|
  keep = [n, n + 1]
  inner = |x| (x.abs() + 1) * 2
  total = inner(-n) + inner(n + 1)
  keep[0] + keep[1] + total
outer(3) + outer(5)";
    assert_eq!(run(script).unwrap(), "62");
}

#[test]
fn lookup_checks_each_map_before_its_base() {
    let source = "
base = {a: 1, b: 2}
middle = {@base: base, b: 3}
top = {@base: middle, c: 4}
top.a, top.b, top.c
";
    assert_eq!(run(source).unwrap(), "(1, 3, 4)");
    fails("a = {@base: {}}\na.missing", "'missing' not found");
}
