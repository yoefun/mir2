//! NPCObject.Process / CheckVisible。角色、任务和服务共用同一套可见性条件。
use super::NpcInfo;
use crate::world::{PlayerState, SessionId, World, WorldProvider};
use chrono::{Datelike, Local, Timelike};
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct When {
    minute: u16,
    weekday: &'static str,
}
impl When {
    fn now() -> Self {
        const DAYS: [&str; 7] = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        let now = Local::now();
        Self {
            minute: (now.hour() * 60 + now.minute()) as u16,
            weekday: DAYS[now.weekday().num_days_from_monday() as usize],
        }
    }
}
impl NpcInfo {
    fn scheduled(&self) -> bool {
        self.time_visible || !self.day_of_week.is_empty()
    }
    fn active(&self, time: When) -> bool {
        if !self.day_of_week.is_empty() && !self.day_of_week.eq_ignore_ascii_case(time.weekday) {
            return false;
        }
        if !self.time_visible {
            return true;
        }
        let start = u16::from(self.hour_start) * 60 + u16::from(self.minute_start);
        let end = u16::from(self.hour_end) * 60 + u16::from(self.minute_end);
        (start..end).contains(&time.minute)
    }
    fn permitted(&self, p: &PlayerState) -> bool {
        let class = match p.job.as_u8() {
            0 => "Warrior",
            1 => "Wizard",
            2 => "Taoist",
            _ => return false,
        };
        (self.min_lev <= 0 || i32::from(p.level) >= i32::from(self.min_lev))
            && (self.max_lev <= 0 || i32::from(p.level) <= i32::from(self.max_lev))
            && (self.class_required.is_empty() || self.class_required.eq_ignore_ascii_case(class))
            && (self.flag_needed == 0
                || p.quests.values().any(|q| {
                    q.flag_tasks
                        .iter()
                        .any(|t| t.number == self.flag_needed && t.state)
                }))
    }

    pub(crate) fn visible_to(&self, p: &PlayerState) -> bool {
        self.permitted(p) && (!self.scheduled() || self.active(When::now()))
    }
}

/// 地图内只扫描本图的 NPC。位置索引只存放静态数据的下标，不复制 NPC 或任务表。
#[derive(Clone, Debug, Default)]
pub(crate) struct NpcIndex {
    by_map: HashMap<i32, Vec<usize>>,
    tiles: HashMap<(i32, i32, i32), Vec<usize>>,
}

impl NpcIndex {
    pub fn new(list: &[NpcInfo]) -> Self {
        let mut index = Self::default();
        for (i, n) in list.iter().enumerate() {
            index.by_map.entry(n.map_index).or_default().push(i);
            index
                .tiles
                .entry((n.map_index, n.location_x, n.location_y))
                .or_default()
                .push(i);
        }
        index
    }
    pub fn blocked(&self, npcs: &[NpcInfo], point: (i32, i32, i32)) -> bool {
        self.tiles.get(&point).into_iter().flatten().any(|&i| {
            let npc = &npcs[i];
            !npc.scheduled() || npc.active(When::now())
        })
    }
}

impl<P: WorldProvider> World<P> {
    pub fn can_see_npc(&self, sid: SessionId, npc: &NpcInfo, range: u32) -> bool {
        self.players.get(&sid).is_some_and(|p| {
            p.map_index == npc.map_index
                && npc.location_x.abs_diff(p.x) <= range
                && npc.location_y.abs_diff(p.y) <= range
                && npc.visible_to(p)
        })
    }

    pub fn npc_indices_in_view(&self, sid: SessionId, range: u32) -> Vec<usize> {
        let Some(p) = self.players.get(&sid) else {
            return vec![];
        };
        let mut time = None;
        self.npc_index
            .by_map
            .get(&p.map_index)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&i| {
                let n = &self.provider.npc_infos()[i];
                n.location_x.abs_diff(p.x) <= range
                    && n.location_y.abs_diff(p.y) <= range
                    && n.permitted(p)
                    && (!n.scheduled() || n.active(*time.get_or_insert_with(When::now)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn travelling_merchant_start_inclusive_end_exclusive_and_weekday() {
        let npc = NpcInfo {
            time_visible: true,
            hour_start: 7,
            minute_start: 30,
            hour_end: 8,
            minute_end: 30,
            day_of_week: "Monday".into(),
            ..Default::default()
        };
        let monday = |minute| {
            npc.active(When {
                minute,
                weekday: "Monday",
            })
        };
        assert!(!monday(449) && monday(450) && monday(509) && !monday(510));
        assert!(!npc.active(When {
            minute: 450,
            weekday: "Sunday"
        }));
    }
}
