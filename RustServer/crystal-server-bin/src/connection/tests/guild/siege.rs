use super::*;
use crystal_server_core::world::siege::{Battle, SiegeState, SiegeWrite};

fn siege() -> Setup {
    Setup::configure(false, |db| {
        let server = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crystal-server-core/tests/fixtures/jev/Server.MirDB");
        let mut map = map::load_conquest_infos_from_mirdb(&server)
            .unwrap()
            .remove(0);
        assert_eq!((map.id.0, map.conquest_type, map.game), (1, 0, 3));
        map.map_index = db.get_map_info_by_file_name("0").unwrap().index;
        map.palace_index = db.get_map_info_by_file_name("3").unwrap().index;
        map.location_x = 16;
        map.location_y = 14;
        map.size = 3;
        map.gates.clear();
        map.walls.clear();
        map.guards.clear();
        db.map_infos
            .iter_mut()
            .find(|m| m.index == map.map_index)
            .unwrap()
            .movements[0]
            .conquest_index = 1;
        install_npc(db, 0, 44, "BichonProvince/BichonWall/Administrator");
        let mut officer = db.npc_infos[0].clone();
        officer.map_index = map.palace_index;
        db.npc_infos.push(officer);
        install_npc(db, 1, 304, "MongchonProvince/SabukWall/Conquest");
        let mut shop = db.npc_infos[0].clone();
        shop.index = 172;
        shop.location_x = 11;
        shop.location_y = 11;
        shop.file_name = "MongchonProvince/SabukWall/Potion".into();
        let script =
            "[@MAIN]\n#SAY\n<购买/@Buy>\n[@Buy]\n#SAY\n<返回/@Main>\n[Trade]\n(HP)DrugSmall 5";
        db.npc_books.insert(
            shop.index,
            Arc::new(Book::parse(
                &shop.file_name,
                &script.lines().map(str::to_owned).collect::<Vec<_>>(),
            )),
        );
        db.npc_infos.push(shop);
        db.conquest_infos = vec![map];
    })
}

fn enter(p: &mut Pair, id: i32) {
    p.tick(50);
    p.client.play.merchant.id = Some(npc_object_id(id));
    let ids = p.act(Action::Call("@MAIN".into()));
    assert!(
        ids.contains(&Id::NpcResponse),
        "{id} {ids:?} {:?}",
        p.client.play.messages
    );
}

fn choose(p: &mut Pair, key: &str) -> Vec<Id> {
    let merchant = &p.client.play.merchant;
    assert!(
        merchant.choices.iter().any(|(_, k)| k == key),
        "{key} {:?} {:?}",
        merchant.page,
        merchant.choices
    );
    p.act(Action::Call(key.into()))
}

fn request(p: &mut Pair) -> Vec<Id> {
    enter(p, 44);
    choose(p, "@REQUESTCASTLEWAR");
    choose(p, "@REQUESTCASTLEWARNOW")
}

fn prepare(h: &Setup, p: &mut Pair) {
    material(h, p, 871);
    balance(p, 1_000_400);
}
fn apply(h: &Setup, p: &mut Pair) -> Battle {
    prepare(h, p);
    let ids = request(p);
    assert!(
        ids.contains(&Id::LoseGold),
        "{ids:?} {:?}",
        p.client.play.merchant.page
    );
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 400);
    assert!(p.client.play.bag.inventory[30].is_none());
    let state = saved(h);
    let b = state.battle.unwrap();
    assert!(p.client.play.merchant.page.join("").contains(&b.date()));
    b
}

fn saved(h: &Setup) -> SiegeState {
    let state = h.store.load_siege().unwrap().unwrap();
    assert_eq!(h.world.lock().unwrap().siege_state(), Some(&state));
    state
}
fn jump(h: &Setup, p: &mut Pair, to: i64) -> Vec<Id> {
    let now = h.world.lock().unwrap().calendar_ms();
    assert!(to >= now);
    p.tick((to - now) as u64)
}
fn tile(h: &Setup, p: &mut Pair, palace: bool, x: i32, y: i32) {
    let layout = &h.db.conquest_infos[0];
    skills::travel(
        h,
        p,
        if palace {
            layout.palace_index
        } else {
            layout.map_index
        },
        x,
        y,
    );
    poll(p);
}

fn ownership(h: &Setup, name: &str) {
    let mut w = h.world.lock().unwrap();
    let state = SiegeState {
        owner: Some(w.get_guild_info_by_name(name).unwrap().id),
        ..Default::default()
    };
    h.store.save_siege(&state, SiegeWrite::State).unwrap();
    w.restore_siege(state).unwrap();
}

#[test]
fn siege_application_is_leader_only_requires_confirmation_and_recovers_a_single_payment() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    join(&mut a, &mut b);
    prepare(&h, &mut b);
    assert!(!request(&mut b).contains(&Id::LoseGold));
    balance(&mut a, 1_000_400);
    assert!(!request(&mut a).contains(&Id::LoseGold));
    assert!(h.store.load_siege().unwrap().is_none());
    prepare(&h, &mut a);
    enter(&mut a, 44);
    assert!(a
        .act(Action::Call("@REQUESTCASTLEWARNOW".into()))
        .is_empty());
    assert_eq!(a.client.play.user.as_ref().unwrap().gold, 1_000_400);
    let idx = a.server.current_char_index.unwrap();
    let battle = apply(&h, &mut a);
    assert!(battle.defender.is_none());
    assert!(!a
        .act(Action::Call("@REQUESTCASTLEWARNOW".into()))
        .contains(&Id::LoseGold));
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .gold,
        400
    );
    assert!(h
        .store
        .load_character_items(ACCOUNT, idx)
        .unwrap()
        .unwrap()
        .0
        .slots[30]
        .is_none());
    prepare(&h, &mut a);
    assert!(!request(&mut a).contains(&Id::LoseGold));
    assert_eq!(a.client.play.user.as_ref().unwrap().gold, 1_000_400);
    assert!(a.client.play.bag.inventory[30].is_some());
    let state = saved(&h);
    a.logout();
    b.logout();
    let mut restored = World::new((*h.db).clone(), h.config.clone());
    restored.init_guilds_from_db(h.store.load_all_guilds().unwrap());
    restored.restore_siege(state).unwrap();
    assert_eq!(restored.siege_state().unwrap().battle, Some(battle));
    *h.world.lock().unwrap() = restored;
    a.enter();
    enter(&mut a, 44);
    choose(&mut a, "@REQUESTCASTLEWAR");
    assert!(a
        .client
        .play
        .merchant
        .page
        .join("")
        .contains(&battle.date()));
}

#[test]
fn contested_palace_ignores_corpses_retains_last_holder_and_lets_the_defender_recapture() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    let mut c = player(&h, 3);
    found(&h, &mut a, FIRST);
    found(&h, &mut b, SECOND);
    ownership(&h, SECOND);
    let battle = apply(&h, &mut a);
    tile(&h, &mut a, true, 12, 13);
    tile(&h, &mut b, true, 13, 13);
    tile(&h, &mut c, true, 13, 14);
    jump(&h, &mut a, battle.start_ms - 1);
    assert_eq!(saved(&h).owner, battle.defender);
    assert!(jump(&h, &mut a, battle.start_ms).contains(&Id::Chat));
    assert!(poll(&mut c).contains(&Id::Chat));
    assert_eq!(saved(&h).owner, battle.defender);
    tile(&h, &mut b, false, 16, 14);
    a.tick(1000);
    assert_eq!(saved(&h).owner, battle.defender);
    tile(&h, &mut c, false, 14, 12);
    assert!(a.tick(1000).contains(&Id::Chat));
    assert_eq!(saved(&h).owner, Some(battle.challenger));
    tile(&h, &mut b, true, 13, 13);
    skills::arm(&h);
    h.world.lock().unwrap().set_player_hp_mp(2, 1, 0).unwrap();
    a.act(Action::Mode(3));
    a.tick(2000);
    a.send(skills::swing(0));
    a.tick(300);
    assert!(poll(&mut b).contains(&Id::Death));
    assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(0));
    tile(&h, &mut a, false, 16, 14);
    a.tick(1000);
    assert_eq!(saved(&h).owner, Some(battle.challenger));
    b.act(Action::Revive);
    assert!(!b.client.play.dead);
    tile(&h, &mut b, true, 13, 13);
    a.tick(1000);
    assert_eq!(saved(&h).owner, battle.defender);
    jump(&h, &mut a, battle.end_ms);
    assert!(saved(&h).battle.is_none());
    tile(&h, &mut b, false, 8, 8);
    tile(&h, &mut a, true, 8, 8);
    a.tick(2000);
    assert_eq!(saved(&h).owner, battle.defender);
    assert!(a
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains("攻城战结束")));
}

fn quote(p: &mut Pair) -> u32 {
    enter(p, 172);
    assert!(choose(p, "@BUY").contains(&Id::NpcGoods));
    p.client.play.merchant.goods[0].price
}

fn set_tax(p: &mut Pair, option: &str) {
    enter(p, 304);
    choose(p, "@TAX");
    choose(p, option);
}

#[test]
fn sabuk_quotes_exempt_owner_block_stale_prices_and_credit_only_transaction_differences() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    ownership(&h, FIRST);
    tile(&h, &mut b, true, 14, 12);
    enter(&mut b, 304);
    assert!(!b
        .client
        .play
        .merchant
        .choices
        .iter()
        .any(|(_, k)| k == "@TAX" || k == "@WITHDRAWAL"));
    assert!(b.act(Action::Call("@TAX4".into())).is_empty());
    assert_eq!(saved(&h).tax, 0);
    tile(&h, &mut b, false, 12, 12);
    let base = h.db.get_item_info(658).unwrap().price * 5;
    assert_eq!(quote(&mut b), base);
    tile(&h, &mut a, true, 12, 12);
    set_tax(&mut a, "@TAX4");
    assert_eq!(saved(&h).tax, 25);
    let before = b.client.play.user.as_ref().unwrap().gold;
    assert!(!b.act(Action::Buy(0)).contains(&Id::LoseGold));
    assert_eq!(b.client.play.user.as_ref().unwrap().gold, before);
    let cost = quote(&mut b);
    assert_eq!(cost, base * 5 / 4);
    assert!(b.act(Action::Buy(0)).contains(&Id::LoseGold));
    assert_eq!(b.client.play.user.as_ref().unwrap().gold, before - cost);
    assert_eq!(saved(&h).treasury, cost - base);
    tile(&h, &mut a, false, 8, 8);
    assert_eq!(quote(&mut a), base);
    assert!(a.act(Action::Buy(0)).contains(&Id::LoseGold));
    assert_eq!(saved(&h).treasury, cost - base);
    tile(&h, &mut a, true, 8, 8);
    enter(&mut a, 304);
    choose(&mut a, "@WITHDRAWAL");
    assert!(choose(&mut a, "@WITHDRAWAL1").contains(&Id::GuildStorageGoldChange));
    assert_eq!(saved(&h).treasury, 0);
    assert_eq!(
        a.client.play.social.guild.as_ref().unwrap().gold,
        cost - base
    );
    assert_eq!(h.store.load_all_guilds().unwrap()[0].gold, cost - base);
    assert!(!a
        .act(Action::Call("@WITHDRAWAL1".into()))
        .contains(&Id::GuildStorageGoldChange));
}

#[test]
fn failed_registration_capture_merchant_and_treasury_writes_never_publish_unpaid_changes() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    prepare(&h, &mut a);
    a.server.save_character().unwrap();
    let db = rusqlite::Connection::open(h.tmp.path().join("accounts.db")).unwrap();
    let fail = || {
        db.execute_batch("CREATE TRIGGER stop_save BEFORE INSERT ON sabuk BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap()
    };
    let recover = || db.execute_batch("DROP TRIGGER stop_save;").unwrap();
    fail();
    assert!(!request(&mut a).contains(&Id::LoseGold));
    assert!(h.store.load_siege().unwrap().is_none());
    assert!(a.client.play.bag.inventory[30].is_some());
    assert_eq!(a.server.current_stats.as_ref().unwrap().gold, 1_000_400);
    let idx = a.server.current_char_index.unwrap();
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .gold,
        1_000_400
    );
    recover();
    let battle = apply(&h, &mut a);
    tile(&h, &mut a, true, 12, 12);
    fail();
    jump(&h, &mut a, battle.start_ms);
    assert_eq!(saved(&h).owner, None);
    recover();
    a.tick(1000);
    assert_eq!(saved(&h).owner, Some(battle.challenger));
    jump(&h, &mut a, battle.end_ms);
    set_tax(&mut a, "@TAX1");
    let cost = quote(&mut b);
    let held = b.client.play.user.as_ref().unwrap().gold;
    let inventory = b.client.play.bag.inventory.clone();
    fail();
    assert!(!b.act(Action::Buy(0)).contains(&Id::LoseGold));
    assert_eq!(saved(&h).treasury, 0);
    assert_eq!(
        b.server.current_stats.as_ref().unwrap().gold,
        i64::from(held)
    );
    assert_eq!(b.client.play.bag.inventory, inventory);
    recover();
    assert!(b.act(Action::Buy(0)).contains(&Id::LoseGold));
    let tax = cost - h.db.get_item_info(658).unwrap().price * 5;
    assert_eq!(saved(&h).treasury, tax);
    assert_ne!(tax, 0);
    fail();
    enter(&mut a, 304);
    choose(&mut a, "@WITHDRAWAL");
    assert!(!choose(&mut a, "@WITHDRAWAL1").contains(&Id::GuildStorageGoldChange));
    assert_eq!(saved(&h).treasury, tax);
    assert_eq!(h.store.load_all_guilds().unwrap()[0].gold, 0);
    assert_eq!(a.client.play.social.guild.as_ref().unwrap().gold, 0);
}

#[test]
fn city_ownership_gates_only_the_reserved_palace_door_and_blocks_orphaned_disband() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    ownership(&h, FIRST);
    let gate = |p: &mut Pair| {
        tile(&h, p, false, 10, 8);
        p.tick(2000);
        p.act(Action::Step(2, false))
    };
    assert!(!gate(&mut b).contains(&Id::MapChanged));
    assert_eq!(b.server.current_map_index, h.db.conquest_infos[0].map_index);
    tile(&h, &mut b, false, 14, 12);
    assert!(gate(&mut a).contains(&Id::MapChanged));
    assert_eq!(
        a.server.current_map_index,
        h.db.conquest_infos[0].palace_index
    );
    assert!(!a
        .act(Action::Chat("@退出行会".into()))
        .contains(&Id::GuildStatus));
    assert_eq!(h.store.load_all_guilds().unwrap().len(), 1);
}

#[test]
fn ending_after_outage_skips_retroactive_capture_and_keeps_the_last_persisted_holder() {
    let h = siege();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    found(&h, &mut b, SECOND);
    ownership(&h, SECOND);
    let battle = apply(&h, &mut a);
    tile(&h, &mut a, true, 12, 12);
    jump(&h, &mut a, battle.end_ms + 1);
    assert_eq!(saved(&h).owner, battle.defender);
    assert!(saved(&h).battle.is_none());
}

#[test]
fn a_suspended_host_advances_calendar_deadlines_without_fast_forwarding_combat() {
    let h = siege();
    let mut a = player(&h, 1);
    found(&h, &mut a, FIRST);
    let battle = apply(&h, &mut a);
    let mut w = h.world.lock().unwrap();
    let frame = w.current_time_ms() + 50;
    w.sync_calendar(frame, battle.start_ms);
    let events = crate::simulation::advance(&mut w, frame, h.store.as_ref());
    assert_eq!(w.current_time_ms(), frame);
    assert_eq!(w.calendar_ms(), battle.start_ms);
    assert!(events.iter().any(|e|matches!(e,world::WorldEvent::PartySystemMessage{message,..} if message.contains("攻城战开始"))));
    w.sync_calendar(frame + 50, 0);
    crate::simulation::advance(&mut w, frame + 50, h.store.as_ref());
    assert_eq!(w.calendar_ms(), battle.start_ms + 50);
    w.sync_calendar(frame + 100, battle.end_ms);
    crate::simulation::advance(&mut w, frame + 100, h.store.as_ref());
    assert_eq!(w.current_time_ms(), frame + 100);
    assert!(w.siege_state().unwrap().battle.is_none());
}
