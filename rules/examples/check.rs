//! Tells what is wrong with a technology tree, and with the world that goes with it:
//! `cargo run -p atom-rules --example check TREE [WORLD]`

use std::{env, error::Error, fs};

use atom_rules::{tree::Tree, world::World};

fn main() -> Result<(), Box<dyn Error>> {
    let file = env::args().nth(1).ok_or("which file?")?;
    let tree = Tree::read(&fs::read_to_string(file)?).map_err(|wrongs| wrongs.join("\n"))?;
    println!(
        "Good: {} materials, {} recipes, {} parts in {} models, {} technologies",
        tree.materials.len(),
        tree.recipes.len(),
        tree.parts.len(),
        tree.models().count(),
        tree.technologies.len(),
    );
    if let Some(file) = env::args().nth(2) {
        let world = World::read(&fs::read_to_string(file)?, &tree);
        let world = world.map_err(|wrongs| wrongs.join("\n"))?;
        println!("Good: a ship of {} parts", world.start.layout.len());
    }
    Ok(())
}
