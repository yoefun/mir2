use crystal_game_model::{classic, locale::dialogue_line};
use crystal_server_core::world::{npc_script::Facts, WorldDatabase, WorldProvider};
use std::{collections::BTreeSet, fs, io, path::Path};

pub fn audit(
    db: &WorldDatabase,
    out: Option<&Path>,
) -> io::Result<BTreeSet<super::routes::Transport>> {
    let mut moves = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let mut english = BTreeSet::new();
    let mut details = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for npc in &db.npc_infos {
        let Some(book) = db.npc_books.get(&npc.index) else {
            unresolved.insert(format!("{}\t{}\t缺少脚本", npc.index, npc.file_name));
            continue;
        };
        for (enabled, first_choice) in [(false, true), (true, true), (true, false)] {
            let facts = Facts {
                gold: if enabled { 20000000 } else { 0 },
                level: if enabled { 40 } else { 1 },
                pk: 0,
                quest: &|_, _| enabled,
                items: &|item| {
                    if enabled && db.get_item_info_by_name(item).is_some() {
                        2
                    } else {
                        0
                    }
                },
            };
            let mut queue = BTreeSet::from(["@MAIN".to_string()]);
            let mut checked = BTreeSet::new();
            while let Some(key) = queue.pop_first() {
                assert!(!classic::blocked_command(&key));
                if !checked.insert(key.clone()) {
                    continue;
                }
                let mut first = true;
                let Some(r) = book.resolve_with(&key, &facts, |_| {
                    first_choice || !std::mem::take(&mut first)
                }) else {
                    unresolved.insert(format!("{}\t{}\t{key}", npc.index, npc.file_name));
                    continue;
                };
                paths.insert((npc.index, key.clone()));
                if let Some((file, loc)) = r.destination.as_ref() {
                    moves.insert((npc.index, file.clone(), *loc));
                    assert!(
                        db.get_map_info_by_file_name(file).is_some(),
                        "{} {key} {file}",
                        npc.index
                    );
                    details.insert(format!(
                        "{}\t{key}\tMOVE {file} {loc:?} {}",
                        npc.index, r.fee
                    ));
                }
                let (lines, keys) = book.visible_page(&r, db);
                if lines.is_empty() && r.exchange.is_none() && r.destination.is_none() {
                    unresolved.insert(format!("{}\t{}\t{key} 空页面", npc.index, npc.file_name));
                }
                queue.extend(
                    keys.into_iter()
                        .filter(|k| !matches!(k.as_str(), "@CLOSE" | "@EXIT")),
                );
                for line in lines {
                    details.insert(format!("{}\t{key}\t{line}", npc.index));
                    let (body, links) = dialogue_line(&line);
                    for text in std::iter::once(body).chain(links.into_iter().map(|v| v.0)) {
                        if text.chars().any(|c| c.is_ascii_alphabetic())
                            && !text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
                        {
                            english.insert(text);
                        }
                    }
                }
            }
        }
    }
    println!(
        "NPC 入口与选项 {}，未处理 {}，待汉化文本 {}",
        paths.len(),
        unresolved.len(),
        english.len()
    );
    let passed = !paths.is_empty() && unresolved.is_empty() && english.is_empty();
    if let Some(out) = out {
        for (name, set) in [
            ("npc-pages.tsv", details),
            ("npc-errors.tsv", unresolved),
            ("npc-en.txt", english),
        ] {
            fs::write(
                out.join(name),
                set.into_iter().collect::<Vec<_>>().join("\n"),
            )?;
        }
    }
    if !passed {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "存在空白、未解析或未汉化的 NPC 选项",
        ));
    }
    Ok(moves)
}
