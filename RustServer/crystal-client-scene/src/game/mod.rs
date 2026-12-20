pub(crate) mod actors;
pub(crate) mod hud;
pub(crate) mod outline;
pub(crate) mod spells;
pub(crate) mod terrain;

use crate::{
    dialogs::Panel,
    front::{Click, Front},
    layout::Block,
    link::Link,
};
use bevy::{prelude::*, window::PrimaryWindow};
use crystal_client_net::{
    play::{Action, Motion, ObjectKind, Play, Target},
    session::Phase,
};
use crystal_game_model::{movement::DIRECTIONS, Position};
use std::io;

const WIDTH: f32 = 48.;
const HEIGHT: f32 = 32.;
const CENTER: Vec2 = Vec2::new(512., 318.);

fn position(motion: Motion, now: u64) -> Vec2 {
    let (x, y) = motion.visual_position(now);
    Vec2::new(x * WIDTH, -y * HEIGHT)
}

fn cell(p: Position) -> Vec2 {
    Vec2::new(p.x as f32 * WIDTH, -(p.y as f32) * HEIGHT)
}

fn screen_tile(cursor: Vec2, origin: Vec2) -> Position {
    let p = origin + Vec2::new(cursor.x - CENTER.x, CENTER.y - cursor.y);
    Position {
        x: (p.x / WIDTH).round() as i32,
        y: (-p.y / HEIGHT).round() as i32,
    }
}

/// 鼠标优先命中实际脚下格，其次命中朝上的人物图像。相同位置按对象号稳定选择。
fn hit_test(play: &Play, point: Position) -> Option<u32> {
    play.nearby
        .iter()
        .filter_map(|(&id, obj)| {
            if obj.hidden || obj.motion.pose.is_corpse() || obj.motion.pos.x != point.x {
                return None;
            }
            let reach = match obj.kind {
                ObjectKind::Item(_) | ObjectKind::Gold(_) => 0,
                ObjectKind::Spell(_) => return None,
                _ => 1,
            };
            let dy = obj.motion.pos.y.saturating_sub(point.y);
            (0..=reach).contains(&dy).then_some((dy, reach, id))
        })
        .min()
        .map(|(_, _, id)| id)
}

pub(crate) fn cast(play: &Play, key: u8, cursor: Option<Position>) -> io::Result<Action> {
    let Some(m) = play.magics.iter().find(|m| m.key == key) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "请先在技能页绑定快捷键",
        ));
    };
    let target = cursor
        .and_then(|p| hit_test(play, p))
        .or_else(|| cursor.is_none().then_some(play.target).flatten())
        .filter(|id| {
            play.nearby.get(id).is_some_and(|o| {
                matches!(o.kind, ObjectKind::Player { .. } | ObjectKind::Monster(_))
            })
        });
    let point = target
        .and_then(|id| play.nearby.get(&id))
        .map(|o| o.motion.pos)
        .or(cursor)
        .unwrap_or(play.motion.pos);
    Ok(Action::Cast(m.spell, point, target))
}

pub(crate) fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui: Query<&Interaction, With<Block>>,
    front: Res<Front>,
    link: Res<Link>,
    view: Res<terrain::View>,
    mut send: EventWriter<Click>,
) {
    use KeyCode::*;
    if front.focus.is_some()
        || link.session.phase != Phase::Playing
        || link.session.pending.is_some()
    {
        return;
    }
    for (key, panel) in [
        (KeyB, Panel::Inventory),
        (KeyC, Panel::Character),
        (KeyV, Panel::Skills),
        (KeyQ, Panel::Quests),
        (KeyT, Panel::Social),
        (KeyO, Panel::Settings),
        (KeyG, Panel::Guild),
    ] {
        if keys.just_pressed(key) {
            send.send(Click::Panel(panel));
            return;
        }
    }
    if keys.just_pressed(KeyM) {
        send.send(Click::Map);
        return;
    }
    if keys.just_pressed(KeyN) {
        send.send(Click::Names);
        return;
    }
    let play = &link.session.play;
    if play.dead {
        if keys.just_pressed(KeyR) {
            send.send(Click::Play(Action::Revive));
        }
        return;
    }
    let Some(map) = &view.terrain else { return };
    let blocked = ui
        .iter()
        .any(|interaction| *interaction != Interaction::None);
    let cursor = window
        .get_single()
        .ok()
        .and_then(Window::cursor_position)
        .filter(|p| p.y < 636. && !blocked)
        .map(|p| screen_tile(p, position(play.motion, link.now)));
    for (i, key) in [F1, F2, F3, F4, F5, F6, F7, F8].iter().enumerate() {
        if keys.just_pressed(*key) {
            let k = i as u8 + 1;
            if let Some(spell) = front.spell.filter(|_| front.panel == Some(Panel::Skills)) {
                send.send(Click::Play(Action::Bind(spell, k)));
            } else if let Ok(action) = cast(play, k, cursor) {
                send.send(Click::Play(action));
            } else {
                send.send(Click::Panel(Panel::Skills));
            }
            return;
        }
    }
    for (i, key) in [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6]
        .iter()
        .enumerate()
    {
        if keys.just_pressed(*key) {
            send.send(Click::Play(Action::Use(i)));
            return;
        }
    }
    if front.panel.is_some() {
        return;
    }
    let shift = keys.any_pressed([ShiftLeft, ShiftRight]);
    let ctrl = keys.any_pressed([ControlLeft, ControlRight]);
    let dir = |p| play.motion.pos.towards(p).unwrap_or(play.motion.dir);
    let action = if keys.just_pressed(Tab) {
        Action::PickUp
    } else if keys.pressed(KeyH)
        || (keys.any_pressed([AltLeft, AltRight])
            && mouse.pressed(MouseButton::Left)
            && cursor.is_some())
    {
        Action::Harvest(cursor.map_or(play.motion.dir, dir))
    } else if keys.pressed(Space) {
        let selected = play
            .target
            .and_then(|id| play.nearby.get(&id))
            .map(|o| o.motion.pos);
        Action::Attack(selected.or(cursor).map_or(play.motion.dir, dir))
    } else if let Some(point) = cursor
        .filter(|_| mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Right))
    {
        if ctrl {
            Action::Turn(dir(point))
        } else if shift && mouse.just_pressed(MouseButton::Left) {
            Action::Attack(dir(point))
        } else if mouse.just_pressed(MouseButton::Left) {
            if let Some(id) = hit_test(play, point) {
                Action::Navigate(Target::Interact(id), false)
            } else if point == play.motion.pos {
                Action::PickUp
            } else {
                Action::Navigate(Target::Tile(point), false)
            }
        } else {
            Action::Navigate(Target::Tile(point), true)
        }
    } else {
        let dx = keys.any_pressed([KeyD, ArrowRight]) as i32
            - keys.any_pressed([KeyA, ArrowLeft]) as i32;
        let dy =
            keys.any_pressed([KeyS, ArrowDown]) as i32 - keys.any_pressed([KeyW, ArrowUp]) as i32;
        let Some(direction) = DIRECTIONS
            .iter()
            .position(|&d| d == (dx, dy))
            .map(|k| k as u8)
        else {
            return;
        };
        if ctrl {
            Action::Turn(direction)
        } else {
            let free = |p: Position| {
                map.is_walkable(p.x, p.y)
                    && !play
                        .nearby
                        .values()
                        .any(|o| o.blocking() && o.motion.pos == p)
            };
            let Some(first) = play.motion.pos.step(direction).filter(|&p| free(p)) else {
                return;
            };
            Action::Step(direction, shift && first.step(direction).is_some_and(free))
        }
    };
    send.send(Click::Play(action));
}

pub(crate) fn advance(mut link: ResMut<Link>, view: Res<terrain::View>) {
    if link.session.phase != Phase::Playing || link.session.pending.is_some() {
        return;
    }
    let Some(map) = view.terrain.as_ref() else {
        return;
    };
    let now = link.now;
    let r = link
        .session
        .play
        .advance(map, now)
        .and_then(|p| p.map_or(Ok(()), |p| link.send(p)));
    if let Err(e) = r {
        link.report(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_handles_scroll_and_cell_borders() {
        let p = Position { x: 320, y: 251 };
        assert_eq!(screen_tile(CENTER, cell(p)), p);
        assert_eq!(screen_tile(CENTER + Vec2::new(23., -15.), cell(p)), p);
        assert_eq!(
            screen_tile(CENTER + Vec2::new(25., -17.), cell(p)),
            Position { x: 321, y: 250 }
        );
        assert_eq!(
            screen_tile(CENTER - Vec2::new(40., 0.), cell(p) + Vec2::new(40., 0.)),
            p
        );
    }
}
