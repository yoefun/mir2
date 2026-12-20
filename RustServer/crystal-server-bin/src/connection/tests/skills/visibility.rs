use super::*;
use crystal_server_core::world::types::PetKind;
use std::collections::HashSet;

fn dense() -> (Setup, Pair, i32) {
    let points: Vec<_> = (0..15)
        .flat_map(|i| (0..12).map(move |j| (12 + 5 * i, 7 + 5 * j)))
        .collect();
    let h = arena_at(&points, 50);
    let mut bytes = vec![0u8; 8 + 96 * 96 * 26];
    bytes[..8].copy_from_slice(&[1, 0, b'C', b'#', 96, 0, 96, 0]);
    fs::write(h.config.map_path.join("0.map"), bytes).unwrap();
    let (p, _) = caster(&h, 2, &[65, 78]);
    let map = p.server.current_map_index;
    assert_eq!(h.world.lock().unwrap().monsters_for_map(map).len(), 180);
    (h, p, map)
}

// 参考路径完整扫描同图实体。逐个比对增量次序，防止刚好在分块边缘时少发或重发。
fn compare(
    world: &World<RuntimeDatabase>,
    sid: u32,
    range: u32,
    known: &HashSet<u64>,
) -> HashSet<u64> {
    let (map, x, y, _) = world.player_position(sid).unwrap();
    let list = world.monsters_for_map(map);
    let expected = list
        .iter()
        .filter(|m| {
            (x.abs_diff(m.x) <= range && y.abs_diff(m.y) <= range)
                || (m.is_pet && m.owner_session_id == Some(sid))
        })
        .collect::<Vec<_>>();
    let (visible, added) = world.monster_view_changes(sid, range, known);
    assert_eq!(visible, expected.iter().map(|m| m.id).collect());
    assert_eq!(
        added
            .iter()
            .map(|(m, _)| (m.id, m.x, m.y, m.dead))
            .collect::<Vec<_>>(),
        expected
            .iter()
            .filter(|m| !known.contains(&m.id))
            .map(|m| (m.id, m.x, m.y, m.dead))
            .collect::<Vec<_>>()
    );
    visible
}

#[test]
fn dense_view_preserves_spawn_order_and_exact_edges_across_walks_and_corpse_cleanup() {
    let (h, mut p, map) = dense();
    let mut known = HashSet::new();
    for pos in [0, 1, 30, 31, 32, 33, 63, 65, 94, 95] {
        travel(&h, &mut p, map, pos, pos);
        let world = h.world.lock().unwrap();
        for range in [0, 1, 16, 16, 31, 32, 33, 95, u32::MAX] {
            compare(&world, 1, range, &HashSet::new());
            known = compare(&world, 1, range, &known);
        }
    }
    travel(&h, &mut p, map, 31, 31);
    let mut world = h.world.lock().unwrap();
    let id = world
        .monsters_for_map(map)
        .into_iter()
        .find(|m| m.x == 32 && m.y == 32)
        .unwrap()
        .id;
    world.mark_monster_dead(map, id);
    for _ in 0..5 {
        assert!(compare(&world, 1, 16, &HashSet::new()).contains(&id));
    }
    let now = world.current_time_ms();
    world.update(now + 9_999);
    assert!(compare(&world, 1, 16, &HashSet::new()).contains(&id));
    world.update(now + 10_000);
    for _ in 0..5 {
        assert!(!compare(&world, 1, 16, &HashSet::new()).contains(&id));
    }
}

#[test]
fn owner_tracks_a_distant_pet_exactly_once_and_swap_removal_cannot_stale_the_index() {
    let (h, mut p, map) = dense();
    let mut b = observer(&h);
    let mut world = h.world.lock().unwrap();
    for _ in 0..5 {
        compare(&world, 1, 16, &HashSet::new());
    }
    let id = world
        .spawn_pet_for_player(1, PetKind::TaoistSkeleton)
        .unwrap();
    drop(world);
    travel(&h, &mut p, map, 63, 63);
    travel(&h, &mut b, map, 64, 63);
    let mut world = h.world.lock().unwrap();
    for _ in 0..5 {
        assert!(compare(&world, 1, 16, &HashSet::new()).contains(&id));
        assert!(!compare(&world, 2, 16, &HashSet::new()).contains(&id));
    }
    assert!(world.recall_pet_for_player(1, PetKind::TaoistSkeleton, &mut Vec::new()));
    for _ in 0..5 {
        assert!(compare(&world, 2, 16, &HashSet::new()).contains(&id));
        assert!(compare(&world, 1, 16, &HashSet::new()).contains(&id));
    }
    world.remove_all_pets_for_session(1);
    for _ in 0..5 {
        assert!(!compare(&world, 1, 16, &HashSet::new()).contains(&id));
    }
}
