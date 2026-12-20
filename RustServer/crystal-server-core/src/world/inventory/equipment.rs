//! 装备属性和外观在装备改变时一起计算，视野查询只读缓存。
use super::{can_store, locate, Grid, Item, Receipt, Slots};
use crate::{
    item::Equipment,
    stats::{Stat, Stats},
    stats_util::aggregated_item_stats,
    world::{Job, PlayerState, PlayerStats, World, WorldProvider},
};
use crystal_shared_proto::item_types::ItemInfoData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub weapon: i16,
    pub weapon_effect: i16,
    pub armour: i16,
    pub wing_effect: u8,
    pub light: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            weapon: -1,
            weapon_effect: 0,
            armour: 0,
            wing_effect: 0,
            light: 0,
        }
    }
}

/// 与 C# Functions.GetRealItem 的职业和等级替换一致。普通装备直接返回。
pub fn real_item<'a>(
    origin: &'a ItemInfoData,
    level: u16,
    job: u8,
    items: &'a [ItemInfoData],
) -> &'a ItemInfoData {
    if !origin.class_based && !origin.level_based {
        return origin;
    }
    let class = 1u8.checked_shl(u32::from(job)).unwrap_or_default();
    let mut found = origin;
    for info in items {
        if info.required_gender != origin.required_gender
            || !info.name.starts_with(&origin.name)
            || (origin.class_based && info.required_class != class)
        {
            continue;
        }
        if !origin.level_based {
            return info;
        }
        if info.required_type != 0
            || u16::from(info.required_amount) > level
            || info.required_amount < found.required_amount
            || (!origin.class_based && info.required_amount == found.required_amount)
        {
            continue;
        }
        found = info;
    }
    found
}

pub(crate) fn calculate(
    db: &impl WorldProvider,
    equipment: &Equipment,
    level: u16,
    job: Job,
    stats: &mut PlayerStats,
) -> Appearance {
    let mut looks = Appearance::default();
    let mut bonuses = Stats::default();
    for item in equipment.slots.iter().flatten() {
        let Some(origin) = db.get_item_info(item.item_index) else {
            continue;
        };
        if origin.durability != 0 && item.current_dura == 0 {
            continue;
        }
        let info = real_item(origin, level, job.as_u8(), db.item_infos());
        looks.light = looks.light.max(info.light);
        match info.item_type {
            1 => {
                looks.weapon = info.shape;
                looks.weapon_effect = i16::from(info.effect);
            }
            2 => {
                looks.armour = info.shape;
                looks.wing_effect = info.effect;
            }
            _ => {}
        }
        bonuses.add(&aggregated_item_stats(info, item));
    }
    stats.set_equip_stats(&bonuses);
    stats.recalc_if_dirty_for_job(job);
    looks
}

pub(crate) fn cap(stats: &PlayerStats, hp: i32, mp: i32) -> (i32, i32) {
    (
        hp.min(stats.total.get(Stat::HP).max(1)),
        mp.min(stats.total.get(Stat::MP).max(0)),
    )
}

fn removable(db: &impl WorldProvider, p: &PlayerState, item: &Item, to: Grid) -> bool {
    if (item.cursed && !p.unlock_curse) || item.wedding_ring > 0 {
        return false;
    }
    to != Grid::Storage
        || db
            .get_item_info(item.item_index)
            .is_some_and(|info| can_store(info, item))
}

impl Slots<'_> {
    pub(super) fn equip<P: WorldProvider>(
        &mut self,
        world: &World<P>,
        p: &PlayerState,
        from: Grid,
        id: u64,
        to: i32,
        receipt: &mut Receipt,
    ) -> Option<()> {
        let slots = match from {
            Grid::Inventory => &mut self.bag,
            Grid::Storage => &mut self.store,
            _ => return None,
        };
        let (i, item) = locate(slots, id)?;
        let to = usize::try_from(to).ok()?;
        let dst = self.worn.get_mut(to)?;
        if item.soul_bound_id != -1 && item.soul_bound_id != p.character_index {
            return None;
        }
        if let Some(old) = dst {
            if !removable(&world.provider, p, old, from) {
                return None;
            }
            receipt.unlock = old.cursed;
        }
        if !world.can_equip_item_for_player(p, item, to) {
            return None;
        }
        let info = world.provider.get_item_info(item.item_index)?;
        let item = slots[i].as_mut()?;
        if info.need_identify && !item.identified {
            item.identified = true;
            receipt.refreshed.push(item.clone());
        }
        if info.bind & 512 != 0 && item.soul_bound_id == -1 {
            item.soul_bound_id = p.character_index;
            receipt.refreshed.push(item.clone());
        }
        std::mem::swap(dst, &mut slots[i]);
        Some(())
    }

    pub(super) fn remove(
        &mut self,
        db: &impl WorldProvider,
        p: &PlayerState,
        to: Grid,
        id: u64,
        slot: i32,
        receipt: &mut Receipt,
    ) -> Option<()> {
        let dst = match to {
            Grid::Inventory => &mut self.bag,
            Grid::Storage => &mut self.store,
            _ => return None,
        };
        let dst = dst.get_mut(slot as usize).filter(|it| it.is_none())?;
        let (i, item) = locate(self.worn, id)?;
        if !removable(db, p, item, to) {
            return None;
        }
        receipt.unlock = item.cursed;
        *dst = self.worn[i].take();
        Some(())
    }
}
