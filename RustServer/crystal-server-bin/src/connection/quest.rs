//! NPC 索引在出包时转换为运行时对象号。任务包与普通物品使用不同的消息。
use super::{npc_object_id, LoginConnection, Stage};
use crystal_server_core::{
    account::{CharacterAssets, StoreError},
    world::{
        npc::NpcInfo,
        quest_runtime::{QuestAction, QuestUpdate},
        WorldProvider,
    },
};
use crystal_shared_proto::{
    login::{CAbandonQuest, CAcceptQuest, CFinishQuest, CShareQuest},
    quest::{SChangeQuest, SCompleteQuest, SDeleteQuestItem, SGainedQuestItem, SNewQuestInfo},
    user::{SGainedItem, SUserSlotsRefresh},
};
use std::io;

impl LoginConnection {
    pub(super) fn quest_info(&self, id: i32, out: &mut Vec<Vec<u8>>) {
        let Some(mut q) = self.world_db.get_quest_info(id).cloned() else {
            return;
        };
        q.npc_index = npc_object_id(q.npc_index as i32);
        q.finish_npc_index = npc_object_id(q.finish_npc_index as i32);
        if let Ok(packet) = q
            .encode_client_info_bytes(&self.world_db.item_infos)
            .and_then(|quest_bytes| SNewQuestInfo { quest_bytes }.encode())
        {
            out.push(Self::encode_raw(packet));
        }
    }

    pub(super) fn npc_quest_ids(&self, npc: &NpcInfo, out: &mut Vec<Vec<u8>>) -> Vec<i32> {
        let mut ids = npc.collect_quest_indexes.clone();
        for &id in &npc.finish_quest_indexes {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for &id in &ids {
            self.quest_info(id, out);
        }
        ids
    }

    pub(super) fn flush_quest_updates(&self, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let (now, updates) = {
            let mut world = self.world.lock().unwrap();
            (
                world.current_time_ms(),
                world.drain_quest_updates(self.session_id),
            )
        };
        let mut refresh = false;
        for update in updates {
            use QuestUpdate::*;
            let packet = match &update {
                Completed(ids) => SCompleteQuest {
                    completed_quests: ids.clone(),
                }
                .encode(),
                Add(progress) | Update(progress) | Remove(progress) => {
                    let state = match update {
                        Add(_) => 0,
                        Update(_) => 1,
                        _ => 2,
                    };
                    progress
                        .to_client_progress_bytes(now)
                        .and_then(|quest_bytes| {
                            SChangeQuest {
                                quest_bytes,
                                quest_state: state,
                                track_quest: state == 0,
                            }
                            .encode()
                        })
                }
                Gained(i) => i
                    .encode_to_bytes()
                    .and_then(|item_bytes| SGainedQuestItem { item_bytes }.encode()),
                Removed(uid, count) => SDeleteQuestItem {
                    unique_id: *uid,
                    count: *count,
                }
                .encode(),
                Reward(i) => {
                    refresh = true;
                    SGainedItem::from_user_item(i).and_then(|p| p.encode())
                }
            };
            match packet {
                Ok(pkt) => out.push(Self::encode_raw(pkt)),
                Err(e) => tracing::warn!(?e, "无法编码任务消息"),
            }
        }
        if refresh {
            self.refresh_bag(out);
        }
    }

    pub(super) fn refresh_bag(&self, out: &mut Vec<Vec<u8>>) {
        let items = self.world.lock().unwrap().player_items(self.session_id);
        if let Some((inventory, equipment)) = items {
            let packet = SUserSlotsRefresh {
                inventory: inventory.slots,
                equipment: equipment.slots,
            };
            if let Ok(raw) = packet.encode() {
                out.push(Self::encode_raw(raw));
            }
        }
    }

    fn change_quest(&mut self, id: i32, action: QuestAction, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let (Some(account), Some(index), Some(mut stats)) = (
            self.account_id.clone(),
            self.current_char_index,
            self.current_stats.clone(),
        ) else {
            return;
        };
        let result = self.world.lock().unwrap().quest_action(
            self.session_id,
            id,
            action,
            |p, journal, gold| {
                stats.gold = i64::from(
                    u32::try_from(stats.gold)
                        .ok()
                        .and_then(|g| g.checked_add(gold))
                        .ok_or_else(|| {
                            StoreError::Io(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "持有金币超过上限",
                            ))
                        })?,
                );
                if p.character_index != index {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "角色已切换").into());
                }
                let assets = CharacterAssets::snapshot(account, stats, p);
                self.store.save_progress(&assets, p.level, journal)
            },
        );
        match result {
            Err(reason) => self.send_system_chat(reason, out),
            Ok(events) => {
                self.flush_quest_updates(out);
                self.handle_world_events(events, out);
            }
        }
    }

    pub(crate) fn handle_accept_quest(&mut self, msg: CAcceptQuest, out: &mut Vec<Vec<u8>>) {
        if !self
            .world_db
            .get_quest_info(msg.quest_index)
            .is_some_and(|q| msg.npc_index == npc_object_id(q.npc_index as i32))
        {
            return;
        }
        self.change_quest(msg.quest_index, QuestAction::Accept, out);
    }
    pub(crate) fn handle_finish_quest(&mut self, msg: CFinishQuest, out: &mut Vec<Vec<u8>>) {
        self.change_quest(
            msg.quest_index,
            QuestAction::Finish(msg.selected_item_index),
            out,
        );
    }
    pub(crate) fn handle_abandon_quest(&mut self, msg: CAbandonQuest, out: &mut Vec<Vec<u8>>) {
        self.change_quest(msg.quest_index, QuestAction::Abandon, out);
    }
    pub(crate) fn handle_share_quest(&mut self, msg: CShareQuest, out: &mut Vec<Vec<u8>>) {
        // 经典版在阶段分发中屏蔽任务分享，保留协议处理供对照。
        let mut events = Vec::new();
        self.world.lock().unwrap().share_quest_with_party(
            self.session_id,
            msg.quest_index,
            &mut events,
        );
        self.handle_world_events(events, out);
    }
}
