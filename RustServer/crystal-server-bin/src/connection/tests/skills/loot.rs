use super::*;
use crystal_client_net::play::ObjectKind;
use crystal_server_core::world::drop::DropInfo;
use crystal_shared_proto::item::{CDropGold, CDropItem, SDropItem};

fn stock(h: &Setup, p: &mut Pair, id: i32, n: u16) {
    let mut world = h.world.lock().unwrap();
    let (mut inv, eq) = world.player_items(1).unwrap();
    inv.slots[20] = Some(create_fresh_user_item(
        h.db.get_item_info(id).unwrap(),
        7654321,
        n,
    ));
    world.set_player_items(1, inv, eq);
    drop(world);
    let mut out = vec![];
    p.server.refresh_bag(&mut out);
    p.receive(out);
    p.server.save_character().unwrap();
}

fn ground(p: &Pair, gold: bool) -> (u32, Position) {
    p.client
        .play
        .nearby
        .iter()
        .find_map(|(&id, o)| {
            matches!(
                (gold, &o.kind),
                (true, ObjectKind::Gold(_)) | (false, ObjectKind::Item(_))
            )
            .then_some((id, o.motion.pos))
        })
        .expect("视野内未找到掉落")
}

fn goto(h: &Setup, p: &mut Pair, pos: Position) {
    let map = p.server.current_map_index;
    travel(h, p, map, pos.x, pos.y);
    assert_eq!((p.server.current_x, p.server.current_y), (pos.x, pos.y));
    p.tick(0);
}

fn drop_request(n: u16, hero: bool) -> RawPacket {
    CDropItem {
        unique_id: 7654321,
        count: n,
        hero_inventory: hero,
    }
    .encode()
    .unwrap()
}

fn supplies() -> Setup {
    Setup::configure(false, |db| {
        for item in &mut db.item_infos {
            match item.index {
                658 => item.stack_size = 10,
                659 => item.bind |= 2,
                660 => item.bind |= 128,
                _ => {}
            }
        }
    })
}

fn sql(h: &Setup) -> rusqlite::Connection {
    rusqlite::Connection::open(h.tmp.path().join("accounts.db")).unwrap()
}

fn stored(h: &Setup, p: &Pair) -> Option<u16> {
    h.store
        .load_character_items(ACCOUNT, p.server.current_char_index.unwrap())
        .unwrap()
        .unwrap()
        .0
        .slots[20]
        .as_ref()
        .map(|i| i.count)
}

#[test]
fn drop_late_arrival_map_reentry_and_pickup_are_visible_once_to_each_viewer() {
    let h = supplies();
    let mut p = h.player();
    stock(&h, &mut p, 658, 9);
    assert_eq!(
        p.send(drop_request(3, false)),
        [Id::ObjectItem, Id::DropItem, Id::UserSlotsRefresh]
    );
    assert_eq!(stored(&h, &p), Some(6));
    let (id, pos) = ground(&p, false);
    assert!(
        p.client.play.nearby[&id].name.contains("金创药")
            && p.client.play.nearby[&id].name.contains('3')
    );
    let mut other = observer(&h);
    assert_eq!(ground(&other, false), (id, pos));
    assert!(!other.tick(50).contains(&Id::ObjectItem));
    let origin = other.server.current_map_index;
    let next = h.db.get_map_info_by_file_name("3").unwrap().index;
    travel(&h, &mut other, next, 2, 4);
    assert!(!other.client.play.nearby.contains_key(&id));
    travel(&h, &mut other, origin, pos.x, pos.y);
    other.tick(50);
    assert_eq!(ground(&other, false), (id, pos));
    assert_eq!(
        other.act(Action::PickUp),
        [Id::GainedItem, Id::ObjectRemove, Id::UserSlotsRefresh]
    );
    let taken = other
        .client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .find(|i| i.item_index == 658 && i.count >= 3)
        .unwrap();
    assert_ne!(taken.unique_id, 7654321);
    assert!(!other.client.play.nearby.contains_key(&id));
    let ids = p.tick(0);
    assert_eq!(ids.iter().filter(|&&i| i == Id::ObjectRemove).count(), 1);
    assert!(!ids.contains(&Id::GainedItem));
    assert!(!p.client.play.nearby.contains_key(&id));
    assert!(!p.tick(50).contains(&Id::ObjectRemove));
    assert!(other.act(Action::PickUp).is_empty());
}

#[test]
fn drop_rejects_dead_hero_bound_bad_count_and_forbidden_maps_and_consumes_destroy_only_items() {
    let h = supplies();
    let mut p = h.player();
    stock(&h, &mut p, 659, 1);
    let refused = |p: &mut Pair, req: RawPacket| {
        let frames = p.server.handle_packet(req);
        let ack = frames
            .iter()
            .map(|f| decode(f))
            .find(|p| p.id == Id::DropItem as i16)
            .unwrap();
        assert!(!SDropItem::decode(&ack.payload).unwrap().success);
        assert!(!p.receive(frames).contains(&Id::ObjectItem));
    };
    refused(&mut p, drop_request(1, false));
    stock(&h, &mut p, 658, 4);
    for (count, hero) in [(0, false), (5, false), (1, true)] {
        refused(&mut p, drop_request(count, hero));
    }
    h.world.lock().unwrap().set_player_hp_mp(1, 0, 0).unwrap();
    refused(&mut p, drop_request(1, false));
    assert_eq!(stored(&h, &p), Some(4));
    h.world.lock().unwrap().set_player_hp_mp(1, 1, 0).unwrap();
    stock(&h, &mut p, 660, 1);
    assert_eq!(
        p.act(Action::Drop(20)),
        [Id::DropItem, Id::UserSlotsRefresh]
    );
    assert_eq!(stored(&h, &p), None);
    let blocked = Setup::configure(false, |db| {
        for map in &mut db.map_infos {
            map.no_throw_item = true;
        }
    });
    let mut hero = blocked.player();
    stock(&blocked, &mut hero, 658, 1);
    refused(&mut hero, drop_request(1, false));
    assert_eq!(stored(&blocked, &hero), Some(1));
}

#[test]
fn unavailable_landing_cell_never_spends_gold_or_removes_an_item() {
    let h = supplies();
    let mut bytes = field();
    for x in 0..24 {
        for y in 0..24 {
            if (x, y) != (8, 8) {
                bytes[8 + (x * 24 + y) * 26 + 5] = 0x20;
            }
        }
    }
    fs::write(h.tmp.path().join("0.map"), bytes).unwrap();
    let mut p = h.player();
    stock(&h, &mut p, 658, 1);
    p.server.current_stats.as_mut().unwrap().gold = 300;
    let ids = p.send(CDropGold { amount: 300 }.encode().unwrap());
    assert!(!ids.contains(&Id::LoseGold), "{ids:?}");
    assert_eq!(p.server.current_stats.as_ref().unwrap().gold, 300);
    assert!(!p.act(Action::Drop(20)).contains(&Id::ObjectItem));
    assert_eq!(stored(&h, &p), Some(1));
    assert!(p.client.play.bag.inventory[20].is_some());
}

#[test]
fn failed_drop_or_pickup_cannot_publish_a_duplicate_or_erase_the_ground_item() {
    let h = supplies();
    let mut p = h.player();
    stock(&h, &mut p, 658, 4);
    let db = sql(&h);
    let fail = || {
        db.execute_batch("CREATE TRIGGER stop_loot BEFORE UPDATE ON characters BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap()
    };
    let retry = || db.execute_batch("DROP TRIGGER stop_loot;").unwrap();
    fail();
    assert!(!p.send(drop_request(4, false)).contains(&Id::ObjectItem));
    assert_eq!(stored(&h, &p), Some(4));
    retry();
    p.send(drop_request(4, false));
    assert_eq!(stored(&h, &p), None);
    let (id, pos) = ground(&p, false);
    goto(&h, &mut p, pos);
    fail();
    let ids = p.act(Action::PickUp);
    assert!(
        !ids.contains(&Id::GainedItem) && !ids.contains(&Id::ObjectRemove),
        "{ids:?}"
    );
    assert_eq!(ground(&p, false), (id, pos));
    assert_eq!(stored(&h, &p), None);
    retry();
    assert!(p.act(Action::PickUp).contains(&Id::GainedItem));
    p.logout();
    p.enter();
    assert_eq!(
        p.client
            .play
            .bag
            .inventory
            .iter()
            .flatten()
            .filter(|i| i.item_index == 658)
            .map(|i| i.count as u32)
            .sum::<u32>(),
        5
    );
    assert!(!p.client.play.nearby.contains_key(&id));
}

#[test]
fn gold_is_saved_before_publication_refuses_overflow_and_can_be_retried() {
    let h = supplies();
    let mut p = h.player();
    p.server.current_stats.as_mut().unwrap().gold = 3500;
    p.client.play.user.as_mut().unwrap().gold = 3500;
    let mut viewer = observer(&h);
    let request = |amount| CDropGold { amount }.encode().unwrap();
    for amount in [0, 3501, u32::MAX] {
        assert!(!p.send(request(amount)).contains(&Id::LoseGold));
    }
    assert_eq!(
        p.act(Action::DropGold(2200)),
        [Id::ObjectGold, Id::LoseGold]
    );
    let (id, pos) = ground(&p, true);
    assert_eq!(p.client.play.nearby[&id].name, "金币 × 2200");
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 1300);
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, p.server.current_char_index.unwrap())
            .unwrap()
            .unwrap()
            .gold,
        1300
    );
    let ids = viewer.tick(0);
    assert!(ids.contains(&Id::ObjectGold) && !ids.contains(&Id::LoseGold));
    goto(&h, &mut viewer, pos);
    viewer.server.current_stats.as_mut().unwrap().gold = i64::from(u32::MAX);
    assert!(!viewer.act(Action::PickUp).contains(&Id::GainedGold));
    assert_eq!(ground(&viewer, true).0, id);
    viewer.server.current_stats.as_mut().unwrap().gold = 11;
    viewer.client.play.user.as_mut().unwrap().gold = 11;
    h.world.lock().unwrap().set_player_hp_mp(2, 0, 0).unwrap();
    assert!(viewer.act(Action::PickUp).is_empty());
    h.world.lock().unwrap().set_player_hp_mp(2, 5, 0).unwrap();
    assert_eq!(
        viewer.act(Action::PickUp),
        [Id::GainedGold, Id::ObjectRemove]
    );
    assert!(p.tick(0).contains(&Id::ObjectRemove));
    viewer.logout();
    viewer.enter();
    assert_eq!(viewer.client.play.user.as_ref().unwrap().gold, 2211);
}

fn fight(group: bool) -> (Setup, Pair, Pair, u32) {
    let h = arena_with(&[(9, 8)], 1, |db| {
        let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        m.drops = vec![DropInfo {
            chance: 1,
            item_index: Some(221),
            gold: 0,
            grouped_drop: None,
            drop_type: 0,
            quest_required: false,
        }];
    });
    let (mut p, _) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    if group {
        for t in [&mut p, &mut other] {
            if !t.client.play.social.allow_group {
                t.act(Action::SwitchGroup);
            }
        }
        p.act(Action::Invite("路过少侠".into()));
        assert!(other.tick(0).contains(&Id::GroupInvite));
        other.act(Action::Reply(true));
        p.tick(0);
    }
    arm(&h);
    p.send(swing(0));
    let ids = p.tick(650);
    assert!(ids.contains(&Id::ObjectItem), "{ids:?}");
    other.tick(0);
    let (id, pos) = ground(&other, false);
    goto(&h, &mut other, pos);
    (h, p, other, id)
}

#[test]
fn monster_loot_excludes_strangers_for_a_minute_but_never_locks_out_party_members() {
    let (_h, mut owner, mut other, id) = fight(false);
    assert!(!other.act(Action::PickUp).contains(&Id::GainedItem));
    assert!(other
        .client
        .play
        .messages
        .back()
        .unwrap()
        .contains("其他玩家"));
    other.tick(60_000);
    assert!(!other.act(Action::PickUp).contains(&Id::GainedItem));
    other.tick(1);
    assert!(other.act(Action::PickUp).contains(&Id::GainedItem));
    owner.tick(0);
    assert!(!owner.client.play.nearby.contains_key(&id));
    let (_h, _owner, mut friend, _) = fight(true);
    assert!(friend.act(Action::PickUp).contains(&Id::GainedItem));
}

#[test]
fn setup_item_timeout_is_measured_in_minutes_and_expiry_removes_one_object() {
    let mut h = supplies();
    h.configure_ini(
        "Setup.ini",
        "[Game]\nItemTimeOut=2\nPlayerDiedItemTimeOut=8\n",
    );
    let mut p = h.player();
    stock(&h, &mut p, 658, 1);
    p.act(Action::Drop(20));
    let (id, _) = ground(&p, false);
    assert!(!p.tick(120000).contains(&Id::ObjectRemove));
    assert!(p.client.play.nearby.contains_key(&id));
    assert!(p.tick(1).contains(&Id::ObjectRemove));
    assert!(!p.client.play.nearby.contains_key(&id));
    assert!(!p.tick(1).contains(&Id::ObjectRemove));
}

#[test]
fn full_bag_skips_a_partial_stack_without_duplicate_items_and_takes_gold_on_the_same_tile() {
    let h = supplies();
    let mut bytes = field();
    for x in 0..24 {
        for y in 0..24 {
            if x != 8 || !(7..=8).contains(&y) {
                bytes[8 + (x * 24 + y) * 26 + 5] = 0x20;
            }
        }
    }
    fs::write(h.tmp.path().join("0.map"), bytes).unwrap();
    let mut p = h.player();
    stock(&h, &mut p, 658, 3);
    p.server.current_stats.as_mut().unwrap().gold = 17;
    p.client.play.user.as_mut().unwrap().gold = 17;
    assert!(p.send(drop_request(3, false)).contains(&Id::ObjectItem));
    assert!(p.act(Action::DropGold(17)).contains(&Id::ObjectGold));
    let (item_id, pos) = ground(&p, false);
    assert_eq!(pos, ground(&p, true).1);
    goto(&h, &mut p, pos);
    let fill = |count| {
        let mut w = h.world.lock().unwrap();
        let (mut inv, eq) = w.player_items(1).unwrap();
        for (i, slot) in inv.slots.iter_mut().enumerate() {
            let (id, n) = if i == 20 { (658, count) } else { (221, 1) };
            *slot = Some(create_fresh_user_item(
                h.db.get_item_info(id).unwrap(),
                6000 + i as u64,
                n,
            ));
        }
        w.set_player_items(1, inv, eq);
    };
    fill(9);
    let ids = p.act(Action::PickUp);
    assert!(
        ids.contains(&Id::GainedGold) && !ids.contains(&Id::GainedItem),
        "{ids:?}"
    );
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 17);
    assert_eq!(stored(&h, &p), Some(9));
    assert_eq!(ground(&p, false).0, item_id);
    assert!(!p.act(Action::PickUp).contains(&Id::ObjectRemove));
    assert_eq!(stored(&h, &p), Some(9));
    fill(7);
    assert!(p.act(Action::PickUp).contains(&Id::GainedItem));
    assert_eq!(stored(&h, &p), Some(10));
    assert_eq!(
        p.client.play.bag.inventory[20].as_ref().unwrap().unique_id,
        6020
    );
    assert!(!p.client.play.nearby.contains_key(&item_id));
}

fn challenge(boss: i32, item: i32, harvest: bool) {
    let h = arena_with(&[(9, 8)], 1, |db| {
        let map = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        map.respawns[0].monster_index = boss;
        let m = db
            .monster_infos
            .iter_mut()
            .find(|m| m.index == boss)
            .unwrap();
        // 固定一件实际配置中的装备必出，保留正式 AI、怪物编号和物品定义。
        m.drops.retain(|d| d.item_index == Some(item));
        assert_eq!(m.drops.len(), 1);
        m.drops[0].chance = 1;
        m.stats.set(Stat::HP, 1);
        m.stats.set(Stat::Agility, 0);
        m.view_range = 0;
        m.move_speed = 60000;
        m.attack_speed = 60000;
    });
    let (mut p, _) = caster(&h, 0, &[]);
    arm(&h);
    p.send(swing(0));
    let ids = p.tick(650);
    assert_eq!(health(&h, &p, 9, 8), 0);
    assert_eq!(ids.contains(&Id::ObjectItem), !harvest, "{ids:?}");
    if harvest {
        for _ in 0..2 {
            assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
            p.tick(350);
        }
        let ids = p.act(Action::Harvest(2));
        assert!(
            ids.contains(&Id::GainedItem) && ids.contains(&Id::ObjectHarvested),
            "{ids:?}"
        );
        p.tick(350);
        assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
    } else {
        let (_, pos) = ground(&p, false);
        goto(&h, &mut p, pos);
        assert!(p.act(Action::PickUp).contains(&Id::GainedItem));
    }
    let owned = |p: &Pair| {
        p.client
            .play
            .bag
            .inventory
            .iter()
            .flatten()
            .filter(|i| i.item_index == item)
            .map(|i| i.unique_id)
            .collect::<Vec<_>>()
    };
    let ids = owned(&p);
    assert_eq!(ids.len(), 1);
    p.logout();
    p.enter();
    assert_eq!(owned(&p), ids);
}

#[test]
fn ape_yields_wizard_ring_only_by_harvesting_and_never_twice() {
    challenge(321, 431, true);
}

#[test]
fn blood_demon_and_red_moon_drop_warrior_and_taoist_rings_on_ground() {
    challenge(322, 430, false);
    challenge(324, 432, false);
}

#[test]
fn six_shadow_bosses_drop_the_corresponding_armour_and_preserve_item_identity() {
    for (boss, armour) in [
        (17601, 343),
        (17602, 344),
        (17603, 345),
        (17604, 346),
        (17605, 347),
        (17606, 348),
    ] {
        challenge(boss, armour, false);
    }
}
