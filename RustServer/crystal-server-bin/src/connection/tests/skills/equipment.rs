use super::*;
use crystal_client_net::play::ObjectKind;
use crystal_shared_proto::item::{CEquipItem, CRemoveItem, ItemGrid};

fn find(p: &Pair, id: i32) -> usize {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .position(|s| s.as_ref().is_some_and(|item| item.item_index == id))
        .unwrap()
}

fn looks(other: &Pair) -> (i16, i16) {
    let ObjectKind::Player { weapon, armour, .. } = other.client.play.nearby[&1].kind else {
        panic!("观察目标不是玩家");
    };
    (weapon, armour)
}

#[test]
fn observer_sees_initial_armour_then_only_changed_appearance() {
    let h = Setup::new();
    let mut p = h.player();
    p.act(Action::Use(find(&p, 317)));
    let mut other = observer(&h);
    other.tick(0);
    assert_eq!(looks(&other), (-1, 1));
    assert_eq!(
        p.act(Action::Use(find(&p, 221))),
        [Id::EquipItem, Id::UserSlotsRefresh]
    );
    let updates = |ids: Vec<Id>| ids.iter().filter(|&&id| id == Id::PlayerUpdate).count();
    assert_eq!(updates(other.tick(50)), 1);
    assert_eq!(looks(&other), (0, 1));
    assert_eq!(updates(other.tick(50)), 0);
    p.act(Action::Unequip(0));
    assert_eq!(updates(other.tick(50)), 1);
    assert_eq!(looks(&other), (-1, 1));
}

#[test]
fn identification_binding_and_hp_cap_are_saved_before_ack() {
    let h = Setup::configure(false, |db| {
        let info = db.item_infos.iter_mut().find(|i| i.index == 221).unwrap();
        info.need_identify = true;
        info.bind |= 512;
        info.stats.entries.push((Stat::HP as u8, 30));
    });
    let mut p = h.player();
    let index = p.server.current_char_index.unwrap();
    let sword = find(&p, 221);
    let base = h.world.lock().unwrap().player_max_hp_mp(1).unwrap().0;
    assert_eq!(
        p.act(Action::Use(sword)),
        [
            Id::RefreshItem,
            Id::RefreshItem,
            Id::EquipItem,
            Id::UserSlotsRefresh
        ]
    );
    let (bag, eq, _) = h
        .store
        .load_character_items(ACCOUNT, index)
        .unwrap()
        .unwrap();
    assert!(bag.slots[sword].is_none());
    let saved = eq.slots[0].as_ref().unwrap();
    assert_eq!(saved.soul_bound_id, index);
    assert!(saved.identified);
    {
        let mut w = h.world.lock().unwrap();
        assert_eq!(w.player_max_hp_mp(1).unwrap().0, base + 30);
        w.set_player_hp_mp(1, base + 30, 0).unwrap();
    }
    assert_eq!(
        p.act(Action::Unequip(0)),
        [Id::RemoveItem, Id::HealthChanged, Id::UserSlotsRefresh]
    );
    assert_eq!(p.client.play.user.as_ref().unwrap().hp, base);
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, index)
            .unwrap()
            .unwrap()
            .hp,
        base
    );
    assert_eq!(
        p.act(Action::Use(find(&p, 221))),
        [Id::EquipItem, Id::UserSlotsRefresh]
    );
}

#[test]
fn warehouse_equip_requires_npc_and_swaps_on_both_grids() {
    let h = Setup::new();
    let mut p = h.player();
    let index = p.server.current_char_index.unwrap();
    let mut storage = crystal_server_core::account::AccountStorage::classic();
    storage.slots[0] = Some(create_fresh_user_item(
        h.db.get_item_info(222).unwrap(),
        5001,
        1,
    ));
    h.store.save_account_storage(ACCOUNT, &storage).unwrap();
    let grid = ItemGrid::Storage as u8;
    assert!(p.client.play.action(Action::EquipStored(0), p.now).is_err());
    assert_eq!(
        p.send(
            CEquipItem {
                grid,
                unique_id: 5001,
                to: 0
            }
            .encode()
            .unwrap()
        ),
        [Id::EquipItem]
    );
    assert!(p.client.play.bag.equipment[0].is_none());
    p.act(Action::Use(find(&p, 221)));
    let sword = p.client.play.bag.equipment[0].as_ref().unwrap().unique_id;
    shop(&h, &mut p);
    p.act(Action::Call("@Storage".into()));
    assert_eq!(
        p.act(Action::EquipStored(0)),
        [Id::EquipItem, Id::UserStorage, Id::UserSlotsRefresh]
    );
    assert_eq!(
        p.client.play.bag.storage[0].as_ref().unwrap().unique_id,
        sword
    );
    assert_eq!(p.client.play.bag.shape(0), 1);
    let saved = || {
        h.store
            .load_account_storage(ACCOUNT)
            .unwrap()
            .unwrap()
            .slots
    };
    assert_eq!(saved()[0].as_ref().unwrap().unique_id, sword);
    let remove = |to| {
        CRemoveItem {
            grid,
            unique_id: 5001,
            to,
        }
        .encode()
        .unwrap()
    };
    assert_eq!(p.send(remove(0)), [Id::RemoveItem]);
    assert_eq!(
        p.send(remove(79)),
        [Id::RemoveItem, Id::UserStorage, Id::UserSlotsRefresh]
    );
    assert_eq!(saved()[79].as_ref().unwrap().unique_id, 5001);
    assert!(h
        .store
        .load_character_items(ACCOUNT, index)
        .unwrap()
        .unwrap()
        .1
        .slots[0]
        .is_none());
}

#[test]
fn failed_equipment_save_does_not_change_stats_slots_or_visibility() {
    let h = Setup::new();
    let mut p = h.player();
    let mut other = observer(&h);
    other.tick(0);
    let sword = find(&p, 221);
    let dc = || h.world.lock().unwrap().player_stat(1, Stat::MaxDC).unwrap();
    let base = dc();
    p.server.save_character().unwrap();
    let db = rusqlite::Connection::open(h.tmp.path().join("accounts.db")).unwrap();
    db.execute_batch("CREATE TRIGGER stop_gear BEFORE UPDATE ON characters BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    let out = p.act(Action::Use(sword));
    assert!(out.contains(&Id::EquipItem));
    assert!(!out.contains(&Id::UserSlotsRefresh));
    assert_eq!(dc(), base);
    assert_eq!(find(&p, 221), sword);
    assert!(!other.tick(50).contains(&Id::PlayerUpdate));
    assert_eq!(looks(&other).0, -1);
    db.execute_batch("DROP TRIGGER stop_gear;").unwrap();
    assert!(p.act(Action::Use(sword)).contains(&Id::UserSlotsRefresh));
    assert!(dc() > base);
    assert!(other.tick(50).contains(&Id::PlayerUpdate));
}

#[test]
fn wrong_slot_gender_weight_owner_and_curse_cannot_be_bypassed_by_packets() {
    let h = Setup::configure(false, |db| {
        db.item_infos
            .iter_mut()
            .find(|i| i.index == 222)
            .unwrap()
            .weight = 255;
    });
    let mut p = h.player();
    let mut w = h.world.lock().unwrap();
    let (mut bag, mut eq) = w.player_items(1).unwrap();
    for (slot, id) in [(20, 221), (21, 318), (22, 222), (23, 221)] {
        bag.slots[slot] = Some(create_fresh_user_item(
            h.db.get_item_info(id).unwrap(),
            200 + slot as u64,
            1,
        ));
    }
    bag.slots[23].as_mut().unwrap().soul_bound_id = 12345;
    w.set_player_items(1, bag.clone(), eq.clone());
    drop(w);
    let try_slot = |unique_id, to| {
        CEquipItem {
            grid: 1,
            unique_id,
            to,
        }
        .encode()
        .unwrap()
    };
    for (id, slot) in [
        (220, -1),
        (220, 1),
        (220, 10),
        (220, 999),
        (221, 1),
        (222, 0),
        (223, 0),
    ] {
        assert_eq!(p.send(try_slot(id, slot)), [Id::EquipItem]);
    }
    assert!(h.world.lock().unwrap().player_items(1).unwrap().1.slots[0].is_none());
    let mut cursed = create_fresh_user_item(h.db.get_item_info(222).unwrap(), 9999, 1);
    cursed.cursed = true;
    eq.slots[0] = Some(cursed);
    h.world.lock().unwrap().set_player_items(1, bag, eq);
    assert_eq!(p.send(try_slot(220, 0)), [Id::EquipItem]);
    assert_eq!(
        p.send(
            CRemoveItem {
                grid: 1,
                unique_id: 9999,
                to: 18
            }
            .encode()
            .unwrap()
        ),
        [Id::RemoveItem]
    );
    let (bag, eq) = h.world.lock().unwrap().player_items(1).unwrap();
    assert_eq!(eq.slots[0].as_ref().unwrap().unique_id, 9999);
    assert_eq!(bag.slots[20].as_ref().unwrap().unique_id, 220);
    assert!(bag.slots[18].is_none());
}

#[test]
fn red_moon_equipment_requires_current_attack_magic_or_spirit_before_wearing() {
    for (class, id, stat, need, bonus) in [
        (0, 430, Stat::MaxDC, 40, 7),
        (1, 431, Stat::MaxMC, 28, 6),
        (2, 432, Stat::MaxSC, 25, 7),
    ] {
        let h = arena();
        let (mut p, _) = caster(&h, class, &[]);
        let ring = h.db.get_item_info(id).unwrap();
        assert_eq!(
            (ring.required_type, ring.required_amount),
            (3 + class, need as u8)
        );
        let mut w = h.world.lock().unwrap();
        let (mut bag, mut eq) = w.player_items(1).unwrap();
        bag.slots[20] = Some(create_fresh_user_item(ring, 8700, 1));
        eq.slots[0] = Some(create_fresh_user_item(
            h.db.get_item_info(221).unwrap(),
            8800,
            1,
        ));
        w.set_player_items(1, bag.clone(), eq.clone());
        let base = w.player_stat(1, stat).unwrap();
        drop(w);
        for current in [need - 1, need] {
            let mut w = h.world.lock().unwrap();
            eq.slots[0].as_mut().unwrap().added_stats.entries = vec![(stat as u8, current - base)];
            w.set_player_items(1, bag.clone(), eq.clone());
            assert_eq!(w.player_stat(1, stat), Some(current));
            drop(w);
            let mut out = Vec::new();
            p.server.refresh_bag(&mut out);
            p.receive(out);
            p.act(Action::Use(20));
            let w = h.world.lock().unwrap();
            let (after, actual) = w.player_items(1).unwrap();
            if current < need {
                assert_eq!(after.slots[20].as_ref().unwrap().unique_id, 8700);
                assert!(actual.slots[7].is_none());
            } else {
                assert!(after.slots[20].is_none());
                assert_eq!(actual.slots[7].as_ref().unwrap().unique_id, 8700);
                assert_eq!(w.player_stat(1, stat), Some(need + bonus));
            }
        }
        p.logout();
        p.enter();
        assert_eq!(p.client.play.attributes.total.get(stat), need + bonus);
    }
}
