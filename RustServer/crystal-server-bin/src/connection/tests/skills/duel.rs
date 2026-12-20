use super::*;
use crystal_client_net::play::Pose;
use crystal_server_core::account::CharacterPosition;

fn poll(p: &mut Pair) -> Vec<Id> {
    let frames = p.server.poll_outbound();
    p.receive(frames)
}

fn duel(h: &Setup, class: u8, skills: &[u8]) -> (Pair, Pair, i32) {
    let (mut a, _) = caster(h, class, skills);
    let mut b = observer(h);
    let field = h.db.get_map_info_by_file_name("3").unwrap().index;
    travel(h, &mut a, field, 12, 13);
    travel(h, &mut b, field, 13, 13);
    poll(&mut a);
    poll(&mut b);
    assert!(a.client.play.nearby.contains_key(&2));
    assert!(b.client.play.nearby.contains_key(&1));
    (a, b, field)
}

#[test]
fn peace_invalid_mode_and_safe_zone_never_injure_players() {
    let h = arena();
    let (mut a, mut b, field) = duel(&h, 0, &[]);
    arm(&h);
    assert!(!a
        .send(login::CChangeAMode { mode: 255 }.encode())
        .contains(&Id::ChangeAMode));
    assert!(!a
        .send(login::CChangePMode { mode: 4 }.encode())
        .contains(&Id::ChangePMode));
    assert!(a.act(Action::Mode(0)).contains(&Id::ChangeAMode));
    let before = h.world.lock().unwrap().player_current_hp_mp(2);
    assert!(a.send(swing(0)).contains(&Id::UserLocation));
    a.tick(2_000);
    assert!(!poll(&mut b).contains(&Id::Struck));
    assert_eq!(h.world.lock().unwrap().player_current_hp_mp(2), before);
    a.act(Action::Mode(5));
    travel(&h, &mut a, field, 10, 8);
    travel(&h, &mut b, field, 11, 8);
    assert!(a.send(swing(0)).contains(&Id::UserLocation));
    a.tick(500);
    assert!(!poll(&mut b).contains(&Id::Struck));
    assert_eq!(h.world.lock().unwrap().player_current_hp_mp(2), before);
}

#[test]
fn lethal_melee_and_instant_half_moon_have_identical_recipients_and_safe_revive() {
    for instant in [false, true] {
        let h = arena();
        let (mut a, mut b, field) = duel(&h, 0, &[4]);
        arm(&h);
        let y = if instant { 12 } else { 13 };
        if instant {
            travel(&h, &mut b, field, 13, y);
            assert!(a.send(toggle(4, 1)).contains(&Id::SpellToggle));
        }
        assert!(a.act(Action::Mode(5)).contains(&Id::ChangeAMode));
        h.world.lock().unwrap().set_player_hp_mp(2, 1, 0).unwrap();
        assert!(!b.send(login::CTownRevive.encode()).contains(&Id::Revived));
        let mut sent = a.send(swing(if instant { 4 } else { 0 }));
        if !instant {
            assert!(!a.tick(299).contains(&Id::ObjectDied));
            sent.extend(a.tick(1));
        }
        assert!(sent.contains(&Id::ObjectDied), "{instant} {sent:?}");
        assert!(!sent.contains(&Id::Death));
        let got = poll(&mut b);
        assert_eq!(
            got.iter().filter(|&&id| id == Id::Death).count(),
            1,
            "{instant} {got:?}"
        );
        assert!(got.contains(&Id::Struck));
        assert!(!got.contains(&Id::ObjectDied));
        assert!(b.client.play.dead);
        assert_eq!(b.client.play.motion.pose, Pose::Dead);
        assert_eq!(b.client.play.user.as_ref().unwrap().hp, 0);
        assert_eq!(a.client.play.nearby[&2].motion.pose, Pose::Dead);
        let index = b.server.current_char_index.unwrap();
        let mut bind = CharacterPosition {
            map_index: h.db.get_map_info_by_file_name("0").unwrap().index,
            x: 6,
            y: 8,
            direction: 0,
        };
        h.store
            .save_character_bind("Watch02", index, &bind)
            .unwrap();
        assert!(!b.act(Action::Revive).contains(&Id::Revived));
        assert!(b.client.play.dead);
        assert_eq!(
            h.world.lock().unwrap().player_current_hp_mp(2).unwrap().0,
            0
        );
        bind.x = 8;
        h.store
            .save_character_bind("Watch02", index, &bind)
            .unwrap();
        let ids = b.act(Action::Revive);
        assert_eq!(
            ids.iter()
                .copied()
                .filter(|id| matches!(id, Id::MapChanged | Id::HealthChanged | Id::Revived))
                .collect::<Vec<_>>(),
            [Id::MapChanged, Id::HealthChanged, Id::Revived],
            "{ids:?}"
        );
        assert!(!b.client.play.dead);
        assert_eq!(b.client.play.motion.pos, Position { x: 8, y: 8 });
        let expected = h.world.lock().unwrap().player_max_hp_mp(2).unwrap();
        let user = b.client.play.user.as_ref().unwrap();
        assert_eq!((user.hp, user.mp), expected);
        assert!(!b.send(login::CTownRevive.encode()).contains(&Id::Revived));
        a.tick(2_000);
        a.act(Action::Step(if instant { 1 } else { 2 }, false));
        assert_eq!(a.client.play.motion.pos, Position { x: 13, y });
        assert!(!a.client.play.nearby.contains_key(&2));
        b.logout();
        b.enter();
        assert_eq!(b.client.play.map.file, "0");
        assert_eq!(b.client.play.motion.pos, Position { x: 8, y: 8 });
        assert!(!b.client.play.dead);
    }
}

#[test]
fn moved_target_avoids_projectile_and_repulsion_faces_the_caster() {
    let h = arena();
    let (mut a, mut b, field) = duel(&h, 1, &[31, 32]);
    a.act(Action::Mode(5));
    arm(&h);
    let before = h.world.lock().unwrap().player_current_hp_mp(2).unwrap().0;
    assert!(a.send(command(31, 2, 13, 13)).contains(&Id::Magic));
    travel(&h, &mut b, field, 16, 13);
    a.tick(2000);
    assert_eq!(
        h.world.lock().unwrap().player_current_hp_mp(2).unwrap().0,
        before
    );
    travel(&h, &mut b, field, 13, 13);
    let ids = a.send(command(32, 0, 12, 13));
    assert!(ids.contains(&Id::ObjectPushed), "{ids:?}");
    assert!(!ids.contains(&Id::Pushed));
    let got = poll(&mut b);
    assert!(got.contains(&Id::Pushed), "{got:?}");
    assert!(!got.contains(&Id::ObjectPushed));
    let pos = b.client.play.motion.pos;
    assert_eq!(pos, a.client.play.nearby[&2].motion.pos);
    assert_eq!(b.client.play.motion.dir, 6);
    assert!((16..=17).contains(&pos.x));
    assert_eq!(pos.y, 13);
}

#[test]
fn poison_colour_vitals_and_logout_clear_are_consistent_for_both_clients() {
    for (item, mask) in [(710, 1), (711, 2)] {
        let h = arena();
        let (mut a, mut b, _) = duel(&h, 2, &[63]);
        a.act(Action::Mode(5));
        arm(&h);
        supply(&h, &mut a, item, 2);
        let hp = || h.world.lock().unwrap().player_current_hp_mp(2).unwrap();
        let before = hp();
        assert!(a.send(command(63, 2, 13, 13)).contains(&Id::Magic));
        a.tick(499);
        assert_eq!(hp(), before);
        assert!(a.tick(1).contains(&Id::ObjectPoisoned));
        let ids = poll(&mut b);
        assert_eq!(
            ids.iter().filter(|&&id| id == Id::Poisoned).count(),
            1,
            "{ids:?}"
        );
        assert!(!ids.contains(&Id::Struck));
        assert_eq!(b.client.play.condition.poison, mask);
        assert_eq!(a.client.play.condition_of(2).poison, mask);
        let after = hp();
        assert_eq!(after.0 < before.0, mask == 1);
        assert_eq!(before.1, after.1);
        let user = b.client.play.user.as_ref().unwrap();
        assert_eq!((user.hp, user.mp), after);
        a.logout();
        a.enter();
        let ids = b.tick(2001);
        assert!(ids.contains(&Id::Poisoned), "{ids:?}");
        assert_eq!(b.client.play.condition.poison, 0);
        assert_eq!(hp(), after);
        assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(0));
    }
}

#[test]
fn lethal_green_poison_awards_pk_once_and_clears_on_death() {
    let h = arena();
    let (mut a, mut b, _) = duel(&h, 2, &[63]);
    a.act(Action::Mode(5));
    arm(&h);
    supply(&h, &mut a, 710, 1);
    a.send(command(63, 2, 13, 13));
    a.tick(500);
    poll(&mut b);
    h.world.lock().unwrap().set_player_hp_mp(2, 1, 0).unwrap();
    a.tick(2000);
    assert!(!poll(&mut b).contains(&Id::Death));
    assert!(a.tick(1).contains(&Id::ObjectDied));
    let ids = poll(&mut b);
    assert_eq!(
        ids.iter().filter(|&&id| id == Id::Death).count(),
        1,
        "{ids:?}"
    );
    assert_eq!(b.client.play.condition.poison, 0);
    assert!(b.client.play.dead);
    assert!(!a.tick(2001).contains(&Id::ObjectDied));
    assert!(!poll(&mut b).contains(&Id::Death));
    assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(100));
    assert_eq!(
        a.client.play.user.as_ref().unwrap().name_colour_argb,
        0xff8b4513u32 as i32
    );
    assert_eq!(
        b.client.play.nearby[&1].name_colour_argb,
        0xff8b4513u32 as i32
    );
    a.logout();
    a.enter();
    assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(100));
    assert_eq!(
        a.client.play.user.as_ref().unwrap().name_colour_argb,
        0xffffff00u32 as i32
    );
    assert!(!a.tick(12_000).contains(&Id::ColourChanged));
    assert!(a.tick(1).contains(&Id::ColourChanged));
    assert_eq!(a.client.play.user.as_ref().unwrap().name_colour_argb, -1);
    assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(99));
}
