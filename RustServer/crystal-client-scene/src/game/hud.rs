use super::terrain::View;
use crate::{
    dialogs::Panel,
    front::{Click, Field, Front},
    layout::*,
    link::Link,
};
use bevy::prelude::*;
use crystal_client_asset::classic::{Library, Picture, PictureCache};
use crystal_client_net::play::Action;

#[derive(Component)]
pub(crate) enum HudImage {
    Belt(usize),
    Map,
    Marker,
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
    ui.z = 2;
    let point = ui.rect(0., 0., 5., 5., Color::srgb(1., 0.18, 0.08));
    ui.commands
        .entity(point)
        .insert((HudImage::Marker, Visibility::Hidden));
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
    ui.bound(12., 669., 180., 15., RED, Dynamic::Life);
    ui.bound(
        12.,
        691.,
        180.,
        15.,
        Color::srgb(0.51, 0.79, 1.),
        Dynamic::Mana,
    );
    ui.bound(12., 713., 180., 14., JADE, Dynamic::Exp);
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
) {
    let play = &link.session.play;
    let mini = front.show_map && play.map.mini_map != 0 && view.terrain.is_some();
    let mut can_show = false;
    let mut marker = None;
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
            HudImage::Marker => {
                marker = Some((vis, style));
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
    if let Some((mut vis, mut style)) = marker {
        let show = if can_show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != show {
            *vis = show;
        }
        if let Some(map) = view.terrain.as_ref().filter(|_| can_show) {
            let p = play.motion.pos;
            let x = Val::Px(853. + 159. * (p.x as f32 / map.width() as f32).clamp(0., 1.));
            let y = Val::Px(7. + 106. * (p.y as f32 / map.height() as f32).clamp(0., 1.));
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
