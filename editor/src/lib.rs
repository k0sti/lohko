//! Builds the worlds of apps. It draws with egui over a picture of the world, and changes the app
//! as its own scripts could. Whoever has the window gives it what happens there, and does what it
//! asks for: see [`Errand`]. Nothing here knows of any app.

mod build;
mod clip;
mod editor;
mod ghost;
mod history;
mod icons;
mod levels;
mod panels;
mod radial;
mod select;
mod shapes;
mod store;
#[cfg(test)]
mod tests;
mod theme;
mod tools;
mod view;

pub use editor::{Editor, Errand};

/// How a value of a state or a property is written.
pub(crate) fn text_of(value: &lohko_app::Value) -> String {
    use lohko_app::Value;
    match value {
        Value::Null => "none".into(),
        Value::Flag(flag) => flag.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(n) => {
            let text = format!("{n:.3}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        Value::Text(text) => text.clone(),
        Value::Node(_) => "a node".into(),
        Value::List(list) => {
            let all: Vec<String> = list.iter().take(8).map(text_of).collect();
            let more = if list.len() > 8 { ", …" } else { "" };
            format!("[{}{more}]", all.join(", "))
        }
        Value::Map(map) => format!("{} values", map.len()),
    }
}
