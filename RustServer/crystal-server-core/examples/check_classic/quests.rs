//! 从运行时装入的任务逐行调用与客户端相同的汉化入口，避免只检查标题。
use crystal_game_model::locale::quest_line;
use crystal_server_core::world::WorldDatabase;
use std::{fs, path::Path};

pub fn audit(db: &WorldDatabase, output: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let mut report = Vec::new();
    let mut issues = Vec::new();
    for q in &db.quest_infos {
        let flags = q
            .flag_tasks
            .iter()
            .map(|flag| flag.message.clone())
            .collect::<Vec<_>>();
        let kills = q
            .kill_tasks
            .iter()
            .map(|task| task.message.clone())
            .collect::<Vec<_>>();
        for (kind, lines) in [
            ("Description", q.description.as_slice()),
            ("TaskDescription", &q.task_description),
            ("ReturnDescription", &q.return_description),
            ("CompletionDescription", &q.completion_description),
            ("GotoMessage", std::slice::from_ref(&q.goto_message)),
            ("KillMessage", std::slice::from_ref(&q.kill_message)),
            ("ItemMessage", std::slice::from_ref(&q.item_message)),
            ("FlagMessage", std::slice::from_ref(&q.flag_message)),
            ("FlagTask", &flags),
            ("KillTask", &kills),
        ] {
            for (n, src) in lines.iter().enumerate() {
                if src.trim().is_empty() {
                    continue;
                }
                let id = q.id.0;
                let zh = quest_line(id, kind, n, src);
                let row = format!("{id}\t{kind}\t{n}\t{src}\t{zh}");
                if zh.contains("占位")
                    || zh
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .any(|s| s.len() > 1)
                    || (!src.trim().is_empty() && zh.trim().is_empty())
                {
                    issues.push(row.clone());
                }
                report.push(row);
            }
        }
    }
    if let Some(out) = output {
        fs::write(out.join("quest-text.tsv"), report.join("\n"))?;
        fs::write(out.join("quest-text-errors.tsv"), issues.join("\n"))?;
    }
    println!("任务文案 {} 行，待核对 {} 行", report.len(), issues.len());
    if let Some(line) = issues.first() {
        return Err(format!("任务文案中有空行或未翻译的词 {line}").into());
    }
    Ok(())
}
