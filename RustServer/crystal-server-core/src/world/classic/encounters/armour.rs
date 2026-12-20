//! 重装首领和桃源野怪只复用本地定义的形象、战斗动作与基础属性。
//! 原怪物的任务、脚本、召唤、号角掉落等不能随外观复制进来。
use super::{monster_id, reward, spawn, DropInfo, Exclusive, WorldDatabase};
use crate::{stats::Stat, world::monster::MonsterInfo};
use crystal_game_model::classic::rooms::ROOMS;
mod gates;

// 每个暗之首领与其房间共用数字编号，分别在怪物表和地图表查找。
const MONSTERS: [(i32, &str, &str, u16); 9] = [
    (17600, "StoneTombGhoul", "Ghoul", 74),
    (17601, "ShadowRedApe", "RedEvilApe", 60),
    (17602, "ShadowBoneElite", "BoneElite", 26),
    (17603, "ShadowBoneLord", "BoneLord", 93),
    (17604, "ShadowDarkDevil", "DarkDevil", 77),
    (17605, "ShadowGreyApe", "GreyEvilApe", 59),
    (17606, "ShadowWoomaTaurus", "WoomaTaurus", 34),
    (17607, "OrchardShinsu", "Shinsu1", 80),
    (17608, "OrchardSkeleton", "BoneFamiliar", 78),
];

const SUITS: [&str; 6] = [
    "SteelArmour(M)",
    "SteelArmour(F)",
    "DragonRobe(M)",
    "DragonRobe(F)",
    "TitanArmour(M)",
    "TitanArmour(F)",
];

/// 导入筛选前检查保留编号，包含随后会被屏蔽的记录，防止旧角色误进新房间。
pub(crate) fn slots_available(db: &WorldDatabase) -> bool {
    let free = ROOMS.iter().all(|room| {
        !db.map_infos.iter().any(|m| {
            (m.index == room.index || m.file_name.eq_ignore_ascii_case(room.key))
                && !(m.index == room.index && m.file_name == room.key && m.title == room.title)
        })
    }) && MONSTERS.iter().all(|&(id, name, _, image)| {
        !db.monster_infos.iter().any(|m| {
            (m.index == id || m.name == name)
                && !(m.index == id && m.name == name && m.image == image)
        })
    });
    if !free {
        tracing::warn!("地图或怪物编号与经典版重装内容冲突，保留已有记录，跳过重装房间");
    }
    free
}

fn supply(db: &WorldDatabase, m: &mut MonsterInfo, name: &str, chance: i32) {
    if let Some(item) = db.item_infos.iter().find(|i| i.name == name) {
        m.drops.push(DropInfo {
            chance,
            item_index: Some(item.index),
            gold: 0,
            grouped_drop: None,
            drop_type: 0,
            quest_required: false,
        });
    }
}

fn make_monster(
    db: &WorldDatabase,
    &(id, name, source, image): &(i32, &str, &str, u16),
) -> Option<MonsterInfo> {
    let base = db
        .monster_infos
        .iter()
        .find(|m| m.image == image && m.name == source)?;
    let mut m = MonsterInfo {
        index: id,
        name: name.into(),
        can_tame: false,
        can_push: false,
        has_spawn_script: false,
        has_die_script: false,
        drop_path: String::new(),
        drops: Vec::new(),
        ..base.clone()
    };
    match id {
        17600 => {
            m.ai = 24;
            m.stats.set(Stat::HP, 5000);
            m.experience = 4000;
            // 保留尸王的技能书和普通奖励，脚本任务物品由最终过滤器处理。
            m.drops.clone_from(&base.drops);
            for weapon in ["JudgementMace", "WarMageStaff", "SoulSabre"] {
                if !db.item_infos.iter().any(|i| {
                    i.name == weapon && m.drops.iter().any(|d| d.item_index == Some(i.index))
                }) {
                    supply(db, &mut m, weapon, 100);
                }
            }
        }
        17601..=17606 => {
            // 暗之双头金刚与祭坛金刚的获取方式不同，暗之首领均在死亡时落地。
            if m.ai == 9 {
                m.ai = 0;
            }
            m.stats.set(Stat::HP, 3000);
            m.experience = 3000;
            m.drops.push(DropInfo {
                chance: 1,
                item_index: None,
                gold: 3000,
                grouped_drop: None,
                drop_type: 0,
                quest_required: false,
            });
            supply(db, &mut m, "TownTeleport", 1);
            for _ in 0..2 {
                for potion in ["(HP)DrugLarge", "(MP)DrugLarge", "SunPotion(M)"] {
                    supply(db, &mut m, potion, 2);
                }
            }
        }
        17607 | 17608 => {
            let shinsu = id == 17607;
            m.ai = 0;
            m.experience = if shinsu { 1000 } else { 500 };
            m.stats.set(Stat::HP, if shinsu { 1000 } else { 500 });
            supply(
                db,
                &mut m,
                if shinsu {
                    "SummonShinsu"
                } else {
                    "SummonSkeleton"
                },
                if shinsu { 1000 } else { 200 },
            );
            supply(db, &mut m, "SunPotion", 10);
        }
        _ => return None,
    }
    Some(m)
}

pub(super) fn install(db: &mut WorldDatabase, rewards: &mut Vec<Exclusive>) {
    // 小型测试库和自定义库可缺少来源。先完整解析，再发布互通的房间与专属奖励。
    if !gates::ready(db)
        || !SUITS.iter().all(|&s| {
            db.item_infos
                .iter()
                .any(|i| i.name == s && i.item_type == 2)
        })
    {
        return;
    }
    let Some(bee) = monster_id(db, "WhimperingBee", 35) else {
        return;
    };
    let Some(monsters) = MONSTERS
        .iter()
        .map(|spec| make_monster(db, spec))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    for m in monsters {
        if let Some(old) = db.monster_infos.iter_mut().find(|i| i.index == m.index) {
            *old = m;
        } else {
            db.monster_infos.push(m);
        }
    }
    gates::install(db, bee);
    for (room, name) in ROOMS[1..].iter().zip(SUITS) {
        reward(db, rewards, room.index, name, 2, 55);
    }
}
