//! What is written over the picture.

use atom_game::{
    crew::Panel,
    menu::{self, Tab},
    play::{DASH_PAUSE, Game, MOST, Phase, State},
    ship::Post,
    split::Tile,
    view::{COLORS, Who},
};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use glam::{Mat4, Vec3};

use crate::hands::{Hands, Holder};

/// The keys of the second half of the keyboard.
#[cfg(not(target_arch = "wasm32"))]
const ARROWS: &str = "keyboard 2: arrows roll, right Ctrl or the key left of right Shift hops, right Shift dashes, Backspace leaves";
#[cfg(target_arch = "wasm32")]
const ARROWS: &str = "keyboard 2: arrows roll, the key left of right Shift hops, right Shift dashes, Backspace leaves";

const DARK: Color32 = Color32::from_rgba_premultiplied(14, 17, 28, 200);

fn color(player: usize) -> Color32 {
    let [r, g, b] = COLORS[player];
    Color32::from_rgb(r, g, b)
}

/// With a shade, to be read over anything.
fn write(painter: &Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let by = Vec2::splat((size / 14.0).max(1.0));
    painter.text(
        at + by,
        align,
        text,
        font.clone(),
        Color32::from_black_alpha(190),
    );
    painter.text(at, align, text, font, color);
}

fn ordinal(place: usize) -> String {
    let end = match place {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{place}{end}")
}

/// What the robot of a player makes, and for how long.
fn working(game: &Game, player: usize) -> Option<String> {
    let rules = &game.ship.as_ref()?.rules;
    let (what, left) = rules.work(player)?;
    Some(format!("{} {left:.0} s", menu::name(rules, &what)))
}

/// Text in a box, cut off where it ends.
fn line(painter: &Painter, at: Pos2, wide: f32, text: &str, size: f32, color: Color32) {
    let area = Rect::from_min_size(at - Vec2::new(0.0, size), Vec2::new(wide, 2.0 * size));
    let font = FontId::proportional(size);
    let painter = painter.with_clip_rect(area);
    painter.text(at, Align2::LEFT_CENTER, text, font, color);
}

/// Above the card of each player: what they have open, or what was last told to them.
fn menus(painter: &Painter, screen: Rect, unit: f32, game: &Game, hands: &Hands) {
    let Some(ship) = &game.ship else { return };
    let gap = 8.0 * unit;
    let foot = screen.bottom() - 62.0 * unit;
    let middle = |i: usize| screen.center().x + (i as f32 - 2.5) * 158.0 * unit;
    let open = |i: &usize| {
        let panel = game.players[*i].and_then(|p| p.panel);
        matches!(panel, Some(Panel::Menu(_)))
    };
    let opened: Vec<usize> = (0..MOST).filter(open).collect();
    let most = (screen.width() - gap) / opened.len().max(1) as f32 - gap;
    let wide = (330.0 * unit).min(most);
    // As near to their cards as they fit beside each other.
    let mut left = screen.left() + gap;
    let mut areas = Vec::new();
    for (n, &i) in opened.iter().enumerate() {
        let after = (opened.len() - n) as f32 * (wide + gap);
        let x = (middle(i) - wide / 2.0).clamp(left, (screen.right() - after).max(left));
        left = x + wide + gap;
        let Some(Some(Panel::Menu(open))) = game.players[i].map(|p| p.panel) else {
            continue;
        };
        let high = 292.0 * unit;
        let area = Rect::from_min_size(Pos2::new(x, foot - high), Vec2::new(wide, high));
        areas.push(area);
        painter.rect_filled(area, 7.0 * unit, Color32::from_black_alpha(215));
        let edge = Stroke::new(2.0 * unit, color(i));
        painter.rect_stroke(area, 7.0 * unit, edge, StrokeKind::Inside);
        let inner = wide - 20.0 * unit;
        let at = |y: f32| area.left_top() + Vec2::new(10.0, y) * unit;
        let grey = Color32::from_gray(150);
        for (t, tab) in Tab::ALL.into_iter().enumerate() {
            let part = inner / Tab::ALL.len() as f32;
            let here = t == open.tab;
            let color = if here { Color32::WHITE } else { grey };
            let place = at(16.0) + Vec2::new(t as f32 * part, 0.0);
            line(painter, place, part, tab.name(), 14.0 * unit, color);
            if here {
                let under = Rect::from_min_size(
                    place + Vec2::new(0.0, 10.0) * unit,
                    Vec2::new(part - 8.0 * unit, 2.0 * unit),
                );
                painter.rect_filled(under, 0.0, self::color(i));
            }
        }
        const ROWS: usize = 10;
        let rows = game.rows(i, Tab::ALL[open.tab]);
        let row = open.row.min(rows.len().saturating_sub(1));
        let first = row
            .saturating_sub(ROWS / 2)
            .min(rows.len().saturating_sub(ROWS));
        if rows.is_empty() {
            line(
                painter,
                at(44.0),
                inner,
                "Nothing here yet",
                13.0 * unit,
                grey,
            );
        }
        for (n, each) in rows.iter().enumerate().skip(first).take(ROWS) {
            let y = 42.0 + 19.0 * (n - first) as f32;
            if n == row {
                let from = at(y) - Vec2::new(5.0, 9.5) * unit;
                let mark = Rect::from_min_size(from, Vec2::new(inner + 10.0 * unit, 19.0 * unit));
                painter.rect_filled(mark, 4.0 * unit, Color32::from_white_alpha(38));
            }
            let color = if each.ready { Color32::WHITE } else { grey };
            line(painter, at(y), inner, &each.text, 13.5 * unit, color);
        }
        // All that the chosen one takes, on as many lines as it needs.
        if let Some(each) = rows.get(row) {
            let font = FontId::proportional(12.0 * unit);
            let color = Color32::from_rgb(255, 214, 92);
            let text = painter.layout(each.more.clone(), font, color, inner);
            let clipped = painter.with_clip_rect(area);
            clipped.galley(at(238.0), text, color);
        }
    }
    for i in 0..MOST {
        let Some(player) = game.players[i] else {
            continue;
        };
        // Over the menus, if one is in the way.
        let near = |r: &Rect| r.expand(80.0 * unit).x_range().contains(middle(i));
        let above = if areas.iter().any(near) { 300.0 } else { 8.0 };
        let mut at = Pos2::new(middle(i), foot - above * unit);
        let size = 13.5 * unit;
        if !game.notes[i].0.is_empty() {
            let text = &game.notes[i].0;
            write(
                painter,
                at,
                Align2::CENTER_BOTTOM,
                text,
                size,
                Color32::WHITE,
            );
            at.y -= 18.0 * unit;
        }
        let [hop, dash, take] = hands.holders[i].unwrap_or(Holder::Lost).buttons();
        let hint = match player.panel {
            Some(Panel::Cursor { .. }) => match game.carries(i) {
                Some(model) => format!(
                    "{}: {hop} puts, {dash} height, {take} back",
                    menu::name(&ship.rules, model)
                ),
                None => format!("{hop} takes off, {dash} height, {take} back"),
            },
            None if player.digs || player.bot => continue,
            None => {
                let place = game.marble(i).map(|m| m.place);
                let Some(lode) = place.and_then(|p| game.lode_at(p)) else {
                    continue;
                };
                let lode = &game.lodes[lode];
                format!("{take} digs {}", menu::name(&ship.rules, &lode.material))
            }
            Some(Panel::Menu(_)) => continue,
        };
        write(painter, at, Align2::CENTER_BOTTOM, &hint, size, color(i));
    }
}

/// Metres from a player at which heaps have their names over them.
const NAMED: f32 = 16.0;

/// A view: where it is, whom it follows, from where, and how it looks.
pub type Shown = (Tile, Who, Vec3, Mat4);

/// `name` is that of the course.
pub fn draw(context: &egui::Context, (game, name): (&Game, &str), hands: &Hands, views: &[Shown]) {
    let painter = context.layer_painter(egui::LayerId::background());
    let screen = context.content_rect();
    // All sizes are for a window of 720 points.
    let unit = screen.height() / 720.0;

    for i in 0..MOST {
        let Some(marble) = game.marble(i) else {
            continue;
        };
        let Some((tile, _, eye, matrix)) = views.iter().find(|v| v.1.players[i]) else {
            continue;
        };
        let place = marble.between(game.part()).0 + Vec3::Y * 1.3;
        let over = matrix.project_point3(place - *eye);
        let part = tile.corner + tile.size * (over.truncate() + 1.0) / 2.0;
        let at = Pos2::new(
            screen.left() + part.x * screen.width(),
            screen.bottom() - part.y * screen.height(),
        );
        write(
            &painter,
            at,
            Align2::CENTER_BOTTOM,
            &(i + 1).to_string(),
            17.0 * unit,
            Color32::WHITE,
        );
    }

    for rover in &game.rovers {
        let Some(marble) = game.rover_marble(rover) else {
            continue;
        };
        let name = rover.name();
        for (tile, _, eye, matrix) in views {
            let place = marble.between(game.part()).0 + Vec3::Y * 1.3;
            let over = matrix.project_point3(place - *eye);
            let seen = over.truncate().abs().max_element() < 1.0 && (0.0..1.0).contains(&over.z);
            if !seen || place.distance(*eye) > 160.0 {
                continue;
            }
            let part = tile.corner + tile.size * (over.truncate() + 1.0) / 2.0;
            let at = Pos2::new(
                screen.left() + part.x * screen.width(),
                screen.bottom() - part.y * screen.height(),
            );
            let grey = Color32::from_gray(215);
            write(
                &painter,
                at,
                Align2::CENTER_BOTTOM,
                &name,
                14.0 * unit,
                grey,
            );
        }
    }

    if let (Some(ship), Some(ride)) = (&game.ship, game.ride()) {
        for (tile, who, eye, matrix) in views {
            let on = |over: glam::Vec2| {
                let part = tile.corner + tile.size * (over + 1.0) / 2.0;
                Pos2::new(
                    screen.left() + part.x * screen.width(),
                    screen.bottom() - part.y * screen.height(),
                )
            };
            // Names of the heaps near someone.
            let near: Vec<Vec3> = (0..atom_game::remote::SEEN)
                .filter(|i| who.players[*i])
                .filter_map(|i| Some(game.body(i)?.place))
                .collect();
            for lode in game.lodes.iter().filter(|l| l.left > 0) {
                let over = matrix.project_point3(lode.place + Vec3::Y * 1.1 - *eye);
                let seen = over.truncate().abs().max_element() < 1.0;
                if seen && near.iter().any(|p| p.distance(lode.place) < NAMED) {
                    let name = menu::name(&ship.rules, &lode.material);
                    let pale = Color32::from_rgb(255, 240, 200);
                    let at = on(over.truncate());
                    write(
                        &painter,
                        at,
                        Align2::CENTER_BOTTOM,
                        &name,
                        13.0 * unit,
                        pale,
                    );
                }
            }
            // Which way the ship is, if it is not in the picture.
            let at = *matrix * (ride.place - *eye).extend(1.0);
            let way = at.truncate().truncate();
            let seen = at.w > 0.0 && (way / at.w).abs().max_element() < 0.98;
            let far = near.iter().map(|p| p.distance(ride.place));
            let far = far.fold(f32::INFINITY, f32::min);
            if seen || !far.is_finite() {
                continue;
            }
            let edge = way / (way.x.abs() / 0.88).max(way.y.abs() / 0.72).max(1e-6);
            let (at, to) = (on(edge), on(edge * 1.06) - on(edge));
            let to = to.normalized();
            let side = Vec2::new(-to.y, to.x);
            let tip = [to * 15.0, side * 8.0, side * -8.0].map(|v| at + v * unit);
            let line = Stroke::new(1.5 * unit, Color32::BLACK);
            painter.add(egui::Shape::convex_polygon(
                tip.to_vec(),
                Color32::WHITE,
                line,
            ));
            let text = format!("ship {far:.0} m");
            let from = at - to * 14.0 * unit;
            write(
                &painter,
                from,
                Align2::CENTER_CENTER,
                &text,
                14.0 * unit,
                Color32::WHITE,
            );
        }
    }

    if views.len() > 1 {
        for (tile, ..) in views {
            let corner = Pos2::new(
                screen.left() + tile.corner.x * screen.width(),
                screen.bottom() - (tile.corner.y + tile.size.y) * screen.height(),
            );
            let size = Vec2::new(tile.size.x * screen.width(), tile.size.y * screen.height());
            let line = Stroke::new(1.5 * unit, Color32::BLACK);
            painter.rect_stroke(
                Rect::from_min_size(corner, size),
                0.0,
                line,
                StrokeKind::Middle,
            );
        }
    }

    // A card for each player along the bottom.
    let size = Vec2::new(150.0, 46.0) * unit;
    let gap = 8.0 * unit;
    let wide = MOST as f32 * (size.x + gap) - gap;
    for i in 0..MOST {
        let left = screen.center().x - wide / 2.0 + i as f32 * (size.x + gap);
        let corner = Pos2::new(left, screen.bottom() - size.y - gap);
        let card = Rect::from_min_size(corner, size);
        painter.rect_filled(card, 7.0 * unit, DARK);
        let Some(player) = &game.players[i] else {
            let text = "free: press A or a key";
            let font = FontId::proportional(13.0 * unit);
            let faint = Color32::from_gray(150);
            painter.text(card.center(), Align2::CENTER_CENTER, text, font, faint);
            continue;
        };
        let line = Stroke::new(2.0 * unit, color(i));
        painter.rect_stroke(card, 7.0 * unit, line, StrokeKind::Inside);
        let ball = card.left_center() + Vec2::new(23.0, 0.0) * unit;
        painter.circle_filled(ball, 13.0 * unit, color(i));
        write(
            &painter,
            ball,
            Align2::CENTER_CENTER,
            &(i + 1).to_string(),
            16.0 * unit,
            Color32::WHITE,
        );
        let state = match player.state {
            _ if hands.holders[i] == Some(Holder::Lost) => "gamepad lost".into(),
            State::Home(place) => format!("{} in the goal", ordinal(place)),
            State::Away(_) => "coming back".into(),
            State::Rolling(_) if working(game, i).is_some() => working(game, i).unwrap(),
            State::Rolling(_) if game.steered(i).is_some() => {
                let rover = game.steered(i).expect("it was just there");
                match rover.signal {
                    s if s > 0.0 => format!("steers {}: {:.0} %", rover.name(), 100.0 * s),
                    _ => format!("{}: no signal", rover.name()),
                }
            }
            State::Rolling(_) if player.digs => "digs".into(),
            State::Rolling(_) if player.post == Some(Post::Helm) => "steers the ship".into(),
            State::Rolling(_) if player.post.is_some() => "treads the wheel".into(),
            State::Rolling(_) if player.bot => "bot".into(),
            State::Rolling(_) => {
                let keys = hands.holders[i].and_then(Holder::keys);
                keys.unwrap_or("gamepad").into()
            }
        };
        let text = |y: f32, text: &str, size: f32, color: Color32| {
            let at = card.left_top() + Vec2::new(44.0, y) * unit;
            let font = FontId::proportional(size * unit);
            painter.text(at, Align2::LEFT_CENTER, text, font, color);
        };
        text(14.0, &state, 14.0, Color32::WHITE);
        let numbers = match &game.ship {
            Some(ship) => {
                let robot = ship.rules.robot(i);
                let stock = robot.map(|r| ship.rules.stock(r)).unwrap_or_default();
                let carried: i64 = stock.iter().map(|(_, n)| n).sum();
                format!("carries {carried}")
            }
            None => format!("{} wins   {} lost", player.wins, player.deaths),
        };
        text(31.0, &numbers, 11.5, Color32::from_gray(180));
        // Full when the next dash is ready.
        let ready = 1.0 - player.tired / DASH_PAUSE;
        let low = card.left_bottom() + Vec2::new(44.0, -6.0) * unit;
        let bar = Rect::from_min_size(low, Vec2::new(96.0 * ready, 2.5) * unit);
        painter.rect_filled(bar, 0.0, color(i));
    }

    menus(&painter, screen, unit, game, hands);

    let title = |y: f32, text: &str, size: f32, color: Color32| {
        let at = Pos2::new(screen.center().x, screen.top() + y * unit);
        write(
            &painter,
            at,
            Align2::CENTER_CENTER,
            text,
            size * unit,
            color,
        );
    };
    if let Some(ship) = &game.ship {
        let at = screen.right_top() + Vec2::new(-14.0, 14.0) * unit;
        let speed = game.ride().map_or(0.0, |r| r.speed.length());
        let text = format!("battery {:.0} %   {speed:.1} m/s", 100.0 * ship.charge());
        write(
            &painter,
            at,
            Align2::RIGHT_TOP,
            &text,
            17.0 * unit,
            Color32::WHITE,
        );
    }
    let gold = Color32::from_rgb(255, 214, 92);
    match game.phase {
        Phase::Waiting => {
            title(64.0, "ATOM MARBLES", 52.0, gold);
            let text = match game.players.iter().any(Option::is_some) {
                _ if !game.ready => "The land is growing ...",
                true => "Menu or Enter starts",
                false => "Press A on a gamepad, W or an arrow key to join",
            };
            title(112.0, text, 22.0, Color32::WHITE);
            title(142.0, name, 18.0, gold);
            let help = [
                "gamepad: left stick rolls, A hops, X dashes, View leaves",
                "camera: right stick turns it, LT and LB zoom  ·  keys: J L I K, U O, H puts it back",
                "keyboard 1: WASD rolls, Space hops, left Shift dashes, Q leaves",
                ARROWS,
                "B adds a bot  ·  C another course  ·  M mutes  ·  T music",
            ];
            for (i, text) in help.into_iter().enumerate() {
                let y = 168.0 + 20.0 * i as f32;
                title(y, text, 15.0, Color32::from_gray(225));
            }
        }
        Phase::Roaming
            if game.time < 12.0 || !game.ready || game.players.iter().all(Option::is_none) =>
        {
            title(28.0, name, 20.0, gold);
            let text = match game.ready {
                true if game.ship.is_some() => "Your ship. Attach to the panel to steer it",
                true => "Roll wherever you like",
                false => "The land is growing ...",
            };
            title(58.0, text, 22.0, Color32::WHITE);
            let help = [
                "join: A on a gamepad, W or an arrow key  ·  A or Space hops, X or Shift dashes",
                "camera: right stick turns it, LT and LB zoom  ·  keys: J L I K, U O, H puts it back",
                "B adds a bot  ·  C another place  ·  R back to the start  ·  M mutes  ·  T music",
            ];
            let ship = [
                "Y, Tab or , opens the menu: make, build, change the chassis, sail elsewhere",
                "B, E or . attaches to the panel or the treadwheel, and digs the heaps ashore",
            ];
            let ship = ship.into_iter().filter(|_| game.ship.is_some());
            for (i, text) in ship.chain(help).enumerate() {
                title(86.0 + 20.0 * i as f32, text, 15.0, Color32::from_gray(225));
            }
        }
        Phase::Roaming => {}
        Phase::Counting(left) => title(220.0, &left.ceil().to_string(), 130.0, gold),
        Phase::Racing(left) => {
            if game.time < 1.0 {
                title(220.0, "GO!", 130.0, gold);
            }
            let time = format!("{}:{:04.1}", game.time as u32 / 60, game.time % 60.0);
            title(28.0, &time, 26.0, Color32::WHITE);
            if let Some(left) = left {
                let text = format!("{} seconds left", left.ceil());
                title(58.0, &text, 20.0, gold);
            }
        }
        Phase::Over => {
            title(90.0, "FINISH", 64.0, gold);
            let mut order: Vec<(usize, usize)> = (0..MOST)
                .filter_map(|i| match game.players[i]?.state {
                    State::Home(place) => Some((place, i)),
                    _ => None,
                })
                .collect();
            order.sort();
            for (place, i) in order {
                let y = 130.0 + 34.0 * place as f32;
                let text = format!("{}   player {}", ordinal(place), i + 1);
                title(y, &text, 26.0, color(i));
            }
            title(400.0, "Menu or Enter: the next race", 22.0, Color32::WHITE);
        }
    }
}
