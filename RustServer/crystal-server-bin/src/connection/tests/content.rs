use super::*;
use crystal_shared_proto::item::SNewItemInfo;

#[test]
fn world_and_sessions_share_the_original_rows_and_lookup_order() {
    let h = Setup::new();
    let one = h.client(1);
    let two = h.client(2);
    let db = &one.server.world_db;
    assert!(Arc::ptr_eq(&one.server.setup, &two.server.setup));
    assert!(std::ptr::eq(
        db.item_infos(),
        two.server.world_db.item_infos()
    ));
    assert!(std::ptr::eq(db.map_infos(), h.db.map_infos()));
    let old: &WorldDatabase = db;
    fn same<T>(original: Option<&T>, indexed: Option<&T>) {
        assert_eq!(
            original.map(std::ptr::from_ref),
            indexed.map(std::ptr::from_ref)
        );
    }
    for id in (-2..=1600).chain([i32::MIN, i32::MAX]) {
        same(old.get_item_info(id), db.get_item_info(id));
        same(old.get_map_info(id), db.get_map_info(id));
        same(old.get_monster_info(id), db.get_monster_info(id));
        same(old.get_npc_info(id), db.get_npc_info(id));
        same(old.get_quest_info(id), db.get_quest_info(id));
    }
    for id in 0..=u8::MAX {
        same(old.get_magic_info(id), db.get_magic_info(id));
        if let Some(kind) = world::BuffType::from_u8(id) {
            same(old.get_buff_info(kind), db.get_buff_info(kind));
        }
    }
    same(
        old.get_item_info_by_name("woodensword"),
        db.get_item_info_by_name("woodensword"),
    );
    same(
        old.get_map_info_by_file_name("0"),
        db.get_map_info_by_file_name("0"),
    );
}

#[test]
fn item_definitions_keep_their_bytes_and_precede_instances_on_each_login() {
    let h = Setup::new();
    let mut p = h.client(1);
    p.register(ACCOUNT);
    p.create(ROLE, 0);
    let baseline: Vec<_> =
        h.db.item_infos()
            .iter()
            .map(|info| {
                SNewItemInfo::from_item_info(info)
                    .unwrap()
                    .encode()
                    .unwrap()
                    .encode()
            })
            .collect();
    assert!(!baseline.is_empty());
    for _ in 0..2 {
        let packet = p.client.enter().unwrap();
        let frames = p.server.handle_packet(packet);
        let first = frames
            .iter()
            .position(|b| decode(b).id == Id::NewItemInfo as i16)
            .unwrap();
        let end = first + baseline.len();
        assert_eq!(&frames[first..end], baseline);
        let ids = p.receive(frames);
        assert_eq!(
            ids.iter().filter(|&&id| id == Id::NewItemInfo).count(),
            baseline.len()
        );
        for kind in [Id::UserInformation, Id::UserSlotsRefresh] {
            assert!(ids.iter().position(|&id| id == kind).unwrap() >= end);
        }
        p.logout();
    }
}

#[test]
fn oversized_item_fails_setup_instead_of_panicking_on_login() {
    let h = Setup::new();
    let mut item = h.db.get_item_info(221).unwrap().clone();
    item.name = "剑".repeat(25_000);
    let db = WorldDatabase {
        item_infos: vec![item],
        ..Default::default()
    }
    .into_runtime();
    assert!(SessionSetup::new(&db, h.config.clone()).is_err());
}
