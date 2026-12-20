//! 网络对象与 Bevy 实体之间的投影。角色换装时重建分层，移动时只更新父节点。
use super::{cell, position, HEIGHT, WIDTH};
use crate::{
    front::Front,
    layout::{Fonts, GOLD, JADE, PAPER, RED},
    link::Link,
    SceneState,
};
use bevy::{prelude::*, sprite::Anchor};
use crystal_client_asset::classic::{Frame, Library, Picture, PictureCache};
use crystal_client_net::play::{Effect, Motion, ObjectKind, Play, Pose};
use std::collections::HashMap;

#[derive(Component, Clone, Copy)]
pub(crate) struct Body(u32);

/// 仅主体贴图可以让整组部件可见。头发、武器和光效可能先于主体完成异步加载。
#[derive(Component)]
pub(crate) struct MainLayer;

pub(crate) fn reveal(
    ready: Query<(&Parent, &Visibility), (With<MainLayer>, Changed<Visibility>)>,
    mut bodies: Query<&mut Visibility, (With<Body>, Without<MainLayer>)>,
) {
    for (parent, visibility) in &ready {
        if *visibility != Visibility::Hidden {
            if let Ok(mut body) = bodies.get_mut(parent.get()) {
                body.set_if_neq(Visibility::Inherited);
            }
        }
    }
}

#[derive(Component)]
pub(crate) struct Part {
    id: u32,
    kind: ObjectKind,
    library: Library,
    base: usize,
}

#[derive(Component)]
pub(crate) struct Nameplate(u32);

#[derive(Component)]
pub(crate) struct Gauge(u32);

#[derive(Resource, Default)]
pub(crate) struct Roster {
    entities: HashMap<u32, (ObjectKind, bool, Entity)>,
    epoch: u64,
}

#[derive(Component)]
pub(crate) struct Damage {
    at: u64,
    base_y: f32,
}

fn owner(play: &Play, id: u32, now: u64) -> Option<(ObjectKind, Motion, &str, Option<u8>)> {
    if let Some(u) = play.user.as_ref().filter(|u| u.object_id == id) {
        let kind = ObjectKind::Player {
            class: u.class,
            gender: u.gender,
            hair: u.hair,
            armour: play.bag.shape(1),
            weapon: play.bag.shape(0),
        };
        Some((kind, play.motion, &u.name, None))
    } else {
        let obj = play.nearby.get(&id)?;
        if obj.hidden || obj.motion.pos.distance(play.motion.pos) > 22 {
            return None;
        }
        Some((obj.kind, obj.display_motion(now), &obj.name, obj.health))
    }
}

pub(crate) fn reset(mut roster: ResMut<Roster>) {
    *roster = Roster::default();
}

fn gold(amount: u32) -> usize {
    match amount {
        0..100 => 112,
        100..200 => 113,
        200..500 => 114,
        500..1000 => 115,
        _ => 116,
    }
}

fn layers(kind: ObjectKind) -> [Option<(Library, usize)>; 3] {
    use ObjectKind::*;
    let mut result = [None; 3];
    result[0] = Some(match kind {
        Player {
            gender,
            hair,
            armour,
            weapon,
            ..
        } => {
            result[1] = Some((Library::Hair(u16::from(hair)), 808 * gender as usize));
            // 空手也保留一个隐藏的手持层，采集时临时用 01 号小刀，结束后无需重建角色。
            let held = u16::try_from(weapon).unwrap_or(1);
            result[2] = Some((Library::Weapon(held), 416 * gender as usize));
            (Library::Armour(armour.max(0) as u16), 808 * gender as usize)
        }
        Npc(i) => (Library::Npc(i), 0),
        Monster(i) => (Library::Monster(i), 0),
        Item(i) => (Library::Ground, i as usize),
        Gold(amount) => (Library::Ground, gold(amount)),
        // SpellObject 和技能栏图标使用不同的库与帧表。
        Spell(39) => (Library::SpellGlow(1), 1630),
        Spell(73) => (Library::SpellGlow(1), 1390),
        Spell(200) => (Library::Monster(69), 304),
        Spell(201) => (Library::Effect, 64),
        Spell(_) => return result,
    });
    result
}

pub(crate) fn sync(
    mut commands: Commands,
    mut roster: ResMut<Roster>,
    link: Res<Link>,
    fonts: Res<Fonts>,
) {
    let play = &link.session.play;
    let changed = play.map_epoch != roster.epoch;
    roster.epoch = play.map_epoch;
    roster.entities.retain(|&id, (kind, shield, e)| {
        if !changed
            && owner(play, id, link.now).is_some_and(|v| v.0 == *kind)
            && play.condition_of(id).shield == *shield
        {
            return true;
        }
        commands.entity(*e).despawn_recursive();
        false
    });
    let Some(user) = &play.user else { return };
    for id in std::iter::once(user.object_id).chain(play.nearby.keys().copied()) {
        if roster.entities.contains_key(&id) {
            continue;
        }
        let Some((kind, _, name, _)) = owner(play, id, link.now) else {
            continue;
        };
        let shield = play.condition_of(id).shield;
        let entity = commands
            .spawn((
                SpatialBundle {
                    visibility: Visibility::Hidden,
                    ..default()
                },
                Body(id),
                StateScoped(SceneState::Game),
            ))
            .with_children(|parts| {
                let shield_layer = shield.then_some((Library::SpellGlow(1), 3890));
                for (layer, (library, base)) in layers(kind)
                    .into_iter()
                    .flatten()
                    .chain(shield_layer)
                    .enumerate()
                {
                    let mut sprite = parts.spawn((
                        SpriteBundle {
                            sprite: Sprite {
                                anchor: Anchor::TopLeft,
                                ..default()
                            },
                            visibility: Visibility::Hidden,
                            ..default()
                        },
                        Part {
                            id,
                            kind,
                            library,
                            base,
                        },
                    ));
                    if layer == 0 {
                        sprite.insert(MainLayer);
                    }
                    if play.is_me(id) {
                        if let Some(overlay) = super::outline::HeroLayer::for_library(library) {
                            sprite.insert(overlay);
                        }
                    }
                }
                if !name.is_empty() {
                    let (color, y) = match kind {
                        ObjectKind::Npc(_) => (JADE, 73.),
                        ObjectKind::Item(_) | ObjectKind::Gold(_) => (GOLD, 17.),
                        ObjectKind::Monster(0 | 1) => (Color::srgb_u8(135, 206, 235), 66.),
                        ObjectKind::Monster(_) => (RED, 66.),
                        _ if play.is_me(id) => (Color::WHITE, 67.),
                        _ => (PAPER, 67.),
                    };
                    parts.spawn((
                        Text2dBundle {
                            text: Text::from_section(
                                name,
                                TextStyle {
                                    font: fonts.body.clone(),
                                    font_size: 17.,
                                    color,
                                },
                            ),
                            transform: Transform::from_xyz(0., y, 230.),
                            ..default()
                        },
                        Nameplate(id),
                    ));
                }
                if matches!(kind, ObjectKind::Monster(_) | ObjectKind::Player { .. }) {
                    parts.spawn((
                        SpriteBundle {
                            sprite: Sprite {
                                color: Color::srgb(0.85, 0.13, 0.08),
                                anchor: Anchor::CenterLeft,
                                custom_size: Some(Vec2::new(48., 3.)),
                                ..default()
                            },
                            transform: Transform::from_xyz(-24., 53., 220.),
                            visibility: Visibility::Hidden,
                            ..default()
                        },
                        Gauge(id),
                    ));
                }
            })
            .id();
        roster.entities.insert(id, (kind, shield, entity));
    }
}

/// v3 图库提供逐动作帧表，基础三职业 v2 沿用 C# Common 帧段与性别偏移。
fn fallback(kind: ObjectKind, pose: Pose) -> Frame {
    use Pose::*;
    let (start, count, interval) = match kind {
        ObjectKind::Player { .. } => match pose {
            Idle => (0, 4, 500),
            Walk => (32, 6, 100),
            Run => (80, 6, 100),
            Swing | Swing2 | Shoot | Rise => (136, 6, 100),
            Cast => (296, 6, 100),
            Hit => (360, 3, 100),
            Harvest => (344, 2, 175),
            Dead | Skeleton => (384, 4, 100),
        },
        ObjectKind::Npc(_) => (0, 4, 450),
        _ => match pose {
            Idle => (0, 4, 500),
            Walk | Run => (32, 6, 100),
            Swing | Swing2 | Shoot | Rise | Cast => (80, 6, 100),
            Hit => (128, 2, 100),
            Harvest => (0, 4, 500),
            Dead | Skeleton => (144, 10, 100),
        },
    };
    Frame {
        start,
        count,
        skip: 0,
        interval,
        reverse: false,
        blend: false,
    }
}

fn ground_step(id: u8, dir: u8, now: u64) -> usize {
    match id {
        39 => ((now / 120) % 6) as usize,
        73 => ((now / 100) % 10) as usize,
        200 => usize::from(dir & 7),
        201 => usize::from(dir.saturating_sub(1).min(4)),
        _ => 0,
    }
}

fn displayed(part: &Part, motion: Motion, now: u64) -> Option<Library> {
    if let (Library::Weapon(_), ObjectKind::Player { weapon, .. }) = (part.library, part.kind) {
        if motion.pose == Pose::Harvest && motion.progress(now) < 1. {
            return Some(Library::Weapon(1));
        }
        if weapon < 0 {
            return None;
        }
    }
    Some(part.library)
}

fn layer_depth(library: Library, dir: u8) -> f32 {
    match library {
        Library::SpellGlow(1) => 0.002,
        Library::Hair(_) => 0.0005,
        // PlayerObject.Draw 在上、左下、左、左上四个方向先画普通武器。
        Library::Weapon(_) if matches!(dir, 0 | 5..=7) => -0.0008,
        Library::Weapon(_) => 0.001,
        _ => 0.,
    }
}

fn picture(part: &Part, lib: Library, motion: Motion, now: u64, cache: &PictureCache) -> Picture {
    use Pose::*;
    if let ObjectKind::Spell(id) = part.kind {
        return Picture(lib, part.base + ground_step(id, motion.dir, now));
    }
    if lib == Library::Ground {
        return Picture(lib, part.base);
    }
    if lib == Library::SpellGlow(1) {
        // PlayerObject.MagicShield，受击时替换为破纹动画，随后回到三帧常驻光效。
        let elapsed = now.saturating_sub(motion.since);
        let index = if motion.pose == Pose::Hit && elapsed < 600 {
            3900 + (elapsed / 200) as usize
        } else {
            3890 + ((now / 200) % 3) as usize
        };
        return Picture(lib, index);
    }
    let progress = motion.progress(now);
    let pose = if progress < 1. || motion.pose.is_corpse() {
        motion.pose
    } else {
        Idle
    };
    let action = match pose {
        Idle => 0,
        Walk => 1,
        Run => 2,
        Swing => 9,
        Swing2 => 10,
        Shoot => 14,
        Rise => 24,
        Hit => 18,
        Cast => 20,
        Harvest => 19,
        Dead => 21,
        Skeleton => 23,
    };
    let frame = cache
        .frame(lib, action)
        .filter(|f| f.count > 0)
        .or_else(|| {
            match pose {
                Skeleton => Some(21),
                Swing2 | Shoot => Some(9),
                Rise => Some(0),
                _ => None,
            }
            .map(|fallback| cache.frame(lib, fallback))
            .flatten()
            .filter(|f| f.count > 0)
        })
        .unwrap_or_else(|| fallback(part.kind, pose));
    let count = frame.count.max(1) as usize;
    let step = if pose == Idle {
        (now / frame.interval.max(50) as u64) as usize % count
    } else {
        ((progress * count as f32) as usize).min(count - 1)
    };
    Picture(lib, part.base + frame.index(motion.dir, step).unwrap_or(0))
}

pub(crate) fn animate(
    link: Res<Link>,
    mut cache: ResMut<PictureCache>,
    front: Res<Front>,
    mut bodies: Query<(&Body, &mut Transform), Without<Part>>,
    mut sprites: Query<
        (
            &Part,
            &mut Transform,
            &mut Handle<Image>,
            &mut Visibility,
            &mut Sprite,
        ),
        (Without<Gauge>, Without<Nameplate>),
    >,
    mut labels: Query<(&Nameplate, &mut Text, &mut Visibility), Without<Gauge>>,
    mut gauges: Query<(&Gauge, &mut Visibility, &mut Sprite)>,
) {
    let play = &link.session.play;
    for (body, mut transform) in &mut bodies {
        if let Some((kind, motion, _, _)) = owner(play, body.0, link.now) {
            let z = if matches!(
                kind,
                ObjectKind::Item(_) | ObjectKind::Gold(_) | ObjectKind::Spell(200 | 201)
            ) || motion.pose.is_corpse()
            {
                -0.5
            } else {
                motion.pos.y as f32 * 0.01 + 0.005
            };
            let target = position(motion, link.now).round().extend(z);
            if transform.translation != target {
                transform.translation = target;
            }
        }
    }
    for (part, mut transform, mut texture, mut vis, mut drawn) in &mut sprites {
        let Some((_, motion, _, _)) = owner(play, part.id, link.now) else {
            continue;
        };
        let Some(library) = displayed(part, motion, link.now) else {
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
                *texture = Handle::default();
            }
            continue;
        };
        let selected = play.target == Some(part.id);
        let condition = play.condition_of(part.id);
        let tint = match condition.poison & 3 {
            _ if part.library == Library::SpellGlow(1) => Color::WHITE,
            1 => Color::srgb(0.50, 1., 0.52),
            2 => Color::srgb(1., 0.48, 0.43),
            3 => Color::srgb(0.92, 0.56, 1.),
            _ if selected => Color::linear_rgb(1.36, 1.20, 0.89),
            _ if play.is_me(part.id) && play.buffs.contains_key(&2) => {
                Color::srgba(1., 1., 1., 0.48)
            }
            _ => Color::WHITE,
        };
        if drawn.color != tint {
            drawn.color = tint;
        }
        let key = picture(part, library, motion, link.now, &cache);
        let sprite = if let Some(hit) = cache.request(key) {
            hit
        } else if cache.ready(key) && key.1 != part.base {
            let Some(stand) = cache.request(Picture(key.0, part.base)) else {
                continue;
            };
            stand
        } else {
            continue;
        };
        let z = layer_depth(library, motion.dir);
        if *texture != sprite.texture || transform.translation.z != z {
            *texture = sprite.texture.clone();
            if drawn.custom_size != Some(sprite.size) {
                drawn.custom_size = Some(sprite.size);
            }
            transform.translation = if part.library == Library::Ground {
                Vec3::new(-sprite.size.x / 2., sprite.size.y / 2., z)
            } else {
                Vec3::new(
                    sprite.offset.x - WIDTH / 2.,
                    HEIGHT / 2. - sprite.offset.y,
                    z,
                )
            };
            vis.set_if_neq(Visibility::Inherited);
        }
    }
    for (plate, mut label, mut vis) in &mut labels {
        let Some((kind, motion, name, _)) = owner(play, plate.0, link.now) else {
            continue;
        };
        if matches!(kind, ObjectKind::Player { .. }) {
            let argb = if play.is_me(plate.0) {
                play.user.as_ref().unwrap().name_colour_argb
            } else {
                play.nearby[&plate.0].name_colour_argb
            };
            let [_, r, g, b] = argb.to_be_bytes();
            let color = Color::srgb_u8(r, g, b);
            if label.sections[0].style.color != color {
                label.sections[0].style.color = color;
            }
        }
        // GameScene.DrawObjects 的常驻名称只覆盖存活对象。
        let shown = if !motion.pose.is_corpse() && (front.names || play.target == Some(plate.0)) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != shown {
            *vis = shown;
        }
        if label.sections[0].value != name {
            label.sections[0].value = name.to_owned();
        }
    }
    for (gauge, mut vis, mut sprite) in &mut gauges {
        let health = owner(play, gauge.0, link.now)
            .and_then(|entry| entry.3)
            .unwrap_or_default();
        let visible = play
            .nearby
            .get(&gauge.0)
            .is_some_and(|actor| actor.health_until > link.now);
        let shown = if health > 0 && visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != shown {
            *vis = shown;
        }
        let size = Some(Vec2::new(0.48 * health as f32, 3.));
        if sprite.custom_size != size {
            sprite.custom_size = size;
        }
    }
}

fn damage_label(effect: &Effect) -> (String, Color) {
    let color = if effect.amount < 0 {
        JADE
    } else if effect.on_self {
        RED
    } else {
        GOLD
    };
    let text = if effect.missed {
        "闪避".to_string()
    } else if effect.amount == 0 {
        "未破防".to_string()
    } else {
        format!("{:+}", -i64::from(effect.amount))
    };
    (text, color)
}

pub(crate) fn damage(
    mut commands: Commands,
    mut link: ResMut<Link>,
    front: Res<Front>,
    fonts: Res<Fonts>,
    mut shown: Query<(Entity, &Damage, &mut Transform)>,
) {
    let now = link.now;
    for (e, damage, mut transform) in &mut shown {
        let elapsed = now.saturating_sub(damage.at);
        if elapsed >= 850 || !front.volumes {
            commands.entity(e).despawn();
            continue;
        }
        transform.translation.y = damage.base_y + 0.06 * elapsed as f32;
    }
    for effect in link.session.play.effects.drain(..) {
        if !front.volumes {
            continue;
        }
        let (text, color) = damage_label(&effect);
        let at = cell(effect.pos) + Vec2::new(8., 45.);
        commands.spawn((
            Text2dBundle {
                text: Text::from_section(
                    text,
                    TextStyle {
                        font: fonts.body.clone(),
                        font_size: 21.,
                        color,
                    },
                ),
                transform: Transform::from_translation(at.extend(910.)),
                ..default()
            },
            Damage {
                at: effect.at,
                base_y: at.y,
            },
            StateScoped(SceneState::Game),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damage_text_distinguishes_dodge_absorption_and_player_hp_loss() {
        let mut effect = Effect {
            pos: crystal_game_model::Position { x: 0, y: 0 },
            on_self: true,
            missed: true,
            amount: 0,
            at: 0,
        };
        assert_eq!(damage_label(&effect), ("闪避".into(), RED));
        effect.missed = false;
        assert_eq!(damage_label(&effect), ("未破防".into(), RED));
        effect.amount = 2;
        assert_eq!(damage_label(&effect), ("-2".into(), RED));
        effect.on_self = false;
        assert_eq!(damage_label(&effect), ("-2".into(), GOLD));
        effect.amount = -1;
        assert_eq!(damage_label(&effect), ("+1".into(), JADE));
    }

    #[test]
    fn ground_effects_use_the_map_libraries_and_original_loop_lengths() {
        assert_eq!(
            layers(ObjectKind::Spell(39))[0],
            Some((Library::SpellGlow(1), 1630))
        );
        assert_eq!(
            layers(ObjectKind::Spell(73))[0],
            Some((Library::SpellGlow(1), 1390))
        );
        assert_eq!(
            layers(ObjectKind::Spell(200))[0],
            Some((Library::Monster(69), 304))
        );
        assert_eq!(ground_step(200, 7, 999), 7);
        assert_eq!(
            [119, 120, 719, 720].map(|t| ground_step(39, 0, t)),
            [0, 1, 5, 0]
        );
        assert_eq!(
            [99, 100, 999, 1000].map(|t| ground_step(73, 0, t)),
            [0, 1, 9, 0]
        );
    }
    #[test]
    fn eight_weapon_directions_and_temporary_harvest_knife_keep_gender_and_equipment() {
        for dir in 0..8 {
            let z = layer_depth(Library::Weapon(7), dir);
            if [0, 5, 6, 7].contains(&dir) {
                assert!(z < layer_depth(Library::Armour(0), dir));
            } else {
                assert!(z > layer_depth(Library::Hair(1), dir));
            }
        }
        let cache = PictureCache::new(Default::default());
        for gender in [0, 1] {
            for weapon in [-1, 7] {
                let kind = ObjectKind::Player {
                    class: 1,
                    gender,
                    hair: 2,
                    armour: 0,
                    weapon,
                };
                let (library, base) = layers(kind)[2].unwrap();
                let part = Part {
                    id: 5,
                    kind,
                    library,
                    base,
                };
                let held = u16::try_from(weapon).ok().map(Library::Weapon);
                assert_eq!(displayed(&part, Motion::default(), 0), held);
                for dir in 0..8 {
                    let motion = Motion {
                        dir,
                        pose: Pose::Harvest,
                        since: 1000,
                        duration: crystal_game_model::classic::HARVEST_DELAY_MS,
                        ..default()
                    };
                    for (time, step) in [(1000, 0), (1174, 0), (1175, 1), (1349, 1)] {
                        let draw = displayed(&part, motion, time).unwrap();
                        let expected = 416 * gender as usize + 344 + 2 * dir as usize + step;
                        assert_eq!(
                            picture(&part, draw, motion, time, &cache),
                            Picture(Library::Weapon(1), expected)
                        );
                    }
                    assert_eq!(displayed(&part, motion, 1350), held);
                }
                assert_eq!(part.kind, kind);
            }
        }
    }
    #[test]
    fn original_gender_offsets_and_gold_thresholds() {
        let hero = ObjectKind::Player {
            class: 1,
            gender: 1,
            hair: 4,
            armour: -1,
            weapon: 6,
        };
        assert_eq!(
            layers(hero),
            [
                Some((Library::Armour(0), 808)),
                Some((Library::Hair(4), 808)),
                Some((Library::Weapon(6), 416))
            ]
        );
        assert_eq!(
            [1, 99, 100, 199, 200, 499, 500, 999, 1000].map(gold),
            [112, 112, 113, 113, 114, 114, 115, 115, 116]
        );
        assert_eq!(fallback(hero, Pose::Dead).index(7, 3), Some(415));
    }
}
