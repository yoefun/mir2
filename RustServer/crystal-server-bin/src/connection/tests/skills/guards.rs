use super::{attacks::once, *};
use crystal_client_net::play::{MonsterEffect, Pose};

fn post(guards: &[i32], points: &[(i32, i32)]) -> Setup {
    arena_with(points, 500, |db| {
        let field = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        // Jev 比奇实库的不同刷新点可共用编号 0。
        for spawn in &mut field.respawns {
            spawn.respawn_index = 0;
        }
        for (&index, spawn) in guards.iter().zip(&mut field.respawns) {
            spawn.monster_index = index;
            spawn.direction = 3;
            let info = db
                .monster_infos
                .iter_mut()
                .find(|m| m.index == index)
                .unwrap();
            for stat in [Stat::MinDC, Stat::MaxDC] {
                info.stats.set(stat, 40);
            }
            info.stats.set(Stat::Accuracy, 255);
        }
    })
}

#[test]
fn two_guards_return_to_posts_and_share_one_delayed_kill_and_respawn() {
    let h = post(&[3, 4], &[(10, 6), (9, 8), (12, 8)]);
    let (mut p, _) = caster(&h, 0, &[]);
    let map = p.server.current_map_index;
    let mut other = observer(&h);
    let before = h.world.lock().unwrap().monsters_for_map(map);
    assert_eq!(before.len(), 3);
    let victim = before[2].id;
    let start = p.tick(50);
    let slash = [
        Id::ObjectAttack,
        Id::ObjectTurn,
        Id::ObjectAttack,
        Id::ObjectTurn,
    ];
    assert!(start.windows(4).any(|s| s == slash), "{start:?}");
    let frames = other.server.poll_outbound();
    assert!(other.receive(frames).windows(4).any(|s| s == slash));
    for guard in &before[..2] {
        let actor = &p.client.play.nearby[&(guard.id as u32)];
        assert_eq!(
            actor.motion.pos,
            Position {
                x: guard.x,
                y: guard.y
            }
        );
        assert_eq!(actor.motion.dir, 3);
        assert!(actor.blocking());
        let view = actor.display_motion(p.now);
        assert_eq!(view.pose, Pose::Swing);
        assert_eq!(view.pos, Position { x: 12, y: 9 });
        assert_eq!(view.dir, 0);
        assert_eq!(actor.display_motion(p.now + 500).pos, actor.motion.pos);
    }
    assert!(!p.tick(299).contains(&Id::ObjectDied));
    assert_eq!(health(&h, &p, 12, 8), 500);
    let slain = p.tick(1);
    let frames = other.server.poll_outbound();
    for packets in [slain, other.receive(frames)] {
        let death = [
            Id::ObjectStruck,
            Id::DamageIndicator,
            Id::ObjectHealth,
            Id::ObjectDied,
        ];
        assert!(packets.windows(4).any(|s| s == death), "{packets:?}");
        for id in death {
            once(&packets, id);
        }
        assert!(!packets.contains(&Id::GainExperience));
    }
    assert!(p.client.play.nearby[&(victim as u32)]
        .motion
        .pose
        .is_corpse());
    let after = h.world.lock().unwrap().monsters_for_map(map);
    assert_eq!(after[2].id, victim);
    assert!(after[2].dead);
    assert_eq!(after[2].dead_until_ms, p.now as i64 + 10_000);
    p.tick(10_001);
    assert_eq!(h.world.lock().unwrap().monsters_for_map(map).len(), 2);
    p.tick(30 * 60_000);
    let again = h.world.lock().unwrap().monsters_for_map(map);
    assert_eq!(again.len(), 3);
    assert_ne!(again[2].id, victim);
    assert_eq!(again[2].hp, 500);
}

#[test]
fn sentry_rejects_player_damage_and_rechecks_murder_points_before_impact() {
    for index in [3, 4] {
        let h = post(&[index], &[(9, 8)]);
        let (mut p, _) = caster(&h, 0, &[]);
        arm(&h);
        let initial = health(&h, &p, 9, 8);
        let hit = p.act(Action::Attack(2));
        assert!(hit.contains(&Id::UserLocation), "{hit:?}");
        assert!(!hit.contains(&Id::ObjectStruck));
        assert_eq!(health(&h, &p, 9, 8), initial);
        h.world.lock().unwrap().restore_player_pk(1, 199);
        assert!(!p.tick(50).contains(&Id::ObjectAttack));
        h.world.lock().unwrap().restore_player_pk(1, 200);
        let cast = p.tick(50);
        once(&cast, Id::ObjectAttack);
        once(&cast, Id::ObjectTurn);
        h.world.lock().unwrap().restore_player_pk(1, 199);
        assert!(!p.tick(300).contains(&Id::Struck));
        h.world.lock().unwrap().restore_player_pk(1, 200);
        once(&p.tick(1700), Id::ObjectAttack);
        assert!(!p.tick(299).contains(&Id::Struck));
        once(&p.tick(1), Id::Struck);
    }
}

#[test]
fn town_archer_ignores_monsters_and_only_releases_at_a_red_player() {
    let h = post(&[1], &[(12, 8), (11, 7)]);
    let (mut p, id) = caster(&h, 0, &[]);
    let before = h.world.lock().unwrap().player_current_hp_mp(1).unwrap().0;
    h.world.lock().unwrap().restore_player_pk(1, 199);
    for _ in 0..2 {
        let idle = p.tick(50);
        assert!(!idle.contains(&Id::ObjectAttack));
        assert!(!idle.contains(&Id::ObjectRangeAttack));
    }
    h.world.lock().unwrap().restore_player_pk(1, 200);
    assert!(!p.tick(50).contains(&Id::ObjectRangeAttack));
    let cast = p.tick(50);
    once(&cast, Id::ObjectRangeAttack);
    assert!(!cast.contains(&Id::ObjectTurn));
    let actor = &p.client.play.nearby[&id];
    assert_eq!(actor.motion.pose, Pose::Shoot);
    assert_eq!(actor.motion.dir, 6);
    let (kind, shot) = p.client.play.monster_effects.pop_front().unwrap();
    assert_eq!(kind, MonsterEffect::Ranged(139));
    assert_eq!((shot.owner, shot.target_id), (id, 1));
    assert_eq!(shot.from.distance(shot.to), 4);
    h.world.lock().unwrap().restore_player_pk(1, 199);
    assert!(!p.tick(699).contains(&Id::Struck));
    once(&p.tick(1), Id::Struck);
    assert!(h.world.lock().unwrap().player_current_hp_mp(1).unwrap().0 < before);
    assert_eq!(health(&h, &p, 11, 7), 500);
    assert!(!p.tick(2500).contains(&Id::ObjectRangeAttack));
}

#[test]
fn duplicate_spawn_numbers_keep_separate_patrol_points_waits_and_collision() {
    let h = arena_with(&[(10, 6), (12, 6), (9, 6)], 100, |db| {
        let field = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        for (spawn, path) in field.respawns.iter_mut().zip(["East", "West", ""]) {
            spawn.respawn_index = 0;
            spawn.monster_index = 3;
            if !path.is_empty() {
                spawn.route_path = format!("Patrol\\{path}");
            }
        }
        db.monster_infos
            .iter_mut()
            .find(|m| m.index == 3)
            .unwrap()
            .move_speed = 500;
    });
    let root = h.tmp.path().join("Envir/Routes/PATROL");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("East.txt"), "broken\n10,6,1000\n11,6\n9,6\n").unwrap();
    fs::write(root.join("West.txt"), "12,6\n12,7\n12,6\n").unwrap();
    let (mut p, _) = caster(&h, 0, &[]);
    let map = p.server.current_map_index;
    let positions = || {
        h.world
            .lock()
            .unwrap()
            .monsters_for_map(map)
            .iter()
            .map(|m| (m.x, m.y))
            .collect::<Vec<_>>()
    };
    let step = p.tick(50);
    once(&step, Id::ObjectWalk);
    assert_eq!(positions(), [(10, 6), (12, 7), (9, 6)]);
    assert!(!p.tick(499).contains(&Id::ObjectWalk));
    once(&p.tick(1), Id::ObjectWalk);
    assert_eq!(positions(), [(10, 6), (12, 6), (9, 6)]);
    p.tick(1499);
    assert_eq!(positions()[0], (10, 6));
    p.tick(1);
    assert_eq!(positions()[0], (11, 6));
    p.tick(500);
    assert_eq!(positions()[0], (10, 6));
    p.tick(500);
    assert_eq!(positions()[0], (10, 6));
    assert_eq!(positions()[2], (9, 6));
}

#[test]
fn tao_guard_checks_pet_owner_mode_at_selection_and_impact() {
    let h = post(&[4], &[(10, 6)]);
    let (mut p, _) = caster(&h, 2, &[65]);
    let map = p.server.current_map_index;
    let mode = |value| h.world.lock().unwrap().set_player_attack_mode(1, value);
    mode(0);
    supply(&h, &mut p, 712, 2);
    assert!(p.send(command(65, 0, 8, 8)).contains(&Id::Magic));
    let spawn = p.tick(500);
    assert!(spawn.contains(&Id::ObjectMonster), "{spawn:?}");
    let pet = || {
        h.world
            .lock()
            .unwrap()
            .monsters_for_map(map)
            .into_iter()
            .find(|m| m.owner_session_id == Some(1))
            .unwrap()
    };
    assert!(!p.tick(50).contains(&Id::ObjectAttack));
    mode(5);
    once(&p.tick(50), Id::ObjectAttack);
    mode(0);
    assert!(!p.tick(300).contains(&Id::ObjectDied));
    assert!(!pet().dead);
    mode(1);
    once(&p.tick(1700), Id::ObjectAttack);
    once(&p.tick(300), Id::ObjectDied);
    assert!(pet().dead);
    assert_eq!(p.client.play.user.as_ref().unwrap().experience, 0);
}

#[test]
fn guard_walks_around_a_wall_for_a_distant_waypoint() {
    let h = arena_with(&[(7, 8)], 100, |db| {
        let field = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        field.respawns[0].monster_index = 3;
        field.respawns[0].route_path = "West".into();
    });
    let root = h.tmp.path().join("Envir/Routes");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("West.txt"), "5,8\n").unwrap();
    let (mut p, id) = caster(&h, 0, &[]);
    once(&p.tick(50), Id::ObjectWalk);
    let step = p.client.play.nearby[&id].motion;
    assert_eq!(step.from, Position { x: 7, y: 8 });
    assert!(matches!((step.pos.x, step.pos.y), (6, 7 | 9)), "{step:?}");
    let m = &h
        .world
        .lock()
        .unwrap()
        .monsters_for_map(p.server.current_map_index)[0];
    assert_eq!(step.pos, Position { x: m.x, y: m.y });
}
