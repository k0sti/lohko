//! The materials that all apps have: each is a kind of matter and a colour, in five steps from dark to
//! light. `palette.toml` says what they are.

use std::{collections::BTreeMap, sync::LazyLock};

use lohko_models::{Material, Pattern};
use toml::{Table, Value};

/// How the names of the steps end. The one in the middle has the name of the colour alone.
const STEPS: [&str; 5] = ["-darkest", "-dark", "", "-light", "-lightest"];

static ALL: LazyLock<BTreeMap<String, Material>> =
    LazyLock::new(|| read(include_str!("palette.toml")).expect("the palette is right"));

pub(crate) fn all() -> &'static BTreeMap<String, Material> {
    &ALL
}

fn read(text: &str) -> Result<BTreeMap<String, Material>, String> {
    let table: Table = text.parse().map_err(|e| format!("{e}"))?;
    let part = |name: &str| {
        let part = table.get(name).and_then(Value::as_table);
        part.ok_or_else(|| format!("there is no `{name}`"))
    };
    let (paints, lights) = (part("paints")?, part("lights")?);
    let mut all = BTreeMap::new();
    for (kind, how) in part("kinds")? {
        let how = how.as_table().ok_or_else(|| format!("{kind} is a table"))?;
        let (of, with) = matter(how).map_err(|text| format!("{kind}: {text}"))?;
        let mut add = |name: String, colour: &Value, glows: bool| {
            let colour = colour.as_str().and_then(crate::package::colour_of);
            let colour = colour.ok_or_else(|| format!("{name} has no colour"))?;
            let glows = glows || of.glows;
            let clear = if glows { 0.0 } else { of.clear };
            let own = Material {
                colour,
                glows,
                clear,
                ..of
            };
            match all.insert(name.clone(), own) {
                Some(_) => Err(format!("{name} is there twice")),
                None => Ok(()),
            }
        };
        let own = how.get("colours").and_then(Value::as_table);
        let painted = with.paints.then_some(paints);
        for (colour, steps) in painted.into_iter().chain(own).flatten() {
            let steps = steps.as_array().filter(|all| all.len() == STEPS.len());
            let steps = steps.ok_or_else(|| format!("{kind}-{colour} has five steps"))?;
            for (step, value) in STEPS.iter().zip(steps) {
                add(format!("{kind}-{colour}{step}"), value, false)?;
            }
        }
        for (light, value) in lights.iter().filter(|_| with.glow) {
            add(format!("{kind}-glow-{light}"), value, true)?;
        }
    }
    Ok(all)
}

/// Which colours a kind has beside its own.
#[derive(Default)]
struct With {
    paints: bool,
    glow: bool,
}

/// What all materials of a kind have in common.
fn matter(how: &Table) -> Result<(Material, With), String> {
    let (mut of, mut with) = (Material::default(), With::default());
    for (name, value) in how {
        let number = value.as_float().or(value.as_integer().map(|n| n as f64));
        let number = number.map(|n| n as f32);
        let to = match name.as_str() {
            "weight" => &mut of.weight,
            "grip" => &mut of.grip,
            "bounce" => &mut of.bounce,
            "hard" => &mut of.hard,
            "crease" => &mut of.crease,
            "rough" => &mut of.rough,
            "metal" => &mut of.metal,
            "round" => &mut of.round,
            "spread" => &mut of.spread,
            "clear" => &mut of.clear,
            "pattern" => {
                let mut patterns = Pattern::ALL.iter();
                let found = patterns.find(|(name, _)| value.as_str() == Some(name));
                of.pattern = found.ok_or("there is no such pattern")?.1;
                continue;
            }
            "wettable" | "glows" | "waves" | "paints" | "glow" => {
                let flag = value
                    .as_bool()
                    .ok_or(format!("`{name}` is true or false"))?;
                match name.as_str() {
                    "wettable" => of.wettable = Some(flag),
                    "glows" => of.glows = flag,
                    "waves" => of.waves = flag,
                    "paints" => with.paints = flag,
                    _ => with.glow = flag,
                }
                continue;
            }
            "colours" => continue,
            odd => return Err(format!("there is no `{odd}`")),
        };
        *to = number.ok_or(format!("`{name}` is a number"))?;
    }
    Ok((of, with))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_differ_in_colour_alone() {
        let light = |name: &str| all()[name].colour.map(u32::from).iter().sum::<u32>();
        for (name, middle) in all() {
            if name.contains("-glow-") || STEPS.iter().any(|s| !s.is_empty() && name.ends_with(s)) {
                continue;
            }
            let steps = STEPS.map(|step| format!("{name}{step}"));
            for step in &steps {
                let colour = middle.colour;
                assert_eq!(
                    Material {
                        colour,
                        ..all()[step]
                    },
                    *middle,
                    "{step}"
                );
            }
            assert!(steps.is_sorted_by_key(|s| light(s)), "{name}");
        }
    }

    #[test]
    fn it_has_what_its_kinds_say() {
        let wood = all()["wood-red-dark"];
        assert_eq!((wood.weight, wood.pattern), (550.0, Pattern::Grain));
        let (glass, lamp) = (all()["glass-red"], all()["glass-glow-red"]);
        assert!(glass.clear > 0.8 && !glass.glows);
        assert!(lamp.clear == 0.0 && lamp.glows);
        assert!(all()["water-blue"].waves && !all().contains_key("stone-pink"));
    }
}
