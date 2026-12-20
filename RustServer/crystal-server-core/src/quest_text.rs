use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::world::content;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestKillTask {
    pub monster_index: i32,
    pub count: i32,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestItemTask {
    pub item_index: i32,
    pub count: u16,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestFlagTask {
    pub number: i32,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestItemReward {
    pub item_index: i32,
    pub count: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct QuestTextData {
    pub description: Vec<String>,
    pub task_description: Vec<String>,
    pub return_description: Vec<String>,
    pub completion_description: Vec<String>,

    pub carry_items: Vec<QuestItemTask>,
    pub kill_tasks: Vec<QuestKillTask>,
    pub item_tasks: Vec<QuestItemTask>,
    pub flag_tasks: Vec<QuestFlagTask>,

    pub fixed_rewards: Vec<QuestItemReward>,
    pub select_rewards: Vec<QuestItemReward>,

    pub exp_reward: u32,
    pub gold_reward: u32,
    pub credit_reward: u32,
}

fn read_lines(path: &Path) -> io::Result<Vec<String>> {
    let s = content::read_to_string(path)?;
    let s = s.replace("\r\n", "\n");
    let s = s.replace('\r', "\n");
    Ok(s.split_terminator('\n').map(|l| l.to_string()).collect())
}

fn extract_first_quoted(line: &str) -> String {
    let start = match line.find('"') {
        Some(i) => i,
        None => return String::new(),
    };

    let rest = &line[(start + 1)..];
    let end = match rest.find('"') {
        Some(i) => i,
        None => return String::new(),
    };

    rest[..end].to_string()
}

pub fn load_translation_map(csv_path: &Path) -> io::Result<HashMap<(i32, String, i32), String>> {
    let mut out = HashMap::new();

    let raw = match content::read_to_string(csv_path) {
        Ok(s) => s,
        Err(_) => return Ok(out),
    };

    for (i, line) in raw.lines().enumerate() {
        if i == 0 {
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }

        let parts: Vec<&str> = line.split(';').collect();
        if parts.len() < 7 {
            continue;
        }

        let quest_index: i32 = match parts[0].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };

        let typ = parts[3].trim().to_string();

        let line_index: i32 = parts[4].trim().parse().unwrap_or(0);

        let chinese = parts[6].to_string();
        if chinese.trim().is_empty() {
            continue;
        }

        out.insert((quest_index, typ, line_index), chinese);
    }

    Ok(out)
}

fn apply_translations(quest_index: i32, typ: &str, list: &mut [String], map: &HashMap<(i32, String, i32), String>) {
    for (i, s) in list.iter_mut().enumerate() {
        if let Some(v) = map.get(&(quest_index, typ.to_string(), i as i32)) {
            if !v.trim().is_empty() {
                *s = v.clone();
            }
        }
    }
}

fn parse_item_task(
    line: &str,
    item_lookup: &impl Fn(&str) -> Option<i32>,
) -> Option<QuestItemTask> {
    if line.len() < 1 {
        return None;
    }

    let split: Vec<&str> = line.split_whitespace().collect();
    if split.is_empty() {
        return None;
    }

    let mut count: u16 = 1;
    if split.len() > 1 {
        let _ = split[1].parse::<u16>().map(|v| count = v);
    }

    let idx = item_lookup(split[0])?;
    let message = extract_first_quoted(line);

    Some(QuestItemTask {
        item_index: idx,
        count,
        message,
    })
}

fn parse_kill_task(
    line: &str,
    monster_lookup: &impl Fn(&str) -> Option<i32>,
) -> Option<QuestKillTask> {
    if line.len() < 1 {
        return None;
    }

    let split: Vec<&str> = line.split_whitespace().collect();
    if split.is_empty() {
        return None;
    }

    let mut count: i32 = 1;
    if split.len() > 1 {
        let _ = split[1].parse::<i32>().map(|v| count = v);
    }

    let idx = monster_lookup(split[0])?;
    let message = extract_first_quoted(line);

    Some(QuestKillTask {
        monster_index: idx,
        count,
        message,
    })
}

fn parse_flag_task(line: &str) -> Option<QuestFlagTask> {
    if line.len() < 1 {
        return None;
    }

    let split: Vec<&str> = line.split_whitespace().collect();
    if split.is_empty() {
        return None;
    }

    let number: i32 = split[0].parse().unwrap_or(-1);

    // C# check: number < 0 || number > Globals.FlagIndexCount - 1000
    // Globals.FlagIndexCount = 1999
    if number < 0 || number > 999 {
        return None;
    }

    let message = extract_first_quoted(line);

    Some(QuestFlagTask { number, message })
}

fn parse_reward_lines(
    out: &mut Vec<QuestItemReward>,
    line: &str,
    item_lookup: &impl Fn(&str) -> Option<i32>,
) {
    if line.len() < 1 {
        return;
    }

    let split: Vec<&str> = line.split_whitespace().collect();
    if split.is_empty() {
        return;
    }

    let mut count: u16 = 1;
    if split.len() > 1 {
        let _ = split[1].parse::<u16>().map(|v| count = v);
    }

    let name = split[0];

    if let Some(idx) = item_lookup(name) {
        out.push(QuestItemReward { item_index: idx, count });
        return;
    }

    if let Some(idx) = item_lookup(&format!("{}(M)", name)) {
        out.push(QuestItemReward { item_index: idx, count });
    }

    if let Some(idx) = item_lookup(&format!("{}(F)", name)) {
        out.push(QuestItemReward { item_index: idx, count });
    }
}

fn join_rel(base: &Path, rel: &str) -> PathBuf {
    let rel = rel.replace('\\', &std::path::MAIN_SEPARATOR.to_string());
    base.join(rel)
}

pub fn load_quest_text_data(
    quest_file: &Path,
    quest_index: i32,
    item_lookup: &impl Fn(&str) -> Option<i32>,
    monster_lookup: &impl Fn(&str) -> Option<i32>,
    translation_csv_path: Option<&Path>,
) -> io::Result<QuestTextData> {
    parse_quest_text(quest_file,quest_index,item_lookup,monster_lookup,translation_csv_path,false)
}

/// 正常启动严格检查目标和奖励。保留公开读取接口的 C# 容错语义，用于对照原始导出。
pub(crate) fn parse_quest_text(
    quest_file: &Path,
    quest_index:i32,
    item_lookup:&impl Fn(&str)->Option<i32>,
    monster_lookup:&impl Fn(&str)->Option<i32>,
    translation_csv_path:Option<&Path>,
    strict:bool,
) -> io::Result<QuestTextData> {
    let mut data = QuestTextData::default();

    let lines = read_lines(quest_file)?;

    let mut header=String::new();
    for line in lines {
        let value=line.trim();
        if value.starts_with('[') {
            header=value.to_ascii_uppercase();
            continue;
        }
        if value.starts_with("//") {
            header.clear();
            continue;
        }
        if value.is_empty(){ continue }
        let invalid=||io::Error::new(io::ErrorKind::InvalidData,
            format!("任务 {quest_index} {header} 引用无效或数量错误 {value}"));
        match header.as_str() {
            "[@DESCRIPTION]"=>data.description.push(line),
            "[@TASKDESCRIPTION]"=>data.task_description.push(line),
            "[@RETURNDESCRIPTION]"=>data.return_description.push(line),
            "[@COMPLETION]"=>data.completion_description.push(line),
            "[@CARRYITEMS]" | "[@ITEMTASKS]"=> {
                if let Some(task)=parse_item_task(value,item_lookup).filter(|t|!strict || t.count>0) {
                    if header=="[@CARRYITEMS]" {data.carry_items.push(task)}
                    else {data.item_tasks.push(task)}
                } else if strict {return Err(invalid())}
            }
            "[@KILLTASKS]"=> {
                if let Some(task)=parse_kill_task(value,monster_lookup).filter(|t|!strict || t.count>0) {
                    data.kill_tasks.push(task);
                } else if strict {return Err(invalid())}
            }
            "[@FLAGTASKS]"=> {
                if let Some(task)=parse_flag_task(value){data.flag_tasks.push(task)}
                else if strict {return Err(invalid())}
            }
            "[@FIXEDREWARDS]" | "[@SELECTREWARDS]"=> {
                let list=if header=="[@FIXEDREWARDS]"{&mut data.fixed_rewards}else{&mut data.select_rewards};
                let prev=list.len();
                parse_reward_lines(list,value,item_lookup);
                if strict && (list.len()==prev || list[prev..].iter().any(|r|r.count==0)){return Err(invalid())}
            }
            "[@EXPREWARD]" | "[@GOLDREWARD]" | "[@CREDITREWARD]"=> {
                let reward=match value.parse::<u32>() {
                    Ok(n)=>n,
                    Err(_) if strict=>return Err(invalid()),
                    Err(_)=>continue,
                };
                match header.as_str() {
                    "[@EXPREWARD]"=>data.exp_reward=reward,
                    "[@GOLDREWARD]"=>data.gold_reward=reward,
                    _=>data.credit_reward=reward
                }
            }
            _=>{}
        }
    }

    if let Some(csv) = translation_csv_path {
        let map = load_translation_map(csv)?;
        if !map.is_empty() {
            apply_translations(quest_index, "Description", &mut data.description, &map);
            apply_translations(quest_index, "TaskDescription", &mut data.task_description, &map);
            apply_translations(quest_index, "ReturnDescription", &mut data.return_description, &map);
            apply_translations(
                quest_index,
                "CompletionDescription",
                &mut data.completion_description,
                &map,
            );
        }
    }

    Ok(data)
}

pub fn default_translation_csv_path() -> PathBuf {
    // crystal-server-core/ -> RustServer/ -> mir2/
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = base
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or(base);
    join_rel(root, "docs/translations/quest_details_translation.csv")
}
