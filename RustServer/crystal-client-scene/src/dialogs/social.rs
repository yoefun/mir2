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
        heading(ui, 303., 66., 530., 519., "队伍与好友");
        ui.text(327., 136., 76., 15., MUTED, "角色名");
        ui.input(393., 130., 242., Field::Contact);
        ui.picture_button(133, 650., 130., 72., 30., Click::Invite);
        ui.button(731., 130., 79., 30., "加好友", Click::AddFriend);
        ui.select(
            328.,
            179.,
            167.,
            30.,
            if social.allow_group {
                "允许组队"
            } else {
                "拒绝组队"
            },
            Click::Play(Action::SwitchGroup),
            social.allow_group,
        );
        ui.picture_button(396, 510., 179., 78., 30., Click::Play(Action::Trade));
        ui.text(601., 185., 209., 13., MUTED, "交易时需面对面站立");
        ui.title(5, 328., 240., 1.15);
        ui.title(6, 578., 240., 1.15);
        for (i, name) in social.group.iter().take(10).enumerate() {
            let y = 274. + 27. * i as f32;
            ui.text(328., y + 3., 150., 14., PAPER, brief(name, 10));
            ui.button(
                486.,
                y,
                64.,
                24.,
                "移出",
                Click::Play(Action::Kick(name.clone())),
            );
        }
        let total = social.friends.len().div_ceil(8);
        let page = front.page.min(total.saturating_sub(1));
        for (i, friend) in social.friends.iter().enumerate().skip(page * 8).take(8) {
            let y = 274. + 30. * (i % 8) as f32;
            ui.text(
                575.,
                y + 3.,
                160.,
                14.,
                if friend.online { JADE } else { MUTED },
                brief(&friend.name, 11),
            );
            ui.button(
                747.,
                y,
                62.,
                24.,
                "删除",
                Click::Play(Action::Unfriend(friend.index)),
            );
        }
        pages(ui, 583., 533., page, total);
    }
}

pub(super) fn guild(ui: &mut Ui, play: &Play) {
    let Some(me) = &play.user else { return };
    heading(ui, 266., 72., 492., 495., "行会");
    if me.guild_name.is_empty() {
        ui.center(
            291.,
            233.,
            442.,
            17.,
            PAPER,
            "尚未加入行会。\n可接受行会邀请或向管理员申请创建。",
        );
        return;
    }
    ui.text(
        296.,
        142.,
        430.,
        21.,
        GOLD,
        format!("{}   {}", me.guild_name, me.guild_rank),
    );
    if let Some(guild) = &play.social.guild {
        ui.text(
            296.,
            185.,
            430.,
            16.,
            MUTED,
            format!("成员 {} / {}", guild.member_count, guild.max_members),
        );
    }
    ui.text(296., 230., 430., 17., GOLD, "行会公告");
    ui.text(
        296.,
        266.,
        430.,
        15.,
        PAPER,
        brief(&play.social.notice.join("\n"), 212),
    );
    ui.button(
        436.,
        510.,
        151.,
        31.,
        "刷新公告",
        Click::Play(Action::GuildNotice),
    );
}
