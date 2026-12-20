//! 行会面板。成员和职务按页创建 UI，未显示的页不分配按钮和文字实体。
mod controls;
use super::*;
pub(crate) use controls::{action, Command, GuildView, Tab};
use crystal_client_net::play::{GuildAction as Op, GuildPrompt};

fn cmd(c: Command) -> Click {
    Click::Guild(c)
}

pub(super) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    if let Some((question, _)) = &front.guild.confirm {
        heading(ui, 229., 186., 566., 219., "请确认");
        ui.center(251., 261., 522., 17., PAPER, question);
        ui.button(321., 337., 146., 35., "确认", cmd(Command::Confirm));
        ui.button(557., 337., 146., 35., "返回", cmd(Command::Back));
        return;
    }
    if let Some(prompt) = play.social.guild_prompt {
        let (title, field, action) = match prompt {
            GuildPrompt::Create => ("建立行会", "行会名称", "申请建会"),
            GuildPrompt::War => ("行会宣战", "对方行会", "申请宣战"),
        };
        heading(ui, 229., 139., 566., 317., title);
        ui.text(
            258.,
            208.,
            510.,
            16.,
            PAPER,
            brief(&play.merchant.page.join(" "), 58),
        );
        ui.text(258., 289., 106., 16., GOLD, field);
        ui.input(365., 283., 398., Field::Guild);
        ui.text(365., 323., 406., 14., MUTED, "3 至 20 个汉字、字母或数字");
        ui.button(321., 382., 146., 35., action, cmd(Command::Answer));
        ui.button(557., 382., 146., 35., "取消", Click::Close);
        return;
    }
    let Some(g) = &play.social.guild else {
        heading(ui, 251., 135., 522., 326., "行会");
        ui.center(281., 207., 462., 19., GOLD, "尚未加入行会");
        ui.text(291.,254.,442.,16.,PAPER,"加入行会前请允许接收邀请。达到 22 级后，可携带沃玛号角和一百万金币，到比奇皇宫找管理员申请建会。");
        ui.button(
            358.,
            372.,
            308.,
            36.,
            "切换是否接受行会邀请",
            Click::Play(Action::Chat("@允许加入行会".into())),
        );
        return;
    };
    heading(
        ui,
        152.,
        46.,
        720.,
        539.,
        &format!(
            "{}    ·    {}",
            brief(&g.guild_name, 13),
            brief(&g.guild_rank_name, 9)
        ),
    );
    let tabs = [
        (Tab::Notice, "会内公告"),
        (Tab::Members, "成员名册"),
        (Tab::Ranks, "职务权限"),
        (Tab::Funds, "行会资金"),
    ];
    for (i, (tab, label)) in tabs.into_iter().enumerate() {
        ui.select(
            180. + i as f32 * 168.,
            110.,
            159.,
            33.,
            label,
            cmd(Command::Tab(tab)),
            front.guild.tab == tab,
        );
    }
    match front.guild.tab {
        Tab::Notice => notice(ui, front, play, g.my_options & 64 != 0),
        Tab::Members => members(ui, front, play, g.my_options, g.my_rank_id),
        Tab::Ranks => ranks(ui, front, play, g.my_options, g.my_rank_id),
        Tab::Funds => funds(ui, play, g.gold, g.my_rank_id == 0),
    }
    ui.rect(177., 505., 669., 1., BRONZE);
    let online = play
        .social
        .ranks
        .iter()
        .flat_map(|r| &r.members)
        .filter(|m| m.online)
        .count();
    ui.text(
        184.,
        529.,
        295.,
        15.,
        MUTED,
        format!(
            "成员 {} / {}    在线 {online}",
            g.member_count, g.max_members
        ),
    );
    ui.text(443., 529., 265., 15., MUTED, "行会聊天用 !~ 加消息");
    ui.button(708., 521., 132., 33., "退出行会", cmd(Command::Leave));
}

fn notice(ui: &mut Ui, front: &Front, play: &Play, can_edit: bool) {
    let notice = &play.social.notice;
    let total = notice.len().div_ceil(7);
    let page = front.page.min(total.saturating_sub(1));
    ui.rect(180., 165., 663., 216., INK);
    if notice.is_empty() {
        ui.center(190., 251., 643., 17., MUTED, "行会暂无公告");
    }
    for (n, line) in notice.iter().skip(7 * page).take(7).enumerate() {
        ui.text(
            198.,
            177. + 28. * n as f32,
            620.,
            16.,
            PAPER,
            brief(line, 36),
        );
    }
    pages(ui, 405., 394., page, total);
    if can_edit {
        ui.input(180., 445., 460., Field::Bulletin);
        ui.button(649., 445., 92., 30., "追加公告", cmd(Command::Append));
        ui.button(751., 445., 92., 30., "清空", cmd(Command::Clear));
    } else {
        ui.center(
            181.,
            452.,
            661.,
            15.,
            MUTED,
            "有公告权限的成员可在此发布消息",
        );
    }
}

fn members(ui: &mut Ui, front: &Front, play: &Play, options: u8, me: i32) {
    let ranks = &play.social.ranks;
    let all = ranks
        .iter()
        .flat_map(|r| r.members.iter().map(move |m| (r, m)));
    let total = all.clone().count().div_ceil(6);
    let page = front.page.min(total.saturating_sub(1));
    let rank = ranks.iter().find(|r| r.index == front.guild.rank);
    ui.text(
        184.,
        164.,
        420.,
        15.,
        GOLD,
        "成员                             职务                    状态",
    );
    if options & 1 != 0 {
        if let Some(r) = rank {
            ui.text(
                579.,
                164.,
                260.,
                15.,
                MUTED,
                format!("任命目标    {}", brief(&r.name, 9)),
            );
        }
    }
    for (i, (r, m)) in all.skip(page * 6).take(6).enumerate() {
        let y = 196. + 34. * i as f32;
        ui.text(184., y, 173., 15., PAPER, brief(&m.name, 10));
        ui.text(352., y, 129., 15., PAPER, brief(&r.name, 8));
        ui.text(
            483.,
            y,
            70.,
            14.,
            if m.online { JADE } else { MUTED },
            if m.online { "在线" } else { "离线" },
        );
        if options & 1 != 0
            && r.index != front.guild.rank
            && (me == 0 || me < i32::from(r.index.min(front.guild.rank)))
        {
            ui.button(
                580.,
                y - 5.,
                119.,
                27.,
                "调整职务",
                cmd(Command::Transfer(m.name.clone(), front.guild.rank)),
            );
        }
        if options & 4 != 0 && me < i32::from(r.index) {
            ui.button(
                715.,
                y - 5.,
                124.,
                27.,
                "移出行会",
                cmd(Command::Remove(m.name.clone())),
            );
        }
    }
    pages(ui, 405., 404., page, total);
    if options & 2 != 0 {
        ui.text(184., 452., 86., 15., MUTED, "角色名");
        ui.input(255., 446., 390., Field::Guild);
        ui.button(657., 446., 182., 30., "邀请加入", cmd(Command::Recruit));
    }
}

fn ranks(ui: &mut Ui, front: &Front, play: &Play, options: u8, me: i32) {
    let ranks = &play.social.ranks;
    let total = ranks.len().div_ceil(6);
    let page = front.page.min(total.saturating_sub(1));
    for (i, r) in ranks.iter().skip(page * 6).take(6).enumerate() {
        ui.select(
            180.,
            164. + 38. * i as f32,
            208.,
            33.,
            &brief(&r.name, 10),
            cmd(Command::Select(r.index)),
            front.guild.rank == r.index,
        );
    }
    pages(ui, 180., 395., page, total);
    if options & 1 != 0 {
        ui.button(
            180.,
            445.,
            208.,
            30.,
            "增加职务",
            Click::Play(Action::Guild(Op::AddRank)),
        );
    }
    let Some(rank) = ranks.iter().find(|r| r.index == front.guild.rank) else {
        return;
    };
    ui.text(
        417.,
        166.,
        420.,
        15.,
        GOLD,
        "选中职务后，可到成员名册任命成员",
    );
    for (i, (bit, name)) in [
        (0, "调整职务"),
        (1, "招收成员"),
        (2, "移出成员"),
        (6, "发布公告"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 209. + 43. * i as f32;
        let enabled = rank.options & (1 << bit) != 0;
        let label = if enabled { "允许" } else { "禁止" };
        ui.text(417., y + 5., 183., 16., PAPER, name);
        if me < i32::from(rank.index) && options & 1 != 0 && options & (1 << bit) != 0 {
            ui.select(
                631.,
                y,
                196.,
                31.,
                label,
                Click::Play(Action::Guild(Op::Permission(rank.index, bit, !enabled))),
                enabled,
            );
        } else {
            ui.center(631., y + 6., 196., 15., MUTED, label);
        }
    }
    if options & 1 != 0 && (me == 0 || me < i32::from(rank.index)) {
        ui.text(
            417.,
            401.,
            413.,
            14.,
            MUTED,
            "职务名称须为 3 至 20 个汉字、字母或数字",
        );
        ui.input(417., 445., 331., Field::Guild);
        ui.button(
            758.,
            445.,
            82.,
            30.,
            "改名",
            cmd(Command::Rename(rank.index)),
        );
    }
}

fn funds(ui: &mut Ui, play: &Play, gold: u32, leader: bool) {
    let held = play.user.as_ref().map_or(0, |p| p.gold);
    ui.center(
        191.,
        194.,
        642.,
        22.,
        GOLD,
        format!("行会资金   {gold} 金币"),
    );
    ui.center(
        191.,
        249.,
        642.,
        17.,
        PAPER,
        format!("身上携带   {held} 金币"),
    );
    ui.text(279., 319., 94., 16., PAPER, "金币数量");
    ui.input(387., 312., 348., Field::Amount);
    ui.button(311., 375., 185., 35., "捐献金币", cmd(Command::Pay(true)));
    if leader {
        ui.button(527., 375., 185., 35., "提取金币", cmd(Command::Pay(false)));
    }
    ui.center(
        191.,
        451.,
        642.,
        15.,
        MUTED,
        "请在安全区内办理。只有会长可以提取金币，宣战费用从行会资金扣除。",
    );
}
