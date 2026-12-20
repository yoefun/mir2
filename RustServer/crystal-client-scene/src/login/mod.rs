use super::{
    front::{Click, Field, Front, Mode},
    layout::*,
    link::Link,
};
use bevy::prelude::*;
use crystal_client_asset::classic::{Library, Picture};

pub(crate) fn draw(ui: &mut Ui, front: &Front, _link: &Link) {
    ui.icon(Picture(Library::Select, 0), 0., 0., 1024., 768.);
    ui.z = 3;
    ui.rect(0., 0., 1024., 768., Color::srgba(0.05, 0.027, 0.015, 0.45));
    ui.z = 4;
    ui.preview(0, 0, 156., 393.);
    ui.preview(1, 1, 842., 408.);
    ui.z = 5;
    ui.center(3., 81., 1024., 74., Color::BLACK, "热血传奇");
    ui.z += 1;
    ui.center(0., 78., 1024., 74., GOLD, "热血传奇");
    ui.center(0., 166., 1024., 21., PAPER, "壹·柒陆    重装上阵");
    let register = front.mode == Mode::Register;
    let change = front.mode == Mode::Change;
    let top = if change {
        192.
    } else if register {
        212.
    } else {
        238.
    };
    let bottom = if change {
        604.
    } else if register {
        584.
    } else {
        548.
    };
    ui.panel(316., top, 392., bottom - top);
    if register || change {
        ui.center(
            316.,
            top + 23.,
            392.,
            29.,
            GOLD,
            if register {
                "注册账号"
            } else {
                "修改密码"
            },
        );
    } else {
        ui.title(30, 448., top + 24., 1.25);
    }
    ui.rect(350., top + 71., 324., 1., BRONZE);
    let mut fields = vec![
        (Field::Account, "账号"),
        (Field::Password, if change { "原密码" } else { "密码" }),
    ];
    if change {
        fields.push((Field::NewPassword, "新密码"));
    }
    if change || register {
        fields.push((Field::Confirm, "确认密码"));
    }
    let mut y = top + 89.;
    for (field, label) in fields {
        if !change && matches!(field, Field::Account | Field::Password) {
            ui.title(
                if field == Field::Account { 31 } else { 32 },
                370.,
                y + 4.,
                1.1,
            );
        } else {
            ui.center(342., y + 4., 86., 16., PAPER, label);
        }
        ui.input(430., y, 240., field);
        y += 44.;
    }
    if !register && !change {
        ui.picture_button(320, 349., y + 3., 56., 56., Click::Submit);
        ui.picture_button(323, 428., y + 14., 116., 30., Click::Mode(Mode::Register));
        ui.picture_button(326, 554., y + 14., 116., 30., Click::Mode(Mode::Change));
    } else {
        ui.center(
            321.,
            y,
            382.,
            14.,
            MUTED,
            "账号 3 至 15 位，密码 5 至 15 位，限英文和数字",
        );
        ui.picture_button(
            if change { 107 } else { 323 },
            374.,
            y + 36.,
            128.,
            34.,
            Click::Submit,
        );
        ui.picture_button(329, 522., y + 36., 128., 34., Click::Back);
    }
    ui.bound(350., bottom - 47., 330., 14., GOLD, Dynamic::Status);
    ui.button(457., 660., 110., 32., "退出游戏", Click::Exit);
}
