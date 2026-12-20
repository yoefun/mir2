use super::*;
use crystal_client_net::play::ObjectKind;
use crystal_server_core::world::map::MineZone;

fn pit(stones: u8, enabled: bool, payout: u8) -> Setup {
    let mut h = Setup::configure(false, |db| {
        let map = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        map.mine_index = 0;
        map.mine_zones = vec![
            MineZone {
                mine: 1,
                location_x: 6,
                location_y: 8,
                size: 2,
            },
            MineZone {
                mine: 0,
                location_x: if enabled { 5 } else { 6 },
                location_y: 8,
                size: 1,
            },
        ];
    });
    h.configure_ini(
        "Mines.ini",
        &format!(
            "\u{feff}[Mine0]
Name=测试矿区
SpotRegenRate=1
MaxStones={stones}
HitRate=100
DropRate={payout}
TotalSlots=1
D0-ItemName=BlackIronOre
D0-MinSlot=0
D0-MaxSlot=0
D0-MinDura=13
D0-MaxDura=14
D1-MinSlot=255
"
        ),
    );
    h
}

fn equip(h: &Setup, p: &mut Pair, index: i32, dura: u16) {
    let sid = p.server.session_id;
    let mut w = h.world.lock().unwrap();
    let (inv, mut eq) = w.player_items(sid).unwrap();
    let mut axe = create_fresh_user_item(
        h.db.get_item_info(index).unwrap(),
        80000 + u64::from(sid),
        1,
    );
    axe.current_dura = dura;
    eq.slots[0] = Some(axe);
    w.set_player_items(sid, inv, eq);
    drop(w);
    let mut frames = vec![];
    p.server.refresh_bag(&mut frames);
    p.receive(frames);
}

fn miner(h: &Setup) -> Pair {
    let mut p = h.player();
    p.act(Action::Step(6, false));
    assert_eq!(p.client.play.motion.pos, Position { x: 7, y: 8 });
    equip(h, &mut p, 836, 8000);
    p.tick(1500);
    p
}

fn ore(p: &Pair) -> Vec<(u64, u16)> {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .filter(|i| i.item_index == 828)
        .map(|i| (i.unique_id, i.current_dura))
        .collect()
}

fn durability(p: &Pair) -> u16 {
    p.client.play.bag.equipment[0]
        .as_ref()
        .unwrap()
        .current_dura
}

#[test]
fn pickaxe_wall_pays_black_iron_and_announces_impact_at_four_hundred_ms() {
    let h = pit(255, true, 100);
    let mut p = miner(&h);
    let mut watcher = observer(&h);
    // 初次敲击补充，不能拿矿。立刻重放包受攻击间隔限制。
    assert!(!p.act(Action::Attack(6)).contains(&Id::DuraChanged));
    assert!(p
        .send(
            login::CAttack {
                direction: 6,
                spell: 0
            }
            .encode()
        )
        .is_empty());
    p.tick(1500);
    let ids = p.act(Action::Attack(6));
    assert!(ids.contains(&Id::GainedItem), "{ids:?}");
    assert!(ids.contains(&Id::DuraChanged));
    assert!(!ids.contains(&Id::MapEffect));
    assert!((5..=19).contains(&(8000 - durability(&p))));
    let loot = ore(&p);
    assert_eq!(loot.len(), 1);
    assert_eq!(loot[0].1, 13_000);
    assert!(!p.tick(399).contains(&Id::MapEffect));
    assert!(p.client.play.casts.is_empty());
    let hit = p.tick(1);
    assert!(
        hit.iter().position(|&id| id == Id::MapEffect).unwrap()
            < hit.iter().position(|&id| id == Id::ObjectSpell).unwrap()
    );
    let cast = p.client.play.casts.back().unwrap();
    assert_eq!(
        (cast.spell, cast.from, cast.direction),
        (201, Position { x: 7, y: 8 }, 6)
    );
    let ids = watcher.tick(0);
    assert!(ids.contains(&Id::MapEffect));
    assert!(!ids.contains(&Id::GainedItem));
    let (&rock, first) = p
        .client
        .play
        .nearby
        .iter()
        .find(|(_, o)| o.kind == ObjectKind::Spell(201))
        .unwrap();
    assert_eq!(first.motion.dir, 1);
    p.tick(1100);
    p.act(Action::Attack(6));
    p.tick(400);
    assert_eq!(p.client.play.nearby[&rock].motion.dir, 2);
    assert_eq!(ore(&p).len(), 2);
    p.tick(298_100);
    assert!(
        p.client.play.nearby.contains_key(&rock),
        "后一次命中应延长碎石寿命"
    );
    p.tick(1_500);
    assert!(!p.client.play.nearby.contains_key(&rock));
    let loot = ore(&p);
    let dura = durability(&p);
    p.logout();
    p.enter();
    assert_eq!(ore(&p), loot);
    assert_eq!(durability(&p), dura);
}

#[test]
fn mining_rejects_walkable_tiles_excluded_zones_wrong_and_broken_tools() {
    for enabled in [false, true] {
        let h = pit(255, enabled, 100);
        let mut p = miner(&h);
        for (tool, hp, dir) in [(836, 8000, 0), (221, 8000, 6), (836, 0, 6)] {
            equip(&h, &mut p, tool, hp);
            for _ in 0..3 {
                let ids = p.act(Action::Attack(dir));
                assert!(!ids.contains(&Id::DuraChanged));
                assert!(!ids.contains(&Id::GainedItem));
                assert!(!p.tick(1500).contains(&Id::MapEffect));
            }
        }
        equip(&h, &mut p, 836, 1);
        assert!(!p.act(Action::Attack(6)).contains(&Id::GainedItem));
        p.tick(1500);
        assert_eq!(p.act(Action::Attack(6)).contains(&Id::GainedItem), enabled);
        assert_eq!(durability(&p), if enabled { 0 } else { 1 });
        p.tick(1500);
        assert!(!p.act(Action::Attack(6)).contains(&Id::GainedItem));
    }
}

#[test]
fn mining_empty_slot_does_not_pay_but_hit_still_costs_durability() {
    let h = pit(255, true, 0);
    let mut p = miner(&h);
    p.act(Action::Attack(6));
    p.tick(1500);
    let ids = p.act(Action::Attack(6));
    assert!(ids.contains(&Id::DuraChanged));
    assert!(!ids.contains(&Id::GainedItem));
    assert!(p.tick(400).contains(&Id::MapEffect));
    assert!(ore(&p).is_empty());
}

#[test]
fn prospectors_share_the_same_wall_and_empty_spots_regenerate_only_after_deadline() {
    // Random.Next(2) 最多只补一块矿。两人从不同站位敲同一格墙。
    let h = pit(2, true, 100);
    let mut p = miner(&h);
    let mut other = observer(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut other, map, 7, 7);
    equip(&h, &mut other, 836, 8000);
    let mut paid = false;
    for _ in 0..12 {
        assert!(!p.act(Action::Attack(6)).contains(&Id::DuraChanged));
        p.tick(1_500);
        if p.act(Action::Attack(6)).contains(&Id::GainedItem) {
            paid = true;
            break;
        }
        p.tick(58_501);
    }
    assert!(paid, "固定种子应至少补充一次");
    other.tick(0);
    assert!(!other.act(Action::Attack(5)).contains(&Id::GainedItem));
    // 第一刀在 1500 毫秒前补充。恰好到期时仍不可补充，下一刀才能刷新。
    other.tick(58_500);
    assert!(!other.act(Action::Attack(5)).contains(&Id::DuraChanged));
    other.tick(1500);
    assert!(!other.act(Action::Attack(5)).contains(&Id::DuraChanged));
    assert_eq!(durability(&other), 8000);
    assert!(ore(&other).is_empty());
    assert_eq!(ore(&p).len(), 1);
}

#[test]
fn packed_bag_never_creates_ground_ore_or_duplicates_after_a_slot_is_freed() {
    let h = pit(255, true, 100);
    let mut p = miner(&h);
    let fill = |full: bool| {
        let mut w = h.world.lock().unwrap();
        let (mut bag, eq) = w.player_items(1).unwrap();
        for (k, slot) in bag.slots.iter_mut().enumerate() {
            if !full && k == 15 {
                *slot = None
            } else {
                *slot = Some(create_fresh_user_item(
                    h.db.get_item_info(221).unwrap(),
                    200_000 + k as u64,
                    1,
                ));
            }
        }
        w.set_player_items(1, bag, eq);
    };
    fill(true);
    p.act(Action::Attack(6));
    p.tick(1500);
    let ids = p.act(Action::Attack(6));
    assert!(ids.contains(&Id::DuraChanged));
    assert!(!ids.contains(&Id::GainedItem));
    assert!(!ids.contains(&Id::ObjectItem));
    fill(false);
    p.tick(1500);
    let ids = p.act(Action::Attack(6));
    assert_eq!(ids.iter().filter(|&&id| id == Id::GainedItem).count(), 1);
    assert_eq!(ore(&p).len(), 1);
}
