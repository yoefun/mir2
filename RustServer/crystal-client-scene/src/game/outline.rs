//! 地图名字与伤害数字沿用 MirLabel 的四向黑色描边。
//! 在 Bevy 排版与可见性筛选之后复用字形图集，不增加主世界的文字实体。
use super::actors::{Damage, Nameplate};
use bevy::{
    color::LinearRgba,
    prelude::*,
    render::Extract,
    sprite::{ExtractedSprite, ExtractedSprites},
};

fn outline(glyph: &ExtractedSprite) -> [ExtractedSprite; 4] {
    [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y].map(|offset| ExtractedSprite {
        transform: GlobalTransform::from_translation(offset.extend(-0.01)) * glyph.transform,
        color: LinearRgba::new(0., 0., 0., glyph.color.alpha),
        ..*glyph
    })
}

pub(crate) fn extract(
    mut commands: Commands,
    labels: Extract<Query<(), Or<(With<Nameplate>, With<Damage>)>>>,
    mut batch: ResMut<ExtractedSprites>,
    mut pending: Local<Vec<(Entity, ExtractedSprite)>>,
) {
    if labels.is_empty() {
        return;
    }
    for glyph in batch.sprites.values() {
        if glyph.original_entity.is_some_and(|id| labels.contains(id)) {
            pending.extend(outline(glyph).map(|sprite| (commands.spawn_empty().id(), sprite)));
        }
    }
    batch.sprites.extend(pending.drain(..));
}

#[cfg(test)]
mod tests {
    use super::*;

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
