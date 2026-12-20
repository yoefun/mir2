use super::*;
use crystal_client_net::play::Invitation;

pub(super) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    let social = &play.social;
    if let Some(invite) = &social.invite {
        heading(ui, 322., 184., 380., 223., "收到邀请");
        let text = match invite {
            Invitation::Group(name) => format!("{name} 邀请你组队"),
            Invitation::Guild(name) => format!("{name} 邀请你加入行会"),
            Invitation::Trade(name) => format!("{name} 希望与你交易"),
        };
        ui.center(342., 262., 340., 17., PAPER, text);
        ui.picture_button(206, 370., 337., 109., 35., Click::Play(Action::Reply(true)));
        ui.picture_button(
            210,
            545.,
            337.,
            109.,
            35.,
            Click::Play(Action::Reply(false)),
        );
    } else if let Some(name) = &social.trade {
        inventory::draw(ui, front, play);
        heading(
            ui,
            51.,
            65.,
            454.,
            516.,
            &format!("与 {} 交易", brief(name, 11)),
        );
        ui.text(
            76.,
            133.,
            401.,
            16.,
            GOLD,
            format!("对方出价   {} 金币", social.their_gold),
        );
        ui.text(76., 275., 401., 16., GOLD, "我的物品   点击可撤回");
        for (side, items) in [&social.their_items, &social.offered]
            .into_iter()
            .enumerate()
        {
            for n in 0..10 {
                let (x, y) = (
                    77. + 80. * (n % 5) as f32,
                    166. + 141. * side as f32 + 49. * (n / 5) as f32,
                );
                ui.rect(x, y, 76., 46., INK);
                if let Some(it) = items.get(n).and_then(Option::as_ref) {
                    if side == 1 {
                        if let Some(to) = play.bag.inventory.iter().position(Option::is_none) {
                            ui.button(x, y, 76., 46., "", Click::Play(Action::Retrieve(n, to)));
                        }
                    }
                    inventory::icon(ui, play, it, x + 22., y + 7., 32.);
                }
            }
        }
        ui.text(76., 428., 80., 15., PAPER, "交易金币");
        ui.input(161., 422., 177., Field::Amount);
        ui.button(346., 422., 130., 30., "追加金币", Click::OfferGold);
        ui.button(
            79.,
            507.,
            180.,
            35.,
            if social.trade_locked {
                "取消锁定"
            } else {
                "锁定并确认"
            },
            Click::Play(Action::ConfirmTrade(!social.trade_locked)),
        );
        ui.button(289., 507., 180., 35., "取消交易", Click::Close);
    } else {
        let me = play.user.as_ref().map_or("", |user| user.name.as_str());
        let leader = social.group.first().is_some_and(|name| name == me);
        let limit = crystal_game_model::classic::MAX_GROUP_SIZE;
        heading(ui, 142., 32., 740., 552., "队伍与好友");
        ui.text(164., 102., 68., 15., MUTED, "角色名");
        ui.input(224., 96., 236., Field::Contact);
        ui.picture_button(133, 473., 96., 76., 31., Click::Invite);
        ui.button(560., 96., 80., 31., "加好友", Click::AddFriend);
        ui.select(
            661.,
            96.,
            196.,
            31.,
            if social.allow_group {
                "允许组队"
            } else {
                "拒绝组队"
            },
            Click::Play(Action::SwitchGroup),
            social.allow_group,
        );
        ui.title(5, 163., 155., 1.15);
        ui.text(
            235.,
            156.,
            80.,
            14.,
            GOLD,
            format!("{} / {limit}", social.group.len()),
        );
        ui.text(326., 156., 248., 14., MUTED, "地图与坐标");
        ui.title(6, 633., 155., 1.15);
        ui.rect(163., 184., 694., 1., BRONZE);
        ui.rect(611., 149., 1., 407., BRONZE);
        for (i, name) in social.group.iter().take(limit).enumerate() {
            let y = 192. + 22. * i as f32;
            if i == 0 {
                ui.text(166., y + 2., 36., 13., GOLD, "队长");
            }
            ui.text(
                205.,
                y + 1.,
                118.,
                14.,
                if name == me { JADE } else { PAPER },
                brief(name, 8),
            );
            ui.bound(326., y + 1., 205., 14., MUTED, Dynamic::GroupLocation(i));
            if leader && name != me {
                ui.picture_button(
                    136,
                    538.,
                    y,
                    60.,
                    20.,
                    Click::Play(Action::Kick(name.clone())),
                );
            } else if name == me {
                ui.button(538., y, 60., 20., "离队", Click::Play(Action::SwitchGroup));
            }
        }
        if social.group.is_empty() {
            ui.text(
                166.,
                204.,
                430.,
                15.,
                MUTED,
                "输入角色名邀请队友。好友列表中的绿色名字表示在线。",
            );
        }
        ui.picture_button(396, 164., 536., 68., 27., Click::Play(Action::Trade));
        ui.text(
            247.,
            540.,
            345.,
            14.,
            MUTED,
            "交易时需面对面站立。离队会关闭组队邀请。",
        );
        let total = social.friends.len().div_ceil(8);
        let page = front.page.min(total.saturating_sub(1));
        for (i, friend) in social.friends.iter().enumerate().skip(page * 8).take(8) {
            let y = 192. + 39. * (i % 8) as f32;
            ui.text(
                632.,
                y + 3.,
                151.,
                14.,
                if friend.online { JADE } else { MUTED },
                brief(&friend.name, 11),
            );
            ui.button(
                795.,
                y,
                62.,
                24.,
                "删除",
                Click::Play(Action::Unfriend(friend.index)),
            );
        }
        pages(ui, 639., 536., page, total);
    }
}
