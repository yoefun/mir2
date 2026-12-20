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
fn classic_starter_dresses_keep_custom_ranges_and_instance_bonuses() {
    use crystal_server_core::stats::{Stat::*, Stats};

    let mut db = jev();
    for id in [317, 318] {
        let dress = db.get_item_info(id).unwrap();
        let s = Stats::from_entries(&dress.stats.entries);
        assert_eq!((s.get(MinAC), s.get(MaxAC)), (2, 2));
    }
    let dress = db.item_infos.iter_mut().find(|i| i.index == 318).unwrap();
    for (stat, value) in &mut dress.stats.entries {
        if *stat == MinAC as u8 {
            *value = 1;
        }
    }
    db.apply_classic_rules();
    db.apply_classic_rules();
    for (id, lower) in [(317, 0), (318, 1)] {
        let dress = db.get_item_info(id).unwrap();
        let s = Stats::item(&dress.stats.entries, &[(MaxAC as u8, 1)]);
        assert_eq!((s.get(MinAC), s.get(MaxAC)), (lower, 3));
        assert_eq!((s.get(MinMAC), s.get(MaxMAC)), (0, 1));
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
        // 定点首领不能排在可能占用其唯一刷新格的散布小怪之后。
        let fixed = room.respawns.iter().take_while(|r| r.spread == 0);
        assert!(fixed.into_iter().any(|r| r.monster_index == id));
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

#[test]
fn hidden_rooms_use_separate_routes_and_never_reenable_their_templates() {
    use classic::rooms::ROOMS;
    use crystal_server_core::stats::Stat;
    let mut db = jev();
    db.apply_classic_rules();
    db.apply_classic_rules();
    for r in ROOMS {
        let room = db.get_map_info(r.index).unwrap();
        assert_eq!(room.file_name, r.key);
        assert_eq!(room.title, r.title);
        assert_eq!(room.terrain_file(), r.terrain);
        assert!(db.get_map_info_by_file_name(r.terrain).is_none());
        assert!(room.no_mount && room.no_reincarnation && room.safe_zones.is_empty());
        assert!(db.npc_infos.iter().all(|n| n.map_index != room.index));
        let back = &room.movements[0];
        let origin = db.get_map_info(back.dest_map_index).unwrap();
        let doors: Vec<_> = origin
            .movements
            .iter()
            .filter(|p| p.dest_map_index == r.index)
            .collect();
        assert_eq!(doors.len(), 1);
        let door = doors[0];
        assert_eq!(door.need_hole, r.index == 17600);
        assert_ne!((door.source_x, door.source_y), (back.dest_x, back.dest_y));
        assert_ne!((back.source_x, back.source_y), (door.dest_x, door.dest_y));
        let boss = db.get_monster_info(r.index).unwrap();
        assert!(!boss.can_tame && !boss.has_die_script && !boss.has_spawn_script);
        if r.index == 17600 {
            assert_eq!(boss.ai, 24);
            assert_eq!(origin.file_name, "D717");
            assert!(origin.respawns.iter().any(|s| s.monster_index == boss.index
                && (s.location_x, s.location_y) == (door.source_x, door.source_y)
                && s.count == 1
                && s.spread == 0));
            assert_eq!(
                room.respawns
                    .iter()
                    .map(|s| s.monster_index)
                    .collect::<HashSet<_>>(),
                HashSet::from([156, 17607, 17608])
            );
        } else {
            assert_eq!(room.respawns.len(), 1);
            let spawn = &room.respawns[0];
            assert_eq!(
                (spawn.monster_index, spawn.count, spawn.delay),
                (r.index, 1, 360)
            );
            assert_eq!(boss.stats.get(Stat::HP), 3000);
            let suit = 343 + r.index - 17601;
            assert!(boss
                .drops
                .iter()
                .any(|d| d.item_index == Some(suit) && d.chance == 55));
            assert!(boss
                .drops
                .iter()
                .any(|d| d.item_index == Some(719) && d.chance == 1));
            assert!(db
                .monster_infos
                .iter()
                .all(|m| m.index == boss.index
                    || !m.drops.iter().any(|d| d.item_index == Some(suit))));
        }
    }
}

#[test]
fn incomplete_or_conflicting_custom_databases_keep_their_original_ids_and_routes() {
    let original = jev();
    for scenario in 0..4 {
        let mut db = original.clone();
        match scenario {
            0 => db.monster_infos.retain(|m| m.name != "Shinsu1"),
            1 => db.monster_infos[0].index = 17601,
            2 => {
                db.map_infos
                    .iter_mut()
                    .find(|m| m.file_name == "D10053")
                    .unwrap()
                    .index = 17602
            }
            _ => db.item_infos.retain(|i| i.index != 345),
        }
        db.apply_classic_rules();
        assert!(db
            .map_infos
            .iter()
            .all(|m| !m.file_name.starts_with("C176")));
        assert!(db.monster_infos.iter().all(|m| m.name != "ShadowGreyApe"));
        if scenario == 1 {
            assert_eq!(
                db.get_monster_info(17601).unwrap().name,
                original.monster_infos[0].name
            );
        } else if scenario == 2 {
            assert_eq!(db.get_map_info(17602).unwrap().file_name, "D10053");
        }
    }
}
