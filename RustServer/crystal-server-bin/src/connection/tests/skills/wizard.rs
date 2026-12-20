use super::*;
use crystal_client_net::play::{ObjectKind, Pose};
use world::{combat::player_has_buff, BuffType};

fn mana(h: &Setup) -> i32 {
    h.world.lock().unwrap().player_current_hp_mp(1).unwrap().1
}

fn cast_once(h: &Setup, p: &mut Pair, spell: u8, id: u32, x: i32, y: i32) -> Vec<Id> {
    let before = mana(h);
    let info = h.db.get_magic_info(spell).unwrap();
    let cost = i32::from(info.base_cost) + 3 * i32::from(info.level_cost);
    let ids = p.send(command(spell, id, x, y));
    let ack = if spell == 5 { Id::MagicCast } else { Id::Magic };
    assert!(ids.contains(&ack), "技能 {spell} {ids:?}");
    if spell == 5 {
        assert!(!ids.contains(&Id::Magic));
    }
    assert_eq!(before - mana(h), cost, "技能 {spell}");
    assert_eq!(p.client.play.user.as_ref().unwrap().mp, before - cost);
    assert!(!p.send(command(spell, id, x, y)).contains(&ack));
    assert_eq!(before - mana(h), cost);
    ids
}

#[test]
fn bolts_apply_once_at_impact_and_logout_cancels_pending_damage() {
    for (spell, time) in [(31, 700), (34, 700), (36, 500)] {
        let h = arena();
        let (mut p, id) = caster(&h, 1, &[spell]);
        arm(&h);
        cast_once(&h, &mut p, spell, id, 12, 8);
        p.tick(time - 1);
        assert_eq!(health(&h, &p, 12, 8), 1000);
        p.tick(1);
        let after = health(&h, &p, 12, 8);
        assert!(after < 1000, "技能 {spell}");
        p.tick(3_000);
        assert_eq!(health(&h, &p, 12, 8), after);
        cast_once(&h, &mut p, spell, id, 12, 8);
        p.logout();
        p.enter();
        p.tick(time);
        assert_eq!(health(&h, &p, 12, 8), after);
    }
}

#[test]
fn hellfire_hits_three_four_tile_rays_with_staggered_delays() {
    let points = [(9, 8), (10, 6), (11, 11), (12, 8), (13, 8), (10, 9)];
    let h = arena_at(&points, 1000);
    let (mut p, _) = caster(&h, 1, &[35]);
    arm(&h);
    cast_once(&h, &mut p, 35, 0, 12, 8);
    p.tick(499);
    for (index, (x, y)) in points[..4].iter().copied().enumerate() {
        assert_eq!(health(&h, &p, x, y), 1000);
        p.tick(if index == 0 { 1 } else { 100 });
        assert!(health(&h, &p, x, y) < 1000, "{x} {y}");
    }
    p.tick(500);
    assert_eq!(health(&h, &p, 13, 8), 1000);
    assert_eq!(health(&h, &p, 10, 9), 1000);
}

#[test]
fn firebang_ice_storm_lightning_and_thunder_storm_follow_exact_cells() {
    let points = [(9, 8), (10, 6), (11, 7), (12, 8), (13, 9), (14, 8), (15, 8)];
    for (spell, hit) in [
        (38, &[2, 3, 4][..]),
        (46, &[2, 3, 4][..]),
        (40, &[0, 3, 5][..]),
        (42, &[0, 1][..]),
    ] {
        let h = arena_at(&points, 1000);
        let (mut p, _) = caster(&h, 1, &[spell]);
        arm(&h);
        cast_once(&h, &mut p, spell, 0, 12, 8);
        p.tick(499);
        assert!(points.iter().all(|&(x, y)| health(&h, &p, x, y) == 1000));
        p.tick(1);
        for (i, (x, y)) in points.iter().enumerate() {
            assert_eq!(
                health(&h, &p, *x, *y) < 1000,
                hit.contains(&i),
                "技能 {spell} {x} {y}"
            );
        }
    }
}

#[test]
fn firewall_is_cross_shaped_ticks_every_two_seconds_and_clears_for_observers() {
    let h = arena_at(&[(12, 8), (13, 8), (13, 9)], 1000);
    let (mut p, _) = caster(&h, 1, &[39]);
    let mut other = observer(&h);
    arm(&h);
    let count = |p: &Pair| {
        p.client
            .play
            .nearby
            .values()
            .filter(|o| matches!(o.kind, ObjectKind::Spell(39)))
            .count()
    };
    cast_once(&h, &mut p, 39, 0, 12, 8);
    p.tick(499);
    assert_eq!(count(&p), 0);
    p.tick(1);
    assert_eq!(count(&p), 5);
    let after = health(&h, &p, 12, 8);
    assert!(after < 1000);
    assert!(health(&h, &p, 13, 8) < 1000);
    assert_eq!(health(&h, &p, 13, 9), 1000);
    let frames = other.server.poll_outbound();
    other.receive(frames);
    assert_eq!(count(&other), 5);
    p.tick(1999);
    assert_eq!(health(&h, &p, 12, 8), after);
    p.tick(1);
    assert!(health(&h, &p, 12, 8) < after);
    let dest = h.db.get_map_info_by_file_name("3").unwrap().index;
    travel(&h, &mut p, dest, 8, 8);
    other.tick(50);
    assert_eq!(count(&p), 0);
    assert_eq!(count(&other), 0);
}

#[test]
fn shield_refreshes_real_damage_reduction_and_does_not_stack() {
    let h = arena();
    let (mut p, _) = caster(&h, 1, &[43]);
    let reduction = || {
        h.world
            .lock()
            .unwrap()
            .player_stat(1, Stat::DamageReductionPercent)
            .unwrap()
    };
    cast_once(&h, &mut p, 43, 0, 8, 8);
    p.tick(499);
    assert_eq!(reduction(), 0);
    assert!(p.tick(1).contains(&Id::AddBuff));
    assert_eq!(reduction(), 50);
    assert!(p.client.play.condition.shield);
    let seconds = p.client.play.buffs[&24].remaining_ms(p.now).unwrap();
    assert!(seconds > 5000);
    let mut other = observer(&h);
    assert!(other.client.play.condition_of(1).shield);
    p.tick(5000);
    assert_eq!(
        p.client.play.buffs[&24].remaining_ms(p.now),
        Some(seconds - 5000)
    );
    cast_once(&h, &mut p, 43, 0, 8, 8);
    p.tick(500);
    assert_eq!(reduction(), 50);
    assert!(p.tick(1_000_000).contains(&Id::RemoveBuff));
    assert!(!p.client.play.condition.shield);
    assert!(!p.client.play.buffs.contains_key(&24));
    let frames = other.server.poll_outbound();
    other.receive(frames);
    assert!(!other.client.play.condition_of(1).shield);
    assert_eq!(reduction(), 0);
}

#[test]
fn teleport_respects_bind_range_delay_and_mana_penalty() {
    let h = arena();
    let (mut p, _) = caster(&h, 1, &[37]);
    cast_once(&h, &mut p, 37, 0, 8, 8);
    assert!(!p.tick(199).contains(&Id::MapChanged));
    let ids = p.tick(1);
    assert!(ids.contains(&Id::MapChanged), "{ids:?}");
    assert!(p.client.play.motion.pos.distance(Position { x: 8, y: 8 }) <= 6);
    assert!(player_has_buff(
        &*h.world.lock().unwrap(),
        1,
        BuffType::TemporalFlux
    ));
    p.tick(30_000);
    assert!(!player_has_buff(
        &*h.world.lock().unwrap(),
        1,
        BuffType::TemporalFlux
    ));
}

#[test]
fn repulsion_checks_level_pushability_and_updates_both_views() {
    let h = arena_with(&[(9, 8)], 1000, |db| {
        let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        m.level = 1;
        m.can_push = true;
    });
    let (mut p, id) = caster(&h, 1, &[32]);
    let mut other = observer(&h);
    let ids = cast_once(&h, &mut p, 32, 0, 8, 8);
    assert!(ids.contains(&Id::ObjectPushed), "{ids:?}");
    let frames = other.server.poll_outbound();
    let ids = other.receive(frames);
    assert!(ids.contains(&Id::ObjectPushed), "{ids:?}");
    let pos = p.client.play.nearby[&id].motion.pos;
    assert!((12..=13).contains(&pos.x));
    assert_eq!(pos.y, 8);
    assert_eq!(pos, other.client.play.nearby[&id].motion.pos);
    let world = h.world.lock().unwrap();
    let (x, y, _) = world
        .monster_position(p.server.current_map_index, id.into())
        .unwrap();
    assert_eq!((x, y), (pos.x, pos.y));
}

#[test]
fn turn_undead_only_kills_undead_and_only_after_delay() {
    for undead in [false, true] {
        let h = arena_with(&[(12, 8)], 1000, |db| {
            let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
            m.level = 1;
            m.undead = undead;
        });
        let (mut p, id) = caster(&h, 1, &[44]);
        h.world
            .lock()
            .unwrap()
            .set_player_level_and_experience(1, 90, 0)
            .unwrap();
        cast_once(&h, &mut p, 44, id, 12, 8);
        p.tick(499);
        assert_eq!(health(&h, &p, 12, 8), 1000);
        let ids = p.tick(1);
        assert_eq!(ids.contains(&Id::ObjectDied), undead, "{ids:?}");
    }
}

#[test]
fn dash_stops_at_safe_zone_and_interpolates_successful_movement() {
    let h = arena();
    let (mut p, _) = caster(&h, 0, &[5]);
    let ids = cast_once(&h, &mut p, 5, 0, 8, 8);
    assert!(ids.contains(&Id::UserDashFail), "{ids:?}");
    assert_eq!(p.client.play.motion.pos, Position { x: 8, y: 8 });
    let dest = h.db.get_map_info_by_file_name("3").unwrap().index;
    travel(&h, &mut p, dest, 7, 12);
    p.tick(20000);
    let ids = cast_once(&h, &mut p, 5, 0, 8, 12);
    assert!(ids.contains(&Id::UserDash), "{ids:?}");
    let motion = &p.client.play.motion;
    assert_eq!(motion.pose, Pose::Run);
    assert_eq!(motion.from, Position { x: 7, y: 12 });
    assert_eq!(motion.pos.y, 12);
    assert!((12..=13).contains(&motion.pos.x));
    assert_eq!(motion.progress(p.now + 150), 0.5);
}

fn tameable(allowed: bool) -> Setup {
    arena_with(&[(12, 8)], 120, |db| {
        let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        m.can_tame = allowed;
        m.level = 1;
    })
}

#[test]
fn shock_delayed_taming_owner_name_and_expiry_are_synchronized() {
    let h = tameable(true);
    let (mut p, id) = caster(&h, 1, &[33]);
    let map = p.server.current_map_index;
    let mob = || {
        h.world
            .lock()
            .unwrap()
            .monsters_for_map(map)
            .into_iter()
            .find(|m| m.id == u64::from(id))
            .unwrap()
    };
    assert_eq!(p.client.play.nearby[&id].name, "稻草人");
    for _ in 0..60 {
        let m = mob();
        let mut w = h.world.lock().unwrap();
        let (hp, mp) = w.player_max_hp_mp(1).unwrap();
        w.set_player_hp_mp(1, hp, mp).unwrap();
        drop(w);
        cast_once(&h, &mut p, 33, id, m.x, m.y);
        p.tick(499);
        assert!(mob().owner_session_id.is_none());
        let got = p.tick(1);
        if mob().is_pet {
            assert!(got.contains(&Id::ObjectName), "{got:?}");
            break;
        }
        p.tick(2000);
    }
    let pet = mob();
    assert_eq!(pet.owner_session_id, Some(1));
    assert_eq!(pet.max_pet_level, 7);
    assert_eq!(pet.respawn_index, 0);
    let expected = format!("稻草人({ROLE})");
    assert_eq!(p.client.play.nearby[&id].name, expected);
    let mut late = observer(&h);
    assert_eq!(late.client.play.nearby[&id].name, expected);
    p.tick(2000);
    let m = mob();
    cast_once(&h, &mut p, 33, id, m.x, m.y);
    p.tick(499);
    assert_eq!(mob().shock_time_ms, 0);
    p.tick(1);
    assert_eq!(mob().shock_time_ms, p.now as i64 + 25_000);
    assert_eq!(mob().owner_session_id, Some(1));
    p.tick((pet.tame_until_ms as u64) - p.now - 1);
    assert!(mob().is_pet);
    assert!(p.tick(1).contains(&Id::ObjectName));
    assert!(!mob().is_pet);
    assert_eq!(mob().owner_session_id, None);
    let frames = late.server.poll_outbound();
    late.receive(frames);
    assert_eq!(late.client.play.nearby[&id].name, "稻草人");
    assert_eq!(p.client.play.nearby[&id].name, "稻草人");
}

#[test]
fn shock_rechecks_map_and_cannot_tame_forbidden_monster() {
    for allowed in [false, true] {
        let h = tameable(allowed);
        let (mut p, id) = caster(&h, 1, &[33]);
        let original = p.server.current_map_index;
        let other = h.db.get_map_info_by_file_name("3").unwrap().index;
        for _ in 0..12 {
            let mut w = h.world.lock().unwrap();
            let (hp, mp) = w.player_max_hp_mp(1).unwrap();
            w.set_player_hp_mp(1, hp, mp).unwrap();
            drop(w);
            cast_once(&h, &mut p, 33, id, 12, 8);
            if allowed {
                travel(&h, &mut p, other, 8, 8);
            }
            p.tick(2000);
            let m = h.world.lock().unwrap().monsters_for_map(original).remove(0);
            assert!(!m.is_pet);
            if allowed {
                assert_eq!(m.shock_time_ms, 0);
                travel(&h, &mut p, original, 8, 8);
            }
        }
    }
}
