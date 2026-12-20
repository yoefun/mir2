//! 施法起手、飞行和命中帧。效果独立于战斗判定，在切换地图时统一释放。
use super::{cell, position, HEIGHT, WIDTH};
use crate::{link::Link, SceneState};
use bevy::{prelude::*, sprite::Anchor};
use crystal_client_asset::{
    classic::{Picture, PictureCache},
    effects::{plan, plan_monster, Animation, Location},
};
use crystal_client_net::play::Play;
use crystal_game_model::Position;

pub(crate) fn emit(
    mut commands: Commands,
    mut link: ResMut<Link>,
    view: Res<super::terrain::View>,
) {
    if link.session.play.casts.is_empty() && link.session.play.monster_effects.is_empty() {
        return;
    }
    let play = &mut link.session.play;
    let epoch = play.map_epoch;
    let mut spawn = |clip: Animation| {
        commands.spawn((
            SpriteBundle {
                sprite: Sprite {
                    anchor: Anchor::TopLeft,
                    ..default()
                },
                visibility: Visibility::Hidden,
                ..default()
            },
            clip,
            StateScoped(SceneState::Game),
        ));
    };
    for cast in play.casts.drain(..) {
        plan(
            cast,
            epoch,
            |p| {
                view.terrain
                    .as_ref()
                    .is_some_and(|map| map.is_walkable(p.x, p.y))
            },
            &mut spawn,
        );
    }
    for (kind, cast) in play.monster_effects.drain(..) {
        plan_monster(kind, cast, epoch, &mut spawn);
    }
}

fn follow(play: &Play, id: u32, fallback: Position, now: u64) -> Vec2 {
    if play.is_me(id) {
        return position(play.motion, now);
    }
    play.nearby
        .get(&id)
        .filter(|v| !v.hidden)
        .map_or_else(|| cell(fallback), |v| position(v.motion, now))
}

pub(crate) fn animate(
    mut commands: Commands,
    link: Res<Link>,
    mut cache: ResMut<PictureCache>,
    mut clips: Query<(
        Entity,
        &Animation,
        &mut Transform,
        &mut Visibility,
        &mut Handle<Image>,
    )>,
) {
    let now = link.now;
    let play = &link.session.play;
    for (e, a, mut transform, mut vis, mut image) in &mut clips {
        let elapsed = now.saturating_sub(a.at);
        if play.map_epoch != a.epoch || elapsed >= a.duration {
            commands.entity(e).despawn();
            continue;
        }
        let i = a.step(elapsed);
        if a.at <= now + 150 {
            let offset = if matches!(a.location, Location::Missile) {
                30
            } else {
                (a.duration / a.count as u64).max(1)
            };
            let next = a.step(elapsed.saturating_add(offset));
            if next != i {
                cache.request(Picture(a.library, a.start + next));
            }
        }
        let Some(sprite) = cache.request(Picture(a.library, a.start + i)) else {
            continue;
        };
        if now < a.at {
            continue;
        }
        let c = a.cast;
        let target = || follow(play, c.target_id, c.to, now);
        let at = match a.location {
            Location::Owner => follow(play, c.owner, c.from, now),
            Location::Target => target(),
            Location::Tile(pos) => cell(pos),
            Location::Retract => cell(c.from),
            Location::Missile => cell(c.from).lerp(target(), elapsed as f32 / a.duration as f32),
        };
        let p = at + Vec2::new(sprite.offset.x - WIDTH / 2., HEIGHT / 2. - sprite.offset.y);
        let translation = p.round().extend(150.);
        if transform.translation != translation {
            transform.translation = translation;
        }
        if *image != sprite.texture {
            *image = sprite.texture.clone();
        }
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
    }
}
