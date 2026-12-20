use super::*;

fn hostile(power: i32) -> Setup {
    arena_with(&[(13, 13)], 1000, |db| {
        let m = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        m.view_range = 1;
        m.ai = 0;
        m.attack_speed = 1000;
        for key in [Stat::MinDC, Stat::MaxDC] {
            m.stats.set(key, power);
        }
        m.stats.set(Stat::Accuracy, 100);
        for key in [Stat::AttackBonus, Stat::CriticalDamage, Stat::CriticalRate] {
            m.stats.set(key, 0);
        }
    })
}

fn equip(h: &Setup, p: &mut Pair, slot: usize, id: i32, dura: u16) {
    let mut w = h.world.lock().unwrap();
    let (bag, mut eq) = w.player_items(1).unwrap();
    let mut item = create_fresh_user_item(h.db.get_item_info(id).unwrap(), 90_000 + slot as u64, 1);
    item.current_dura = dura;
    eq.slots[slot] = Some(item);
    w.set_player_items(1, bag, eq);
    drop(w);
    sync_bag(p);
}

fn sync_bag(p: &mut Pair) {
    let mut frames = vec![];
    p.server.refresh_bag(&mut frames);
    p.receive(frames);
}

fn full(h: &Setup) {
    let mut w = h.world.lock().unwrap();
    let (hp, mp) = w.player_max_hp_mp(1).unwrap();
    w.set_player_hp_mp(1, hp, mp).unwrap();
}

fn durability(p: &Pair, slot: usize) -> u16 {
    p.client.play.bag.equipment[slot]
        .as_ref()
        .unwrap()
        .current_dura
}

pub(super) fn once(ids: &[Id], id: Id) {
    assert_eq!(
        ids.iter().filter(|&&got| got == id).count(),
        1,
        "{id:?} {ids:?}"
    );
}

#[test]
fn monster_single_attack_broadcast_and_armour_wear_respect_cooldown() {
    let h = hostile(50);
    let (mut p, _) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 12, 13);
    equip(&h, &mut p, 0, 221, 2000);
    equip(&h, &mut p, 1, 317, 1100);
    equip(&h, &mut p, 9, 712, 10);
    full(&h);
    let hp = || h.world.lock().unwrap().player_current_hp_mp(1).unwrap().0;
    let before = hp();
    let swing = p.tick(3000);
    once(&swing, Id::ObjectAttack);
    assert!(!swing.contains(&Id::DamageIndicator));
    assert!(!p.tick(299).contains(&Id::Struck));
    assert_eq!(hp(), before);
    assert_eq!(durability(&p, 1), 1100);
    let ids = p.tick(1);
    assert!(!ids.contains(&Id::ObjectAttack));
    for id in [
        Id::Struck,
        Id::DamageIndicator,
        Id::DuraChanged,
        Id::HealthChanged,
    ] {
        once(&ids, id);
    }
    let frames = other.server.poll_outbound();
    let got = other.receive(frames);
    for id in [Id::ObjectAttack, Id::ObjectStruck, Id::DamageIndicator] {
        once(&got, id);
    }
    assert!(!got
        .iter()
        .any(|id| matches!(id, Id::DuraChanged | Id::Struck | Id::HealthChanged)));
    assert!(hp() < before);
    assert_eq!(p.client.play.user.as_ref().unwrap().hp, hp());
    assert_eq!(
        (durability(&p, 0), durability(&p, 1), durability(&p, 9)),
        (2000, 1099, 10)
    );
    assert!(!p.tick(699).contains(&Id::ObjectAttack));
    once(&p.tick(1), Id::ObjectAttack);
    assert_eq!(durability(&p, 1), 1099);
    once(&p.tick(300), Id::Struck);
    assert_eq!(durability(&p, 1), 1098);
    p.logout();
    p.enter();
    assert_eq!(durability(&p, 1), 1098);
}

#[test]
fn broken_weapon_loses_stats_and_survives_relogin() {
    let h = arena_at(&[(9, 8)], 1000);
    let (mut p, _) = caster(&h, 0, &[]);
    let dc = || h.world.lock().unwrap().player_stat(1, Stat::MaxDC).unwrap();
    let base = dc();
    equip(&h, &mut p, 0, 221, 1);
    let mut other = observer(&h);
    other.tick(0);
    assert_eq!(p.client.play.bag.shape(0), 0);
    assert!(dc() > base);
    p.send(swing(0));
    assert!(!p.tick(299).contains(&Id::DuraChanged));
    once(&p.tick(1), Id::DuraChanged);
    assert_eq!(durability(&p, 0), 0);
    assert_eq!(p.client.play.bag.shape(0), -1);
    once(&other.tick(0), Id::PlayerUpdate);
    assert!(matches!(
        other.client.play.nearby[&1].kind,
        crystal_client_net::play::ObjectKind::Player { weapon: -1, .. }
    ));
    assert_eq!(dc(), base);
    p.tick(2000);
    p.send(swing(0));
    assert!(!p.tick(300).contains(&Id::DuraChanged));
    p.logout();
    p.enter();
    assert_eq!(durability(&p, 0), 0);
    assert_eq!(dc(), base);
}

#[test]
fn revival_ring_saves_once_then_lethal_monster_hit_emits_one_death() {
    let h = hostile(2000);
    let (mut p, _) = caster(&h, 0, &[]);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 12, 13);
    equip(&h, &mut p, 7, 399, 3000);
    once(&p.tick(3000), Id::ObjectAttack);
    assert_eq!(durability(&p, 7), 3000);
    let ids = p.tick(300);
    assert!(!ids.contains(&Id::Death), "{ids:?}");
    assert_eq!(durability(&p, 7), 1999);
    assert_eq!(
        p.client.play.user.as_ref().unwrap().hp,
        h.world.lock().unwrap().player_max_hp_mp(1).unwrap().0
    );
    assert!(!p.client.play.dead);
    once(&p.tick(700), Id::ObjectAttack);
    assert!(!p.tick(299).contains(&Id::Death));
    let ids = p.tick(1);
    once(&ids, Id::Death);
    assert!(p.client.play.dead);
    assert_eq!(p.client.play.user.as_ref().unwrap().hp, 0);
    assert!(!p.tick(1000).contains(&Id::Death));
}

#[test]
fn actual_hit_shortens_magic_shield_by_sixty_ms_per_damage() {
    let h = hostile(60);
    let (mut p, _) = caster(&h, 1, &[43]);
    full(&h);
    let map = p.server.current_map_index;
    travel(&h, &mut p, map, 12, 13);
    assert!(p.send(command(43, 0, 12, 13)).contains(&Id::Magic));
    let hp = || h.world.lock().unwrap().player_current_hp_mp(1).unwrap().0;
    let start = hp();
    let ids = p.tick(3000);
    once(&ids, Id::ObjectAttack);
    assert!(p.client.play.condition.shield, "{ids:?}");
    assert_eq!(hp(), start);
    once(&p.tick(300), Id::AddBuff);
    let after = hp();
    assert!((1..=30).contains(&(start - after)));
    let remaining = |p: &Pair| p.client.play.buffs[&24].remaining_ms(p.now).unwrap();
    let duration = remaining(&p);
    once(&p.tick(700), Id::ObjectAttack);
    once(&p.tick(300), Id::AddBuff);
    let hit = after - hp();
    assert!((1..=30).contains(&hit));
    assert_eq!(remaining(&p), duration - 1000 - 60 * hit as u64);
}
