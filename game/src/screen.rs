//! What is written over the picture.

use atom_game::{
    play::{DASH_PAUSE, Game, MOST, Phase, State},
    ship::Post,
    view::COLORS,
};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use glam::Vec3;

use crate::hands::{Hands, Holder};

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

/// `project` gives where a place is on the screen, from -1 to 1 to the right and up.
/// `name` is that of the course.
pub fn draw(
    context: &egui::Context,
    (game, name): (&Game, &str),
    hands: &Hands,
    project: impl Fn(Vec3) -> Vec3,
) {
    let painter = context.layer_painter(egui::LayerId::background());
    let screen = context.content_rect();
    // All sizes are for a window of 720 points.
    let unit = screen.height() / 720.0;

    for i in 0..MOST {
        let Some(marble) = game.marble(i) else {
            continue;
        };
        let over = project(marble.between(game.part()).0 + Vec3::Y * 1.3);
        let at = Pos2::new(
            screen.center().x + over.x * screen.width() / 2.0,
            screen.center().y - over.y * screen.height() / 2.0,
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
        let numbers = format!("{} wins   {} lost", player.wins, player.deaths);
        text(31.0, &numbers, 11.5, Color32::from_gray(180));
        // Full when the next dash is ready.
        let ready = 1.0 - player.tired / DASH_PAUSE;
        let low = card.left_bottom() + Vec2::new(44.0, -6.0) * unit;
        let bar = Rect::from_min_size(low, Vec2::new(96.0 * ready, 2.5) * unit);
        painter.rect_filled(bar, 0.0, color(i));
    }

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
                "keyboard 2: arrows roll, right Ctrl or the key left of right Shift hops, right Shift dashes, Backspace leaves",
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
            let ship = game.ship.is_some().then_some(
                "B, E or the key left of / attaches to the panel or the treadwheel, and lets go",
            );
            for (i, text) in ship.into_iter().chain(help).enumerate() {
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
