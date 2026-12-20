//! 战斗耐久和魔法盾寿命。按唯一物品编号通知持有者，装备损坏时才刷新整套属性。
use crate::{
    stats::Stat,
    world::{BuffType, SessionId, World, WorldEvent, WorldProvider},
};
use rand::Rng;

impl<P: WorldProvider> World<P> {
    pub(super) fn wear_equipment(
        &mut self,
        sid: SessionId,
        weapon: bool,
        events: &mut Vec<WorldEvent>,
    ) {
        self.damage_equipment(sid, weapon, None, events);
    }

    pub(crate) fn wear_pick(&mut self, sid: SessionId, amount: i32, events: &mut Vec<WorldEvent>) {
        self.damage_equipment(sid, true, Some(amount), events);
    }

    fn damage_equipment(
        &mut self,
        sid: SessionId,
        weapon: bool,
        wear: Option<i32>,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(player) = self.players.get_mut(&sid) else {
            return;
        };
        const NO_DURA_LOSS: i16 = 0x0400;
        if player.equipment.slots.iter().flatten().any(|item| {
            self.provider
                .get_item_info(item.item_index)
                .is_some_and(|i| i.unique & NO_DURA_LOSS != 0)
        }) {
            return;
        }
        let mut broken = false;
        for (slot, item) in player.equipment.slots.iter_mut().enumerate() {
            if weapon != (slot == 0) {
                continue;
            }
            let Some(item) = item.as_mut().filter(|i| i.current_dura > 0) else {
                continue;
            };
            let Some(info) = self.provider.get_item_info(item.item_index) else {
                continue;
            };
            if info.item_type == 8 || info.durability == 0 {
                continue;
            }
            let strong = info
                .stats
                .entries
                .iter()
                .chain(&item.added_stats.entries)
                .filter(|(k, _)| *k == Stat::Strong as u8)
                .fold(0i32, |sum, (_, v)| sum.saturating_add(*v))
                .max(0);
            // Random.Next(1) + 1 总是 1，Random.Next(4) + 1 范围为 1..=4。
            let base = if weapon {
                wear.unwrap_or_else(|| rand::thread_rng().gen_range(1..=4))
            } else {
                1
            };
            item.current_dura = item
                .current_dura
                .saturating_sub((base - strong).max(1) as u16);
            broken |= item.current_dura == 0;
            events.push(WorldEvent::DurabilityChanged {
                session_id: sid,
                unique_id: item.unique_id,
                current_dura: item.current_dura,
            });
        }
        if broken {
            self.recalc_player_equipment_stats(sid);
        }
    }

    pub(super) fn wear_shield(
        &mut self,
        sid: SessionId,
        damage: i32,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(player) = self.players.get_mut(&sid) else {
            return;
        };
        let Some(index) = player
            .active_buffs
            .iter()
            .position(|b| b.buff_type == BuffType::MagicShield && !b.infinite)
        else {
            return;
        };
        let shield = &mut player.active_buffs[index];
        shield.expire_time_ms = shield
            .expire_time_ms
            .saturating_sub(i64::from(damage.max(0)) * 60);
        if shield.expire_time_ms <= self.time_ms {
            player.active_buffs.remove(index);
            player.refresh_buffs();
            events.push(WorldEvent::RemoveBuff {
                session_id: sid,
                buff_type: BuffType::MagicShield as u8,
            });
        } else {
            let mut update = shield.clone();
            update.expire_time_ms = shield.expire_time_ms.saturating_sub(self.time_ms);
            let mut buff_bytes = Vec::new();
            update.encode(&mut buff_bytes, sid);
            events.push(WorldEvent::AddBuff {
                session_id: sid,
                buff_bytes,
            });
        }
    }
}
