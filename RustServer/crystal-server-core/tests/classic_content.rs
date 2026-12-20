mod support;

use crystal_game_model::classic;
use crystal_server_core::world::{map, WorldDatabase, WorldProvider};
use std::collections::HashSet;

#[test]
fn jev_classic_catalog_has_starter_gear_skills_and_connected_destinations() {
    let path = support::jev_root().join("Server.MirDB");
    let mut db = WorldDatabase {
        item_infos: map::load_item_infos_from_mirdb(&path).unwrap(),
        map_infos: map::load_map_infos_from_mirdb(&path).unwrap(),
        npc_infos: map::load_npc_infos_from_mirdb(&path).unwrap(),
        magic_infos: map::load_magic_infos_from_mirdb(&path).unwrap(),
        quest_infos: map::load_quest_infos_from_mirdb(&path).unwrap(),
        monster_infos: map::load_monster_infos_from_mirdb(&path).unwrap(),
        ..Default::default()
    };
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
