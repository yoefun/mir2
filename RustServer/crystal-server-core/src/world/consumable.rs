//! 玩家使用物品。全部校验和落盘完成后才改变背包、占位、技能或状态。
use super::{
    configs::setup_config::setup_config, magic::UserMagic, BuffType, PlayerState, SessionId, World,
    WorldEvent, WorldProvider,
};
use crate::{
    account::{CharacterPosition, StoreError},
    quest::QuestJournal,
    stats::{Stat, Stats},
    stats_util::stats_from_map,
};
use crystal_shared_proto::item_types::{ItemInfoData, UserItemData};
use rand::Rng;

#[derive(Default)]
pub struct Used {
    pub events: Vec<WorldEvent>,
    pub magic: Option<UserMagic>,
    pub message: Option<&'static str>,
    pub repaired: Option<(u64, u16, u16)>,
    pub refresh: Option<Box<UserItemData>>,
    pub vitals: Option<(i32, i32)>,
    pub from: Option<(i32, i32, i32)>,
}

impl PlayerState {
    pub(super) fn learn(&mut self, spell: u8) -> Option<UserMagic> {
        if !super::skills::job_owns_spell(self.job, spell)
            || self.magics.iter().any(|m| m.spell == spell)
        {
            return None;
        }
        let magic = UserMagic::new(spell);
        self.magics.push(magic.clone());
        Some(magic)
    }

    fn apply_potion(
        &mut self,
        info: &ItemInfoData,
        item: &UserItemData,
        used: &mut Used,
    ) -> Option<Vec<(BuffType, i64, Stats)>> {
        let mut pending = Vec::new();
        let mut base = stats_from_map(&info.stats);
        let hp = base.get(Stat::HP).max(0);
        let mp = base.get(Stat::MP).max(0);
        match info.shape {
            0 if hp > 0 || mp > 0 => {
                self.pot_hp =
                    (i32::from(self.pot_hp).saturating_add(hp)).min(u16::MAX as i32) as u16;
                self.pot_mp =
                    (i32::from(self.pot_mp).saturating_add(mp)).min(u16::MAX as i32) as u16;
            }
            1 if hp > 0 || mp > 0 => {
                self.hp = self
                    .hp
                    .saturating_add(hp)
                    .min(self.stats.total.get(Stat::HP).max(0));
                self.mp = self
                    .mp
                    .saturating_add(mp)
                    .min(self.stats.total.get(Stat::MP).max(0));
                used.vitals = Some((self.hp, self.mp));
            }
            2 if !self.unlock_curse => {
                self.unlock_curse = true;
                used.message = Some("可以卸下一件被诅咒的装备");
            }
            3 if info.durability > 0 => {
                base.add(&stats_from_map(&item.added_stats));
                for (stat, kind) in [
                    (Stat::MaxDC, BuffType::Impact),
                    (Stat::MaxMC, BuffType::Magic),
                    (Stat::MaxSC, BuffType::Taoist),
                    (Stat::AttackSpeed, BuffType::Storm),
                    (Stat::HP, BuffType::HealthAid),
                    (Stat::MP, BuffType::ManaAid),
                    (Stat::MaxAC, BuffType::Defence),
                    (Stat::MaxMAC, BuffType::MagicDefence),
                    (Stat::BagWeight, BuffType::BagWeight),
                ] {
                    if base.get(stat) > 0 {
                        let mut stats = Stats::default();
                        stats.set(stat, base.get(stat));
                        pending.push((kind, i64::from(info.durability) * 60_000, stats));
                    }
                }
                if pending.is_empty() {
                    return None;
                }
            }
            _ => return None, // 1.76 不启用经验、掉率等增益道具。
        }
        Some(pending)
    }
}

fn apply_oil(
    weapon: &mut UserItemData,
    info: &ItemInfoData,
    shape: i16,
    used: &mut Used,
    rng: &mut impl Rng,
) -> Option<()> {
    match shape {
        3 if info.bind & 64 == 0
            && !weapon
                .rental_information
                .as_ref()
                .is_some_and(|r| r.binding_flags & 64 != 0) =>
        {
            let luck = stats_from_map(&weapon.added_stats).get(Stat::Luck);
            if luck >= 7 {
                return None;
            }
            let total = stats_from_map(&info.stats)
                .get(Stat::Luck)
                .saturating_add(luck);
            let new_luck = if luck > -i32::from(setup_config().items.max_luck.max(1))
                && rng.gen_range(0..20) == 0
            {
                used.message = Some("你的武器受到了诅咒");
                luck - 1
            } else if luck <= 0 || rng.gen_range(0..total.saturating_mul(10).max(1)) == 0 {
                used.message = Some("你的武器获得了幸运");
                luck + 1
            } else {
                used.message = Some("祝福油没有生效");
                return Some(());
            };
            weapon
                .added_stats
                .entries
                .retain(|(key, _)| *key != Stat::Luck as u8);
            if new_luck != 0 {
                weapon
                    .added_stats
                    .entries
                    .push((Stat::Luck as u8, new_luck));
            }
            used.refresh = Some(Box::new(weapon.clone()));
        }
        4 | 5 if info.bind & 32 == 0 && weapon.current_dura < weapon.max_dura => {
            if shape == 4 {
                weapon.max_dura -= (weapon.max_dura - weapon.current_dura).min(5_000) / 30;
                weapon.current_dura = weapon
                    .current_dura
                    .saturating_add(5_000)
                    .min(weapon.max_dura);
                used.message = Some("武器已部分修复");
            } else {
                if info.bind & 1024 != 0 {
                    return None;
                }
                weapon.current_dura = weapon.max_dura;
                used.message = Some("武器已完全修复");
            }
            used.repaired = Some((weapon.unique_id, weapon.max_dura, weapon.current_dura));
        }
        _ => return None,
    }
    Some(())
}

impl<P: WorldProvider> World<P> {
    fn scroll_target(
        &mut self,
        sid: SessionId,
        shape: i16,
        bind: impl FnOnce() -> Option<CharacterPosition>,
    ) -> Option<(i32, i32, i32)> {
        let (map, (x, y)) = match shape {
            0 => {
                let b = bind()?;
                let mut rng = rand::thread_rng();
                let target = (0..20).find_map(|_| {
                    let x = b.x.checked_add(rng.gen_range(-100..100))?;
                    let y = b.y.checked_add(rng.gen_range(-100..100))?;
                    self.teleport_target(sid, b.map_index, Some((x, y)))
                })?;
                (b.map_index, target)
            }
            1 => {
                let b = bind()?;
                (
                    b.map_index,
                    self.teleport_target(sid, b.map_index, Some((b.x, b.y)))?,
                )
            }
            2 => {
                let map = self.player_position(sid)?.0;
                (map, self.teleport_target(sid, map, None)?)
            }
            _ => return None,
        };
        Some((map, x, y))
    }

    pub fn use_consumable(
        &mut self,
        sid: SessionId,
        uid: u64,
        bind: impl FnOnce() -> Option<CharacterPosition>,
        commit: impl FnOnce(&PlayerState, &QuestJournal, bool) -> Result<(), StoreError>,
    ) -> Result<Option<Used>, StoreError> {
        let Some(player) = self.players.get(&sid) else {
            return Ok(None);
        };
        if uid == 0 || player.trade_partner.is_some() {
            return Ok(None);
        }
        let Some((slot, item)) = player
            .inventory
            .slots
            .iter()
            .enumerate()
            .find_map(|(i, slot)| {
                slot.as_ref()
                    .filter(|v| v.unique_id == uid && v.count != 0)
                    .map(|v| (i, v))
            })
        else {
            return Ok(None);
        };
        if !self.can_use_item_for_player(sid, item) {
            return Ok(None);
        }
        let Some(info) = self.provider.get_item_info(item.item_index) else {
            return Ok(None);
        };
        let mut used = Used::default();
        let mut buffs = Vec::new();
        let mut next = player.clone();
        if item.count == 1 {
            next.inventory.slots[slot] = None
        } else if let Some(entry) = &mut next.inventory.slots[slot] {
            entry.count -= 1
        }
        match (info.item_type, info.shape) {
            (13, _) => {
                let Some(pending) = next.apply_potion(info, item, &mut used) else {
                    return Ok(None);
                };
                buffs = pending;
            }
            (17, shape @ 0..=2) => {
                used.from = Some((next.map_index, next.x, next.y));
                let Some(dest) = self.scroll_target(sid, shape, bind) else {
                    return Ok(None);
                };
                (next.map_index, next.x, next.y) = dest;
            }
            (17, shape @ 3..=5) => {
                let Some(weapon) = next.equipment.slots.first_mut().and_then(Option::as_mut) else {
                    return Ok(None);
                };
                let Some(weapon_info) = self.provider.get_item_info(weapon.item_index) else {
                    return Ok(None);
                };
                if apply_oil(
                    weapon,
                    weapon_info,
                    shape,
                    &mut used,
                    &mut rand::thread_rng(),
                )
                .is_none()
                {
                    return Ok(None);
                }
            }
            (20, shape) => {
                let Ok(spell) = u8::try_from(shape) else {
                    return Ok(None);
                };
                if self.provider.get_magic_info(spell).is_none() {
                    return Ok(None);
                }
                let Some(magic) = next.learn(spell) else {
                    return Ok(None);
                };
                used.magic = Some(magic);
            }
            _ => return Ok(None),
        }
        commit(&next, &self.quest_journal(sid)?, used.magic.is_some())?;
        self.players.insert(sid, next);
        if used.magic.is_some() {
            self.recompute_player_passives_for_session(sid);
        }
        if let Some(old) = used.from {
            self.finish_teleport(sid, old, &mut used.events)
        }
        if used.refresh.is_some() || used.repaired.is_some() {
            self.recalc_player_equipment_stats(sid)
        }
        for (kind, duration, stats) in buffs {
            self.add_player_buff(sid, kind, duration, stats, Vec::new(), &mut used.events);
        }
        Ok(Some(used))
    }
}
