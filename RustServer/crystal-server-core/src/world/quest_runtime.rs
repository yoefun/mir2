//! 接取、交付和放弃共用同一份事务。角色物品与任务包彼此独立，
//! 只有提交成功才会向客户端发送变更。世界层不依赖 Bevy、连接或具体数据库。
use super::{PlayerState, SessionId, World, WorldEvent, WorldProvider};
use crate::{
    account::StoreError,
    item::{create_fresh_user_item, next_item_id},
    quest::{QuestId, QuestInfo, QuestJournal, QuestProgress},
};
use crystal_shared_proto::item_types::{ItemInfoData, UserItemData};

mod bag;
mod journal;
mod progress;

#[derive(Clone, Copy, Debug)]
pub enum QuestAction {
    Accept,
    Finish(i32),
    Abandon,
}

#[derive(Clone, Debug)]
pub enum QuestUpdate {
    Add(QuestProgress),
    Update(QuestProgress),
    Remove(QuestProgress),
    Completed(Vec<i32>),
    Gained(UserItemData),
    Removed(u64, u16),
    Reward(UserItemData),
}

impl<P: WorldProvider> World<P> {
    pub fn drain_quest_updates(&mut self, sid: SessionId) -> Vec<QuestUpdate> {
        self.players
            .get_mut(&sid)
            .map(|p| std::mem::take(&mut p.quest_updates))
            .unwrap_or_default()
    }

    pub fn player_quest_items(&self, sid: SessionId) -> Vec<Option<UserItemData>> {
        self.players
            .get(&sid)
            .map(|p| p.quest_inventory.clone())
            .unwrap_or_default()
    }

    /// 与 PlayerObject.AcceptQuest / FinishQuest 一致，使用实际玩家位置，而非客户端上报的 NPC。
    fn quest_npc_in_range(&self, p: &PlayerState, index: u32) -> bool {
        self.provider.get_npc_info(index as i32).is_some_and(|n| {
            n.map_index == p.map_index
                && n.location_x.abs_diff(p.x) <= 16
                && n.location_y.abs_diff(p.y) <= 16
                && n.visible_to(p)
        })
    }

    pub fn quest_action(
        &mut self,
        sid: SessionId,
        id: i32,
        action: QuestAction,
        commit: impl FnOnce(&PlayerState, &QuestJournal, u32) -> Result<(), StoreError>,
    ) -> Result<Vec<WorldEvent>, &'static str> {
        let q = self.provider.get_quest_info(id).ok_or("此任务未开放")?;
        let p = self.players.get(&sid).ok_or("角色不在线")?;
        if p.dead || p.trade_partner.is_some() {
            return Err("当前无法办理任务");
        }
        let now = self.current_time_ms();
        let mut events = Vec::new();
        let mut gold = 0;
        let mut exp = 0;
        let timer = q.time_limit_seconds;
        let mut next = p.clone();
        match action {
            QuestAction::Accept => {
                if !self.quest_npc_in_range(p, q.npc_index) {
                    return Err("请靠近接取任务的人物");
                }
                if !self.can_player_accept_quest(sid, id) {
                    return Err("未满足接取条件，或已接取过此任务");
                }
                if p.quests.len() >= 20 {
                    return Err("最多同时接取 20 个任务");
                }
                for carry in &q.carry_items {
                    let info = self
                        .provider
                        .get_item_info(carry.item_index)
                        .ok_or("缺少任务物品")?;
                    bag::give_carry(&mut next, info, carry.count)?;
                }
                let mut progress = QuestProgress::new_from_quest(q);
                progress.start_time_ms = Some(now);
                progress.process_item(&next.quest_inventory);
                progress.check_completed(q, self.provider.item_infos(), now);
                next.quest_updates.push(QuestUpdate::Add(progress.clone()));
                next.quests.insert(q.id, progress);
            }
            QuestAction::Finish(selected) => {
                if !self.quest_npc_in_range(p, q.finish_npc_index) {
                    return Err("请靠近交付任务的人物");
                }
                let mut progress = next.quests.remove(&QuestId(id)).ok_or("尚未接取此任务")?;
                progress.process_item(&next.quest_inventory);
                if !progress.check_completed(q, self.provider.item_infos(), now) {
                    return Err("任务目标尚未达成");
                }
                // CFinishQuest.SelectedItemIndex 指向已下发的列表位置，而非数据库索引。
                let choice = if q.select_rewards.is_empty() {
                    if selected != -1 {
                        return Err("该任务没有可选奖励");
                    }
                    None
                } else {
                    Some(
                        q.select_rewards
                            .get(selected as usize)
                            .ok_or("请先选择任务奖励")?,
                    )
                };
                let mut rewards = Vec::new();
                for r in q.fixed_rewards.iter().chain(choice) {
                    let info = self
                        .provider
                        .get_item_info(r.item_index)
                        .ok_or("缺少任务奖励")?;
                    Self::place_rewards(&mut next, info, r.count, &mut rewards)?;
                }
                next.completed_quests.push(id);
                next.quest_updates
                    .push(QuestUpdate::Completed(next.completed_quests.clone()));
                next.quest_updates.push(QuestUpdate::Remove(progress));
                for t in q.carry_items.iter().chain(&q.item_tasks) {
                    bag::take(&mut next, t.item_index, t.count)?;
                }
                next.quest_updates
                    .extend(rewards.into_iter().map(QuestUpdate::Reward));
                self.clean_quest_bag(&mut next);
                gold = q.gold_reward;
                exp = q.exp_reward;
            }
            QuestAction::Abandon => {
                let progress = next.quests.remove(&q.id).ok_or("尚未接取此任务")?;
                next.quest_updates.push(QuestUpdate::Remove(progress));
                self.clean_quest_bag(&mut next);
            }
        }
        // 交付涉及升级，使用和打怪相同的经验表。失败时恢复整份玩家状态和待发通知。
        let original = self.players.insert(sid, next).expect("角色已经检查");
        if gold != 0 {
            events.push(WorldEvent::PlayerGainedGold {
                session_id: sid,
                amount: gold,
            });
        }
        if exp != 0 {
            events.push(WorldEvent::GainExperience {
                session_id: sid,
                amount: exp,
            });
            self.gain_experience_for_session(sid, exp, &mut events);
        }
        let result = self
            .quest_journal(sid)
            .map_err(StoreError::Io)
            .and_then(|journal| commit(&self.players[&sid], &journal, gold));
        if let Err(e) = result {
            self.players.insert(sid, original);
            tracing::warn!(?e, id, sid, "任务存档失败，已回滚");
            return Err("无法保存任务，未扣除物品，请稍后重试");
        }
        if timer > 0 {
            let key = format!("Quest-{id}");
            match action {
                QuestAction::Accept => self.set_player_timer(sid, &key, timer, 1),
                _ => self.expire_player_timer(sid, &key),
            }
        }
        Ok(events)
    }
}
