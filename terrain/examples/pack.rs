//! Reads a map of land and writes it in as few bytes as it can: `cargo run --release -p
//! lohko-terrain --example pack -- FROM TO`.

use lohko_terrain::drawn::Map;

fn main() -> Result<(), String> {
    let [from, to] = <[String; 2]>::try_from(std::env::args().skip(1).collect::<Vec<_>>())
        .map_err(|_| "say which file to read and which to write")?;
    let bytes = std::fs::read(&from).map_err(|e| format!("{from}: {e}"))?;
    let map = Map::read(&bytes).ok_or_else(|| format!("{from}: is not a map of land"))?;
    let packed = map.write();
    println!("{} bytes, before {}", packed.len(), bytes.len());
    std::fs::write(&to, packed).map_err(|e| format!("{to}: {e}"))
}
