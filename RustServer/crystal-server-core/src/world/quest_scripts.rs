//! 对应 QuestInfo.LoadInfo 与 NPCScript.ParseQuests。MirDB 只保存元数据。
//! 在转成联机包时再将静态 NPC 索引换成当前世界的 ObjectID。
use super::{
    npc_script::{expand_script, script_path},
    WorldDatabase,
};
use crate::{
    quest::{QuestInfo, QuestType},
    quest_text::{parse_quest_text, QuestTextData},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

impl QuestInfo {
    fn apply_text(&mut self, data: QuestTextData) {
        self.description = data.description;
        self.task_description = data.task_description;
        self.return_description = data.return_description;
        self.completion_description = data.completion_description;
        self.carry_items = data.carry_items;
        self.kill_tasks = data.kill_tasks;
        self.item_tasks = data.item_tasks;
        self.flag_tasks = data.flag_tasks;
        self.fixed_rewards = data.fixed_rewards;
        self.select_rewards = data.select_rewards;
        self.exp_reward = data.exp_reward;
        self.gold_reward = data.gold_reward;
        self.credit_reward = data.credit_reward;
        use crystal_game_model::locale::quest_line;
        let id = self.id.0;
        for (field, list) in [
            ("Description", &mut self.description),
            ("TaskDescription", &mut self.task_description),
            ("ReturnDescription", &mut self.return_description),
            ("CompletionDescription", &mut self.completion_description),
        ] {
            for (index, line) in list.iter_mut().enumerate() {
                *line = quest_line(id, field, index, line);
            }
        }
        for flag in &mut self.flag_tasks {
            flag.message = crystal_game_model::locale::quest_flag(id, flag.number, &flag.message).to_owned();
        }
        for (field, line) in [
            ("KillMessage", &mut self.kill_message),
            ("ItemMessage", &mut self.item_message),
            ("FlagMessage", &mut self.flag_message),
        ] {
            *line = quest_line(id, field, 0, line);
        }
    }
}

impl WorldDatabase {
    /// 先解析完整源表，后在 apply_classic_rules 中裁剪。按名称查找允许换序导出。
    pub fn load_quest_scripts(&mut self, envir: &Path) -> Vec<String> {
        let mut issues = Vec::new();
        let items: HashMap<_, _> = self
            .item_infos
            .iter()
            .map(|i| (i.name.to_ascii_lowercase(), i.index))
            .collect();
        let monsters: HashMap<_, _> = self
            .monster_infos
            .iter()
            .map(|i| (i.name.to_ascii_lowercase(), i.index))
            .collect();
        // Jev 牛魔寺庙任务仍使用旧简称，保留 MirDB 的正式名称和怪物编号。
        let mut monsters = monsters;
        if let Some(&index) = monsters.get("electricminotaur") {
            monsters.entry("elecminotaur".into()).or_insert(index);
        }
        let quest_dir = envir.join("Quests");
        for quest in &mut self.quest_infos {
            let result = script_path(&quest_dir, &quest.file_name).and_then(|path| {
                parse_quest_text(
                    &path,
                    quest.id.0,
                    &|name| items.get(&name.to_ascii_lowercase()).copied(),
                    &|name| monsters.get(&name.to_ascii_lowercase()).copied(),
                    None,
                    true,
                )
            });
            quest.npc_index = 0;
            quest.finish_npc_index = 0;
            match result {
                Ok(mut data) => {
                    use crystal_game_model::locale::{display, Kind};
                    for task in &mut data.kill_tasks {
                        if let Some(m) = self
                            .monster_infos
                            .iter()
                            .find(|m| m.index == task.monster_index)
                        {
                            task.message = display(Kind::Monster, m.index, &m.name).to_string();
                        }
                    }
                    quest.apply_text(data);
                }
                Err(e) => {
                    // 原表可能会热加载，不能沿用上次脚本的奖励。
                    quest.apply_text(QuestTextData::default());
                    issues.push(format!("Quests/{}  {e}", quest.file_name));
                }
            }
        }
        let npc_dir = envir.join("NPCs");
        self.npc_books.clear();
        for npc in &mut self.npc_infos {
            let result =
                script_path(&npc_dir, &npc.file_name).and_then(|path| expand_script(&path, envir));
            let lines = match result {
                Ok(lines) => lines,
                Err(e) => {
                    issues.push(format!("NPCs/{}  {e}", npc.file_name));
                    continue;
                }
            };
            let book = super::npc_script::Book::parse(&npc.file_name, &lines);
            self.npc_books.insert(npc.index, std::sync::Arc::new(book));
            let mut in_quests = false;
            for row in &lines {
                let value = row.trim();
                if value.starts_with('[') {
                    in_quests = value.eq_ignore_ascii_case("[QUESTS]");
                    continue;
                }
                if !in_quests {
                    continue;
                }
                let Ok(index) = value.parse::<i32>() else {
                    continue;
                };
                let Some(id) = index.checked_abs().filter(|&id| id != 0) else {
                    continue;
                };
                let list = if index > 0 {
                    &mut npc.collect_quest_indexes
                } else {
                    &mut npc.finish_quest_indexes
                };
                if !list.contains(&id) {
                    list.push(id);
                }
            }
        }
        issues
    }

    pub fn obtainable_items(&self, spawns: &HashSet<i32>) -> HashSet<i32> {
        fn gather(items: &mut HashSet<i32>, drops: &[super::drop::DropInfo]) {
            for drop in drops {
                if let Some(index) = drop.item_index {
                    items.insert(index);
                }
                if let Some(group) = &drop.grouped_drop {
                    gather(items, &group.drops);
                }
            }
        }
        let mut items = HashSet::new();
        for monster in &self.monster_infos {
            if spawns.contains(&monster.index) {
                gather(&mut items, &monster.drops);
            }
        }
        items
    }

    pub(super) fn filter_quests(&mut self, items: &HashSet<i32>) {
        let mut starts = HashMap::new();
        let mut ends = HashMap::new();
        for npc in &self.npc_infos {
            for &q in &npc.collect_quest_indexes {
                starts.insert(q, npc.index as u32);
            }
            for &q in &npc.finish_quest_indexes {
                ends.insert(q, npc.index as u32);
            }
        }
        let spawns: HashSet<_> = self
            .map_infos
            .iter()
            .flat_map(|m| m.respawns.iter().map(|s| s.monster_index))
            .collect();
        let drops = self.obtainable_items(&spawns);
        self.quest_infos.retain_mut(|q| {
            let (Some(&start),Some(&end))=(starts.get(&q.id.0),ends.get(&q.id.0)) else{return false};
            q.npc_index=start;
            q.finish_npc_index=end;
            q.credit_reward=0;
            // 混合的职业选择奖励只移除刺客、弓手等禁用物品。固定奖励被禁则整条停用。
            let selective=!q.select_rewards.is_empty();
            q.select_rewards.retain(|r|items.contains(&r.item_index));
            (!selective||!q.select_rewards.is_empty())
                && matches!(q.quest_type,QuestType::GENERAL|QuestType::STORY)
                && q.required_class.0&7!=0
                && !(q.description.is_empty() && q.task_description.is_empty())
                && q.carry_items.iter().chain(&q.item_tasks).all(|i|items.contains(&i.item_index))
                && q.fixed_rewards.iter().all(|i|items.contains(&i.item_index))
                // 不保留只在古代层、虫洞等已停用区域掉落的目标。进行中的旧任务另行保存在日志。
                && (!self.drop_tables_loaded || q.item_tasks.iter().all(|goal|drops.contains(&goal.item_index)
                    || q.carry_items.iter().any(|i|i.item_index==goal.item_index && i.count>=goal.count)))
                && q.kill_tasks.iter().all(|t|spawns.contains(&t.monster_index))
        });

        // 从无前置的任务向后求可达集，一并移除前置指向已屏蔽地图、物品或循环的任务。
        let mut active = HashSet::new();
        loop {
            let before = active.len();
            for q in &self.quest_infos {
                if q.required_quest == 0 || active.contains(&q.required_quest) {
                    active.insert(q.id.0);
                }
            }
            if before == active.len() {
                break;
            }
        }
        self.quest_infos.retain(|q| active.contains(&q.id.0));
        // 在任务和 NPC 脚本合并后生成交付位置。旧库里有些地点已随 NPC 迁移。
        use crystal_game_model::{classic::map_title, locale::{display, known_quest_destination, Kind}};
        for quest in &mut self.quest_infos {
            if !known_quest_destination(quest.id.0, &quest.goto_message) {
                continue;
            }
            let Some(npc) = self.npc_infos.iter().find(|n| n.index as u32 == quest.finish_npc_index)
                else { continue };
            let Some(map) = self.map_infos.iter().find(|m| m.index == npc.map_index)
                else { continue };
            let area = match map_title(&map.file_name) {
                Some(title) => title,
                None => display(Kind::Map, map.index, &map.title),
            };
            let name = display(Kind::Npc, npc.index, &npc.name);
            quest.goto_message = format!("前往{area}（{}，{}），找{name}交付。", npc.location_x, npc.location_y);
        }
        let needed: HashSet<_> = self
            .quest_infos
            .iter()
            .flat_map(|q| {
                q.carry_items
                    .iter()
                    .chain(&q.item_tasks)
                    .map(|i| i.item_index)
            })
            .collect();
        // Quest 类型物品只有在保留的任务引用它时才可获得。
        self.item_infos
            .retain(|i| i.item_type != 34 || needed.contains(&i.index));
        for npc in &mut self.npc_infos {
            npc.collect_quest_indexes
                .retain(|q| active.contains(q) && starts[q] == npc.index as u32);
            npc.finish_quest_indexes
                .retain(|q| active.contains(q) && ends[q] == npc.index as u32);
        }
    }
}
