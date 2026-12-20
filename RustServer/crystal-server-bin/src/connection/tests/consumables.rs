use super::*;
use crystal_server_core::{
    account::{CharacterPosition, StoreError},
    item::create_fresh_user_item,
    stats::Stat,
};
use crystal_shared_proto::item_types::UserItemData;

fn stock(h: &Setup, p: &mut Pair, list: &[(i32, u16)]) {
    let mut w = h.world.lock().unwrap();
    let (mut bag, eq) = w.player_items(1).unwrap();
    for (index, &(id, count)) in list.iter().enumerate() {
        bag.slots[index] = Some(create_fresh_user_item(
            h.db.get_item_info(id).unwrap(),
            90_000 + index as u64,
            count,
        ));
    }
    w.set_player_items(1, bag, eq);
    drop(w);
    sync(p);
}

fn sync(p: &mut Pair) {
    let mut packets = vec![];
    p.server.refresh_bag(&mut packets);
    p.receive(packets);
}

fn regen(h: &Setup, p: &mut Pair, time: i64) -> Vec<Id> {
    let mut events = vec![];
    h.world
        .lock()
        .unwrap()
        .process_player_regen(time, &mut events);
    let mut frames = vec![];
    p.server.handle_world_events(events, &mut frames);
    p.receive(frames)
}

fn vitals(p: &Pair) -> (i32, i32) {
    let u = p.client.play.user.as_ref().unwrap();
    (u.hp, u.mp)
}

#[test]
fn potion_ticks_independent_from_natural_regen_and_mana_reaches_only_owner() {
    let h = Setup::new();
    let mut p = h.player();
    stock(&h, &mut p, &[(658, 2), (659, 1), (670, 1)]);
    let max = {
        let mut w = h.world.lock().unwrap();
        w.set_player_level_and_experience(1, 12, 0);
        w.process_player_regen(1000, &mut vec![]);
        w.set_player_hp_mp(1, 1, 0);
        w.player_max_hp_mp(1).unwrap()
    };
    assert!(max.0 > 20 && max.1 > 10);
    assert_eq!(p.act(Action::Use(1)), [Id::UseItem, Id::UserSlotsRefresh]);
    assert!(regen(&h, &mut p, 1199).is_empty());
    assert_eq!(regen(&h, &mut p, 1200), [Id::HealthChanged]);
    assert_eq!(vitals(&p), (1, 6));
    assert!(h.boxes.lock().unwrap().values().all(|q| q.is_empty()));
    assert_eq!(p.act(Action::Use(0)), [Id::UseItem, Id::UserSlotsRefresh]);
    assert_eq!(p.client.play.bag.inventory[0].as_ref().unwrap().count, 1);
    assert!(regen(&h, &mut p, 1399).is_empty());
    assert!(regen(&h, &mut p, 1400).contains(&Id::HealthChanged));
    assert_eq!(vitals(&p), (7, 12.min(max.1)));
    assert_eq!(
        p.act(Action::Use(2)),
        [Id::UseItem, Id::UserSlotsRefresh, Id::HealthChanged]
    );
    assert_eq!(vitals(&p), ((7 + 70).min(max.0), max.1));
    h.world.lock().unwrap().set_player_hp_mp(1, max.0, max.1);
    assert!(regen(&h, &mut p, 1450).is_empty());
    h.world.lock().unwrap().set_player_hp_mp(1, 2, 0);
    assert!(regen(&h, &mut p, 1600).is_empty(), "满值后不能保留剩余药效");
    p.act(Action::Use(0));
    h.world.lock().unwrap().set_player_hp_mp(1, 0, 0);
    assert!(regen(&h, &mut p, 1800).is_empty());
    h.world.lock().unwrap().set_player_hp_mp(1, 1, 0);
    assert!(regen(&h, &mut p, 2000).is_empty(), "死亡清空药效");
}

#[test]
fn learn_checks_class_level_and_duplicate_and_commits_skill_with_book() {
    let h = Setup::new();
    let mut p = h.player();
    let fire =
        h.db.item_infos
            .iter()
            .find(|i| i.item_type == 20 && i.shape == 31)
            .unwrap();
    stock(&h, &mut p, &[(973, 1), (973, 1), (fire.index, 1)]);
    let slot = p.server.current_char_index.unwrap();
    assert_eq!(p.act(Action::Use(0)), [Id::UseItem]);
    h.world
        .lock()
        .unwrap()
        .set_player_level_and_experience(1, 7, 0);
    assert_eq!(p.act(Action::Use(2)), [Id::UseItem]);
    let mut w = h.world.lock().unwrap();
    let result = w.use_consumable(
        1,
        90_000,
        || panic!(),
        |_, _, learned| {
            assert!(learned);
            Err(StoreError::Io(std::io::Error::other("模拟事务被中止")))
        },
    );
    assert!(result.is_err());
    assert!(w.player_magics(1).is_empty());
    assert_eq!(
        w.player_items(1).unwrap().0.slots,
        p.client.play.bag.inventory
    );
    drop(w);
    assert_eq!(
        p.act(Action::Use(0)),
        [Id::NewMagic, Id::UseItem, Id::UserSlotsRefresh]
    );
    assert_eq!(p.client.play.magics[0].spell, 1);
    assert_eq!(p.act(Action::Use(1)), [Id::UseItem]);
    let saved = h.store.load_character_magics(ACCOUNT, slot).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].spell, 1);
    let saved = h
        .store
        .load_character_items(ACCOUNT, slot)
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(saved.slots, p.client.play.bag.inventory);
    assert!(saved.slots[0].is_none() && saved.slots[1].is_some() && saved.slots[2].is_some());
    p.logout();
    p.enter();
    assert_eq!(p.client.play.magics[0].spell, 1);
}

fn change_weapon(h: &Setup, p: &mut Pair, change: impl FnOnce(&mut UserItemData)) {
    let mut w = h.world.lock().unwrap();
    let (bag, mut eq) = w.player_items(1).unwrap();
    change(eq.slots[0].as_mut().unwrap());
    w.set_player_items(1, bag, eq);
    drop(w);
    sync(p);
}

#[test]
fn oils_check_durability_and_luck_cap_and_water_unlocks_only_once() {
    let h = Setup::new();
    let mut p = h.player();
    stock(
        &h,
        &mut p,
        &[(706, 1), (707, 1), (709, 1), (123, 2), (221, 1)],
    );
    assert_eq!(p.act(Action::Use(1)), [Id::UseItem]);
    p.act(Action::Use(4));
    assert_eq!(p.act(Action::Use(0)), [Id::UseItem]);
    change_weapon(&h, &mut p, |w| {
        w.max_dura = 10000;
        w.current_dura = 4000;
        w.added_stats.entries.push((Stat::Luck as u8, 7));
        w.cursed = true;
    });
    assert_eq!(p.act(Action::Use(2)), [Id::UseItem]);
    assert!(p.act(Action::Use(0)).contains(&Id::ItemRepaired));
    let w = p.client.play.bag.equipment[0].as_ref().unwrap();
    assert_eq!((w.max_dura, w.current_dura), (9834, 9000));
    assert!(p.act(Action::Use(1)).contains(&Id::ItemRepaired));
    let w = p.client.play.bag.equipment[0].as_ref().unwrap();
    assert_eq!((w.max_dura, w.current_dura), (9834, 9834));
    change_weapon(&h, &mut p, |w| w.added_stats.entries.clear());
    assert!(p.act(Action::Use(2)).contains(&Id::RefreshItem));
    let w = p.client.play.bag.equipment[0].as_ref().unwrap();
    assert_eq!(w.added_stats.entries[0].1.abs(), 1);
    p.act(Action::Unequip(0));
    assert!(p.client.play.bag.equipment[0].is_some());
    assert!(p.act(Action::Use(3)).contains(&Id::UserSlotsRefresh));
    assert_eq!(p.act(Action::Use(3)), [Id::UseItem]);
    p.act(Action::Unequip(0));
    assert!(p.client.play.bag.equipment[0].is_none());
    let cursed = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .position(|i| i.as_ref().is_some_and(|v| v.cursed))
        .unwrap();
    p.act(Action::Use(cursed));
    p.act(Action::Unequip(0));
    assert!(p.client.play.bag.equipment[0].is_some());
}

#[test]
fn town_scroll_never_spends_on_blocked_destination_or_commit_failure() {
    let h = Setup::new();
    let mut p = h.player();
    stock(&h, &mut p, &[(719, 1)]);
    let index = p.server.current_char_index.unwrap();
    let map_index = h.db.get_map_info_by_file_name("3").unwrap().index;
    let mut pos = CharacterPosition {
        map_index,
        x: 6,
        y: 8,
        direction: 0,
    };
    h.store.save_character_bind(ACCOUNT, index, &pos).unwrap();
    let old = h.world.lock().unwrap().player_position(1);
    assert_eq!(p.act(Action::Use(0)), [Id::UseItem]);
    assert_eq!(h.world.lock().unwrap().player_position(1), old);
    pos.x = 4;
    let mut world = h.world.lock().unwrap();
    assert!(world
        .use_consumable(
            1,
            90_000,
            || Some(pos.clone()),
            |_, _, _| Err(StoreError::Io(std::io::Error::other("模拟写入失败")))
        )
        .is_err());
    assert_eq!(world.player_position(1), old);
    assert!(world.player_items(1).unwrap().0.slots[0].is_some());
    drop(world);
    h.store.save_character_bind(ACCOUNT, index, &pos).unwrap();
    let ids = p.act(Action::Use(0));
    assert!(
        ids.contains(&Id::TeleportIn) && ids.contains(&Id::UserSlotsRefresh),
        "{ids:?}"
    );
    assert_eq!(p.client.play.motion.pos, Position { x: 4, y: 8 });
    assert!(p.client.play.bag.inventory[0].is_none());
    p.logout();
    p.enter();
    assert_eq!(p.client.play.motion.pos, Position { x: 4, y: 8 });
    assert!(p.client.play.bag.inventory[0].is_none());
}
