use super::{attacks::once, *};
use crystal_client_net::play::{MonsterEffect, Pose};

fn enemy(ai: u8, image: u16) -> Setup {
    arena_with(&[(13, 13)], 1000, |db| {
        let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        m.ai = ai;
        m.image = image;
        m.view_range = 8;
        m.attack_speed = 2000;
        for key in [Stat::MinDC, Stat::MaxDC, Stat::MinMC, Stat::MaxMC] {
            m.stats.set(key, 10);
        }
        m.stats.set(Stat::Accuracy, 100);
        for key in [Stat::AttackBonus, Stat::CriticalDamage, Stat::CriticalRate] {
            m.stats.set(key, 0);
        }
    })
}

fn hp(h: &Setup, sid: u32) -> i32 {
    h.world.lock().unwrap().player_current_hp_mp(sid).unwrap().0
}

#[test]
fn axe_skeleton_retreats_before_throw_and_hits_after_flight() {
    let h = enemy(8, 24);
    let (mut p, id) = caster(&h, 0, &[]);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 10, 13);
    let before = hp(&h, 1);
    let step = p.tick(3000);
    assert!(!step.contains(&Id::ObjectRangeAttack));
    let a = &p.client.play.nearby[&id];
    assert_eq!((a.motion.pos.x, a.motion.pos.y), (14, 13));
    assert!(!p.tick(299).contains(&Id::ObjectRangeAttack));
    let cast = p.tick(1);
    once(&cast, Id::ObjectRangeAttack);
    let actor = &p.client.play.nearby[&id];
    assert_eq!(actor.motion.pose, Pose::Shoot);
    let (kind, shot) = p.client.play.monster_effects.pop_front().unwrap();
    assert_eq!(kind, MonsterEffect::Ranged(24));
    assert_eq!((shot.owner, shot.target_id), (id, 1));
    assert_eq!(shot.from, actor.motion.pos);
    assert_eq!(shot.to, p.client.play.motion.pos);
    assert!(!cast.contains(&Id::ObjectAttack));
    assert!(!p.tick(699).contains(&Id::Struck));
    assert_eq!(hp(&h, 1), before);
    let impact = p.tick(1);
    once(&impact, Id::Struck);
    assert!(hp(&h, 1) < before);
    assert!(!p.tick(1299).contains(&Id::ObjectRangeAttack));
    once(&p.tick(1), Id::ObjectRangeAttack);
}

#[test]
fn committed_hit_tracks_same_map_but_never_crosses_map_or_logout() {
    for scenario in ["move", "map", "logout"] {
        let h = enemy(0, 9);
        let (mut p, _) = caster(&h, 0, &[]);
        let map = p.server.current_map_index;
        travel(&h, &mut p, map, 12, 13);
        once(&p.tick(3000), Id::ObjectAttack);
        match scenario {
            "move" => travel(&h, &mut p, map, 10, 12),
            "map" => {
                let dst = h.db.get_map_info_by_file_name("3").unwrap().index;
                travel(&h, &mut p, dst, 2, 4);
            }
            _ => {
                p.logout();
                p.enter();
                assert_eq!(p.server.current_map_index, map);
            }
        }
        let before = hp(&h, 1);
        let got = p.tick(300);
        assert_eq!(
            got.contains(&Id::Struck),
            scenario == "move",
            "{scenario} {got:?}"
        );
        assert_eq!(hp(&h, 1) < before, scenario == "move", "{scenario}");
    }
}

#[test]
fn spearman_line_has_distinct_hits_and_private_vitals() {
    let h = enemy(29, 90);
    let (mut p, _) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 12, 13);
    travel(&h, &mut other, map, 11, 13);
    once(&p.tick(3000), Id::ObjectAttack);
    once(&other.tick(0), Id::ObjectAttack);
    let before = hp(&h, 2);
    assert!(!p.tick(299).contains(&Id::Struck));
    once(&p.tick(1), Id::Struck);
    let seen = other.tick(49);
    once(&seen, Id::ObjectStruck);
    assert!(!seen.contains(&Id::Struck) && !seen.contains(&Id::HealthChanged));
    assert_eq!(hp(&h, 2), before);
    once(&other.tick(1), Id::Struck);
    assert!(hp(&h, 2) < before);
    let seen = p.tick(0);
    once(&seen, Id::ObjectStruck);
    assert!(!seen.contains(&Id::HealthChanged));
}

#[test]
fn red_moon_announces_one_swing_and_marks_each_target_before_damage() {
    let h = enemy(13, 62);
    let (mut p, _) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 11, 13);
    travel(&h, &mut other, map, 14, 10);
    let start = [hp(&h, 1), hp(&h, 2)];
    let attack = p.tick(3000);
    once(&attack, Id::ObjectAttack);
    let second = other.tick(0);
    once(&second, Id::ObjectAttack);
    for client in [&p, &other] {
        let marks = client
            .client
            .play
            .monster_effects
            .iter()
            .map(|(kind, cast)| (*kind, cast.target_id))
            .collect::<Vec<_>>();
        assert_eq!(
            marks,
            [(MonsterEffect::RedMoon, 1), (MonsterEffect::RedMoon, 2)]
        );
    }
    for seen in [attack, second] {
        assert_eq!(
            seen.iter().filter(|&&id| id == Id::ObjectEffect).count(),
            2,
            "{seen:?}"
        );
    }
    assert!(!p.tick(299).contains(&Id::Struck));
    assert_eq!([hp(&h, 1), hp(&h, 2)], start);
    once(&p.tick(1), Id::Struck);
    once(&other.tick(0), Id::Struck);
    assert!(hp(&h, 1) < start[0] && hp(&h, 2) < start[1]);
}

#[test]
fn plant_appears_before_attack_hides_and_recovers_without_digging_a_hole() {
    let h = enemy(5, 10);
    let mut p = h.player();
    let map = p.server.current_map_index;
    let visible = || h.world.lock().unwrap().monsters_for_map(map);
    assert!(visible().is_empty());
    travel(&h, &mut p, map, 12, 13);
    let show = p.tick(50);
    let info = show.iter().position(|&id| id == Id::ObjectMonster).unwrap();
    let rise = show.iter().position(|&id| id == Id::ObjectShow).unwrap();
    assert!(info < rise);
    let id = visible()[0].id as u32;
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Rise);
    assert!(!p.tick(999).contains(&Id::ObjectAttack));
    let attack = p.tick(1);
    once(&attack, Id::ObjectAttack);
    assert!(!attack.contains(&Id::ObjectSpell));
    once(&p.tick(300), Id::Struck);
    travel(&h, &mut p, map, 9, 13);
    p.client.play.target = Some(id);
    assert!(!p.tick(699).contains(&Id::ObjectHide));
    let hide = p.tick(1);
    once(&hide, Id::ObjectHide);
    assert!(!hide.contains(&Id::ObjectRemove));
    assert!(!p.client.play.nearby.contains_key(&id));
    assert_eq!(
        p.client.play.monster_effects.pop_front().unwrap().0,
        MonsterEffect::Hide(10)
    );
    assert_eq!(p.client.play.target, None);
    assert!(visible().is_empty());
    travel(&h, &mut p, map, 11, 13);
    assert!(!p.tick(2999).contains(&Id::ObjectShow));
    once(&p.tick(1), Id::ObjectShow);
    assert_eq!(visible()[0].id as u32, id);
    assert!(p.server.known_ground.is_empty());
}

#[test]
fn centipede_checks_seven_tile_area_at_impact_instead_of_attack_time() {
    let h = enemy(14, 41);
    let mut p = h.player();
    let mut other = observer(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 10, 13);
    travel(&h, &mut other, map, 5, 13);
    once(&p.tick(50), Id::ObjectShow);
    assert!(!p.tick(1999).contains(&Id::ObjectAttack));
    once(&p.tick(1), Id::ObjectAttack);
    other.tick(0);
    travel(&h, &mut p, map, 5, 14);
    travel(&h, &mut other, map, 6, 13);
    let before = [hp(&h, 1), hp(&h, 2)];
    assert!(!other.tick(499).contains(&Id::Struck));
    assert_eq!([hp(&h, 1), hp(&h, 2)], before);
    once(&other.tick(1), Id::Struck);
    assert!(!p.tick(0).contains(&Id::Struck));
    assert_eq!(hp(&h, 1), before[0]);
    assert!(hp(&h, 2) < before[1]);
    assert!(!p.tick(1500).contains(&Id::ObjectHide));
    assert!(p.server.known_ground.is_empty());
}

#[test]
fn minotaur_splash_follows_the_target_and_requires_a_live_anchor() {
    for leaves in [false, true] {
        let h = enemy(33, 101);
        let (mut p, id) = caster(&h, 0, &[]);
        let mut other = observer(&h);
        let map = p.server.current_map_index;
        travel(&h, &mut p, map, 11, 13);
        travel(&h, &mut other, map, 6, 13);
        once(&p.tick(3000), Id::ObjectRangeAttack);
        let (kind, shot) = p.client.play.monster_effects.pop_front().unwrap();
        assert_eq!(kind, MonsterEffect::Ranged(101));
        assert_eq!((shot.owner, shot.target_id), (id, 1));
        travel(&h, &mut p, map, 9, 13);
        // 旁观者在原落点五格外，在当前落点三格内。
        let before = hp(&h, 2);
        assert!(!other.tick(499).contains(&Id::Struck));
        if leaves {
            p.logout();
        }
        let result = other.tick(1);
        assert_eq!(result.contains(&Id::Struck), !leaves, "{result:?}");
        assert_eq!(hp(&h, 2) < before, !leaves);
    }
}

#[test]
fn dark_devil_area_and_king_scorpion_line_have_no_target_id() {
    for (ai, image, x, ms) in [(19, 75, 11, 400), (20, 77, 10, 500), (26, 73, 9, 500)] {
        let h = enemy(ai, image);
        let (mut p, id) = caster(&h, 0, &[]);
        let map = p.server.current_map_index;
        travel(&h, &mut p, map, x, 13);
        once(&p.tick(3000), Id::ObjectRangeAttack);
        let (kind, shot) = p.client.play.monster_effects.pop_front().unwrap();
        assert_eq!(kind, MonsterEffect::Ranged(image));
        assert_eq!((shot.owner, shot.target_id), (id, 0));
        assert_eq!(shot.from, shot.to);
        let before = hp(&h, 1);
        assert!(!p.tick(ms - 1).contains(&Id::Struck));
        assert_eq!(hp(&h, 1), before);
        once(&p.tick(1), Id::Struck);
        assert!(hp(&h, 1) < before);
    }
}
