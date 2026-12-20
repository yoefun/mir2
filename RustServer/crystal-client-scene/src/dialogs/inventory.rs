mod controls;
use super::*;
pub(crate) use controls::{action, Command, Controls};
use crystal_client_asset::classic::{Library, Picture};
use crystal_client_net::play::ItemGrid;
use crystal_shared_proto::item_types::UserItemData;

pub(super) fn icon(ui: &mut Ui, play: &Play, item: &UserItemData, x: f32, y: f32, size: f32) {
    if let Some(info) = play.bag.info.get(&item.item_index) {
        ui.icon(
            Picture(Library::Item, info.image as usize),
            x,
            y,
            size,
            size,
        );
    }
    if item.count > 1 {
        ui.text(
            x + 1.,
            y + size - 11.,
            41.,
            12.,
            JADE,
            item.count.to_string(),
        );
    }
}

fn attributes(play: &Play, item: &UserItemData) -> String {
    let Some(info) = play.bag.info.get(&item.item_index) else {
        return String::new();
    };
    let mut stats = [0i32; 16];
    for &(key, value) in info.stats.entries.iter().chain(&item.added_stats.entries) {
        if let Some(total) = stats.get_mut(key as usize) {
            *total = total.saturating_add(value)
        }
    }
    let mut list = Vec::new();
    if item.refine_added > 0 {
        list.push("待鉴定".to_owned());
    }
    for (n, name) in ["防御", "魔御", "攻击", "魔法", "道术"]
        .into_iter()
        .enumerate()
    {
        let (min, max) = (stats[n * 2], stats[n * 2 + 1]);
        if min != 0 || max != 0 {
            list.push(format!("{name} {min}–{max}"))
        }
    }
    for (n, name) in ["准确", "敏捷", "生命", "魔力", "攻速", "幸运"]
        .into_iter()
        .enumerate()
    {
        let value = stats[10 + n];
        if value != 0 {
            list.push(format!("{name} {value:+}"))
        }
    }
    list.join("  ")
}

fn show_requirement(ui: &mut Ui, play: &Play, kind: u8, amount: u8) {
    use crystal_game_model::{inventory::Requirement, stats::Stat::*};
    let (Some(user), Some(req)) = (&play.user, Requirement::from_id(kind)) else {
        return;
    };
    let label = match req {
        Requirement::Level if amount == 0 => return,
        Requirement::Level => "需要等级",
        Requirement::MaxLevel => "最高等级",
        Requirement::Attribute(stat) => match stat {
            MaxAC => "需要防御上限",
            MaxMAC => "需要魔御上限",
            MaxDC => "需要攻击上限",
            MaxMC => "需要魔法上限",
            MaxSC => "需要道术上限",
            MinAC => "需要防御下限",
            MinMAC => "需要魔御下限",
            MinDC => "需要攻击下限",
            MinMC => "需要魔法下限",
            MinSC => "需要道术下限",
            _ => return,
        },
    };
    let stats = &play.attributes;
    if matches!(req, Requirement::Attribute(_)) && !stats.loaded() {
        ui.text(572., 503., 404., 13., MUTED, format!("{label} {amount}"));
        return;
    }
    let current = req.value(user.level, &stats.total);
    let color = if req.met(amount, user.level, &stats.total) {
        PAPER
    } else {
        RED
    };
    ui.text(
        572.,
        503.,
        404.,
        13.,
        color,
        format!("{label} {amount}   当前 {current}"),
    );
}

pub(super) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    let bag = &play.bag;
    let title = if let Some((ItemGrid::Inventory, from, _)) =
        front.items.source.filter(|_| !front.items.splitting)
    {
        format!("从第 {} 格移动到…", from + 1)
    } else {
        format!(
            "背包   {} / {}",
            bag.inventory.iter().flatten().count(),
            bag.inventory.len()
        )
    };
    heading(ui, 551., 65., 445., 516., &title);
    for (i, slot) in bag.inventory.iter().take(46).enumerate() {
        let (x, y) = (571. + 51. * (i % 8) as f32, 129. + 50. * (i / 8) as f32);
        let key = if i < 6 {
            (i + 1).to_string()
        } else {
            String::new()
        };
        ui.select(
            x,
            y,
            47.,
            46.,
            if slot.is_none() { &key } else { "" },
            Click::Item(Command::Select(ItemGrid::Inventory, i)),
            Some(i) == front.slot,
        );
        if let Some(item) = slot {
            icon(ui, play, item, x + 7., y + 6., 32.);
        }
    }
    if let Some((n, item)) = front
        .slot
        .and_then(|i| Some((i, bag.inventory.get(i)?.as_ref()?)))
    {
        ui.text(
            572.,
            437.,
            399.,
            16.,
            GOLD,
            brief(bag.name(item.item_index), 24),
        );
        if let Some(info) = bag.info.get(&item.item_index) {
            let mut data = format!(
                "重量 {}   数量 {}   标价 {}",
                info.weight, item.count, info.price
            );
            if item.max_dura > 0 {
                data.push_str(&format!(
                    "   持久 {:.1}/{:.1}",
                    item.current_dura as f32 / 1000.,
                    item.max_dura as f32 / 1000.
                ));
            }
            ui.text(572., 462., 404., 14., PAPER, data);
            ui.text(
                572.,
                484.,
                404.,
                13.,
                JADE,
                brief(&attributes(play, item), 32),
            );
            show_requirement(ui, play, info.required_type, info.required_amount);
        }
        if front.panel == Some(Panel::Merchant) {
            let act = match play.merchant.service {
                Service::Refine | Service::CheckRefine => {
                    let Some(info) = bag.info.get(&item.item_index) else {
                        return;
                    };
                    let confirm = front.confirm_item == Some(item.unique_id);
                    let label = match (play.merchant.service, info.item_type) {
                        (Service::Refine, _) if play.merchant.refining => return,
                        (Service::Refine, 1) if item.refine_added == 0 => {
                            if confirm {
                                "确认升级"
                            } else {
                                "升级武器"
                            }
                        }
                        (Service::Refine, 5..=7 | 14) => "放入材料",
                        (Service::CheckRefine, 1) if item.refine_added != 0 => {
                            if confirm {
                                "确认鉴定"
                            } else {
                                "鉴定武器"
                            }
                        }
                        _ => return,
                    };
                    ui.select(569., 526., 126., 32., label, Click::Activate, confirm);
                    return;
                }
                Service::Storage => "存入仓库",
                Service::Repair => "普通修理",
                Service::SpecialRepair => "特殊修理",
                Service::BuySell | Service::Sell => "出售一件",
                _ => return,
            };
            if play.merchant.service == Service::Storage {
                controls::buttons(
                    ui,
                    front,
                    ItemGrid::Inventory,
                    n,
                    item,
                    569.,
                    act,
                    Click::Activate,
                );
            } else {
                ui.button(569., 526., 126., 32., act, Click::Activate);
            }
        } else if front.panel == Some(Panel::Social) {
            if let Some(to) = play.social.offered.iter().position(Option::is_none) {
                ui.button(
                    569.,
                    526.,
                    126.,
                    32.,
                    "放入交易栏",
                    Click::Play(Action::OfferItem(n, to)),
                );
            }
        } else {
            let equip = bag
                .info
                .get(&item.item_index)
                .and_then(|info| bag.slot_for(info.item_type))
                .is_some();
            controls::buttons(
                ui,
                front,
                ItemGrid::Inventory,
                n,
                item,
                569.,
                if equip { "穿戴" } else { "使用" },
                Click::Activate,
            );
        }
    } else {
        ui.text(
            572.,
            454.,
            394.,
            15.,
            MUTED,
            "选择物品查看属性。前六格可用数字键操作。",
        );
        if front.panel == Some(Panel::Inventory) {
            let balance = play.user.as_ref().map_or(0, |u| u.gold);
            if let Some(amount) = front.items.coins {
                if amount > 0 {
                    ui.text(
                        572.,
                        490.,
                        390.,
                        14.,
                        GOLD,
                        format!("丢弃 {amount} 金币后，附近的人都可以拾取。"),
                    );
                }
                ui.input(572., 526., 144., Field::Amount);
                ui.select(
                    728.,
                    526.,
                    125.,
                    32.,
                    if amount > 0 {
                        "确认丢弃"
                    } else {
                        "丢弃金币"
                    },
                    Click::Item(Command::Gold),
                    amount > 0,
                );
                ui.button(865., 526., 106., 32., "取消", Click::Item(Command::Cancel));
            } else {
                ui.text(572., 530., 258., 16., GOLD, format!("金币   {balance}"));
                if balance > 0 {
                    ui.button(
                        846.,
                        526.,
                        125.,
                        32.,
                        "丢弃金币",
                        Click::Item(Command::Gold),
                    );
                }
            }
        }
    }
}

pub(super) fn storage(ui: &mut Ui, front: &Front, play: &Play) {
    use ItemGrid::Storage;
    ui.title(0, 68., 132., 1.12);
    let selected = front
        .items
        .store
        .and_then(|i| Some((i, play.bag.storage.get(i)?.as_ref()?)));
    let hint = if let Some((_, item)) = selected {
        format!(
            "{}  × {}",
            brief(play.bag.name(item.item_index), 14),
            item.count
        )
    } else {
        "选择仓库物品取回、穿戴、移动或拆分".to_owned()
    };
    ui.text(173., 130., 304., 14., PAPER, hint);
    let total = play.bag.storage.len().min(80).div_ceil(40);
    let page = front.page.min(total.saturating_sub(1));
    for (i, item) in play.bag.storage.iter().enumerate().skip(page * 40).take(40) {
        let (x, y) = (
            68. + 53. * (i % 8) as f32,
            174. + 54. * ((i % 40) / 8) as f32,
        );
        ui.select(
            x,
            y,
            49.,
            49.,
            "",
            Click::Item(Command::Select(Storage, i)),
            front.items.store == Some(i),
        );
        if let Some(it) = item {
            icon(ui, play, it, x + 8., y + 8., 32.);
        }
    }
    pages(ui, 175., 465., page, total);
    if let Some((i, it)) = selected {
        controls::buttons(
            ui,
            front,
            Storage,
            i,
            it,
            68.,
            "取回",
            Click::Item(Command::Take(i)),
        );
        if play.bag.wear_slot(it).is_some() && front.items.source.is_none() {
            let width = if it.count > 1 { 94. } else { 128. };
            ui.button(
                476. - width,
                526.,
                width,
                32.,
                "穿戴",
                Click::Play(Action::EquipStored(i)),
            );
        }
    }
}
