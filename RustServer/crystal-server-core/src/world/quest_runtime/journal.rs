use super::*;
use crate::{
    item::{decode_item_slots, encode_item_slots, QUEST_INVENTORY_SIZE},
    quest::SavedQuest,
};
use std::io;

impl<P: WorldProvider> World<P> {
    pub fn quest_journal(&self, sid: SessionId) -> io::Result<QuestJournal> {
        let p = self
            .players
            .get(&sid)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到角色"))?;
        let mut active = p.inactive_quests.clone();
        let now = self.current_time_ms();
        active.extend(p.quests.values().map(|q| {
            SavedQuest {
                id: q.quest_id.0,
                elapsed_ms: now.saturating_sub(q.start_time_ms.unwrap_or(now)).max(0),
                kills: q
                    .kill_tasks
                    .iter()
                    .map(|k| (k.monster_index, k.count))
                    .collect(),
                flags: q
                    .flag_tasks
                    .iter()
                    .filter(|t| t.state)
                    .map(|t| t.number)
                    .collect(),
            }
        }));
        active.sort_unstable_by_key(|q| q.id);
        Ok(QuestJournal {
            completed: p.completed_quests.clone(),
            active,
            bag: encode_item_slots(&p.quest_inventory)?,
        })
    }

    pub fn restore_quests(
        &mut self,
        sid: SessionId,
        journal: QuestJournal,
        bag: Vec<Option<UserItemData>>,
    ) {
        let now = self.current_time_ms();
        let Some(p) = self.players.get_mut(&sid) else {
            return;
        };
        p.quest_inventory = bag;
        p.completed_quests = journal.completed;
        p.quests.clear();
        p.quest_updates.clear();
        p.inactive_quests.clear();
        for saved in journal.active {
            if p.completed_quests.contains(&saved.id) {
                continue;
            }
            let Some(q) = self.provider.get_quest_info(saved.id) else {
                p.inactive_quests.push(saved);
                continue;
            };
            let mut progress = QuestProgress::new_from_quest(q);
            progress.start_time_ms = Some(now.saturating_sub(saved.elapsed_ms.max(0)));
            for task in &mut progress.kill_tasks {
                if let Some((_, n)) = saved.kills.iter().find(|(m, _)| *m == task.monster_index) {
                    task.count = (*n).clamp(0, task.required_count);
                }
            }
            for flag in &mut progress.flag_tasks {
                flag.state = saved.flags.contains(&flag.number);
            }
            progress.process_item(&p.quest_inventory);
            progress.check_completed(q, self.provider.item_infos(), now);
            p.quests.insert(q.id, progress);
        }
    }
}

impl QuestJournal {
    /// 登录成功前先验证存档，遇到截断的物品不能以空背包覆盖。
    pub fn decode_bag(&mut self) -> io::Result<Vec<Option<UserItemData>>> {
        if self.bag.is_empty() {
            return Ok(vec![None; QUEST_INVENTORY_SIZE]);
        }
        if self.bag.len() != QUEST_INVENTORY_SIZE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "任务包长度错误"));
        }
        decode_item_slots(std::mem::take(&mut self.bag))
    }
}
