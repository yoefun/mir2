//! 赤月峡谷。Jev 的双头怪原为圣剑外传的密道任务怪，祭坛仅有任务 NPC。
use super::{monster_id, reward, spawn, Exclusive, WorldDatabase};
use crate::stats::Stat::*;

pub(super) fn install(db: &mut WorldDatabase, rewards: &mut Vec<Exclusive>) {
    let Some(altar) = db
        .map_infos
        .iter()
        .position(|m| m.file_name == "D10061" && !m.no_fight && !m.no_drop_monster)
    else {
        return;
    };
    let (Some(ape), Some(demon), Some(moon)) = (
        monster_id(db, "GreyEvilApe", 59),
        monster_id(db, "RedEvilApe", 60),
        monster_id(db, "RedMoonEvil", 62),
    ) else {
        return;
    };
    if !db.map_infos.iter().any(|m| {
        m.file_name == "D10062"
            && !m.no_drop_monster
            && m.respawns
                .iter()
                .any(|r| r.monster_index == moon && r.count != 0)
    }) {
        return;
    }

    for map in &mut db.map_infos {
        if matches!(map.file_name.as_str(), "D10053" | "D10054") {
            map.respawns
                .retain(|r| r.monster_index != ape && r.monster_index != demon);
        }
    }
    let room = &mut db.map_infos[altar];
    // 只负责圣剑外传的 NPC，不再设置无效的角色标志。
    db.npc_infos
        .retain(|n| n.map_index != room.index || n.name != "BigTaoist");
    spawn(room, ape, (10, 19), 1, 0, 360);
    spawn(room, demon, (18, 15), 1, 0, 360);
    for (name, image, count, delay) in [
        ("SpiderBat", 52, 4, 10),
        ("GreatSpider", 55, 3, 10),
        ("LureSpider", 56, 2, 30),
        ("BigApe", 57, 3, 15),
        ("EvilApe", 58, 3, 60),
    ] {
        if let Some(id) = monster_id(db, name, image) {
            spawn(&mut db.map_infos[altar], id, (14, 18), count, 8, delay);
        }
    }
    for m in &mut db.monster_infos {
        if m.index != ape && m.index != demon {
            continue;
        }
        // MonsterObject.GetMonster 中 9 对应 HarvestMonster，共用尸体归属、容量及防重领逻辑。
        let harvest = m.index == ape;
        m.ai = if harvest { 9 } else { 0 };
        m.can_tame = false;
        m.can_push = false;
        m.experience = 4000;
        m.stats.set(HP, 5000);
        for stat in [MinAC, MaxAC] {
            m.stats.set(stat, if harvest { 0 } else { 15 });
        }
        for stat in [MinMAC, MaxMAC] {
            m.stats.set(stat, if harvest { 25 } else { 0 });
        }
    }

    // 旧库仅有零散来源，概率沿用 Jev 同部位的量级。具体取值见经典版验收文档。
    for (id, [helmet, necklace, bracelet, ring]) in [
        (
            demon,
            [
                "GreatHelmet",
                "HeroNecklace",
                "8TrigramWheel",
                "BoundlessRing",
            ],
        ),
        (
            ape,
            [
                "WisdomCoronet",
                "AdamantineNecklace",
                "HangMaWheel",
                "ThunderRing",
            ],
        ),
        (
            moon,
            ["TaoCoronet", "RequiemNecklace", "BokMaWheel", "TaeGukRing"],
        ),
    ] {
        reward(db, rewards, id, helmet, 4, 70);
        reward(db, rewards, id, necklace, 5, 60);
        reward(db, rewards, id, bracelet, 6, 90);
        reward(db, rewards, id, ring, 7, 70);
    }
}
