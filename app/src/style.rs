//! How the 2D tree looks: colours with names, badges, and pictures.

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use serde_json::Value as Json;

use crate::{package::colour_of, value::Value};

/// Pixels in rows from the top, as red, green, blue and alpha.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pixels {
    pub size: [u32; 2],
    /// Not there yet if the picture comes later.
    pub rows: OnceLock<Vec<u8>>,
    /// Its own among those of the app.
    pub number: usize,
}

/// Pixels on a side.
const WIDEST: u32 = 2048;

/// What a page hands over for a picture that it brings only when it is to be seen: this, and then
/// the width and the height.
const LATER: &[u8] = b"\0lohko: a picture that comes later\0";

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn later(size: [u32; 2]) -> Vec<u8> {
    let size = size.map(u32::to_le_bytes);
    [LATER, size.as_flattened()].concat()
}

fn fits([width, height]: [u32; 2]) -> Result<(), String> {
    if width > WIDEST || height > WIDEST {
        return Err(format!(
            "is {width} × {height} pixels, and can have {WIDEST} on a side"
        ));
    }
    Ok(())
}

impl Pixels {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if let Some(&[a, b, c, d, e, f, g, h]) = bytes.strip_prefix(LATER) {
            let size = [[a, b, c, d], [e, f, g, h]].map(u32::from_le_bytes);
            fits(size)?;
            return Ok(Self {
                size,
                rows: OnceLock::new(),
                number: 0,
            });
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let odd = |e: png::DecodingError| format!("can't be read as a PNG: {e}");
        let mut reader = decoder.read_info().map_err(odd)?;
        let (width, height) = (reader.info().width, reader.info().height);
        fits([width, height])?;
        let size = reader.output_buffer_size();
        let mut all = vec![0; size.ok_or("is too large")?];
        let info = reader.next_frame(&mut all).map_err(odd)?;
        let all = &all[..info.buffer_size()];
        let rows = match info.color_type {
            png::ColorType::Rgba => all.to_vec(),
            png::ColorType::Rgb => all
                .chunks(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => {
                let each = all.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]);
                each.collect()
            }
            _ => all.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        };
        Ok(Self {
            size: [width, height],
            rows: rows.into(),
            number: 0,
        })
    }

    /// The bytes of one that comes later are here.
    pub fn came(&self, bytes: &[u8]) -> Result<(), String> {
        let Self { size, rows, .. } = Self::read(bytes)?;
        if size != self.size {
            let ([w, h], [width, height]) = (size, self.size);
            return Err(format!(
                "is {w} × {h} pixels, and was to have {width} × {height}"
            ));
        }
        if let Some(rows) = rows.into_inner() {
            // If it was here already, nothing changes.
            _ = self.rows.set(rows);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Style {
    pub(crate) colours: BTreeMap<String, [u8; 3]>,
    /// The form and colour of each.
    pub(crate) badges: BTreeMap<String, (String, [u8; 3])>,
    pub pictures: BTreeMap<String, Arc<Pixels>>,
    /// The files with fonts, and which of them has each name.
    pub letters: BTreeMap<String, Arc<[u8]>>,
    pub fonts: BTreeMap<String, String>,
}

/// Is it a font that can be drawn with?
pub(crate) fn font(bytes: &[u8]) -> Result<(), String> {
    let read = ab_glyph::FontRef::try_from_slice(bytes);
    read.map(|_| ())
        .map_err(|_| "can't be read as a TrueType font".to_owned())
}

/// Those of the approved style.
const COLOURS: [(&str, &str); 7] = [
    ("shell", "#d3d7dc"),
    ("frame", "#2f343d"),
    ("metal", "#8b949f"),
    ("dark", "#1b1e25"),
    ("on", "#62f0e4"),
    ("off", "#3a4050"),
    ("heat", "#ffb347"),
];
const BADGES: [(&str, &str, &str); 9] = [
    ("structure", "square", "#4a7bd0"),
    ("station", "pentagon", "#e07b2e"),
    ("robot", "shield", "#8a63d2"),
    ("tool", "diamond", "#e3b32b"),
    ("sensing", "octagon", "#25a8c7"),
    ("movement", "arrow", "#d9434e"),
    ("small", "circle", "#7c8798"),
    ("power", "hexagon", "#3db36b"),
    ("radio", "triangle", "#db5fa8"),
];

impl Default for Style {
    fn default() -> Self {
        let read = |text| colour_of(text).expect("it is one");
        let colours = COLOURS.map(|(name, text)| (name.to_owned(), read(text)));
        let badges = BADGES.map(|(name, form, text)| {
            let badge = (form.to_owned(), read(text));
            (name.to_owned(), badge)
        });
        Self {
            colours: colours.into(),
            badges: badges.into(),
            pictures: BTreeMap::new(),
            letters: BTreeMap::new(),
            fonts: BTreeMap::new(),
        }
    }
}

impl Style {
    /// What screen/style.json says in the place of the approved colours. Other keys in it are left
    /// alone, so that the file of the approved style can be taken as it is.
    pub fn read(&mut self, json: &Json) -> Result<(), String> {
        for group in ["neutral", "live"] {
            for (name, value) in json[group].as_object().into_iter().flatten() {
                let colour = value.as_str().and_then(colour_of);
                let odd = || format!("`{group}.{name}` is a colour as #rrggbb");
                self.colours.insert(name.clone(), colour.ok_or_else(odd)?);
            }
        }
        for (name, value) in json["categories"].as_object().into_iter().flatten() {
            let colour = value["colour"].as_str().and_then(colour_of);
            let form = value["badge"].as_str();
            let form = form.filter(|f| BADGES.iter().any(|(_, form, _)| form == f));
            let (Some(colour), Some(form)) = (colour, form) else {
                let forms: Vec<&str> = BADGES.iter().map(|(_, form, _)| *form).collect();
                return Err(format!(
                    "`categories.{name}` has a `colour`, and a `badge`: {}",
                    forms.join(", ")
                ));
            };
            self.badges.insert(name.clone(), (form.to_owned(), colour));
        }
        // `text` is for all that names no other.
        for (name, file) in json["fonts"].as_object().into_iter().flatten() {
            let file = file.as_str().filter(|f| self.letters.contains_key(*f));
            let odd = || format!("`fonts.{name}` is a file in screen/, as `letters.ttf`");
            self.fonts
                .insert(name.clone(), file.ok_or_else(odd)?.to_owned());
        }
        Ok(())
    }

    /// `#rrggbb`, or the name of one.
    pub fn colour(&self, text: &str) -> Option<[u8; 3]> {
        let named = || self.colours.get(text).copied();
        let badge = || self.badges.get(text).map(|(_, colour)| *colour);
        colour_of(text).or_else(named).or_else(badge)
    }

    pub fn badge(&self, name: &str) -> Option<(&str, [u8; 3])> {
        let (form, colour) = self.badges.get(name)?;
        Some((form, *colour))
    }

    /// Names that only the files of the app can tell.
    pub fn check(&self, name: &str, value: &Value) -> Result<(), String> {
        let Some(text) = value.text() else {
            return Ok(());
        };
        match name {
            "box.colour" | "text.colour" | "bar.colour" | "outline.colour"
                if self.colour(text).is_none() =>
            {
                let names: Vec<&str> = self.colours.keys().map(String::as_str).collect();
                Err(format!(
                    "`{name}` is #rrggbb, a category or one of {}, not `{text}`",
                    names.join(", ")
                ))
            }
            "text.font" if text != "text" && !self.fonts.contains_key(text) => Err(format!(
                "`{name}`: there is no font `{text}` in screen/style.json"
            )),
            "picture.badge" if self.badge(text).is_none() => {
                Err(format!("`{name}`: there is no category `{text}`"))
            }
            "picture.file" if !self.pictures.contains_key(text) => {
                Err(format!("`{name}`: there is no picture `{text}`"))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(size: [u32; 2]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, size[0], size[1]);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        let rows = vec![7; (size[0] * size[1] * 4) as usize];
        writer.write_image_data(&rows).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn a_picture_can_come_later() {
        let picture = Pixels::read(&later([3, 2])).unwrap();
        assert_eq!((picture.size, picture.rows.get()), ([3, 2], None));
        let odd = picture.came(&png([2, 3])).unwrap_err();
        assert_eq!(odd, "is 2 × 3 pixels, and was to have 3 × 2");
        assert!(picture.came(b"not one").is_err());
        assert!(picture.rows.get().is_none());
        picture.came(&png([3, 2])).unwrap();
        assert_eq!(picture.rows.get(), Some(&vec![7; 24]));
        assert!(Pixels::read(&later([4000, 2])).is_err());
    }

    #[test]
    fn a_file_changes_colours() {
        let mut style = Style::default();
        assert_eq!(style.colour("on"), Some([0x62, 0xf0, 0xe4]));
        assert_eq!(style.colour("power"), Some([0x3d, 0xb3, 0x6b]));
        let json = serde_json::json!({
            "about": "mine",
            "live": {"on": "#010203"},
            "categories": {"music": {"badge": "circle", "colour": "#040506"}}
        });
        style.read(&json).unwrap();
        assert_eq!(style.colour("on"), Some([1, 2, 3]));
        assert_eq!(style.badge("music"), Some(("circle", [4, 5, 6])));
        let odd = serde_json::json!({"neutral": {"dark": "black"}});
        assert!(style.read(&odd).is_err());
        assert!(style.check("text.colour", &"blue".into()).is_err());
        assert!(style.check("text.colour", &"#0000ff".into()).is_ok());
    }
}
