use super::{
    front::{Click, Field, Front, Mode},
    layout::*,
    link::Link,
};
use bevy::prelude::*;
use crystal_client_asset::classic::{Library, Picture};
use crystal_game_model::classic::{CLASS_NAMES, MAX_CHARACTERS};

pub(crate) fn draw(ui: &mut Ui, front: &Front, link: &Link) {
    let session = &link.session;
    let creating = front.mode == Mode::Create;
    let deleting = front.mode == Mode::Delete;
    ui.icon(Picture(Library::Interface, 65), 0., 0., 1024., 768.);
    ui.z = 3;
    ui.center(0., 11., 1024., 28., GOLD, "玛法大陆");
    if creating {
        ui.title(20, 418., 59., 1.);
    } else {
        ui.title(40, 470., 59., 1.);
    }
    let selection = if creating {
        Some((front.class, front.gender))
    } else {
        session.current_role().map(|role| (role.class, role.gender))
    };
    if let Some((class, gender)) = selection {
        ui.preview(class, gender, 280., 400.);
        ui.center(196., 612., 180., 16., GOLD, CLASS_NAMES[class as usize]);
        ui.center(
            76.,
            665.,
            420.,
            16.,
            MUTED,
            [
                "近战强攻，攻守兼备",
                "远程法术，群体伤害",
                "施毒疗伤，召唤神兽",
            ][class as usize],
        );
    } else {
        ui.preview(0, 0, 281., 395.);
        ui.center(196., 613., 180., 15., PAPER, "等待新角色");
    }
    ui.z = 8;
    if creating || deleting {
        ui.panel(602., 162., 357., 435.);
        let name = session.current_role().map_or("", |r| r.name.as_str());
        ui.center(
            602.,
            193.,
            357.,
            27.,
            GOLD,
            if creating {
                "创建角色"
            } else {
                "删除角色"
            },
        );
        ui.center(
            612.,
            249.,
            337.,
            15.,
            PAPER,
            if creating {
                "请输入角色名".to_owned()
            } else {
                format!("确认删除「{}」", name)
            },
        );
        ui.input(659., 283., 238., Field::Name);
        if creating {
            ui.center(
                615.,
                328.,
                331.,
                13.,
                MUTED,
                "3 至 15 个汉字、字母、数字或下划线",
            );
            for (i, &name) in CLASS_NAMES.iter().enumerate() {
                ui.select(
                    633. + 100. * i as f32,
                    374.,
                    91.,
                    34.,
                    name,
                    Click::Class(i as u8),
                    front.class == i as u8,
                );
            }
            for (i, name) in ["男", "女"].into_iter().enumerate() {
                ui.select(
                    680. + 105. * i as f32,
                    432.,
                    95.,
                    32.,
                    name,
                    Click::Gender(i as u8),
                    front.gender == i as u8,
                );
            }
        } else {
            ui.center(
                632.,
                350.,
                297.,
                15.,
                RED,
                "此操作会删除角色及其存档。\n请在上方输入完整角色名后确认。",
            );
        }
        ui.picture_button(
            if creating { 360 } else { 346 },
            658.,
            513.,
            111.,
            34.,
            Click::Submit,
        );
        ui.picture_button(329, 791., 513., 111., 34., Click::Back);
    } else {
        ui.center(
            612.,
            115.,
            333.,
            23.,
            PAPER,
            format!("角色列表   {} / {}", session.roles.len(), MAX_CHARACTERS),
        );
        for n in 0..MAX_CHARACTERS {
            let y = 193. + 104. * n as f32;
            if let Some(role) = session.roles.get(n) {
                let selected = Some(role.index) == session.selected;
                let id = 660 + role.class as usize + if selected { 5 } else { 0 };
                let node = ui.title(id, 636., y, 1.);
                ui.commands.entity(node).insert((
                    Button,
                    Interaction::None,
                    Click::Choose(role.index),
                    Block,
                    BorderColor::default(),
                    bevy::ui::FocusPolicy::Block,
                ));
                ui.text(
                    742.,
                    y + 7.,
                    179.,
                    14.,
                    if selected { GOLD } else { PAPER },
                    brief(&role.name, 12),
                );
                ui.text(742., y + 29., 40., 14., PAPER, role.level.to_string());
                ui.text(
                    824.,
                    y + 29.,
                    92.,
                    14.,
                    PAPER,
                    CLASS_NAMES[role.class as usize],
                );
            } else {
                ui.select(
                    636.,
                    y,
                    286.,
                    54.,
                    "＋  创建角色",
                    Click::Mode(Mode::Create),
                    false,
                );
            }
        }
        if selection.is_some() {
            ui.picture_button(340, 614., 605., 149., 37., Click::Submit);
            ui.picture_button(346, 785., 605., 149., 37., Click::Mode(Mode::Delete));
        } else {
            ui.picture_button(343, 697., 604., 158., 36., Click::Mode(Mode::Create));
        }
        ui.picture_button(352, 717., 669., 122., 30., Click::BackToLogin);
    }
    ui.bound(320., 736., 590., 15., GOLD, Dynamic::Status);
}
