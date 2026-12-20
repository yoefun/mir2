use super::terrain::View;
use crate::{
    dialogs::Panel,
    front::{Click, Field, Front},
    layout::*,
    link::Link,
};
use bevy::prelude::*;
use crystal_client_asset::classic::{Library, Picture, PictureCache};
use crystal_client_net::play::{Action, Play};
use crystal_game_model::{classic::MAX_GROUP_SIZE, stats::Stat, Position};

#[derive(Component)]
pub(crate) enum HudImage {
    Belt(usize),
    Map,
    Meter(Dynamic),
}

/// 红点为自己，绿色标记按队伍顺序复用，切换场景时随 HUD 一并销毁。
#[derive(Component)]
pub(crate) struct MapMarker(Option<usize>);

impl MapMarker {
    pub(crate) fn position(&self, play: &Play) -> Option<Position> {
        let Some(i) = self.0 else {
            return Some(play.motion.pos);
        };
        let name = play.social.group.get(i)?;
        if play.user.as_ref()?.name == *name {
            return None;
        }
        let data = play.social.locations.get(name)?;
        if data.map.is_empty() || data.map != play.map.display_name() {
            return None;
        }
        data.position
    }
}

const BAR_WIDTH: f32 = 178.;

fn meter_width(current: i64, limit: i64) -> f32 {
    if limit <= 0 || current <= 0 {
        return 0.;
    }
    (BAR_WIDTH * (current as f32 / limit as f32).min(1.))
        .round()
        .max(1.)
}

pub(crate) fn draw(ui: &mut Ui) {
    ui.rect(0., 0., 228., 67., Color::srgba(0.028, 0.021, 0.015, 0.78));
    ui.bound(13., 9., 213., 17., GOLD, Dynamic::Map);
    ui.bound(14., 36., 212., 14., PAPER, Dynamic::Location);
    ui.bound(412., 18., 280., 17., GOLD, Dynamic::Target);
    ui.bound(410., 409., 245., 22., RED, Dynamic::Tip);
    ui.bound(13., 74., 365., 15., JADE, Dynamic::Buffs);
    ui.bound(13., 117., 290., 15., RED, Dynamic::Ailments);

    let map = ui.icon(Picture(Library::MiniMap, 0), 855., 9., 159., 106.);
    ui.commands
        .entity(map)
        .remove::<Artwork>()
        .insert(HudImage::Map);
    ui.z = 1;
    for i in 0..MAX_GROUP_SIZE {
        let dot = ui.rect(0., 0., 5., 5., Color::srgb(0.1, 1., 0.57));
        ui.commands
            .entity(dot)
            .insert((MapMarker(Some(i)), Visibility::Hidden));
    }
    ui.z = 2;
    let point = ui.rect(0., 0., 5., 5., Color::srgb(1., 0.18, 0.08));
    ui.commands
        .entity(point)
        .insert((MapMarker(None), Visibility::Hidden));
    for (i, (title, panel)) in [
        ("背包 B", Panel::Inventory),
        ("人物 C", Panel::Character),
        ("技能 V", Panel::Skills),
        ("任务 Q", Panel::Quests),
        ("队伍 T", Panel::Social),
        ("行会 G", Panel::Guild),
        ("设置 O", Panel::Settings),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            498. + 75. * i as f32,
            602.,
            73.,
            29.,
            title,
            Click::Panel(panel),
        );
    }
    ui.panel(0., 636., 1024., 132.);
    ui.bound(12., 646., 185., 15., GOLD, Dynamic::Info);
    for (kind, y, color) in [
        (Dynamic::Life, 669., Color::srgb(0.44, 0.088, 0.065)),
        (Dynamic::Mana, 691., Color::srgb(0.07, 0.20, 0.39)),
        (Dynamic::Exp, 713., Color::srgb(0.10, 0.29, 0.18)),
    ] {
        ui.rect(12., y, BAR_WIDTH, 20., INK);
        let e = ui.rect(12., y, 0., 20., color);
        ui.commands.entity(e).insert(HudImage::Meter(kind));
        ui.bound(18., y, 170., 14., PAPER, kind);
    }
    ui.bound(12., 735., 180., 14., GOLD, Dynamic::Gold);
    ui.rect(198., 646., 1., 112., BRONZE);
    ui.input(209., 726., 347., Field::Chat);
    ui.button(560., 726., 58., 30., "记录", Click::History);
    ui.rect(626., 645., 1., 112., BRONZE);
    for i in 0..8 {
        let (x, y) = (636. + 95. * (i % 4) as f32, 645. + 28. * (i / 4) as f32);
        ui.button(x, y, 93., 26., "", Click::Cast(i + 1));
        ui.bound(x + 6., y + 5., 87., 13., GOLD, Dynamic::Skill(i + 1));
    }
    for i in 0..6 {
        let x = 636. + 48. * i as f32;
        ui.button(x, 704., 46., 53., "", Click::Play(Action::Use(i)));
        let icon = ui.icon(Picture(Library::Item, 0), x + 8., 707., 30., 30.);
        ui.commands
            .entity(icon)
            .remove::<Artwork>()
            .insert(HudImage::Belt(i));
        ui.bound(x + 5., 737., 41., 12., PAPER, Dynamic::Key(i));
    }
    ui.button(
        928.,
        704.,
        86.,
        25.,
        "拾取 Tab",
        Click::Play(Action::PickUp),
    );
    ui.button(928., 732., 86., 25., "采集 H", Click::Harvest);
    ui.z += 3;
    ui.bound(211., 645., 406., 14., PAPER, Dynamic::Chat);
}

pub(crate) fn update(
    link: Res<Link>,
    front: Res<Front>,
    view: Res<View>,
    mut cache: ResMut<PictureCache>,
    mut icons: Query<
        (&HudImage, &mut Visibility, Option<&mut UiImage>, &mut Style),
        Without<Dynamic>,
    >,
    mut labels: Query<(&Dynamic, &mut Style)>,
    mut markers: Query<
        (&MapMarker, &mut Visibility, &mut Style),
        (Without<HudImage>, Without<Dynamic>),
    >,
) {
    let play = &link.session.play;
    let mini = front.show_map && play.map.mini_map != 0 && view.terrain.is_some();
    let mut can_show = false;
    for (component, mut vis, image, style) in &mut icons {
        let request = match *component {
            HudImage::Belt(n) => play
                .bag
                .inventory
                .get(n)
                .and_then(Option::as_ref)
                .and_then(|data| play.bag.info.get(&data.item_index))
                .map(|info| Picture(Library::Item, info.image as usize)),
            HudImage::Map => mini.then_some(Picture(Library::MiniMap, play.map.mini_map as usize)),
            HudImage::Meter(kind) => {
                let Some(user) = &play.user else { continue };
                let stats = &play.attributes.total;
                let (current, limit) = match kind {
                    Dynamic::Life => (i64::from(user.hp), i64::from(stats.get(Stat::HP))),
                    Dynamic::Mana => (i64::from(user.mp), i64::from(stats.get(Stat::MP))),
                    Dynamic::Exp => (user.experience, user.max_experience),
                    _ => continue,
                };
                let width = Val::Px(meter_width(current, limit));
                if style.width != width {
                    let mut style = style;
                    style.width = width;
                }
                continue;
            }
        };
        let ready = if let (Some(key), Some(mut image)) = (request, image) {
            if let Some(sprite) = cache.request(key) {
                if image.texture != sprite.texture {
                    image.texture = sprite.texture.clone();
                }
                if matches!(component, HudImage::Map) {
                    can_show = true;
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        let show = if ready {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != show {
            *vis = show;
        }
    }
    let terrain = view.terrain.as_ref().filter(|_| can_show);
    for (marker, mut vis, mut style) in &mut markers {
        let shown = terrain.and_then(|map| {
            let p = marker.position(play)?;
            (p.x >= 0
                && p.y >= 0
                && (p.x as usize) < map.width() as usize
                && (p.y as usize) < map.height() as usize)
                .then_some((map, p))
        });
        let show = if shown.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != show {
            *vis = show;
        }
        if let Some((map, p)) = shown {
            let x = Val::Px(853. + 159. * p.x as f32 / map.width() as f32);
            let y = Val::Px(7. + 106. * p.y as f32 / map.height() as f32);
            if style.left != x || style.top != y {
                style.left = x;
                style.top = y;
            }
        }
    }
    for (kind, mut style) in &mut labels {
        if matches!(kind, Dynamic::Chat) {
            let top = if front.chat_history {
                Val::Px(490.)
            } else {
                Val::Px(645.)
            };
            if style.top != top {
                style.top = top;
            }
        }
    }
}

#[test]
fn life_mana_and_experience_bars_are_bounded_and_leave_one_visible_pixel() {
    assert_eq!(meter_width(0, 1), 0.);
    assert_eq!(meter_width(-1, 100), 0.);
    assert_eq!(meter_width(10, 0), 0.);
    assert_eq!(meter_width(i64::MAX, 1), BAR_WIDTH);
    assert_eq!(meter_width(1, i64::MAX), 1.);
    assert_eq!(meter_width(50, 100), BAR_WIDTH / 2.);
}
