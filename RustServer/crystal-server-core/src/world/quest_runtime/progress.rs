use super::*;
use crate::world::drop::{DropInfo, DropRewardInfo};

impl<P: WorldProvider> World<P> {
    /// 普攻、技能与召唤物共用击杀进度，只有队内同地图且在视野中的玩家获得计数。
    pub fn apply_quest_kill_for_player(&mut self, sid: SessionId, monster: i32) -> bool {
        let mut updated = false;
        let now = self.current_time_ms();
        for member in self.nearby_party_members(sid) {
            let Some(p) = self.players.get_mut(&member) else {
                continue;
            };
            for progress in p.quests.values_mut().filter(|p| p.need_kill(monster)) {
                let Some(q) = self.provider.get_quest_info(progress.quest_id.0) else {
                    continue;
                };
                progress.process_kill(monster);
                progress.check_completed(q, self.provider.item_infos(), now);
                p.quest_updates.push(QuestUpdate::Update(progress.clone()));
                updated = true;
            }
        }
        updated
    }

    /// Q 掉落由首个仍缺该物品的角色获得，不会进入普通背包或地面交易。
    pub fn grant_quest_drop(&mut self, sid: SessionId, id: i32) -> bool {
        let Some(info) = self.provider.get_item_info(id) else {
            return false;
        };
        let now = self.current_time_ms();
        for member in self.nearby_party_members(sid) {
            let Some(p) = self.players.get_mut(&member) else {
                continue;
            };
            if !p.quests.values().any(|q| q.need_item(id)) {
                continue;
            }
            if bag::give_carry(p, info, 1).is_err() {
                continue;
            }
            for progress in p.quests.values_mut().filter(|p| p.need_item(id)) {
                let Some(q) = self.provider.get_quest_info(progress.quest_id.0) else {
                    continue;
                };
                progress.process_item(&p.quest_inventory);
                progress.check_completed(q, self.provider.item_infos(), now);
                p.quest_updates.push(QuestUpdate::Update(progress.clone()));
            }
            return true;
        }
        false
    }

    pub(crate) fn roll_loot(
        &mut self,
        sid: SessionId,
        drops: &[DropInfo],
        item_rate: i32,
        gold_rate: i32,
    ) -> DropRewardInfo {
        let mut rng = rand::thread_rng();
        let mut total = DropRewardInfo {
            items: Vec::new(),
            gold: 0,
        };
        for d in drops {
            let Some(reward) = d.attempt_drop(self.drop_rate, item_rate, gold_rate, &mut rng)
            else {
                continue;
            };
            if !d.quest_required {
                total.gold = total.gold.saturating_add(reward.gold);
            }
            for id in reward.items {
                let Some(info) = self.provider.get_item_info(id) else {
                    continue;
                };
                if d.quest_required || info.item_type == 34 {
                    self.grant_quest_drop(sid, id);
                } else {
                    total.items.push(id);
                }
            }
        }
        total
    }

    pub fn apply_quest_flag_for_player(
        &mut self,
        sid: SessionId,
        number: i32,
        flags: &[bool],
    ) -> bool {
        let now = self.current_time_ms();
        let Some(p) = self.players.get_mut(&sid) else {
            return false;
        };
        let mut updated = false;
        for progress in p.quests.values_mut().filter(|p| p.need_flag(number)) {
            let Some(q) = self.provider.get_quest_info(progress.quest_id.0) else {
                continue;
            };
            progress.process_flag(flags);
            if !progress.need_flag(number) {
                progress.check_completed(q, self.provider.item_infos(), now);
                p.quest_updates.push(QuestUpdate::Update(progress.clone()));
                updated = true;
            }
        }
        updated
    }
}
