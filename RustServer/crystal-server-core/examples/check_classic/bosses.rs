//! 从最终生效的物品、掉落和刷新表反查每件首领装备，包含嵌套掉落组。
use crystal_game_model::locale::{display, Kind};
use crystal_server_core::world::WorldDatabase;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::Path,
};

pub fn audit(
    db: &WorldDatabase,
    out: Option<&Path>,
    reachable: impl Fn(i32, i32, i32) -> bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut sources = BTreeMap::<_, BTreeSet<_>>::new();
    for m in &db.monster_infos {
        for id in db.obtainable_items(&HashSet::from([m.index])) {
            sources.entry(id).or_default().insert(m.index);
        }
    }
    let mut rows =
        String::from("地图\t刷新点\t间隔分钟\t怪物编号\t怪物\t方式\t物品编号\t物品\t基础概率\n");
    let mut count = 0;
    for (file, name, ai, gear) in [
        (
            "D10061",
            "RedEvilApe",
            0,
            &["圣战头盔", "圣战项链", "圣战手镯", "圣战戒指"][..],
        ),
        (
            "D10061",
            "GreyEvilApe",
            9,
            &["法神头盔", "法神项链", "法神手镯", "法神戒指"],
        ),
        (
            "D10062",
            "RedMoonEvil",
            13,
            &["天尊头盔", "天尊项链", "天尊手镯", "天尊戒指"],
        ),
        ("C17601", "ShadowRedApe", 0, &["天魔神甲"]),
        ("C17602", "ShadowBoneElite", 0, &["圣战宝甲"]),
        ("C17603", "ShadowBoneLord", 30, &["法神披风"]),
        ("C17604", "ShadowDarkDevil", 20, &["霓裳羽衣"]),
        ("C17605", "ShadowGreyApe", 0, &["天尊道袍"]),
        ("C17606", "ShadowWoomaTaurus", 11, &["天师长袍"]),
    ] {
        let monster = db
            .monster_infos
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("缺少首领 {name}"))?;
        let places = db
            .map_infos
            .iter()
            .flat_map(|map| {
                map.respawns
                    .iter()
                    .filter(|r| r.monster_index == monster.index && r.count > 0)
                    .map(move |r| (map, r))
            })
            .collect::<Vec<_>>();
        let &[(map, r)] = places.as_slice() else {
            return Err(format!("首领刷新地点数有误 {name} {}", places.len()).into());
        };
        let (x, y) = (r.location_x, r.location_y);
        if monster.ai != ai
            || map.file_name != file
            || map.no_fight
            || map.no_drop_monster
            || r.count != 1
            || r.delay == 0
            || !reachable(map.index, x, y)
        {
            return Err(format!("无法正常挑战 {name} {file} {x},{y}").into());
        }
        for &title in gear {
            let item = db
                .item_infos
                .iter()
                .find(|i| display(Kind::Item, i.index, &i.name) == title)
                .ok_or_else(|| format!("缺少 {title}"))?;
            let mut drops = monster
                .drops
                .iter()
                .filter(|d| d.item_index == Some(item.index));
            let drop = drops
                .next()
                .ok_or_else(|| format!("{name} 不产出 {title}"))?;
            if drops.next().is_some()
                || drop.quest_required
                || drop.chance <= 0
                || sources.get(&item.index) != Some(&BTreeSet::from([monster.index]))
            {
                return Err(format!("{name} 的 {title} 来源或概率有误").into());
            }
            let way = if ai == 9 { "采集" } else { "掉落" };
            rows.push_str(&format!(
                "{file}\t{x},{y}\t{}\t{}\t{}\t{way}\t{}\t{title}\t1/{}\n",
                r.delay,
                monster.index,
                display(Kind::Monster, monster.index, name),
                item.index,
                drop.chance
            ));
            count += 1;
        }
    }
    if let Some(dir) = out {
        fs::write(dir.join("bosses.tsv"), rows)?;
    }
    println!("首领专属装备 {count} 件，刷新点可达，来源与获取方式通过");
    Ok(())
}
