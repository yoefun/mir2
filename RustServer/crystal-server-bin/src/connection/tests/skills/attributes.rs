use super::*;
use crystal_game_model::stats::Stats;
use crystal_server_core::world::BuffType;

fn compare(h: &Setup, p: &Pair) {
    use Stat::*;
    let world = h.world.lock().unwrap();
    let panel = &p.client.play.attributes;
    assert!(panel.loaded());
    for key in [
        HP,
        MP,
        MinAC,
        MaxAC,
        MinMAC,
        MaxMAC,
        MinDC,
        MaxDC,
        MinMC,
        MaxMC,
        MinSC,
        MaxSC,
        Accuracy,
        Agility,
        AttackSpeed,
        BagWeight,
        HandWeight,
        WearWeight,
        Luck,
    ] {
        assert_eq!(
            panel.total.get(key),
            world.player_stat(1, key).unwrap(),
            "{key:?}"
        );
    }
}

fn put(h: &Setup, p: &mut Pair, id: i32, count: u16) {
    let mut w = h.world.lock().unwrap();
    let (mut inv, eq) = w.player_items(1).unwrap();
    inv.slots[20] = Some(create_fresh_user_item(
        h.db.get_item_info(id).unwrap(),
        6000,
        count,
    ));
    w.set_player_items(1, inv, eq);
    drop(w);
    let mut out = Vec::new();
    p.server.refresh_bag(&mut out);
    p.receive(out);
}

#[test]
fn three_classes_share_growth_equipment_passives_and_relogin_attributes() {
    for (class, skills) in [(0, vec![1, 2]), (1, vec![31]), (2, vec![62])] {
        let h = arena();
        let (mut p, _) = caster(&h, class, &skills);
        compare(&h, &p);
        let sword = p
            .client
            .play
            .bag
            .inventory
            .iter()
            .position(|s| s.as_ref().is_some_and(|i| i.item_index == 221))
            .unwrap();
        let before = p.client.play.attributes.bag;
        assert!(p.act(Action::Use(sword)).contains(&Id::UserSlotsRefresh));
        compare(&h, &p);
        assert_eq!(
            p.client.play.attributes.bag + p.client.play.attributes.hand,
            before
        );
        assert_ne!(p.client.play.attributes.hand, 0);
        p.logout();
        p.enter();
        compare(&h, &p);
        p.act(Action::Unequip(0));
        compare(&h, &p);
        assert_eq!(p.client.play.attributes.bag, before);
    }
}

#[test]
fn apple_stats_only_reach_the_owner_and_expire_with_health_correction() {
    let h = arena_with(&[(12, 8)], 1000, |db| {
        db.item_infos
            .iter_mut()
            .find(|i| i.index == 674)
            .unwrap()
            .durability = 1;
    });
    let (mut p, _) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    other.tick(0);
    let base = p.client.play.attributes.total.clone();
    put(&h, &mut p, 674, 1);
    let packets = p.act(Action::Use(20));
    assert!(packets.contains(&Id::AddBuff), "{packets:?}");
    assert!(!other.tick(0).contains(&Id::AddBuff));
    compare(&h, &p);
    let hp = base.get(Stat::HP);
    assert_eq!(p.client.play.attributes.total.get(Stat::HP), hp + 50);
    assert_eq!(
        p.client.play.attributes.total.get(Stat::AttackSpeed),
        base.get(Stat::AttackSpeed) + 2
    );
    h.world
        .lock()
        .unwrap()
        .set_player_hp_mp(1, hp + 50, 0)
        .unwrap();
    let out = p.tick(60_000);
    assert!(
        out.contains(&Id::RemoveBuff) && out.contains(&Id::HealthChanged),
        "{out:?}"
    );
    assert_eq!(p.client.play.user.as_ref().unwrap().hp, hp);
    assert_eq!(p.client.play.attributes.total, base);
    compare(&h, &p);
}

#[test]
fn visible_defence_changes_do_not_accumulate_on_refresh() {
    let h = Setup::new();
    let mut p = h.player();
    let base = p.client.play.attributes.total.clone();
    let mut bonus = Stats::default();
    bonus.set(Stat::MaxAC, 7);
    for _ in 0..2 {
        let mut events = Vec::new();
        h.world.lock().unwrap().add_player_buff(
            1,
            BuffType::SoulShield,
            1200,
            bonus.clone(),
            vec![],
            &mut events,
        );
        crate::tick::dispatch(&h.world, &h.boxes, events);
        let out = p.tick(0);
        assert!(out.contains(&Id::AddBuff));
        compare(&h, &p);
        assert_eq!(
            p.client.play.attributes.total.get(Stat::MaxAC),
            base.get(Stat::MaxAC) + 7
        );
    }
    p.tick(2600);
    compare(&h, &p);
    assert_eq!(p.client.play.attributes.total, base);
}

#[test]
fn overloaded_path_steps_and_forced_run_packets_walk_one_tile_for_every_viewer() {
    let h = Setup::configure(false, |db| {
        let pot = db.item_infos.iter_mut().find(|i| i.index == 658).unwrap();
        pot.weight = 120;
        pot.stack_size = 100;
    });
    let mut p = h.player();
    let mut other = observer(&h);
    other.tick(0);
    put(&h, &mut p, 658, 80);
    assert!(p.client.play.attributes.overloaded());
    let pkt = p
        .client
        .play
        .action(Action::Step(0, true), p.now)
        .unwrap()
        .unwrap();
    assert_eq!(pkt.id, login::ClientPacketId::Walk as i16);
    p.send(pkt);
    assert_eq!(p.client.play.motion.pos, Position { x: 8, y: 7 });
    p.tick(600);
    other.tick(0);
    p.send(login::CRun { direction: 0 }.encode());
    let out = other.tick(0);
    assert!(
        out.contains(&Id::ObjectWalk) && !out.contains(&Id::ObjectRun),
        "{out:?}"
    );
    let expected = Position { x: 8, y: 6 };
    assert_eq!(p.client.play.motion.pos, expected);
    assert_eq!(other.client.play.nearby[&1].motion.pos, expected);
    let point = Position { x: 8, y: 3 };
    p.tick(600);
    p.act(Action::Navigate(Target::Tile(point), true));
    let pkt = p
        .client
        .play
        .advance(&Terrain::parse(field()).unwrap(), p.now)
        .unwrap()
        .unwrap();
    assert_eq!(pkt.id, login::ClientPacketId::Walk as i16);
}

#[test]
fn malformed_or_wrong_job_rules_leave_the_live_panel_intact() {
    let h = Setup::new();
    let mut p = h.player();
    let base = p.client.play.attributes.total.clone();
    let rules = world::configs::base_stats::encode_base_stats_for_job(world::Job::Wizard);
    for bytes in [&rules[..], &rules[..rules.len() - 1], &[][..]] {
        assert!(p.client.play.apply(Id::BaseStatsInfo, bytes, 0).is_err());
        assert_eq!(p.client.play.attributes.total, base);
    }
}
