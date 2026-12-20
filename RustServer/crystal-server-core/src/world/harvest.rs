//! 对照 PlayerObject.Harvest、HarvestMonster.Harvest 和 Deer。只有死亡后的可采集怪物保留奖励状态。
use super::{SessionId, World, WorldEvent, WorldProvider};
use crate::{
    item::{create_fresh_user_item, next_item_id},
    stats::Stat,
};
use crystal_game_model::{classic::HARVEST_DELAY_MS, Position};
use crystal_shared_proto::item_types::UserItemData;
use rand::Rng;

#[derive(Debug, Clone)]
pub(super) struct Carcass {
    owner: Option<String>,
    remaining: u8,
    quality: u16,
    loot: Vec<Reward>,
}

#[derive(Debug, Clone)]
enum Reward {
    Quest(i32),
    Item(UserItemData),
}

impl<P: WorldProvider> World<P> {
    /// 可采集怪物在采集时发放奖励。尸体与怪物使用相同生命周期，不允许采集后重掷。
    pub(super) fn prepare_harvest(
        &mut self,
        id: u64,
        monster: i32,
        killer: Option<SessionId>,
    ) -> bool {
        let Some(info) = self.provider.get_monster_info(monster) else {
            return false;
        };
        if !matches!(info.ai, 1 | 2 | 4 | 5 | 7 | 9 | 28) {
            return false;
        }
        if self.carcasses.contains_key(&id) {
            return true;
        }
        let (remaining, quality) = if info.ai == 2 {
            let quality = if self.skill_rng.gen_ratio(1, 7) {
                self.skill_rng.gen_range(0..8) * 2000
            } else {
                self.skill_rng.gen_range(0..4) * 1000
            };
            (5, quality)
        } else {
            (2, 0)
        };
        self.carcasses.insert(
            id,
            Carcass {
                owner: killer
                    .and_then(|sid| self.players.get(&sid))
                    .map(|p| p.name.clone()),
                remaining,
                quality,
                loot: Vec::new(),
            },
        );
        true
    }

    fn harvest_rewards(&mut self, sid: SessionId, monster: i32, carcass: &mut Carcass) {
        let Some(info) = self.provider.get_monster_info(monster) else {
            return;
        };
        let party = self.nearby_party_members(sid);
        let (item_rate, gold_rate) = carcass
            .owner
            .as_ref()
            .and_then(|name| self.players.values().find(|p| &p.name == name))
            .map(|p| {
                (
                    p.stats.total.get(Stat::ItemDropRatePercent),
                    p.stats.total.get(Stat::GoldDropRatePercent),
                )
            })
            .unwrap_or_default();
        for drop in &info.drops {
            let Some(reward) =
                drop.attempt_drop(self.drop_rate, item_rate, gold_rate, &mut self.skill_rng)
            else {
                continue;
            };
            for index in reward.items {
                let Some(item) = self.provider.get_item_info(index) else {
                    continue;
                };
                if drop.quest_required || item.item_type == 34 {
                    if party
                        .iter()
                        .filter_map(|s| self.players.get(s))
                        .any(|p| p.quests.values().any(|q| q.need_item(index)))
                    {
                        carcass.loot.push(Reward::Quest(index));
                    }
                    continue;
                }
                let mut loot = create_fresh_user_item(item, next_item_id(), 1);
                if item.durability > 0 {
                    let initial = self.skill_rng.gen_range(0..item.durability);
                    loot.current_dura = initial.saturating_add(1000).min(item.durability);
                }
                if item.item_type == 15 {
                    loot.current_dura = loot.current_dura.saturating_add(carcass.quality);
                }
                carcass.loot.push(Reward::Item(loot));
            }
        }
    }

    pub(super) fn harvest(
        &mut self,
        session_id: SessionId,
        direction: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get_mut(&session_id) else {
            return;
        };
        let map_index = p.map_index;
        let (x, y) = (p.x, p.y);
        let can_move = direction < 8 && p.can_move_at(self.time_ms);
        if can_move {
            p.direction = direction;
            p.next_action_time_ms = self.time_ms.saturating_add(HARVEST_DELAY_MS as i64);
        }
        events.push(WorldEvent::UserLocation {
            session_id,
            map_index,
            x,
            y,
            direction: p.direction,
        });
        if !can_move {
            return;
        }
        events.push(WorldEvent::ObjectHarvest {
            object_id: session_id,
            map_index,
            x,
            y,
            direction,
            completed: false,
        });
        let Some(front) = (Position { x, y }).step(direction) else {
            return;
        };
        let Some(map) = self.get_or_load_map(map_index) else {
            return;
        };
        let Some(monsters) = self.monsters.get(&map_index) else {
            return;
        };
        let party = self.nearby_party_members(session_id);
        let mut denied = false;
        // 正前方优先，外圈从上到下、从左到右。重叠时每次只处理一具尸体。
        let found = monsters
            .iter()
            .filter(|m| {
                m.dead
                    && !m.harvested
                    && m.dead_until_ms > self.time_ms
                    && m.x.abs_diff(front.x) <= 1
                    && m.y.abs_diff(front.y) <= 1
                    && map.valid_point(m.x, m.y)
            })
            .filter(|m| {
                let Some(c) = self.carcasses.get(&m.id) else {
                    return false;
                };
                if let Some(owner) = &c.owner {
                    if !party
                        .iter()
                        .filter_map(|s| self.players.get(s))
                        .any(|p| &p.name == owner)
                    {
                        denied = true;
                        return false;
                    }
                }
                true
            })
            .min_by_key(|m| (m.x != front.x || m.y != front.y, m.y, m.x))
            .map(|m| (m.id, m.monster_index, m.x, m.y, m.direction));
        let tell = |text: &str| WorldEvent::PartySystemMessage {
            session_id,
            message: text.into(),
        };
        let Some((id, index, x, y, direction)) = found else {
            if denied {
                events.push(tell("附近的猎物不属于你。"));
            }
            return;
        };
        let Some(mut corpse) = self.carcasses.remove(&id) else {
            return;
        };
        if corpse.remaining > 0 {
            corpse.remaining -= 1;
            if corpse.remaining == 0 {
                self.harvest_rewards(session_id, index, &mut corpse);
                if corpse.loot.is_empty() {
                    events.push(tell("什么也没有找到。"));
                }
            }
        } else {
            for i in (0..corpse.loot.len()).rev() {
                match &corpse.loot[i] {
                    Reward::Quest(id) => {
                        self.grant_quest_drop(session_id, *id);
                    }
                    Reward::Item(item) => {
                        let Some(info) = self.provider.get_item_info(item.item_index) else {
                            continue;
                        };
                        let Some(p) = self.players.get_mut(&session_id) else {
                            continue;
                        };
                        if Self::insert_goods(&mut p.inventory, info, item.clone()).is_err() {
                            continue;
                        }
                        events.push(WorldEvent::PlayerGainedItem {
                            session_id,
                            item: item.clone(),
                        });
                    }
                }
                corpse.loot.remove(i);
            }
            if !corpse.loot.is_empty() {
                events.push(tell("背包已满，腾出位置后可继续采集。"));
            }
        }
        if corpse.remaining > 0 || !corpse.loot.is_empty() {
            self.carcasses.insert(id, corpse);
        } else {
            if let Some(m) = self
                .monsters
                .get_mut(&map_index)
                .and_then(|ms| ms.iter_mut().find(|m| m.id == id))
            {
                m.harvested = true;
            }
            events.push(WorldEvent::ObjectHarvest {
                object_id: id as u32,
                map_index,
                x,
                y,
                direction,
                completed: true,
            });
        }
    }
}
