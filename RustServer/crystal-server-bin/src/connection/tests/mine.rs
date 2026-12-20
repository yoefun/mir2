use super::*;
use crystal_client_net::play::ObjectKind;
use crystal_server_core::world::{map::RespawnInfo, WorldEvent};

fn mine() -> Setup {
    gate(110, None)
}

fn gate(monster_index: i32, room: Option<crystal_game_model::classic::rooms::Room>) -> Setup {
    let h = Setup::configure(false, |db| {
        if let Some(room) = room {
            let dest = db
                .map_infos
                .iter_mut()
                .find(|m| m.file_name == "3")
                .unwrap();
            dest.index = room.index;
            dest.file_name = room.key.into();
            dest.title = room.title.into();
        }
        let origin = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        if let Some(room) = room {
            origin.movements[0].dest_map_index = room.index;
        }
        origin.movements[0].need_hole = true;
        origin.respawns.push(RespawnInfo {
            monster_index,
            location_x: 11,
            location_y: 8,
            count: 1,
            spread: 0,
            delay: 120,
            random_delay: 0,
            direction: 0,
            route_path: String::new(),
            respawn_index: 1,
            save_respawn_time: false,
            respawn_ticks: 0,
        });
    });
    if let Some(room) = room {
        fs::write(h.tmp.path().join(format!("{}.map", room.terrain)), field()).unwrap();
    }
    h
}

fn reveal(h: &Setup, p: &mut Pair) -> (i32, u64) {
    let map = p.server.current_map_index;
    let mut world = h.world.lock().unwrap();
    assert!(world.monsters_for_map(map).is_empty());
    let events = world.update(50);
    let mid = world.monsters_for_map(map)[0].id;
    assert!(events
        .iter()
        .any(|e| matches!(e,WorldEvent::ObjectShow{object_id,..} if *object_id==mid)));
    drop(world);
    let frames = p.server.poll_outbound();
    let ids = p.receive(frames);
    assert!(ids.contains(&Id::ObjectMonster));
    assert!(p.server.known_monsters.contains(&mid));
    assert!(p.server.known_ground.is_empty());
    assert!(!p.tick(999).contains(&Id::ObjectSpell));
    assert!(p.tick(1).contains(&Id::ObjectSpell));
    assert_eq!(p.server.known_ground.len(), 1);
    assert!(p
        .client
        .play
        .nearby
        .values()
        .any(|a| matches!(a.kind, ObjectKind::Spell(200))));
    assert!(!p.tick(1).contains(&Id::ObjectSpell));
    (map, mid)
}

#[test]
fn hidden_zombie_opens_hole_after_one_second_and_late_viewers_get_it() {
    let h = mine();
    let mut p = h.player();
    let (map, mid) = reveal(&h, &mut p);
    let mut other = h.client(2);
    other.register("Miner02");
    other.create("矿洞勇士", 0);
    assert!(other.enter().contains(&Id::ObjectSpell));
    assert_eq!(other.server.known_ground, p.server.known_ground);
    h.world.lock().unwrap().mark_monster_dead(map, mid);
    p.act(Action::Step(2, true));
    p.tick(600);
    assert!(p.act(Action::Step(2, false)).contains(&Id::MapChanged));
    assert_eq!(p.client.play.map.file, "3");
    assert!(p.server.known_ground.is_empty());
    assert_eq!(other.server.known_ground.len(), 1);
}

#[test]
fn five_minute_hole_expires_and_normal_floor_no_longer_transfers() {
    let h = mine();
    let mut p = h.player();
    let (map, mid) = reveal(&h, &mut p);
    h.world.lock().unwrap().mark_monster_dead(map, mid);
    p.tick(299_998);
    assert_eq!(p.server.known_ground.len(), 1);
    assert!(p.tick(1).contains(&Id::ObjectRemove));
    assert!(p.server.known_ground.is_empty());
    p.act(Action::Step(2, true));
    p.tick(600);
    assert!(!p.act(Action::Step(2, false)).contains(&Id::MapChanged));
    assert_eq!(p.client.play.map.file, "0");
    assert_eq!(p.client.play.motion.pos, Position { x: 11, y: 8 });
}

#[test]
fn stone_tomb_ghoul_gate_sends_terrain_but_saves_the_separate_orchard_id() {
    let room = crystal_game_model::classic::rooms::ROOMS[0];
    let h = gate(17600, Some(room));
    let mut p = h.player();
    let (map, mid) = reveal(&h, &mut p);
    h.world.lock().unwrap().mark_monster_dead(map, mid);
    p.act(Action::Step(2, true));
    p.tick(600);
    assert!(p.act(Action::Step(2, false)).contains(&Id::MapChanged));
    let check = |p: &Pair| {
        let m = &p.client.play.map;
        assert_eq!(m.file, room.terrain);
        assert_eq!(m.index, room.index);
        assert_eq!(m.title, room.title);
        assert_eq!(p.server.current_map_index, room.index);
        assert_eq!(p.client.play.motion.pos, Position { x: 2, y: 4 });
        assert!(p.server.known_ground.is_empty());
    };
    check(&p);
    p.logout();
    assert!(p.enter().contains(&Id::MapInformation));
    check(&p);
}

#[test]
fn crowded_random_spawns_leave_the_transfer_square_clear() {
    let h = Setup::configure(false, |db| {
        let start = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        // 九个可走格，中间是入口。以超过容量的刷新数触发随机候选的穷尽回退。
        start.respawns.push(RespawnInfo {
            monster_index: 39,
            location_x: 11,
            location_y: 8,
            count: 10,
            spread: 1,
            delay: 10,
            random_delay: 0,
            direction: 0,
            route_path: String::new(),
            respawn_index: 1,
            save_respawn_time: false,
            respawn_ticks: 0,
        });
    });
    let p = h.player();
    let world = h.world.lock().unwrap();
    let list = world.monsters_for_map(p.server.current_map_index);
    assert_eq!(list.len(), 8);
    assert!(list.iter().all(|m| (m.x, m.y) != (11, 8)));
}
