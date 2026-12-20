//! 地图仅保留视口及少量外沿。静态图块获得纹理后退出更新查询。
use super::{cell, position, CENTER, HEIGHT, WIDTH};
use crate::{link::Link, ClientOptions, SceneState};
use bevy::{
    prelude::*,
    sprite::Anchor,
    tasks::{block_on, IoTaskPool, Task},
};
use crystal_client_asset::classic::{Library, Picture, PictureCache};
use crystal_game_model::{
    terrain::{Terrain, Tile},
    Position,
};
use std::{collections::HashMap, fs, io};

type Map = Terrain<Vec<u8>>;
#[derive(Resource, Default)]
pub(crate) struct View {
    epoch: u64,
    pub terrain: Option<Map>,
    task: Option<Task<io::Result<Map>>>,
    center: Option<Position>,
    cells: HashMap<Position, Vec<Entity>>,
}

#[derive(Component)]
pub(crate) struct Painting {
    position: Position,
    layer: u8,
    tile: Tile,
    frames: u8,
    blend: bool,
    tick: u8,
}

impl Painting {
    fn frame(&self, now: u64) -> Picture {
        let step = if self.frames > 1 {
            (now / 100 / (u64::from(self.tick) + 1)) % u64::from(self.frames)
        } else {
            0
        };
        let lib = if self.blend {
            Library::GlowTile(self.tile.library)
        } else {
            Library::Tile(self.tile.library)
        };
        Picture(lib, self.tile.image as usize + step as usize)
    }

    fn translation(&self, size: Vec2, offset: Vec2) -> Vec3 {
        let flat = self.layer == 0
            || (self.frames <= 1
                && (size == Vec2::new(WIDTH, HEIGHT)
                    || size == Vec2::new(WIDTH * 2., HEIGHT * 2.)));
        let (y, z) = if flat {
            (0., -3. + self.layer as f32)
        } else {
            (
                size.y - HEIGHT,
                self.position.y as f32 * 0.01 + self.layer as f32 * 0.001,
            )
        };
        let mut at = cell(self.position) + Vec2::new(-WIDTH / 2., HEIGHT / 2. + y);
        if self.blend && matches!(self.tile.library, 14 | 27 | 100..=198) {
            at.y += 3. * HEIGHT - size.y;
            at += Vec2::new(offset.x, -offset.y);
        } else if self.blend && (2723..=2732).contains(&self.tile.image) {
            at += Vec2::new(offset.x, -offset.y);
        } else if self.tile.library == 28 && offset != Vec2::ZERO {
            at += Vec2::new(offset.x, -offset.y - y);
        }
        at.extend(z)
    }
}

pub(crate) fn reset(mut view: ResMut<View>, mut camera: Query<&mut Transform, With<Camera2d>>) {
    *view = View::default();
    if let Ok(mut transform) = camera.get_single_mut() {
        transform.translation.x = 0.;
        transform.translation.y = 0.;
    }
}

pub(crate) fn load(
    mut commands: Commands,
    mut view: ResMut<View>,
    mut link: ResMut<Link>,
    options: Res<ClientOptions>,
) {
    let play = &link.session.play;
    if play.map_epoch != view.epoch {
        for (_, group) in view.cells.drain() {
            for entity in group {
                commands.entity(entity).despawn();
            }
        }
        *view = View {
            epoch: play.map_epoch,
            ..default()
        };
        let Some(path) = options.map_path(play.map.index, &play.map.file) else {
            link.report("此地图未开放");
            return;
        };
        view.task = Some(IoTaskPool::get().spawn(async move {
            let bytes = fs::read(&path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}，{e}", path.display())))?;
            Terrain::parse(bytes)
        }));
    }
    if view.task.as_ref().is_some_and(Task::is_finished) {
        match block_on(view.task.take().unwrap()) {
            Ok(terrain) => view.terrain = Some(terrain),
            Err(e) => {
                warn!("地图读取失败，{e}");
                link.report("地图读取失败，请检查地图目录后重新进入游戏");
            }
        }
    }
}

/// 地面以偶数格为原点，建筑从脚下格底部向上延伸，额外读取南侧与西侧图块。
pub(crate) fn scroll(
    mut commands: Commands,
    mut view: ResMut<View>,
    link: Res<Link>,
    mut camera: Query<&mut Transform, With<Camera2d>>,
) {
    let play = &link.session.play;
    if play.user.is_none() {
        return;
    }
    let world = position(play.motion, link.now);
    if let Ok(mut c) = camera.get_single_mut() {
        let target = Vec3::new(
            world.x.round(),
            (world.y + CENTER.y - 384.).round(),
            c.translation.z,
        );
        if c.translation != target {
            c.translation = target;
        }
    }
    let View {
        terrain: Some(map),
        center,
        cells,
        ..
    } = &mut *view
    else {
        return;
    };
    let p = play.motion.pos;
    if *center == Some(p) {
        return;
    }
    *center = Some(p);
    let xs = p.x.saturating_sub(18).max(0)..=p.x.saturating_add(13).min(i32::from(map.width()) - 1);
    let ys =
        p.y.saturating_sub(13).max(0)..=p.y.saturating_add(22).min(i32::from(map.height()) - 1);
    cells.retain(|pos, group| {
        if xs.contains(&pos.x) && ys.contains(&pos.y) {
            true
        } else {
            for &e in group.iter() {
                commands.entity(e).despawn();
            }
            false
        }
    });
    for y in ys {
        for x in xs.clone() {
            let position = Position { x, y };
            if cells.contains_key(&position) {
                continue;
            }
            let Some(l) = map.layers(x as u16, y as u16) else {
                continue;
            };
            let mut group = Vec::new();
            for (layer, opt, frames, tick) in [
                (0, l.back, 0, 0),
                (1, l.middle, l.middle_frames, l.middle_tick),
                (2, l.front, l.front_frames, l.front_tick),
            ] {
                let Some(tile) = opt else { continue };
                if layer == 0 && (x % 2 != 0 || y % 2 != 0) {
                    continue;
                }
                let blend = frames != 255 && frames & 0x80 != 0;
                let frames = if frames == 255 { 0 } else { frames & 0x7f };
                let e = commands
                    .spawn((
                        SpriteBundle {
                            sprite: Sprite {
                                anchor: Anchor::TopLeft,
                                ..default()
                            },
                            visibility: Visibility::Hidden,
                            ..default()
                        },
                        Painting {
                            position,
                            layer,
                            tile,
                            frames,
                            tick,
                            blend,
                        },
                        StateScoped(SceneState::Game),
                    ))
                    .id();
                group.push(e);
            }
            cells.insert(position, group);
        }
    }
}

pub(crate) fn paint(
    mut commands: Commands,
    link: Res<Link>,
    mut cache: ResMut<PictureCache>,
    mut tiles: Query<(
        Entity,
        &Painting,
        &mut Handle<Image>,
        &mut Transform,
        &mut Visibility,
        &mut Sprite,
    )>,
) {
    for (entity, tile, mut texture, mut transform, mut visible, mut sprite) in &mut tiles {
        let key = tile.frame(link.now);
        if let Some(image) = cache.request(key) {
            if *texture != image.texture {
                *texture = image.texture.clone();
                // Bevy 0.14 只改变 Handle 不会重算 AABB。空白占位纹理的 1×1 包围盒会裁掉视口边缘。
                if sprite.custom_size != Some(image.size) {
                    sprite.custom_size = Some(image.size);
                }
                transform.translation = tile.translation(image.size, image.offset);
                *visible = Visibility::Inherited;
            }
        }
        if tile.frames <= 1 && cache.ready(key) {
            commands.entity(entity).remove::<Painting>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_tiles_and_buildings_share_the_bottom_edge_and_respect_animation_tick() {
        let mut tile = Painting {
            position: Position { x: 8, y: 9 },
            layer: 2,
            tile: Tile {
                library: 2,
                image: 9,
            },
            frames: 0,
            tick: 0,
            blend: false,
        };
        let ground = tile.translation(Vec2::new(48., 32.), Vec2::ZERO);
        let house = tile.translation(Vec2::new(128., 208.), Vec2::ZERO);
        assert_eq!(ground.y - 32., house.y - 208.);
        assert!(ground.z < house.z);
        tile.frames = 4;
        tile.tick = 2;
        assert_eq!(tile.frame(299).1, 9);
        assert_eq!(tile.frame(300).1, 10);
        assert_eq!(tile.frame(1200).1, 9);
    }
}
