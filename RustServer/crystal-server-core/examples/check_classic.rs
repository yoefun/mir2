//! 核查原表和运行时可达内容。传第二个参数时另存逐行报告，方便比对自有数据。
#[path = "check_classic/bosses.rs"]
mod bosses;
#[path = "check_classic/dialogues.rs"]
mod dialogues;
#[path = "check_classic/patrol.rs"]
mod patrol;
#[path = "check_classic/quests.rs"]
mod quests;
#[path = "check_classic/routes.rs"]
mod routes;
#[path = "check_classic/runtime.rs"]
mod runtime;
use crystal_game_model::{
    classic,
    locale::{display, monster_labels, Kind},
};
use crystal_server_core::world::{map, WorldDatabase, WorldProvider};
use std::{collections::BTreeSet, env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or("缺少服务端数据目录")?);
    let output = args.next().map(PathBuf::from);
    let path = root.join("Server.MirDB");
    let data = WorldDatabase {
        map_infos: map::load_map_infos_from_mirdb(&path)?,
        conquest_infos: map::load_conquest_infos_from_mirdb(&path)?,
        item_infos: map::load_item_infos_from_mirdb(&path)?,
        monster_infos: map::load_monster_infos_from_mirdb(&path)?,
        npc_infos: map::load_npc_infos_from_mirdb(&path)?,
        magic_infos: map::load_magic_infos_from_mirdb(&path)?,
        quest_infos: map::load_quest_infos_from_mirdb(&path)?,
        ..Default::default()
    };
    let mut data = data;
    let mut issues = data.load_quest_scripts(&root.join("Envir"));
    issues.extend(data.load_drops(&root.join("Envir/Drops")));
    if let Some(dir) = &output {
        fs::create_dir_all(dir)?;
        fs::write(dir.join("issues.txt"), issues.join("\n"))?;
    }
    let mut db = data.clone();
    db.apply_classic_rules();
    let mut rows = String::new();
    let mut missing = Vec::new();
    let mut count = 0;
    let mut push = |kind: Kind, active: bool, index: i32, name: &str, detail: String| {
        let zh = display(kind, index, name);
        if active {
            count += 1;
            if !zh.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
                missing.push(format!("{kind:?} {index} {name}"));
            }
        }
        rows.push_str(&format!(
            "{kind:?}\t{}\t{index}\t{name}\t{zh}\t{detail}\n",
            u8::from(active)
        ));
    };
    let mut spawns = BTreeSet::new();
    let mut missing_maps = vec![];
    // 同时列出停用的原始记录和运行时新增的独立经典房间。
    for m in data.map_infos.iter().chain(
        db.map_infos
            .iter()
            .filter(|m| data.get_map_info(m.index).is_none()),
    ) {
        let active = db.get_map_info(m.index).is_some();
        let m = db.get_map_info(m.index).unwrap_or(m);
        if active {
            if !root
                .join("Maps")
                .join(format!("{}.map", m.terrain_file()))
                .is_file()
            {
                missing_maps.push(m.file_name.clone());
            }
            for r in &m.respawns {
                spawns.insert(r.monster_index);
            }
        }
        let destinations = m
            .movements
            .iter()
            .map(|l| l.dest_map_index)
            .collect::<BTreeSet<_>>();
        push(
            Kind::Map,
            active,
            m.index,
            &m.title,
            format!(
                "{}\t{destinations:?}\t{:?}",
                m.terrain_file(),
                m.respawns
                    .iter()
                    .map(|r| r.monster_index)
                    .collect::<BTreeSet<_>>()
            ),
        );
    }
    for n in &data.npc_infos {
        let n = db.get_npc_info(n.index).unwrap_or(n);
        push(
            Kind::Npc,
            db.get_npc_info(n.index).is_some(),
            n.index,
            &n.name,
            format!(
                "{}\t{}\t{}\t{}\t{}\t{:?}\t{:?}",
                n.file_name,
                n.map_index,
                n.location_x,
                n.location_y,
                n.image,
                n.collect_quest_indexes,
                n.finish_quest_indexes
            ) + &format!(
                "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                n.min_lev,
                n.max_lev,
                n.class_required,
                n.flag_needed,
                n.time_visible,
                n.hour_start,
                n.minute_start,
                n.hour_end,
                n.minute_end,
                n.day_of_week
            ),
        );
    }
    // 脚本名是导入键，图号是形象。重排编号可接受，错配形象要明确报错。
    let labels: std::collections::HashMap<_, _> = monster_labels()
        .map(|(_, name, image, title)| (name, (image, title)))
        .collect();
    let mut checked = BTreeSet::new();
    for m in &db.monster_infos {
        if let Some(&(image, title)) = labels.get(m.name.as_str()) {
            assert_eq!(image, m.image, "怪物 {} 图号变化", m.name);
            assert_eq!(display(Kind::Monster, m.index, &m.name), title);
            checked.insert(m.name.as_str());
        } else if spawns.contains(&m.index) {
            return Err(format!("缺少出场怪物的图号及中文名 {} {}", m.index, m.name).into());
        }
        push(
            Kind::Monster,
            spawns.contains(&m.index),
            m.index,
            &m.name,
            format!(
                "{}\t{}\t{}\t{}\t{}",
                m.level,
                m.image,
                m.ai,
                m.drop_path,
                m.drops.len()
            ),
        );
    }
    for name in labels.keys() {
        if !checked.contains(name) {
            return Err(format!("怪物图号清单中有失效键 {name}").into());
        }
    }
    println!(
        "怪物原名、中文名和图号匹配 {}/{}",
        checked.len(),
        labels.len()
    );
    for i in &data.item_infos {
        let i = db.get_item_info(i.index).unwrap_or(i);
        push(
            Kind::Item,
            db.get_item_info(i.index).is_some(),
            i.index,
            &i.name,
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:?}",
                i.item_type,
                i.required_type,
                i.required_amount,
                i.shape,
                i.image,
                i.bind,
                i.grade,
                i.price,
                i.set,
                i.required_class,
                i.stats.entries
            ),
        );
    }
    for q in &data.quest_infos {
        let q = db.get_quest_info(q.id.0).unwrap_or(q);
        push(
            Kind::Quest,
            db.get_quest_info(q.id.0).is_some(),
            q.id.0,
            &q.name,
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                q.file_name,
                q.npc_index,
                q.finish_npc_index,
                q.required_min_level,
                q.required_quest,
                q.description.len(),
                q.quest_type.0
            ),
        );
    }
    quests::audit(&db, output.as_deref())?;
    let moves = dialogues::audit(&db, output.as_deref())?;
    routes::audit(&db, &root, output.as_deref(), moves)?;
    runtime::audit(&db, &root, output.as_deref())?;
    let obtainable = db
        .obtainable_items(&spawns.iter().copied().collect())
        .into_iter()
        .collect::<BTreeSet<_>>();
    if let Some(id) = obtainable
        .iter()
        .find(|&&id| db.get_item_info(id).is_none())
    {
        return Err(format!("掉落仍引用已屏蔽物品 {id}").into());
    }
    let mut sources = Vec::new();
    for q in &db.quest_infos {
        for item in &q.item_tasks {
            if !obtainable.contains(&item.item_index)
                && !db
                    .quest_infos
                    .iter()
                    .flat_map(|q| &q.carry_items)
                    .any(|t| t.item_index == item.item_index)
            {
                sources.push(format!(
                    "{} {} {}",
                    q.id.0,
                    item.item_index,
                    db.get_item_info(item.item_index).unwrap().name
                ));
            }
        }
    }
    println!(
        "掉落物品 {}，待核对任务来源 {}",
        obtainable.len(),
        sources.len()
    );
    if let Some(output) = output {
        fs::write(output.join("content.tsv"), rows)?;
        let icons = db
            .magic_infos
            .iter()
            .map(|m| {
                format!(
                    "{}\t{}\t{}",
                    m.spell,
                    m.icon,
                    classic::skill(m.spell).unwrap().name
                )
            })
            .collect::<Vec<_>>();
        fs::write(output.join("skills.tsv"), icons.join("\n"))?;
        fs::write(output.join("quest-sources.txt"), sources.join("\n"))?;
        fs::write(output.join("drops.txt"), format!("{obtainable:?}"))?;
        fs::write(output.join("untranslated.txt"), missing.join("\n"))?;
    }
    println!("地图 {}，NPC {}，刷怪种类 {}，物品 {}，技能 {}，任务 {}，中文名 {}/{}，缺图 {missing_maps:?}",
        db.map_infos.len(),db.npc_infos.len(),spawns.len(),db.item_infos.len(),db.magic_infos.len(),db.quest_infos.len(),count-missing.len(),count);
    assert!(sources.is_empty(), "存在不可获得的任务物品 {sources:?}");
    assert!(missing.is_empty(), "存在缺少中文名的记录 {missing:?}");
    let skills = db
        .magic_infos
        .iter()
        .map(|s| s.spell)
        .collect::<BTreeSet<_>>();
    let books = db
        .item_infos
        .iter()
        .filter(|i| i.item_type == 20)
        .map(|i| i.shape as u8)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        skills,
        (0..=u8::MAX)
            .filter(|&id| classic::skill(id).is_some())
            .collect()
    );
    assert_eq!(skills, books);
    assert!(db.map_infos.iter().all(|m| m
        .movements
        .iter()
        .all(|l| db.get_map_info(l.dest_map_index).is_some())));
    assert!(db
        .map_infos
        .iter()
        .any(|m| m.safe_zones.iter().any(|z| z.start_point)));
    assert!(missing_maps.is_empty(), "缺少运行时地图 {missing_maps:?}");
    Ok(())
}
