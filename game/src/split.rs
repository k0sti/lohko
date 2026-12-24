//! Who sees what. The ship is the view that all share. Who goes too far from it gets a view of
//! their own, with those who are near them, and it merges again when they return.

use glam::{Vec2, Vec3};

use crate::{
    crew::Panel,
    play::{Game, Player},
    remote::SEEN,
    view::{CARDS, Eye, Look, Who},
};

/// Metres from the ship at which a view splits off, and at which it comes back. With the same
/// for both, the screen would flicker at the border.
const SPLIT: f32 = 110.0;
const MERGE: f32 = 90.0;
/// The same between two players away from the ship.
const PART: f32 = 60.0;
const JOIN: f32 = 45.0;

/// The part of the screen that open menus cover, from below.
const MENUS: f32 = 0.5;

const MOST_COVERED: f32 = 0.85;

/// A part of the screen, from its lower left corner, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub corner: Vec2,
    pub size: Vec2,
}

impl Tile {
    pub const WHOLE: Self = Self {
        corner: Vec2::ZERO,
        size: Vec2::ONE,
    };
}

pub struct Views {
    /// The one with the ship comes last.
    pub eyes: Vec<Eye>,
    away: [bool; SEEN],
}

/// Where the views are: up to three one over the other on the left, and the rest on the right.
pub fn tiles(count: usize) -> Vec<Tile> {
    let tile = |x: f32, y: f32, w: f32, h: f32| Tile {
        corner: Vec2::new(x, y),
        size: Vec2::new(w, h),
    };
    if count <= 1 {
        return vec![Tile::WHOLE];
    }
    // The ship has the right half, until there are too many beside it.
    let right = if count <= 4 { 1 } else { count - 3 };
    let left = count - right;
    let column = |x: f32, n: usize| {
        (0..n).map(move |i| tile(x, 1.0 - (i + 1) as f32 / n as f32, 0.5, 1.0 / n as f32))
    };
    column(0.0, left).chain(column(0.5, right)).collect()
}

impl Views {
    pub fn new(game: &Game, aspect: f32) -> Self {
        let mut views = Self {
            eyes: vec![Eye::new(game, aspect)],
            away: [false; SEEN],
        };
        views.sort(game, aspect);
        views
    }

    /// The same for another place.
    pub fn moved(&self, game: &Game, aspect: f32) -> Self {
        let first = self.eyes.last().expect("there is always one");
        Self {
            eyes: vec![first.moved(game, aspect)],
            away: [false; SEEN],
        }
    }

    /// Those who are away, by the views that they share.
    fn groups(&mut self, game: &Game) -> Vec<Who> {
        let everyone = Who {
            players: [true; SEEN],
            ship: true,
        };
        let Some(ride) = game.ride().filter(|_| game.ship.is_some()) else {
            return vec![everyone];
        };
        let places: [Option<Vec3>; SEEN] = std::array::from_fn(|i| game.body(i).map(|m| m.place));
        for (away, place) in self.away.iter_mut().zip(places) {
            let far = place.map_or(0.0, |p| p.distance(ride.place));
            *away = far > if *away { MERGE } else { SPLIT };
        }
        let mut groups: Vec<Who> = Vec::new();
        for i in (0..SEEN).filter(|i| self.away[*i]) {
            // Whoever had a view together keeps it for longer.
            let near = |group: &&mut Who| {
                (0..SEEN).filter(|j| group.players[*j]).any(|j| {
                    let shared = |e: &Eye| !e.who.ship && e.who.players[i] && e.who.players[j];
                    let reach = if self.eyes.iter().any(shared) {
                        PART
                    } else {
                        JOIN
                    };
                    let far = places[i].zip(places[j]).map(|(a, b)| a.distance(b));
                    far.is_some_and(|f| f < reach)
                })
            };
            match groups.iter_mut().find(near) {
                Some(group) => group.players[i] = true,
                None => {
                    let mut players = [false; SEEN];
                    players[i] = true;
                    groups.push(Who {
                        players,
                        ship: false,
                    });
                }
            }
        }
        let home = self.away.map(|a| !a);
        let anyone = (0..SEEN).any(|i| home[i] && places[i].is_some());
        if anyone || groups.is_empty() {
            groups.push(Who {
                players: home,
                ship: true,
            });
        }
        groups
    }

    /// Give each group its view: that of before, if it had one.
    fn sort(&mut self, game: &Game, aspect: f32) {
        let groups = self.groups(game);
        if groups.len() == self.eyes.len()
            && groups.iter().zip(&self.eyes).all(|(g, e)| *g == e.who)
        {
            return;
        }
        let tiles = tiles(groups.len());
        let old = std::mem::take(&mut self.eyes);
        for (who, tile) in groups.into_iter().zip(tiles) {
            let shares = |e: &&Eye| (0..SEEN).any(|i| who.players[i] && e.who.players[i]);
            let same = old.iter().find(|e| e.who.ship == who.ship && shares(e));
            let like = same.or_else(|| old.iter().find(shares)).or(old.last());
            let aspect = aspect * tile.size.x / tile.size.y;
            let eye = match like {
                // Go on from where it was, if it only lost or got someone.
                Some(eye) if same.is_some() => eye.with(who),
                Some(eye) => eye.with(who).moved(game, aspect),
                None => Eye::new(game, aspect),
            };
            self.eyes.push(eye);
        }
    }

    pub fn follow(&mut self, game: &Game, aspect: f32, seconds: f32) {
        self.sort(game, aspect);
        let count = self.eyes.len();
        let open = |p: &Player| matches!(p.panel, Some(Panel::Menu(_)));
        let open = game.players.iter().flatten().any(open);
        let high = if open { MENUS } else { CARDS / 2.0 };
        for (eye, tile) in self.eyes.iter_mut().zip(tiles(count)) {
            let covered = (high - tile.corner.y).max(0.0) / tile.size.y;
            // Something must be left, or no place is far enough to see all.
            eye.covered = (2.0 * covered).min(MOST_COVERED);
            eye.follow(game, aspect * tile.size.x / tile.size.y, seconds);
        }
    }

    pub fn look(&mut self, look: Look, game: &Game, seconds: f32) {
        let eyes = self.eyes.iter_mut();
        eyes.for_each(|eye| eye.look(look, game, seconds));
    }

    /// The number of the view that a player is in.
    pub fn of(&self, game: &Game, player: usize) -> usize {
        let player = game.looks_at(player);
        let sees = |e: &Eye| e.who.players[player];
        self.eyes.iter().position(sees).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_screen() {
        for count in 1..=SEEN {
            let all = tiles(count);
            assert_eq!(all.len(), count);
            let area: f32 = all.iter().map(|t| t.size.x * t.size.y).sum();
            assert!((area - 1.0).abs() < 1e-5, "{count}: {area}");
        }
        // One away on the left, the ship on the right.
        assert_eq!(tiles(2)[1].corner, Vec2::new(0.5, 0.0));
        assert_eq!(tiles(4)[3].size, Vec2::new(0.5, 1.0));
    }
}
