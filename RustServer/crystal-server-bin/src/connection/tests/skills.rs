use super::*;
use crystal_server_core::stats::Stat;
use crystal_server_core::{
    item::create_fresh_user_item,
    world::{map::RespawnInfo, WorldEvent},
};
use crystal_shared_proto::magic::SMagic;

fn arena() -> Setup {
    arena_at(&[(12, 8)], 1000)
}

mod attacks;
mod enemies;
mod attributes;
mod equipment;
mod guards;
mod harvest;
mod loot;
mod mining;
mod visibility;
mod duel;
mod wizard;

fn arena_at(points: &[(i32, i32)], health: i32) -> Setup {
    arena_with(points, health, |_| {})
}

fn arena_with(
    points: &[(i32, i32)],
    health: i32,
    customize: impl FnOnce(&mut WorldDatabase),
) -> Setup {
    Setup::configure(false, |db| {
        db.npc_infos[0].location_x = 3;
        let monster = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        monster.stats.set(Stat::HP, health);
        for key in [
            Stat::MinAC,
            Stat::MaxAC,
            Stat::MinMAC,
            Stat::MaxMAC,
            Stat::Agility,
        ] {
            monster.stats.set(key, 0);
        }
        monster.level = 40;
        monster.experience = 20;
        monster.move_speed = 60_000;
        monster.attack_speed = 60_000;
        monster.view_range = 0;
        let m = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        for (i, &(x, y)) in points.iter().enumerate() {
            m.respawns.push(RespawnInfo {
                monster_index: 39,
                location_x: x,
                location_y: y,
                count: 1,
                spread: 0,
                delay: 30,
                random_delay: 0,
                direction: 0,
                route_path: String::new(),
                respawn_index: i as i32 + 7,
                save_respawn_time: false,
                respawn_ticks: 0,
            });
        }
        customize(db);
    })
}

fn caster(h: &Setup, class: u8, skills: &[u8]) -> (Pair, u32) {
    let mut p = h.client(1);
    p.register(ACCOUNT);
    p.create(ROLE, class);
    let index = p.client.selected.unwrap();
    let learned = skills
        .iter()
        .map(|&id| {
            let mut magic = UserMagic::new(id);
            magic.level = 3;
            magic
        })
        .collect::<Vec<_>>();
    h.store
        .save_character_magics(ACCOUNT, index, &learned)
        .unwrap();
    h.store.update_character_level(ACCOUNT, index, 40).unwrap();
    h.store.flush_character(ACCOUNT, index).unwrap();
    drop(p);
    // 重连刷新角色选择页，读回在准备阶段写入的等级和技能。
    let mut p = h.client(1);
    p.account(Request::Login, ACCOUNT, PASSWORD, "");
    p.enter();
    assert_eq!(p.client.play.user.as_ref().unwrap().level, 40);
    let mut w = h.world.lock().unwrap();
    w.set_player_level_and_experience(1, 40, 0).unwrap();
    let user = p.client.play.user.as_mut().unwrap();
    (user.hp, user.mp) = w.player_current_hp_mp(1).unwrap();
    let id = w.monsters_for_map(p.server.current_map_index)[0].id as u32;
    (p, id)
}

fn observer(h: &Setup) -> Pair {
    let mut other = h.client(2);
    other.register("Watch02");
    other.create("路过少侠", 0);
    other.enter();
    other
}

fn supply(h: &Setup, p: &mut Pair, id: i32, n: u16) {
    let mut w = h.world.lock().unwrap();
    let (bag, mut eq) = w.player_items(1).unwrap();
    eq.slots[9] = Some(create_fresh_user_item(
        h.db.get_item_info(id).unwrap(),
        80_000,
        n,
    ));
    w.set_player_items(1, bag, eq);
    drop(w);
    let mut frames = vec![];
    p.server.refresh_bag(&mut frames);
    p.receive(frames);
}

fn command(spell: u8, target_id: u32, x: i32, y: i32) -> RawPacket {
    login::CMagic {
        object_id: 1,
        spell,
        direction: 2,
        target_id,
        x,
        y,
        spell_target_lock: target_id != 0,
    }
    .encode()
    .unwrap()
}

fn process(h: &Setup, p: &mut Pair, at: i64) -> Vec<Id> {
    p.now = at as u64;
    let events = h.world.lock().unwrap().update(at);
    crate::tick::dispatch(&h.world, &h.boxes, events);
    let packets = p.server.poll_outbound();
    p.receive(packets)
}

#[test]
fn fireball_mana_position_cooldown_and_separate_viewer_packets() {
    let h = arena();
    let (mut p, target) = caster(&h, 1, &[31]);
    let mut other = observer(&h);
    let before = h.world.lock().unwrap().player_current_hp_mp(1).unwrap().1;
    for invalid in [
        command(31, target, i32::MAX, 8),
        command(31, u32::MAX, 12, 8),
        command(61, target, 12, 8),
        command(41, target, 12, 8),
    ] {
        assert!(!p.send(invalid).contains(&Id::Magic));
    }
    assert_eq!(
        h.world.lock().unwrap().player_current_hp_mp(1).unwrap().1,
        before
    );
    let ids = p.act(Action::Cast(31, Position { x: 12, y: 8 }, Some(target)));
    assert_eq!(
        ids.iter().filter(|&&id| id == Id::Magic).count(),
        1,
        "{ids:?}"
    );
    assert!(!ids.contains(&Id::ObjectMagic));
    let visuals = &p.client.play.casts;
    assert_eq!(visuals.len(), 1);
    assert_eq!(
        (visuals[0].owner, visuals[0].target_id, visuals[0].spell),
        (1, target, 31)
    );
    let after = p.client.play.user.as_ref().unwrap().mp;
    assert!(after < before);
    assert_eq!(
        h.world.lock().unwrap().player_current_hp_mp(1).unwrap().1,
        after
    );
    assert!(!p.send(command(31, target, 12, 8)).contains(&Id::Magic));
    assert_eq!(p.client.play.user.as_ref().unwrap().mp, after);
    let packets = other.server.poll_outbound();
    let ids = other.receive(packets);
    assert_eq!(
        ids.iter().filter(|&&id| id == Id::ObjectMagic).count(),
        1,
        "{ids:?}"
    );
    assert!(!ids.contains(&Id::Magic));
    assert_eq!(other.client.play.casts, p.client.play.casts);
}

#[test]
fn revelation_show_after_delay_broadcast_and_skip_already_revealed() {
    let h = arena();
    let (mut p, target) = caster(&h, 2, &[70]);
    let mut other = observer(&h);
    let initial = p.server.poll_outbound();
    p.receive(initial);
    assert!(p.send(command(70, target, 12, 8)).contains(&Id::Magic));
    process(&h, &mut p, 499);
    assert_eq!(p.client.play.nearby[&target].health, None);
    assert!(h.world.lock().unwrap().revealed_seconds(target).is_none());
    assert!(process(&h, &mut p, 500).contains(&Id::ObjectHealth));
    let actor = &p.client.play.nearby[&target];
    assert_eq!(actor.health, Some(100));
    assert!(actor.health_until >= 5500);
    let frames = other.server.poll_outbound();
    assert!(other.receive(frames).contains(&Id::ObjectHealth));
    assert_eq!(other.client.play.nearby[&target].health, Some(100));
    assert!(other
        .server
        .poll_outbound()
        .iter()
        .all(|f| decode(f).id != Id::ObjectHealth as i16));
    other.server.known_monsters.remove(&u64::from(target));
    other.client.play.nearby.remove(&target);
    let late = other.server.poll_outbound();
    other.receive(late);
    assert_eq!(other.client.play.nearby[&target].health, Some(100));
    let mut w = h.world.lock().unwrap();
    assert!(w.revealed_seconds(target).is_some());
    w.update(3000);
    if w.revealed_seconds(target).is_some() {
        let map = p.server.current_map_index;
        let (x, y, _) = w.monster_position(map, u64::from(target)).unwrap();
        let attempt = w.handle_command(world::WorldCommand::Magic {
            session_id: 1,
            spell: 70,
            spell_target_lock: true,
            direction: 2,
            target_id: target,
            x,
            y,
        });
        assert!(attempt
            .iter()
            .any(|e| matches!(e, WorldEvent::Magic { cast: true, .. })));
        assert!(!w
            .update(3500)
            .iter()
            .any(|e| matches!(e, WorldEvent::HealthRevealed { .. })));
    }
}

#[test]
fn hexagon_requires_target_and_amulet_only_locks_after_half_second() {
    let h = arena();
    let (mut p, target) = caster(&h, 2, &[73]);
    let cast = |p: &mut Pair, packet: RawPacket| {
        let frames = p.server.handle_packet(packet);
        let reply = frames
            .iter()
            .map(|f| decode(f))
            .find(|r| r.id == Id::Magic as i16)
            .unwrap();
        let result = SMagic::decode(&reply.payload).unwrap().cast;
        p.receive(frames);
        result
    };
    assert!(!cast(&mut p, command(73, target, 12, 8)));
    assert!(p.client.play.casts.is_empty());
    p.tick(2000);
    supply(&h, &mut p, 712, 2);
    assert!(!cast(&mut p, command(73, 0, 5, 10)));
    assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 2);
    p.tick(2000);
    let map = p.server.current_map_index;
    let (x, y, _) = h
        .world
        .lock()
        .unwrap()
        .monster_position(map, u64::from(target))
        .unwrap();
    assert!(cast(&mut p, command(73, target, x, y)));
    assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 1);
    assert!(p.server.known_ground.is_empty());
    let ids = process(&h, &mut p, 4500);
    assert_eq!(
        ids.iter().filter(|&&id| id == Id::ObjectSpell).count(),
        8,
        "{ids:?}"
    );
    let mut w = h.world.lock().unwrap();
    let monster = &w.monsters_for_map(map)[0];
    assert_eq!(monster.shock_time_ms, 29500);
    assert!(monster.target_session_id.is_none());
    w.update(29000);
    let m = &w.monsters_for_map(map)[0];
    assert_eq!((m.x, m.y), (x, y));
    assert_eq!(w.ground_in_view(1, 16).len(), 8);
    assert_eq!(
        w.update(29500)
            .iter()
            .filter(|e| matches!(e, WorldEvent::MapSpellRemoved { spell: 73, .. }))
            .count(),
        8
    );
    assert!(w.ground_in_view(1, 16).is_empty());
}

fn toggle(spell: u8, state: i8) -> RawPacket {
    login::CSpellToggle {
        spell,
        can_use_state: state,
    }
    .encode()
    .unwrap()
}
pub(super) fn swing(spell: u8) -> RawPacket {
    login::CAttack {
        direction: 2,
        spell,
    }
    .encode()
}

pub(super) fn arm(h: &Setup) {
    let mut w = h.world.lock().unwrap();
    let (bag, mut eq) = w.player_items(1).unwrap();
    let mut weapon = create_fresh_user_item(h.db.get_item_info(221).unwrap(), 90000, 1);
    for stat in [
        Stat::MinDC,
        Stat::MaxDC,
        Stat::MinMC,
        Stat::MaxMC,
        Stat::MinSC,
        Stat::MaxSC,
        Stat::Accuracy,
    ] {
        weapon.added_stats.entries.push((stat as u8, 80));
    }
    eq.slots[0] = Some(weapon);
    w.set_player_items(1, bag, eq);
}

fn health(h: &Setup, p: &Pair, x: i32, y: i32) -> i32 {
    let w = h.world.lock().unwrap();
    let monsters = w.monsters_for_map(p.server.current_map_index);
    monsters
        .iter()
        .find(|m| (m.x, m.y) == (x, y))
        .unwrap_or_else(|| panic!("缺少目标 {x},{y}"))
        .hp
}

#[test]
fn flaming_sword_requires_charge_spends_once_and_expires_after_ten_seconds() {
    let h = arena_at(&[(9, 8)], 1000);
    let (mut p, target) = caster(&h, 0, &[8]);
    arm(&h);
    let mut other = observer(&h);
    for packet in [
        toggle(8, -1),
        toggle(8, 2),
        toggle(3, 1),
        toggle(9, 1),
        toggle(2, 1),
        swing(8),
        swing(3),
        swing(31),
        login::CAttack {
            direction: 8,
            spell: 0,
        }
        .encode(),
        command(8, target, 9, 8),
    ] {
        let ids = p.send(packet);
        assert!(
            ids.iter()
                .all(|i| !matches!(i, Id::SpellToggle | Id::Magic | Id::UserLocation)),
            "{ids:?}"
        );
    }
    let data = h.db.get_magic_info(8).unwrap();
    let cost = i32::from(data.base_cost) + 3 * i32::from(data.level_cost);
    let (hp, mp) = h.world.lock().unwrap().player_current_hp_mp(1).unwrap();
    h.world.lock().unwrap().set_player_hp_mp(1, hp, cost);
    assert!(!p.send(toggle(8, 1)).contains(&Id::SpellToggle));
    h.world.lock().unwrap().set_player_hp_mp(1, hp, mp);
    let ids = p.act(Action::Cast(8, Position { x: 9, y: 8 }, Some(target)));
    assert!(
        ids.contains(&Id::SpellToggle),
        "{ids:?} cost={cost} mp={mp}"
    );
    assert!(p.client.play.toggled.contains(&8));
    assert_eq!(p.client.play.user.as_ref().unwrap().mp, mp - cost);
    assert!(!p.send(toggle(8, 1)).contains(&Id::SpellToggle));
    assert!(p.act(Action::Attack(2)).contains(&Id::UserLocation));
    assert!(!p.client.play.toggled.contains(&8));
    assert!(!p.send(toggle(8, 1)).contains(&Id::SpellToggle));
    assert!(!p.send(swing(0)).contains(&Id::UserLocation));
    let frames = other.server.poll_outbound();
    let visual = frames
        .iter()
        .map(|f| decode(f))
        .find(|p| p.id == Id::ObjectAttack as i16)
        .unwrap();
    assert_eq!(
        crystal_shared_proto::scene::SObjectAttack::decode(&visual.payload)
            .unwrap()
            .spell,
        8
    );
    p.tick(299);
    assert_eq!(health(&h, &p, 9, 8), 1000);
    assert!(p.tick(1).contains(&Id::DamageIndicator));
    assert!(health(&h, &p, 9, 8) < 1000);
    p.tick(729);
    assert!(!p.send(swing(0)).contains(&Id::UserLocation));
    p.tick(1);
    assert!(p.send(swing(0)).contains(&Id::UserLocation));
    p.tick(8969);
    assert!(!p.send(toggle(8, 1)).contains(&Id::SpellToggle));
    p.tick(1);
    assert!(p.send(toggle(8, 1)).contains(&Id::SpellToggle));
    assert!(p.tick(10_000).contains(&Id::SpellToggle));
    assert!(!p.client.play.toggled.contains(&8));
    assert!(!p.send(swing(8)).contains(&Id::UserLocation));
}

#[test]
fn thrusting_and_half_moon_hit_all_and_only_their_tiles() {
    for (spell, targets) in [(3, &[(10, 8)][..]), (4, &[(9, 7), (9, 9), (8, 9)][..])] {
        let points = [(9, 8), (10, 8), (9, 7), (9, 9), (8, 9), (7, 8)];
        let h = arena_at(&points, 1000);
        let (mut p, _) = caster(&h, 0, &[spell]);
        arm(&h);
        h.world
            .lock()
            .unwrap()
            .set_magic_level_for_player(1, spell, 0, 0)
            .unwrap();
        let before = h.world.lock().unwrap().player_current_hp_mp(1).unwrap().1;
        let cost = if spell == 4 {
            i32::from(h.db.get_magic_info(spell).unwrap().base_cost)
        } else {
            0
        };
        assert!(p.send(toggle(spell, 1)).contains(&Id::SpellToggle));
        let ids = p.act(Action::Attack(2));
        assert!(ids.contains(&Id::UserLocation), "{ids:?}");
        assert_eq!(p.client.play.user.as_ref().unwrap().mp, before - cost);
        for (x, y) in points {
            assert_eq!(
                health(&h, &p, x, y) < 1000,
                targets.contains(&(x, y)),
                "技能 {spell} 坐标 {x},{y}"
            );
        }
        p.tick(300);
        assert!(health(&h, &p, 9, 8) < 1000);
        assert!(p.send(toggle(spell, 0)).contains(&Id::SpellToggle));
        assert!(!p.client.play.toggled.contains(&spell));
    }
}

#[test]
fn projectile_target_and_collision_revalidated_before_consuming_talisman() {
    let h = arena_at(&[(5, 8), (12, 8)], 1000);
    let (mut p, _) = caster(&h, 2, &[64]);
    arm(&h);
    supply(&h, &mut p, 712, 2);
    let monsters = h
        .world
        .lock()
        .unwrap()
        .monsters_for_map(p.server.current_map_index);
    let west = monsters.iter().find(|m| m.x == 5).unwrap().id as u32;
    let east = monsters.iter().find(|m| m.x == 12).unwrap().id as u32;
    p.send(command(64, west, 5, 8));
    assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 2);
    p.tick(2000);
    assert_eq!(health(&h, &p, 5, 8), 1000);
    p.send(command(64, 0, 10, 8));
    p.tick(2000);
    assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 2);
    assert_eq!(health(&h, &p, 12, 8), 1000);
    p.send(command(64, east, 12, 8));
    assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 1);
    p.tick(699);
    assert_eq!(health(&h, &p, 12, 8), 1000);
    p.tick(1);
    assert!(health(&h, &p, 12, 8) < 1000);
}

#[test]
fn lethal_strike_sends_experience_before_level_and_persists_only_remainder() {
    let h = arena_at(&[(9, 8)], 1);
    let (mut p, _) = caster(&h, 0, &[1, 2]);
    arm(&h);
    let mut other = observer(&h);
    let need = world::configs::max_experience_for_level(40);
    h.world
        .lock()
        .unwrap()
        .set_player_level_and_experience(1, 40, need - 1);
    assert!(p.act(Action::Attack(2)).contains(&Id::UserLocation));
    let ids = p.tick(300);
    let order = ids
        .iter()
        .filter(|&&id| matches!(id, Id::GainExperience | Id::LevelChanged | Id::ObjectDied))
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(
        order,
        [Id::GainExperience, Id::LevelChanged, Id::ObjectDied],
        "{ids:?}"
    );
    let user = p.client.play.user.as_ref().unwrap();
    assert_eq!((user.level, user.experience), (41, 19));
    let frames = other.server.poll_outbound();
    let received = other.receive(frames);
    assert!(!received.contains(&Id::GainExperience));
    assert!(received.contains(&Id::ObjectDied));
    assert!(!p.tick(100).contains(&Id::GainExperience));
    p.logout();
    p.enter();
    let user = p.client.play.user.as_ref().unwrap();
    assert_eq!((user.level, user.experience), (41, 19));
}

pub(super) fn travel(h: &Setup, p: &mut Pair, map_index: i32, x: i32, y: i32) {
    let events = h
        .world
        .lock()
        .unwrap()
        .handle_command(world::WorldCommand::Teleport {
            session_id: p.server.session_id,
            map_index,
            x,
            y,
        });
    let mut frames = vec![];
    p.server.handle_world_events(events, &mut frames);
    p.receive(frames);
    assert_eq!(p.server.current_map_index, map_index);
}

#[test]
fn taoist_pets_materials_delayed_spawn_cross_map_recall_and_training() {
    let h = arena();
    let (mut p, _) = caster(&h, 2, &[65, 78]);
    let source = p.server.current_map_index;
    let dest = h.db.get_map_info_by_file_name("3").unwrap().index;
    supply(&h, &mut p, 712, 6);
    let owner = |map| {
        h.world
            .lock()
            .unwrap()
            .monsters_for_map(map)
            .into_iter()
            .filter(|m| m.owner_session_id == Some(1))
            .collect::<Vec<_>>()
    };
    for (spell, cost, expected) in [(65, 1, 1), (78, 5, 2)] {
        let before = p.client.play.bag.equipment[9].as_ref().unwrap().count;
        assert!(p.send(command(spell, 0, 8, 8)).contains(&Id::Magic));
        assert_eq!(
            p.client.play.bag.equipment[9]
                .as_ref()
                .map_or(0, |v| v.count),
            before - cost
        );
        p.tick(499);
        assert_eq!(owner(source).len(), expected - 1);
        let ids = p.tick(1);
        assert!(ids.contains(&Id::ObjectMonster), "{spell} {ids:?}");
        let pets = owner(source);
        assert_eq!(pets.len(), expected);
        assert!(pets
            .iter()
            .all(|m| m.pet_level == 3 && m.max_pet_level == 7 && (m.x, m.y) != (8, 8)));
        assert!(pets
            .iter()
            .any(|m| p.client.play.nearby.contains_key(&(m.id as u32))));
        p.tick(1500);
    }
    let before = owner(source);
    let skeleton = before.iter().find(|m| m.monster_index == 9).unwrap().id;
    assert_ne!((before[0].x, before[0].y), (before[1].x, before[1].y));
    h.world
        .lock()
        .unwrap()
        .gain_experience_for_session(1, 27_000, &mut Vec::new());
    assert!(owner(source)
        .iter()
        .all(|m| m.pet_level == 4 && m.pet_experience == 1000));
    travel(&h, &mut p, dest, 10, 10);
    p.tick(12_000);
    assert!(p.send(command(65, 0, 10, 10)).contains(&Id::Magic));
    p.tick(500);
    assert!(!owner(source).iter().any(|m| m.id == skeleton));
    assert_eq!(owner(dest)[0].id, skeleton);
    assert_eq!(owner(dest)[0].pet_level, 4);
    assert!(p.client.play.bag.equipment[9].is_none());
    p.logout();
    assert!(owner(source).is_empty() && owner(dest).is_empty());
}

#[test]
fn taoist_poison_consumes_only_correct_shape_and_green_ticks_red_does_not() {
    for (item, mask) in [(710, 1), (711, 2)] {
        let h = arena();
        let (mut p, target) = caster(&h, 2, &[63]);
        arm(&h);
        supply(&h, &mut p, 712, 2);
        p.send(command(63, target, 12, 8));
        assert!(p.client.play.casts.is_empty());
        assert_eq!(p.client.play.bag.equipment[9].as_ref().unwrap().count, 2);
        p.tick(2000);
        supply(&h, &mut p, item, 1);
        assert!(p.send(command(63, target, 12, 8)).contains(&Id::Magic));
        assert!(p.client.play.bag.equipment[9].is_none());
        let map = p.server.current_map_index;
        let get = || h.world.lock().unwrap().monsters_for_map(map).remove(0);
        p.tick(499);
        assert_eq!(get().current_poison_mask, 0);
        assert!(p.tick(1).contains(&Id::ObjectPoisoned));
        assert_eq!(get().current_poison_mask, mask);
        assert_eq!(p.client.play.condition_of(target).poison, mask);
        let other = observer(&h);
        assert_eq!(other.client.play.condition_of(target).poison, mask);
        let first = get().hp;
        assert_eq!(first < 1000, mask == 1);
        p.tick(2000);
        assert_eq!(get().hp, first);
        p.tick(1);
        assert_eq!(get().hp < first, mask == 1);
    }
}

#[test]
fn taoist_single_and_area_healing_are_gradual_and_never_heal_hostile_monsters() {
    for spell in [61, 75] {
        let h = arena();
        let (mut p, _) = caster(&h, 2, &[spell]);
        arm(&h);
        let (max, mp) = h.world.lock().unwrap().player_max_hp_mp(1).unwrap();
        h.world.lock().unwrap().set_player_hp_mp(1, 1, mp);
        let hp = || h.world.lock().unwrap().player_current_hp_mp(1).unwrap().0;
        let ids = p.send(command(spell, 0, 8, 8));
        assert!(ids.contains(&Id::Magic), "{spell} {ids:?}");
        p.tick(499);
        assert_eq!(hp(), 1);
        p.tick(1);
        p.tick(600);
        let first = hp();
        assert!(first > 1 && first < max, "{spell} {first}/{max}");
        assert_eq!(p.client.play.user.as_ref().unwrap().hp, first);
        p.tick(600);
        assert!(hp() > first);
        assert_eq!(
            h.world
                .lock()
                .unwrap()
                .monsters_for_map(p.server.current_map_index)[0]
                .hp,
            1000
        );
    }
}

#[test]
fn protective_spells_require_amulet_honour_ground_lock_and_expire() {
    use world::{combat::player_has_buff, BuffType};
    for (spell, buff) in [
        (67, BuffType::Hiding),
        (68, BuffType::Hiding),
        (69, BuffType::SoulShield),
        (71, BuffType::BlessedArmour),
    ] {
        let h = arena();
        let (mut p, target) = caster(&h, 2, &[spell]);
        let active = || player_has_buff(&*h.world.lock().unwrap(), 1, buff);
        supply(&h, &mut p, 712, 1);
        let mut raw = login::CMagic::decode(&command(spell, target, 8, 8).payload).unwrap();
        raw.spell_target_lock = false;
        let ids = p.send(raw.encode().unwrap());
        assert!(ids.contains(&Id::Magic), "{spell} {ids:?}");
        assert!(p.client.play.bag.equipment[9].is_none());
        p.tick(499);
        assert!(!active());
        let ids = p.tick(1);
        assert!(active(), "{spell} {ids:?}");
        assert!(ids.contains(&Id::AddBuff), "{spell} {ids:?}");
        assert_eq!(
            h.world.lock().unwrap().player_hidden(1),
            matches!(spell, 67 | 68)
        );
        p.tick(1_000_000);
        assert!(!active());
        assert!(!h.world.lock().unwrap().player_hidden(1));
    }
}

#[test]
fn passive_sword_training_only_after_a_real_hit_and_rank_changes_update_accuracy() {
    for (class, spell) in [(0, 1), (2, 62)] {
        let h = arena_at(&[(9, 8)], 1000);
        let (mut p, _) = caster(&h, class, &[spell]);
        arm(&h);
        let info = h.db.get_magic_info(spell).unwrap();
        assert!(info.need1 > 3);
        let accuracy = || {
            h.world
                .lock()
                .unwrap()
                .player_stat(1, Stat::Accuracy)
                .unwrap()
        };
        h.world
            .lock()
            .unwrap()
            .set_magic_level_for_player(1, spell, 0, info.need1 - 1)
            .unwrap();
        let old = accuracy();
        p.send(
            login::CAttack {
                direction: 6,
                spell: 0,
            }
            .encode(),
        );
        assert!(!p.tick(1500).contains(&Id::MagicLeveled));
        p.send(swing(0));
        assert!(!p.tick(299).contains(&Id::MagicLeveled));
        let ids = p.tick(1);
        let skill_packets = ids
            .iter()
            .copied()
            .filter(|id| matches!(id, Id::MagicDelay | Id::MagicLeveled))
            .collect::<Vec<_>>();
        assert_eq!(
            skill_packets,
            [Id::MagicDelay, Id::MagicLeveled],
            "{spell} {ids:?}"
        );
        assert_eq!(accuracy(), old + 3);
        assert_eq!(p.client.play.magics[0].level, 1);
        assert!(!p.client.play.cooldowns.contains_key(&spell));
        p.tick(1500);
        p.send(swing(0));
        let ids = p.tick(300);
        assert!(ids.contains(&Id::MagicLeveled));
        assert!(!ids.contains(&Id::MagicDelay));
        let exp = p.client.play.magics[0].experience;
        assert!(exp > 0);
        p.logout();
        p.enter();
        assert_eq!(p.client.play.magics[0].level, 1);
        assert_eq!(p.client.play.magics[0].experience, exp);
    }
}

#[test]
fn slaying_arms_from_real_swing_then_client_spends_charge_once() {
    let h = arena_at(&[(9, 8)], 100000);
    let (mut p, _) = caster(&h, 0, &[2]);
    arm(&h);
    assert!(!p.send(swing(2)).contains(&Id::UserLocation));
    let mut attacks = 0;
    let mut used = false;
    for _ in 0..32 {
        let ready = p.client.play.toggled.contains(&2);
        let packet = p
            .client
            .play
            .action(Action::Attack(2), p.now)
            .unwrap()
            .unwrap();
        let sent = login::CAttack::decode(&packet.payload).unwrap();
        assert_eq!(sent.spell, if ready { 2 } else { 0 });
        assert!(!p.client.play.toggled.contains(&2));
        let ids = p.send(packet);
        assert!(ids.contains(&Id::UserLocation));
        let charged = p.client.play.toggled.contains(&2);
        assert_eq!(ids.contains(&Id::SpellToggle), charged);
        if ready {
            used = true;
        }
        attacks += 1;
        p.tick(2000);
        if used && !charged {
            break;
        }
    }
    assert!(used && attacks >= 2);
    assert!(!p.client.play.toggled.contains(&2));
    assert!(!p.send(swing(2)).contains(&Id::UserLocation));
    assert!(health(&h, &p, 9, 8) < 100000);
}
