//! 只解码服务器的任务定义和变化。奖励的选项是有序列表，原始 ItemIndex 保持不变。
use super::{items::list_len, *};
use crystal_game_model::locale::{display, quest_line, Kind};
use crystal_shared_proto::{
    io::{read_bool, read_i32_le, read_string, read_u16_le, read_u32_le},
    item_types::{ItemInfoData, UserItemData},
    quest::*,
};
use std::io::Read;

#[derive(Debug, Default)]
pub struct Quest {
    pub npc: u32,
    pub finish_npc: u32,
    pub title: String,
    pub detail: Vec<String>,
    pub tasks: Vec<String>,
    pub on_return: Vec<String>,
    pub on_complete: Vec<String>,
    pub min_level: i32,
    pub max_level: i32,
    pub required: i32,
    pub jobs: u8,
    pub exp: u32,
    pub gold: u32,
    pub fixed: Vec<(i32, u16)>,
    pub select: Vec<(i32, u16)>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "任务数据格式错误")
}

fn strings(r: &mut &[u8]) -> io::Result<Vec<String>> {
    (0..list_len(r, 512)?).map(|_| read_string(r)).collect()
}

fn lines(r: &mut &[u8], id: i32, kind: &'static str) -> io::Result<Vec<String>> {
    Ok(strings(r)?
        .into_iter()
        .enumerate()
        .map(|(i, s)| quest_line(id, kind, i, &s))
        .collect())
}

fn rewards(r: &mut &[u8]) -> io::Result<Vec<(i32, u16)>> {
    (0..list_len(r, 64)?)
        .map(|_| {
            let item = ItemInfoData::decode(r)?;
            Ok((item.index, read_u16_le(r)?))
        })
        .collect()
}

impl Quest {
    fn read(mut b: &[u8]) -> io::Result<(i32, Self)> {
        let id = read_i32_le(&mut b)?;
        let npc = read_u32_le(&mut b)?;
        let title = display(Kind::Quest, id, &read_string(&mut b)?).to_owned();
        let _group = read_string(&mut b)?;
        let detail = lines(&mut b, id, "Description")?;
        let tasks = lines(&mut b, id, "TaskDescription")?;
        let on_return = lines(&mut b, id, "ReturnDescription")?;
        let on_complete = lines(&mut b, id, "CompletionDescription")?;
        let min_level = read_i32_le(&mut b)?;
        let max_level = read_i32_le(&mut b)?;
        let required = read_i32_le(&mut b)?;
        let mut bytes = [0u8; 2];
        b.read_exact(&mut bytes)?;
        let [jobs, _kind] = bytes;
        let _seconds = read_i32_le(&mut b)?;
        let gold = read_u32_le(&mut b)?;
        let exp = read_u32_le(&mut b)?;
        let _credit = read_u32_le(&mut b)?;
        let fixed = rewards(&mut b)?;
        let select = rewards(&mut b)?;
        let finish_npc = read_u32_le(&mut b)?;
        if !b.is_empty() {
            return Err(invalid());
        }
        Ok((
            id,
            Self {
                npc,
                finish_npc,
                title,
                detail,
                tasks,
                on_return,
                on_complete,
                min_level,
                max_level,
                required,
                jobs,
                exp,
                gold,
                fixed,
                select,
            },
        ))
    }
}

impl Play {
    pub fn quest_visible(&self, id: i32) -> bool {
        let (Some(user), Some(q)) = (&self.user, self.social.quests.get(&id)) else {
            return false;
        };
        if self.social.completed.contains(&id) {
            return false;
        }
        if self.social.active.contains_key(&id) {
            return true;
        }
        (q.min_level..=q.max_level).contains(&i32::from(user.level))
            && user.class < 3
            && q.jobs & (1 << user.class) != 0
            && (q.required == 0 || self.social.completed.contains(&q.required))
            && self.nearby.contains_key(&q.npc)
    }

    pub(super) fn apply_quests(&mut self, id: Id, b: &[u8]) -> io::Result<bool> {
        match id {
            Id::NewQuestInfo => {
                let (id, definition) = Quest::read(b)?;
                self.social.quests.insert(id, definition);
            }
            Id::ChangeQuest => {
                let q = SChangeQuest::decode(b)?;
                let mut r = q.quest_bytes.as_slice();
                let id = read_i32_le(&mut r)?;
                let tasks = strings(&mut r)?;
                let _taken = read_bool(&mut r)?;
                let done = read_bool(&mut r)?;
                let _new = read_bool(&mut r)?;
                if !r.is_empty() || q.quest_state > 2 {
                    return Err(invalid());
                }
                self.social.ready.remove(&id);
                if q.quest_state == 2 {
                    self.social.active.remove(&id);
                } else {
                    if done {
                        self.social.ready.insert(id);
                    }
                    self.social.active.insert(id, tasks);
                }
            }
            Id::CompleteQuest => {
                self.social.completed = SCompleteQuest::decode(b)?.completed_quests
            }
            Id::GainedQuestItem => {
                let mut incoming = UserItemData::decode_from_bytes(b)?;
                let max = self
                    .bag
                    .info
                    .get(&incoming.item_index)
                    .map_or(1, |i| i.stack_size.max(1));
                let Some(user) = &mut self.user else {
                    return Ok(true);
                };
                let slots = &mut user.quest_inventory;
                if incoming.count == 0
                    || slots
                        .iter()
                        .flatten()
                        .any(|i| i.unique_id == incoming.unique_id)
                {
                    return Err(invalid());
                }
                for old in slots
                    .iter_mut()
                    .flatten()
                    .filter(|i| i.item_index == incoming.item_index)
                {
                    let add = incoming.count.min(max.saturating_sub(old.count));
                    old.count += add;
                    incoming.count -= add;
                    if incoming.count == 0 {
                        break;
                    }
                }
                if incoming.count > 0 {
                    *slots.iter_mut().find(|s| s.is_none()).ok_or_else(invalid)? = Some(incoming);
                }
            }
            Id::DeleteQuestItem => {
                let msg = SDeleteQuestItem::decode(b)?;
                if let Some(user) = self.user.as_mut() {
                    for slot in &mut user.quest_inventory {
                        if let Some(item) = slot.as_mut().filter(|i| i.unique_id == msg.unique_id) {
                            item.count = item.count.saturating_sub(msg.count);
                            if item.count == 0 {
                                *slot = None;
                            }
                            break;
                        }
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
