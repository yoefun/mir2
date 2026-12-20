//! 弹窗只持有选择状态。价格、数量、可用服务与任务来自已收到的服务端数据。
mod character;
pub(crate) mod guild;
pub(crate) mod inventory;
mod journal;
mod npc;
mod social;
use crate::{
    front::{Click, Field, Front},
    layout::*,
    link::Link,
};
use crystal_client_net::play::{Action, Play, Service};
use std::io;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Panel {
    Inventory,
    Character,
    Inspect,
    Skills,
    Merchant,
    Social,
    Quests,
    Settings,
    Guild,
}

pub(crate) fn close(front: &mut Front, link: &mut Link) {
    let play = &link.session.play;
    let packet = match front.panel {
        Some(Panel::Guild) if play.social.guild_prompt.is_some() => {
            play.social.guild_prompt.map(|prompt| {
                Action::Guild(crystal_client_net::play::GuildAction::Answer(
                    prompt,
                    String::new(),
                ))
            })
        }
        Some(Panel::Merchant) if play.merchant.id.is_some() => Some(Action::Call("@EXIT".into())),
        Some(Panel::Social) if play.social.trade.is_some() => Some(Action::CancelTrade),
        Some(Panel::Social) if play.social.invite.is_some() => Some(Action::Reply(false)),
        _ => None,
    };
    if let Some(action) = packet {
        if let Err(e) = link.play(action) {
            link.report(e);
        }
    }
    front.close_panels();
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

pub(crate) fn action(cmd: &Click, front: &mut Front, link: &mut Link) -> io::Result<()> {
    let play = &link.session.play;
    let item = |n: usize| {
        play.bag
            .inventory
            .get(n)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("请先选择物品"))
    };
    let mut update = true;
    let mut send = None;
    match cmd {
        Click::Guild(command) => send = guild::action(command, front, play)?,
        Click::Panel(next) => {
            let toggle = front.panel != Some(*next);
            close(front, link);
            link.play(Action::Stop)?;
            if toggle {
                front.show(*next);
                if *next == Panel::Guild
                    && link
                        .session
                        .play
                        .user
                        .as_ref()
                        .is_some_and(|u| !u.guild_name.is_empty())
                {
                    send = Some(Action::GuildNotice);
                }
            }
        }
        Click::Close => close(front, link),
        Click::Page(direction) => {
            if front.panel == Some(Panel::Quests) {
                front.quest = None;
                front.quest_page = None;
                front.reward = None;
            }
            front.page = front.page.saturating_add_signed(*direction as isize)
        }
        Click::Spell(s) => front.spell = Some(*s),
        Click::Quest(q) => {
            front.quest = Some(*q);
            front.quest_page = None;
            front.reward = None;
        }
        Click::QuestPage(id, page) => {
            front.quest = Some(*id);
            front.quest_page = Some((*id, *page));
        }
        Click::Reward(id, n) => {
            front.quest = Some(*id);
            front.reward = Some(*n);
        }
        Click::Item(command) => send = inventory::action(*command, front, play)?,
        Click::Activate => {
            if let Some(i) = front.slot {
                item(i)?;
                send = Some(if front.panel == Some(Panel::Merchant) {
                    match play.merchant.service {
                        Service::Refine | Service::CheckRefine => {
                            let selected = item(i)?;
                            let details = play
                                .bag
                                .info
                                .get(&selected.item_index)
                                .ok_or_else(|| invalid("物品资料尚未就绪"))?;
                            if details.item_type == 1 {
                                if front.confirm_item != Some(selected.unique_id) {
                                    front.confirm_item = Some(selected.unique_id);
                                    front.popup_dirty = true;
                                    return Ok(());
                                }
                                if play.merchant.service == Service::CheckRefine {
                                    Action::CheckRefine(i)
                                } else {
                                    Action::Refine(i)
                                }
                            } else {
                                Action::DepositMaterial(i)
                            }
                        }
                        Service::Storage => Action::Store(i),
                        Service::Repair | Service::SpecialRepair => Action::Repair(i),
                        Service::Sell | Service::BuySell => Action::Sell(i),
                        _ => return Err(invalid("此处没有该服务")),
                    }
                } else {
                    Action::Use(i)
                });
                front.reset_items();
            }
        }
        Click::Drop => {
            if let Some(n) = front.slot {
                let id = item(n)?.unique_id;
                if front.confirm_item == Some(id) {
                    send = Some(Action::Drop(n));
                    front.slot = None;
                    front.confirm_item = None;
                } else {
                    front.confirm_item = Some(id);
                }
            }
        }
        Click::Invite | Click::AddFriend => {
            let name = front.value(Field::Contact).trim();
            if name.is_empty() {
                return Err(invalid("请填写角色名"));
            }
            send = Some(if matches!(cmd, Click::Invite) {
                Action::Invite(name.into())
            } else {
                Action::Friend(name.into())
            });
            front.focus = None;
        }
        Click::OfferGold => {
            let value = front
                .value(Field::Amount)
                .parse::<u32>()
                .map_err(|_| invalid("请填写正确的金币数量"))?;
            send = Some(Action::OfferGold(value));
            front.focus = None;
        }
        Click::Names => front.names = !front.names,
        Click::Volumes => front.volumes = !front.volumes,
        Click::Sound => front.sound = !front.sound,
        Click::Map => front.show_map = !front.show_map,
        Click::History => {
            front.chat_history = !front.chat_history;
            front.base_dirty = true;
        }
        Click::Cast(key) => send = Some(super::game::cast(play, *key, None)?),
        Click::Harvest => send = Some(Action::Harvest(play.motion.dir)),
        Click::Play(action) => {
            front.confirm_item = None;
            if matches!(action, Action::Call(_)) {
                front.reset_items();
                front.page = 0;
            }
            update = matches!(
                action,
                Action::Bind(..) | Action::Reply(_) | Action::ConfirmTrade(_)
            );
            send = Some(action.clone());
        }
        _ => return Ok(()),
    }
    if update {
        front.popup_dirty = true;
    }
    if let Some(action) = send {
        link.play(action)?;
    }
    Ok(())
}

fn heading(ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, title: &str) {
    ui.panel(x, y, w, h);
    ui.text(x + 20., y + 12., w - 110., 23., GOLD, title);
    ui.picture_button(193, x + w - 85., y + 13., 68., 25., Click::Close);
    ui.rect(x + 15., y + 48., w - 30., 1., BRONZE);
}

/// 按中文全角和拉丁半角估算行宽。先换行再分页，长文本中的金额和日期也要能读到。
fn text_rows(lines: &[String], cells: usize) -> Vec<&str> {
    lines
        .iter()
        .flat_map(|value| wrap_line(value, cells))
        .collect()
}

fn wrap_line(value: &str, cells: usize) -> Vec<&str> {
    let mut rows = Vec::new();
    for mut line in value.split('\n') {
        loop {
            let mut width = 0;
            let mut last = None;
            let mut clause = None;
            let mut split = None;
            for (i, ch) in line.char_indices() {
                // 右标点跟前字，左括号跟后字。优先在后半行的句读处断开。
                if i > 0
                    && !"，。？！、：；）】》」”’…,.!?:;)]".contains(ch)
                    && !line[..i].ends_with(['（', '【', '《', '「', '“', '‘', '(', '['])
                {
                    last = Some(i);
                    if width >= cells / 2 && line[..i].ends_with(['，', '。', '；', '！', '？']) {
                        clause = Some(i);
                    }
                }
                width += if ch.is_ascii() { 1 } else { 2 };
                if i > 0 && width > cells {
                    split = Some(clause.or(last).unwrap_or(i));
                    break;
                }
            }
            let Some(at) = split else {
                rows.push(line);
                break;
            };
            rows.push(&line[..at]);
            line = &line[at..];
        }
    }
    rows
}

fn pages(ui: &mut Ui, x: f32, y: f32, page: usize, total: usize) {
    if total < 2 {
        return;
    }
    if page > 0 {
        ui.button(x, y, 63., 25., "上一页", Click::Page(-1));
    }
    ui.center(
        x + 65.,
        y + 3.,
        68.,
        14.,
        PAPER,
        format!("{} / {}", page + 1, total),
    );
    if page + 1 < total {
        ui.button(x + 138., y, 63., 25., "下一页", Click::Page(1));
    }
}

pub(crate) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    let Some(panel) = front.panel else { return };
    match panel {
        Panel::Inventory => inventory::draw(ui, front, play),
        Panel::Character | Panel::Inspect => character::draw(ui, play, panel == Panel::Inspect),
        Panel::Skills => character::skills(ui, front, play),
        Panel::Merchant => npc::draw(ui, front, play),
        Panel::Social => social::draw(ui, front, play),
        Panel::Quests => journal::draw(ui, front, play),
        Panel::Settings => settings(ui, front, play),
        Panel::Guild => guild::draw(ui, front, play),
    }
}

fn settings(ui: &mut Ui, front: &Front, play: &Play) {
    heading(ui, 285., 65., 454., 506., "游戏设置");
    for (n, (name, active, cmd)) in [
        ("名字显示", front.names, Click::Names),
        ("伤害数字", front.volumes, Click::Volumes),
        ("音效", front.sound, Click::Sound),
        ("小地图", front.show_map, Click::Map),
    ]
    .into_iter()
    .enumerate()
    {
        ui.select(
            311. + 208. * (n % 2) as f32,
            130. + 40. * (n / 2) as f32,
            194.,
            31.,
            &format!("{name}    {}", if active { "开" } else { "关" }),
            cmd,
            active,
        );
    }
    ui.text(313., 222., 384., 16., GOLD, "攻击模式");
    for (n, s) in ["和平", "组队", "行会", "敌对", "善恶", "全体"]
        .into_iter()
        .enumerate()
    {
        ui.select(
            311. + 68. * n as f32,
            249.,
            63.,
            29.,
            s,
            Click::Play(Action::Mode(n as u8)),
            play.mode == n as u8,
        );
    }
    ui.text(313., 295., 384., 16., GOLD, "召唤兽模式");
    for (n, s) in ["跟随攻击", "只跟随", "只攻击", "休息"]
        .into_iter()
        .enumerate()
    {
        ui.select(
            311. + 102. * n as f32,
            321.,
            96.,
            29.,
            s,
            Click::Play(Action::PetMode(n as u8)),
            play.pet_mode == n as u8,
        );
    }
    ui.text(313.,369.,402.,14.,PAPER,"左键行走或交互，右键奔跑，Ctrl ＋ 点击转身\n方向键或 WASD 移动，Shift 奔跑，空格攻击\n1 至 6 使用物品，F1 至 F8 施法，R 回城复活\nTab 拾取，H 采集，M 地图，N 名字，回车聊天");
    ui.button(314., 510., 125., 33., "返回选角", Click::Logout);
    ui.button(450., 510., 125., 33., "退出游戏", Click::Exit);
    ui.button(586., 510., 125., 33., "继续游戏", Click::Close);
}

#[test]
fn chinese_dialogue_preserves_siege_date_cost_and_overflow_pages() {
    let original =
        "比奇兄弟会 已申请攻打沙巴克，开战时间为北京时间 2026年12月22日 20:00 至 23:00。";
    let input = vec![
        original.to_owned(),
        "申请攻城需要 1000000 金币和祖玛头像。".to_owned(),
        "甲乙丙丁".repeat(55),
    ];
    let lines = text_rows(&input, 50);
    assert!(lines.len() > 6);
    assert_eq!(lines.concat(), input.concat());
    assert!(lines.iter().all(|row| row
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum::<usize>()
        <= 50));
    assert_eq!(text_rows(&["甲\n\n乙".into()], 50), ["甲", "", "乙"]);
    let request = "欢迎来到边境村。出村之前，能替我给工艺师捎点东西吗？";
    assert_eq!(
        wrap_line(request, 50),
        ["欢迎来到边境村。出村之前，", "能替我给工艺师捎点东西吗？"]
    );
    assert_eq!(wrap_line("甲乙（丙）", 6), ["甲乙", "（丙）"]);
    assert_eq!(wrap_line("甲乙丙。", 6), ["甲乙", "丙。"]);
    assert_eq!(wrap_line("甲。", 1), ["甲", "。"]);
}
