//! 地图名字与伤害数字沿用 MirLabel 的四向黑色描边。
//! 在 Bevy 排版与可见性筛选之后复用字形图集，不增加主世界的文字实体。
use super::actors::{Damage, Nameplate};
use bevy::{
    color::LinearRgba,
    prelude::*,
    render::Extract,
    sprite::{ExtractedSprite, ExtractedSprites},
};
use crystal_client_asset::classic::Library;

fn outline(glyph: &ExtractedSprite) -> [ExtractedSprite; 4] {
    [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y].map(|offset| ExtractedSprite {
        transform: GlobalTransform::from_translation(offset.extend(-0.01)) * glyph.transform,
        color: LinearRgba::new(0., 0., 0., glyph.color.alpha),
        ..*glyph
    })
}

/// GameScene.DrawObjects 在建筑之后、法术与姓名之前以 0.4 不透明度补绘主角身体和头发。
/// 复用本帧可见精灵，不再生成第二组动画实体、图片或材质。
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeroLayer {
    Body,
    Hair,
}

impl HeroLayer {
    pub(crate) fn for_library(library: Library) -> Option<Self> {
        match library {
            Library::Armour(_) => Some(Self::Body),
            Library::Hair(_) => Some(Self::Hair),
            _ => None,
        }
    }

    fn overlay(self, entity: Entity, sprite: &ExtractedSprite) -> ExtractedSprite {
        let z = match self {
            Self::Body => 120.,
            Self::Hair => 121.,
        };
        let delta = z - sprite.transform.translation().z;
        let mut color = sprite.color;
        color.alpha *= 0.4;
        ExtractedSprite {
            transform: GlobalTransform::from_translation(Vec3::Z * delta) * sprite.transform,
            color,
            // Bevy 的队列用原实体判断可见性，层副本本身不在主世界。
            original_entity: Some(entity),
            ..*sprite
        }
    }
}

pub(crate) fn extract(
    mut commands: Commands,
    labels: Extract<Query<(), Or<(With<Nameplate>, With<Damage>)>>>,
    hero: Extract<Query<(Entity, &HeroLayer)>>,
    mut batch: ResMut<ExtractedSprites>,
    mut pending: Local<Vec<(Entity, ExtractedSprite)>>,
) {
    for (entity, layer) in &hero {
        if let Some(sprite) = batch.sprites.get(&entity) {
            pending.push((commands.spawn_empty().id(), layer.overlay(entity, sprite)));
        }
    }
    if !labels.is_empty() {
        for glyph in batch.sprites.values() {
            if glyph.original_entity.is_some_and(|id| labels.contains(id)) {
                pending.extend(outline(glyph).map(|sprite| (commands.spawn_empty().id(), sprite)));
            }
        }
    }
    batch.sprites.extend(pending.drain(..));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_body_and_hair_stay_visible_through_roofs_without_copying_weapon_or_glow() {
        assert_eq!(
            HeroLayer::for_library(Library::Armour(3)),
            Some(HeroLayer::Body)
        );
        assert_eq!(
            HeroLayer::for_library(Library::Hair(2)),
            Some(HeroLayer::Hair)
        );
        assert_eq!(HeroLayer::for_library(Library::Weapon(1)), None);
        assert_eq!(HeroLayer::for_library(Library::SpellGlow(1)), None);
        let entity = Entity::from_raw(33);
        let sprite = ExtractedSprite {
            transform: GlobalTransform::from_translation(Vec3::new(40., 80., 6.25))
                * GlobalTransform::from_scale(Vec3::splat(1.5)),
            color: LinearRgba::new(0.5, 1., 0.8, 0.5),
            rect: Some(Rect::new(5., 9., 51., 92.)),
            custom_size: Some(Vec2::new(46., 83.)),
            image_handle_id: default(),
            flip_x: true,
            flip_y: false,
            anchor: Vec2::new(-0.5, 0.5),
            original_entity: None,
        };
        let torso = HeroLayer::Body.overlay(entity, &sprite);
        let hair = HeroLayer::Hair.overlay(entity, &sprite);
        for layer in [&torso, &hair] {
            assert_eq!(layer.original_entity, Some(entity));
            assert_eq!(layer.image_handle_id, sprite.image_handle_id);
            assert_eq!(layer.rect, sprite.rect);
            assert_eq!(layer.custom_size, sprite.custom_size);
            assert_eq!(layer.anchor, sprite.anchor);
            assert!(layer.flip_x);
            assert_eq!(
                layer.transform.affine().matrix3,
                sprite.transform.affine().matrix3
            );
            assert_eq!(
                layer.transform.translation().truncate(),
                Vec2::new(40., 80.)
            );
            assert_eq!(layer.color, LinearRgba::new(0.5, 1., 0.8, 0.2));
        }
        assert!(torso.transform.translation().z > 100.);
        assert!(torso.transform.translation().z < hair.transform.translation().z);
        assert!(hair.transform.translation().z < 150.);
        assert_eq!(sprite.color.alpha, 0.5);
    }

    #[test]
    fn name_outline_reuses_the_atlas_and_offsets_in_map_space() {
        let at = Vec3::new(12., 35., 910.);
        let glyph = ExtractedSprite {
            transform: GlobalTransform::from_translation(at)
                * GlobalTransform::from_scale(Vec3::splat(0.5)),
            color: LinearRgba::new(1., 0., 0., 0.75),
            rect: Some(Rect::new(10., 4., 20., 15.)),
            custom_size: None,
            image_handle_id: default(),
            flip_x: false,
            flip_y: false,
            anchor: Vec2::ZERO,
            original_entity: Some(Entity::from_raw(21)),
        };
        let mut offsets = Vec::new();
        for edge in outline(&glyph) {
            assert_eq!(edge.original_entity, glyph.original_entity);
            assert_eq!(edge.image_handle_id, glyph.image_handle_id);
            assert_eq!(edge.rect, glyph.rect);
            assert_eq!(edge.color, LinearRgba::new(0., 0., 0., 0.75));
            let offset = edge.transform.translation() - at;
            assert!(offset.z < 0. && offset.z > -0.1);
            offsets.push(offset.truncate());
        }
        for direction in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
            assert!(offsets.contains(&direction));
        }
    }
}
