mod support;

use crystal_game_model::classic;
use crystal_server_core::world::{map, WorldDatabase, WorldProvider};
use std::collections::HashSet;

fn jev() -> WorldDatabase {
    let path = support::jev_root().join("Server.MirDB");
    WorldDatabase {
        item_infos: map::load_item_infos_from_mirdb(&path).unwrap(),
        map_infos: map::load_map_infos_from_mirdb(&path).unwrap(),
        npc_infos: map::load_npc_infos_from_mirdb(&path).unwrap(),
        magic_infos: map::load_magic_infos_from_mirdb(&path).unwrap(),
        quest_infos: map::load_quest_infos_from_mirdb(&path).unwrap(),
        monster_infos: map::load_monster_infos_from_mirdb(&path).unwrap(),
        ..Default::default()
    }
}

#[test]
fn jev_classic_catalog_has_starter_gear_skills_and_connected_destinations() {
    let mut db = jev();
    let item_count = db.item_infos.len();
    db.apply_classic_rules();
    println!(
        "maps={} items={} npcs={} skills={} quests={}",
        db.map_infos.len(),
        db.item_infos.len(),
        db.npc_infos.len(),
        db.magic_infos.len(),
        db.quest_infos.len()
    );
    println!(
        "start={:?}",
        db.map_infos
            .iter()
            .filter(|m| m.safe_zones.iter().any(|s| s.start_point))
            .map(|m| (&m.file_name, &m.title))
            .collect::<Vec<_>>()
    );
    println!(
        "gear={:?}",
        db.item_infos
            .iter()
            .filter(|i| i.start_item)
            .map(|i| (&i.name, i.index, i.required_class, i.required_gender))
            .collect::<Vec<_>>()
    );
    println!(
        "books={:?}",
        db.item_infos
            .iter()
            .filter(|i| i.item_type == 20)
            .map(|i| (&i.name, i.shape))
            .collect::<Vec<_>>()
    );
    assert!(db
        .map_infos
        .iter()
        .any(|m| m.safe_zones.iter().any(|s| s.start_point)));
    assert!(db.map_infos.iter().all(|m| m
        .movements
        .iter()
        .all(|p| db.get_map_info(p.dest_map_index).is_some())));
    for file in ["0", "1", "2", "3", "D024", "D10062", "D717", "D5071"] {
        assert!(db.get_map_info_by_file_name(file).is_some(), "{file}");
    }
    for file in ["GA0", "HELL00", "WhiteVillage", "DogYoArena2"] {
        assert!(db.get_map_info_by_file_name(file).is_none());
    }
    assert!(db.item_infos.len() < item_count);
    assert!(db
        .item_infos
        .iter()
        .all(|i| !i.can_awakening && i.item_type != 19));
    assert!(db
        .npc_infos
        .iter()
        .all(|n| db.get_map_info(n.map_index).is_some()));
    assert!(!db.npc_infos.is_empty());
    let known: HashSet<_> = (0..=255).filter(|&s| classic::skill(s).is_some()).collect();
    assert_eq!(
        db.magic_infos
            .iter()
            .map(|m| m.spell)
            .collect::<HashSet<_>>(),
        known
    );
    assert_eq!(
        db.item_infos
            .iter()
            .filter(|i| i.item_type == 20)
            .map(|i| i.shape as u8)
            .collect::<HashSet<_>>(),
        known
    );
    for class in 0..=2 {
        for gender in 0..=1 {
            let starter: HashSet<_> = db
                .item_infos
                .iter()
                .filter(|i| {
                    i.start_item
                        && i.required_class & (1 << class) != 0
                        && i.required_gender & (1 << gender) != 0
                })
                .map(|i| i.item_type)
                .collect();
            assert!(
                starter.contains(&1) && starter.contains(&2),
                "{class}/{gender}: {starter:?}"
            );
        }
    }
}

#[test]
fn red_moon_bosses_replace_quest_packs_and_have_one_origin_per_jewel() {
    use crystal_server_core::stats::Stat;
    let mut db = jev();
    db.apply_classic_rules();
    db.apply_classic_rules();
    assert!(db.get_npc_info(112).is_none());
    for (id, file, ai, gear) in [
        (321, "D10061", 9, [431, 503, 563, 605]),
        (322, "D10061", 0, [430, 502, 562, 604]),
        (324, "D10062", 13, [432, 504, 564, 606]),
    ] {
        let room = db.get_map_info_by_file_name(file).unwrap();
        let places: Vec<_> = db
            .map_infos
            .iter()
            .flat_map(|m| {
                m.respawns
                    .iter()
                    .filter(|s| s.monster_index == id)
                    .map(move |s| (m.index, s.count))
            })
            .collect();
        assert_eq!(places, [(room.index, 1)]);
        assert_eq!(
            room.respawns
                .iter()
                .map(|s| s.respawn_index)
                .collect::<HashSet<_>>()
                .len(),
            room.respawns.len()
        );
        let boss = db.get_monster_info(id).unwrap();
        assert_eq!(boss.ai, ai);
        assert_eq!(boss.stats.get(Stat::HP), 5000);
        if file == "D10061" {
            assert_eq!(
                room.respawns
                    .iter()
                    .find(|s| s.monster_index == id)
                    .unwrap()
                    .delay,
                360
            );
            assert_eq!(
                boss.stats.get(Stat::MaxMAC) > boss.stats.get(Stat::MaxAC),
                id == 321
            );
            assert!(!boss.can_tame && !boss.can_push);
        }
        for item in gear {
            let sources: Vec<_> = db
                .monster_infos
                .iter()
                .flat_map(|m| {
                    m.drops
                        .iter()
                        .filter(|d| d.item_index == Some(item) && d.chance > 0 && !d.quest_required)
                        .map(move |_| m.index)
                })
                .collect();
            assert_eq!(sources, [id], "物品 {item}");
        }
    }
}

#[test]
fn exclusive_loot_uses_content_keys_and_preserves_other_group_entries() {
    use crystal_server_core::world::drop::{DropInfo, GroupDropInfo};
    let mut db = jev();
    let item = |id| DropInfo {
        chance: 7,
        item_index: Some(id),
        gold: 0,
        grouped_drop: None,
        drop_type: 0,
        quest_required: false,
    };
    db.item_infos
        .iter_mut()
        .find(|i| i.index == 431)
        .unwrap()
        .index = 50001;
    let other = db
        .monster_infos
        .iter_mut()
        .find(|m| m.index == 353)
        .unwrap();
    other.drops.push(DropInfo {
        item_index: None,
        grouped_drop: Some(GroupDropInfo {
            random: true,
            first: false,
            drops: vec![item(50001), item(221), item(899)],
        }),
        ..item(0)
    });
    let mut missing = db.clone();
    missing.map_infos.retain(|m| m.file_name != "D10061");
    missing.apply_classic_rules();
    assert_eq!(
        missing.obtainable_items(&HashSet::from([353])),
        HashSet::from([221, 50001])
    );
    db.apply_classic_rules();
    assert!(db.obtainable_items(&HashSet::from([321])).contains(&50001));
    let d = &db.get_monster_info(353).unwrap().drops[0];
    assert_eq!(d.chance, 7);
    let g = d.grouped_drop.as_ref().unwrap();
    assert!(g.random && !g.first);
    assert_eq!(g.drops.len(), 1);
    assert_eq!(g.drops[0].item_index, Some(221));
    assert_eq!(g.drops[0].chance, 7);
}
