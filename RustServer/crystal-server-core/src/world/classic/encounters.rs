//! 只在构建经典世界时修改刷怪、掉落。存档、脚本、客户端和数据库仍共用原始编号。
use super::{filter_drops, DropInfo, WorldDatabase};
use crate::world::map::{MapInfo, RespawnInfo};
use std::collections::HashSet;

mod armour;
mod red_moon;

pub(super) use armour::slots_available;

pub(super) struct Exclusive {
    monster: i32,
    item: i32,
    chance: i32,
}

pub(super) fn install(db: &mut WorldDatabase, room_slots: bool) -> Vec<Exclusive> {
    let mut rewards = Vec::new();
    red_moon::install(db, &mut rewards);
    if room_slots {
        armour::install(db, &mut rewards);
    }
    rewards
}

pub(super) fn apply_loot(db: &mut WorldDatabase, rewards: &[Exclusive]) {
    // 连嵌套组的旧来源一起剔除。只处理已经成功定位来源和物品的奖励。
    let mut items: HashSet<_> = db.item_infos.iter().map(|i| i.index).collect();
    for reward in rewards {
        items.remove(&reward.item);
    }
    for monster in &mut db.monster_infos {
        filter_drops(&mut monster.drops, &items);
        for reward in rewards.iter().filter(|r| r.monster == monster.index) {
            monster.drops.push(DropInfo {
                chance: reward.chance,
                item_index: Some(reward.item),
                gold: 0,
                grouped_drop: None,
                drop_type: 0,
                quest_required: false,
            });
        }
    }
}

fn monster_id(db: &WorldDatabase, name: &str, image: u16) -> Option<i32> {
    db.monster_infos
        .iter()
        .find(|m| m.name == name && m.image == image)
        .map(|m| m.index)
}

fn reward(
    db: &WorldDatabase,
    rewards: &mut Vec<Exclusive>,
    monster: i32,
    name: &str,
    kind: u8,
    chance: i32,
) {
    if let Some(item) = db
        .item_infos
        .iter()
        .find(|i| i.name == name && i.item_type == kind)
    {
        rewards.push(Exclusive {
            monster,
            item: item.index,
            chance,
        });
    }
}

fn spawn(
    map: &mut MapInfo,
    monster: i32,
    point: (i32, i32),
    count: u16,
    spread: u16,
    minutes: u16,
) {
    if map.respawns.iter().any(|r| r.monster_index == monster) {
        return;
    }
    // RespawnRuntime 按地图和 respawn_index 共同记账，不能与同图已有刷新点重号。
    let respawn_index = (1..=i32::MAX)
        .find(|i| map.respawns.iter().all(|r| r.respawn_index != *i))
        .expect("map respawn capacity");
    map.respawns.push(RespawnInfo {
        monster_index: monster,
        location_x: point.0,
        location_y: point.1,
        count,
        spread,
        delay: minutes,
        random_delay: 0,
        direction: 4,
        route_path: String::new(),
        respawn_index,
        save_respawn_time: false,
        respawn_ticks: 0,
    });
}
