//! Draws a map of the huge terrain: `map FILE [X Z SPAN]`, in metres.

use lohko_demo::{
    landscape::Terrain,
    params::Params,
    terrain::{CHUNK_CELLS, Column, WORLD_METRES, metres},
};

const TILES: u32 = 32;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = args.first().ok_or("usage: map FILE [X Z SPAN]")?;
    let number = |i: usize, default: f64| args.get(i).map_or(Ok(default), |s| s.parse());
    let (x, z) = (
        number(1, WORLD_METRES / 2.0)?,
        number(2, WORLD_METRES / 2.0)?,
    );
    let span = number(3, WORLD_METRES)?;
    let lod = (5..19)
        .rev()
        .find(|&lod| metres(lod) * TILES as f64 >= span)
        .unwrap_or(5);
    let first = |v: f64| {
        let corner = (v / metres(lod)) as i64 - TILES as i64 / 2;
        corner.clamp(0, (1 << lod) - TILES as i64) as u32
    };
    let (tx, tz) = (first(x), first(z));

    let terrain = Terrain::new(&Params::default());
    let side = (TILES * CHUNK_CELLS) as usize;
    let mut pixels = vec![0; side * side * 3];
    for (n, tile) in (0..TILES * TILES).map(|n| (n, [n % TILES, n / TILES])) {
        let column = Column::new(&terrain, lod, tx + tile[0], tz + n / TILES);
        for (i, j) in (0..CHUNK_CELLS).flat_map(|j| (0..CHUNK_CELLS).map(move |i| (i, j))) {
            let [a, b] = [(i, j), (i + 1, j + 1)].map(|(i, j)| column.surface(i as i32, j as i32));
            let light = 1.0 + ((a - b) as f32 / column.step as f32 * 2.0).clamp(-0.5, 0.4);
            let (_, color) = column.ground(i as i32, j as i32);
            let at =
                (tile[1] * CHUNK_CELLS + j) as usize * side + (tile[0] * CHUNK_CELLS + i) as usize;
            for c in 0..3 {
                pixels[at * 3 + c] = (color[c] as f32 * light) as u8;
            }
        }
    }
    let file = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut encoder = png::Encoder::new(file, side as u32, side as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&pixels)?;
    let from = [tx, tz].map(|t| t as f64 * metres(lod));
    println!("{from:?} and {} km on", TILES as f64 * metres(lod) / 1000.0);
    Ok(())
}
