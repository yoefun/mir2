use super::*;
use crystal_client_net::play::Pose;
use crystal_server_core::world::drop::DropInfo;

fn hunt(ai: u8, loot: &[i32]) -> Setup {
    arena_with(&[(9, 8)], 1, |db| {
        let monster = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        monster.ai = ai;
        monster.drops = loot
            .iter()
            .map(|&id| DropInfo {
                chance: 1,
                item_index: Some(id),
                gold: 0,
                grouped_drop: None,
                drop_type: 0,
                quest_required: false,
            })
            .collect();
    })
}

fn kill(h: &Setup, p: &mut Pair) {
    arm(h);
    p.send(swing(0));
    let ids = p.tick(650);
    assert_eq!(health(h, p, 9, 8), 0);
    assert!(!ids.contains(&Id::ObjectItem));
}

fn meat(p: &Pair) -> Vec<u64> {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .filter(|i| matches!(i.item_index, 850 | 853))
        .map(|i| i.unique_id)
        .collect()
}

#[test]
fn harvest_delays_ownership_rewards_and_observer_skeleton_survive_reentry() {
    let h = hunt(1, &[850]);
    let (mut p, id) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    let ids = p.act(Action::Harvest(2));
    assert!(ids.contains(&Id::UserLocation));
    assert!(!ids.contains(&Id::ObjectHarvest));
    assert_eq!(p.client.play.motion.pose, Pose::Harvest);
    assert!(other.tick(0).contains(&Id::ObjectHarvest));
    assert!(p.act(Action::Harvest(2)).is_empty());
    p.tick(350);
    kill(&h, &mut p);
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Dead);
    other.tick(0);
    assert!(other.act(Action::Harvest(2)).contains(&Id::Chat));
    assert!(meat(&other).is_empty());
    let raw = |direction| login::CHarvest { direction }.encode().unwrap();
    assert_eq!(p.send(raw(9)), [Id::UserLocation]);
    assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
    p.tick(349);
    assert_eq!(p.send(raw(2)), [Id::UserLocation]);
    p.tick(1);
    assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
    p.tick(350);
    let ids = p.act(Action::Harvest(2));
    assert!(
        ids.iter().position(|i| *i == Id::GainedItem).unwrap()
            < ids.iter().position(|i| *i == Id::ObjectHarvested).unwrap()
    );
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Skeleton);
    assert!(!p.client.play.nearby[&id].blocking());
    let ids = other.tick(0);
    assert!(ids.contains(&Id::ObjectHarvested));
    assert!(!ids.contains(&Id::GainedItem));
    assert_eq!(other.client.play.nearby[&id].motion.pose, Pose::Skeleton);
    let loot = meat(&p);
    assert_eq!(loot.len(), 1);
    p.logout();
    p.enter();
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Skeleton);
    assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
    assert_eq!(meat(&p), loot);
    p.tick(10_001);
    assert!(!p.client.play.nearby.contains_key(&id));
}

#[test]
fn deer_needs_five_cuts_and_full_bag_keeps_exact_remaining_meat() {
    let h = hunt(2, &[853, 853]);
    let (mut p, id) = caster(&h, 0, &[]);
    kill(&h, &mut p);
    let mut world = h.world.lock().unwrap();
    let (mut inv, eq) = world.player_items(1).unwrap();
    // C# AddItem 最后还会尝试六个快捷格，必须一并占满。
    for (k, slot) in inv.slots.iter_mut().enumerate() {
        *slot = Some(create_fresh_user_item(
            h.db.get_item_info(221).unwrap(),
            10000 + k as u64,
            1,
        ));
    }
    inv.slots[15] = None;
    world.set_player_items(1, inv, eq);
    drop(world);
    for _ in 0..5 {
        let ids = p.act(Action::Harvest(1)); // 前方右上，尸体位于其下一格。
        assert!(!ids.contains(&Id::GainedItem));
        assert!(!ids.contains(&Id::ObjectHarvested));
        p.tick(350);
    }
    let ids = p.act(Action::Harvest(2));
    assert!(ids.contains(&Id::GainedItem));
    assert!(!ids.contains(&Id::ObjectHarvested));
    assert_eq!(meat(&p).len(), 1);
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Dead);
    p.tick(350);
    assert!(!p.act(Action::Harvest(2)).contains(&Id::GainedItem));
    let mut world = h.world.lock().unwrap();
    let (mut inv, eq) = world.player_items(1).unwrap();
    inv.slots[16] = None;
    world.set_player_items(1, inv, eq);
    drop(world);
    p.tick(350);
    assert!(p.act(Action::Harvest(2)).contains(&Id::ObjectHarvested));
    let items = meat(&p);
    assert_eq!(items.len(), 2);
    assert_ne!(items[0], items[1]);
}

#[test]
fn empty_carcass_finishes_once_on_last_cut_without_reward() {
    let h = hunt(9, &[]);
    let (mut p, id) = caster(&h, 0, &[]);
    kill(&h, &mut p);
    p.act(Action::Harvest(2));
    p.tick(350);
    let ids = p.act(Action::Harvest(2));
    assert!(ids.contains(&Id::ObjectHarvested));
    assert!(!ids.contains(&Id::GainedItem));
    assert_eq!(p.client.play.nearby[&id].motion.pose, Pose::Skeleton);
    p.tick(350);
    assert!(!p.act(Action::Harvest(2)).contains(&Id::ObjectHarvested));
}

#[test]
fn invited_teammate_can_complete_harvest_without_duplicating_the_owner_reward() {
    let h = hunt(1, &[850]);
    let (mut leader, id) = caster(&h, 0, &[]);
    let mut other = observer(&h);
    for p in [&mut leader, &mut other] {
        if !p.client.play.social.allow_group {
            p.act(Action::SwitchGroup);
        }
    }
    leader.act(Action::Invite("路过少侠".into()));
    let ids = other.tick(0);
    assert!(ids.contains(&Id::GroupInvite), "{ids:?}");
    other.act(Action::Reply(true));
    leader.tick(0);
    kill(&h, &mut leader);
    leader.act(Action::Harvest(2));
    other.tick(350);
    other.act(Action::Harvest(2));
    other.tick(350);
    let ids = other.act(Action::Harvest(2));
    assert!(ids.contains(&Id::ObjectHarvested), "{ids:?}");
    leader.tick(350);
    assert_eq!(leader.client.play.nearby[&id].motion.pose, Pose::Skeleton);
    assert!(meat(&leader).is_empty());
    assert_eq!(meat(&other).len(), 1);
    assert!(!leader.act(Action::Harvest(2)).contains(&Id::GainedItem));
}
