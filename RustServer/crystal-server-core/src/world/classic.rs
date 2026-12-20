//! 1.76 内容在导入后、实例化世界前筛选，脚本键及索引不重排。
use super::{drop::DropInfo, WorldDatabase};
use crystal_game_model::classic;
use crystal_shared_proto::item_types::ItemInfoData;
use std::collections::HashSet;

mod encounters;
mod equipment;
mod routes;

fn available_item(item: &ItemInfoData) -> bool {
    // RequiredClass 是位掩码，只有刺客/弓手可以穿戴的装备不能流入商店或掉落。
    if item.required_class != 0 && item.required_class & 7 == 0 {
        return false;
    }
    classic::item_available(&item.name, item.item_type)
        && (item.item_type != 20
            || u8::try_from(item.shape)
                .ok()
                .and_then(classic::skill)
                .is_some())
}

fn filter_drops(drops: &mut Vec<DropInfo>, items: &HashSet<i32>) {
    drops.retain_mut(|drop| {
        if let Some(index) = drop.item_index {
            if !items.contains(&index) {
                return false;
            }
        }
        if let Some(group) = &mut drop.grouped_drop {
            filter_drops(&mut group.drops, items);
            return !group.drops.is_empty() || drop.gold != 0;
        }
        true
    });
}

impl WorldDatabase {
    pub fn apply_classic_rules(&mut self) {
        self.game_shop_items.clear();
        self.recipe_infos.clear();
        self.magic_infos.retain_mut(|info| {
            let Some(skill) = classic::skill(info.spell) else {
                return false;
            };
            [info.level1, info.level2, info.level3] = skill.levels;
            true
        });
        self.item_infos.retain_mut(|info| {
            if !available_item(info) {
                return false;
            }
            if info.item_type == 20 {
                let Some(skill) = classic::skill(info.shape as u8) else {
                    return false;
                };
                info.required_amount = skill.levels[0];
                info.required_type = 0;
                info.required_class = 1 << skill.class;
            }
            if info.name == "WarGodOil" {
                // Jev 的该条记录沿用了逃脱卷的 Shape 0。PlayerObject.UseItem 使用 5 表示战神油。
                info.shape = 5;
            }
            equipment::apply(info);
            info.can_awakening = false;
            info.can_fast_run = false;
            info.slots = 0;
            true
        });
        let room_slots = encounters::slots_available(self);
        self.map_infos
            .retain(|map| !map.gt && classic::map_available(&map.file_name));
        routes::repair(&mut self.map_infos);
        let maps: HashSet<_> = self.map_infos.iter().map(|map| map.index).collect();
        // 经典模式保留沙巴克皇宫，关闭据点、占山和强制攻城，原库记录不改写。
        self.conquest_infos.retain(|c| {
            c.is_sabuk() && maps.contains(&c.map_index) && maps.contains(&c.palace_index)
        });
        for map in &mut self.map_infos {
            map.movements.retain(|m| maps.contains(&m.dest_map_index));
            map.no_mount = true;
            map.no_reincarnation = true;
        }
        self.npc_infos.retain_mut(|npc| {
            npc.can_teleport_to = false;
            let file = npc.file_name.to_ascii_lowercase();
            // 官方基线没有弓手、刺客、钓鱼、坐骑、拍卖、积分、领地、轮回和副本入口。
            let base = file.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".txt");
            maps.contains(&npc.map_index)
                && !file.starts_with("craftingportal")
                // Jev 的古代层传送石、时光石、异界、染发、宝石回收和社区活动不属于三职业版本。
                // 关联经典任务的工艺师和石墓调查点仍开放，禁用它们的扩展菜单。
                && !file.starts_with("ancientcaves/")
                // 指挥官仅对外传任务 154 的标志 951 可见，经典版无此任务。
                && !(base == "luke" && npc.flag_needed == 951)
                && !(base=="stone" && !file.contains("/stonetemple/"))
                && !(file.contains("treepath/") && base=="pillar")
                && !matches!(base, "oddoldman" | "lukestatue" | "icemanstatue" | "hairdresser"
                    | "stones" | "1gime" | "highpriestshinsu" | "prison")
                // 空白占位人物没有可用对话，且原表中未绑定任务。
                && !matches!(base,"apprentice8" | "apprentice9" | "apprentice10" | "apprentice11"
                    | "apprentice12" | "trainertaoist2")
                && !matches!(base, "fishing" | "hero" | "auction" | "intelligentcreature" |
                    "trustmerchant" | "marriage" | "awakening" | "rental" | "gameshop" | "crafting" |
                    "mountmerchant" | "mentor" | "sincloud" | "archercaptain" | "archermage" |
                    "wisefisher" | "stablegirl" | "lottery" | "gtmerchant" | "gt" | "oldmaninfinity" |
                    "downgrade" | "petstore" | "pearlstore" | "premium" | "timestone" | "swampnpc" |
                    "subjagationmanager" | "subjugationlead" | "bountyboard")
        });
        // 先确定刷怪和 NPC，筛出仍有来源的任务后再剔除失效任务物品的掉落。
        let rewards = encounters::install(self, room_slots);
        // 固定刷新点优先占格，防止赤月魔穴等地图的小怪先占住首领的唯一位置。
        // 稳定排序保留同类刷新点顺序，respawn_index 及原表不变。
        for map in &mut self.map_infos {
            map.respawns.sort_by_key(|r| r.spread != 0);
        }
        let active_npcs: HashSet<_> = self.npc_infos.iter().map(|npc| npc.index).collect();
        self.npc_books.retain(|id, _| active_npcs.contains(id));
        self.filter_quests(&self.item_infos.iter().map(|i| i.index).collect());
        encounters::apply_loot(self, &rewards);
    }
}
