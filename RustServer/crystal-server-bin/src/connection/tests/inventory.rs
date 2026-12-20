use super::*;
use crystal_server_core::{account::AccountStorage, item::create_fresh_user_item};
use crystal_shared_proto::{
    item::{
        CMergeItem, CMoveItem, CSplitItem, ItemGrid::*, SMergeItem, SSplitItem, SSplitItem1,
        SStoreItem,
    },
    item_types::UserItemData as Item,
};

fn supplies() -> (Setup, Pair) {
    let h = Setup::configure(false, |db| {
        for info in &mut db.item_infos {
            if matches!(info.index, 658 | 659 | 712) {
                info.stack_size = 10;
            }
            if info.index == 659 {
                info.bind |= 8;
            }
        }
    });
    let mut p = h.player();
    let mut w = h.world.lock().unwrap();
    let (mut inv, mut eq) = w.player_items(1).unwrap();
    for (i, id, n) in [(12, 658, 9), (13, 658, 6), (14, 659, 2), (15, 712, 7)] {
        inv.slots[i] = Some(create_fresh_user_item(
            h.db.get_item_info(id).unwrap(),
            i as u64 + 700,
            n,
        ));
    }
    eq.slots[9] = Some(create_fresh_user_item(
        h.db.get_item_info(712).unwrap(),
        799,
        5,
    ));
    w.set_player_items(1, inv, eq);
    drop(w);
    let mut out = vec![];
    p.server.refresh_bag(&mut out);
    p.receive(out);
    p.server.save_character().unwrap();
    (h, p)
}

fn open(h: &Setup, p: &mut Pair) {
    shop(h, p);
    assert!(p
        .act(Action::Call("@Storage".into()))
        .contains(&Id::NPCStorage));
}

fn saved(h: &Setup, p: &Pair) -> Vec<Option<Item>> {
    h.store
        .load_character_items(ACCOUNT, p.server.current_char_index.unwrap())
        .unwrap()
        .unwrap()
        .0
        .slots
}

fn slot(slots: &[Option<Item>], i: usize) -> Option<(u64, u16)> {
    slots[i].as_ref().map(|s| (s.unique_id, s.count))
}

fn warehouse(h: &Setup) -> AccountStorage {
    h.store.load_account_storage(ACCOUNT).unwrap().unwrap()
}

fn frames(p: &mut Pair, pkt: RawPacket) -> Vec<RawPacket> {
    let out = p.server.handle_packet(pkt);
    let packets = out.iter().map(|b| decode(b)).collect();
    p.receive(out);
    packets
}

#[test]
fn split_confirms_before_the_fresh_instance_and_partial_merges_keep_both_ids() {
    let (h, mut p) = supplies();
    let req = p
        .client
        .play
        .action(Action::Split(Inventory, 12, 3), p.now)
        .unwrap()
        .unwrap();
    let out = frames(&mut p, req);
    assert_eq!(
        out.iter().map(|m| m.id).collect::<Vec<_>>(),
        [43, 42, Id::UserSlotsRefresh as i16]
    );
    let ack = SSplitItem1::decode(&out[0].payload).unwrap();
    assert!(ack.success);
    assert_eq!((ack.unique_id, ack.grid, ack.count), (712, 1, 3));
    let split = SSplitItem::decode(&out[1].payload).unwrap();
    assert_eq!(split.grid, 1);
    let new_id = split.item.unwrap().unique_id;
    assert_ne!(new_id, 712);
    let check = |slots: &[Option<Item>]| {
        assert_eq!(slot(slots, 0), Some((new_id, 3)));
        assert_eq!(slot(slots, 12), Some((712, 6)));
    };
    check(&p.client.play.bag.inventory);
    check(&saved(&h, &p));
    assert_eq!(
        p.act(Action::Arrange(Inventory, 12, Inventory, 13)),
        [Id::MergeItem, Id::UserSlotsRefresh]
    );
    assert_eq!(slot(&p.client.play.bag.inventory, 12), Some((712, 2)));
    assert_eq!(slot(&saved(&h, &p), 13), Some((713, 10)));
    p.act(Action::Arrange(Inventory, 0, Inventory, 12));
    p.logout();
    p.enter();
    assert_eq!(slot(&p.client.play.bag.inventory, 12), Some((712, 5)));
    assert!(slot(&p.client.play.bag.inventory, 0).is_none());
}

#[test]
fn storage_split_move_and_cross_grid_merge_keep_the_hidden_expansion_intact() {
    let (h, mut p) = supplies();
    let mut s = AccountStorage::classic();
    s.has_expanded_storage = true;
    s.expanded_storage_expiry_binary = 98765;
    s.slots.push(Some(create_fresh_user_item(
        h.db.get_item_info(658).unwrap(),
        800,
        9,
    )));
    h.store.save_account_storage(ACCOUNT, &s).unwrap();
    open(&h, &mut p);
    assert_eq!(p.client.play.bag.storage.len(), 80);
    p.act(Action::Store(12));
    assert!(saved(&h, &p)[12].is_none());
    assert_eq!(slot(&warehouse(&h).slots, 0), Some((712, 9)));
    assert_eq!(
        p.act(Action::Split(Storage, 0, 4)),
        [Id::SplitItem1, Id::SplitItem, Id::UserStorage]
    );
    let (split, count) = slot(&p.client.play.bag.storage, 6).unwrap();
    assert_eq!(count, 4);
    assert_ne!(split, 712);
    assert_eq!(
        p.act(Action::Arrange(Storage, 6, Storage, 79)),
        [Id::MoveItem, Id::UserStorage]
    );
    p.act(Action::Arrange(Storage, 79, Inventory, 13));
    assert_eq!(slot(&p.client.play.bag.inventory, 13), Some((713, 10)));
    assert_eq!(slot(&p.client.play.bag.storage, 79), None);
    p.act(Action::Arrange(Inventory, 13, Storage, 0));
    assert_eq!(slot(&p.client.play.bag.inventory, 13), Some((713, 5)));
    assert_eq!(slot(&p.client.play.bag.storage, 0), Some((712, 10)));
    let bad = CSplitItem {
        grid: 4,
        unique_id: 800,
        count: 3,
    }
    .encode()
    .unwrap();
    let out = frames(&mut p, bad);
    assert_eq!(out.len(), 1);
    assert!(!SSplitItem1::decode(&out[0].payload).unwrap().success);
    p.send(
        CMoveItem {
            grid: 4,
            from: 0,
            to: 80,
        }
        .encode()
        .unwrap(),
    );
    let s = warehouse(&h);
    assert!(s.has_expanded_storage);
    assert_eq!(s.expanded_storage_expiry_binary, 98765);
    assert_eq!(slot(&s.slots, 80), Some((800, 9)));
    assert_eq!(slot(&s.slots, 0), Some((712, 10)));
    p.act(Action::Arrange(Storage, 0, Inventory, 12));
    assert_eq!(slot(&saved(&h, &p), 12), Some((712, 10)));
    assert_eq!(slot(&warehouse(&h).slots, 0), None);
}

#[test]
fn equipment_is_not_storage_and_only_equipped_amulets_can_merge() {
    let (h, mut p) = supplies();
    open(&h, &mut p);
    p.act(Action::Store(12));
    for grid in [0, 2, 3, 6, 255] {
        let out = frames(
            &mut p,
            CSplitItem {
                grid,
                unique_id: 712,
                count: 2,
            }
            .encode()
            .unwrap(),
        );
        assert!(!SSplitItem1::decode(&out[0].payload).unwrap().success);
    }
    let request = |g| {
        CMergeItem {
            grid_from: g,
            grid_to: 1,
            id_from: 712,
            id_to: 713,
        }
        .encode()
        .unwrap()
    };
    let out = frames(&mut p, request(2));
    assert!(!SMergeItem::decode(&out[0].payload).unwrap().success);
    assert_eq!(slot(&warehouse(&h).slots, 0), Some((712, 9)));
    p.act(Action::Call("@EXIT".into()));
    let out = frames(&mut p, request(4));
    assert!(!SMergeItem::decode(&out[0].payload).unwrap().success);
    let out = frames(
        &mut p,
        CSplitItem {
            grid: 4,
            unique_id: 712,
            count: 2,
        }
        .encode()
        .unwrap(),
    );
    assert!(!SSplitItem1::decode(&out[0].payload).unwrap().success);
    assert_eq!(slot(&warehouse(&h).slots, 0), Some((712, 9)));
    assert_eq!(
        p.act(Action::Arrange(Inventory, 15, Equipment, 9)),
        [Id::MergeItem, Id::UserSlotsRefresh]
    );
    assert_eq!(slot(&p.client.play.bag.equipment, 9), Some((799, 10)));
    assert_eq!(slot(&saved(&h, &p), 15), Some((715, 2)));
}

#[test]
fn denied_stacks_reject_zero_self_merge_binding_mismatch_and_a_full_grid() {
    let (h, mut p) = supplies();
    open(&h, &mut p);
    let out = frames(
        &mut p,
        login::CStoreItem { from: 14, to: 0 }.encode().unwrap(),
    );
    assert!(!SStoreItem::decode(&out[0].payload).unwrap().success);
    for count in [0, 9, 10, u16::MAX] {
        let out = frames(
            &mut p,
            CSplitItem {
                grid: 1,
                unique_id: 712,
                count,
            }
            .encode()
            .unwrap(),
        );
        assert_eq!(out.len(), 1);
        assert!(!SSplitItem1::decode(&out[0].payload).unwrap().success);
    }
    for id_to in [712, 714, 0] {
        let out = frames(
            &mut p,
            CMergeItem {
                grid_from: 1,
                grid_to: 1,
                id_from: 712,
                id_to,
            }
            .encode()
            .unwrap(),
        );
        assert!(!SMergeItem::decode(&out[0].payload).unwrap().success);
    }
    let mut w = h.world.lock().unwrap();
    let (mut inv, eq) = w.player_items(1).unwrap();
    for (i, s) in inv.slots.iter_mut().enumerate() {
        if s.is_none() {
            *s = Some(create_fresh_user_item(
                h.db.get_item_info(658).unwrap(),
                i as u64 + 2000,
                1,
            ));
        }
    }
    w.set_player_items(1, inv, eq);
    drop(w);
    let out = frames(
        &mut p,
        CSplitItem {
            grid: 1,
            unique_id: 712,
            count: 1,
        }
        .encode()
        .unwrap(),
    );
    assert!(!SSplitItem1::decode(&out[0].payload).unwrap().success);
    assert_eq!(
        slot(
            &h.world.lock().unwrap().player_items(1).unwrap().0.slots,
            12
        ),
        Some((712, 9))
    );
    assert_eq!(slot(&saved(&h, &p), 12), Some((712, 9)));
}

#[test]
fn storage_write_failure_rolls_back_character_and_retries_without_duplication() {
    let (h, mut p) = supplies();
    open(&h, &mut p);
    let db = rusqlite::Connection::open(h.tmp.path().join("accounts.db")).unwrap();
    let fail = || {
        db.execute_batch("CREATE TRIGGER reject_storage BEFORE INSERT ON account_storage BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap()
    };
    let retry = || db.execute_batch("DROP TRIGGER reject_storage;").unwrap();
    fail();
    assert!(!p.act(Action::Store(12)).contains(&Id::UserSlotsRefresh));
    assert_eq!(slot(&saved(&h, &p), 12), Some((712, 9)));
    assert_eq!(slot(&p.client.play.bag.inventory, 12), Some((712, 9)));
    assert!(p.client.play.bag.storage[0].is_none());
    retry();
    p.act(Action::Store(12));
    fail();
    assert!(!p
        .act(Action::Arrange(Storage, 0, Inventory, 13))
        .contains(&Id::UserSlotsRefresh));
    assert!(!p.act(Action::Split(Storage, 0, 2)).contains(&Id::SplitItem));
    assert!(!p.act(Action::Take(0)).contains(&Id::UserSlotsRefresh));
    assert_eq!(slot(&warehouse(&h).slots, 0), Some((712, 9)));
    assert_eq!(slot(&p.client.play.bag.storage, 0), Some((712, 9)));
    assert!(saved(&h, &p)[12].is_none());
    assert_eq!(slot(&saved(&h, &p), 13), Some((713, 6)));
    retry();
    p.act(Action::Take(0));
    p.logout();
    p.enter();
    assert!(warehouse(&h).slots.iter().all(Option::is_none));
    assert_eq!(
        p.client
            .play
            .bag
            .inventory
            .iter()
            .flatten()
            .filter(|i| i.unique_id == 712 && i.count == 9)
            .count(),
        1
    );
}
