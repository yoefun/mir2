use super::*;
use crystal_server_core::account::CharacterAssets;

const PEER: &str = "Trade002";

fn coins(p: &Pair) -> u32 {
    let client = p.client.play.user.as_ref().unwrap().gold;
    assert_eq!(
        p.server.current_stats.as_ref().unwrap().gold,
        i64::from(client)
    );
    client
}

fn tradable(p: &Pair) -> (usize, u64) {
    let bag = &p.client.play.bag;
    bag.inventory
        .iter()
        .enumerate()
        .find_map(|(i, item)| {
            let it = item.as_ref()?;
            (bag.info[&it.item_index].bind & 16 == 0).then_some((i, it.unique_id))
        })
        .expect("初始背包应有可交易物品")
}

fn has(p: &Pair, id: u64) -> bool {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .any(|it| it.unique_id == id)
}

fn pair(h: &Setup) -> (Pair, Pair) {
    let mut a = h.player();
    let mut b = h.client(2);
    b.register(PEER);
    b.create("比奇游侠", 0);
    b.enter();
    a.tick(50);
    b.tick(50);
    a.act(Action::Step(2, false));
    b.tick(600);
    a.tick(50);
    // 站在相邻格但朝向相同，不能交易。
    a.act(Action::Trade);
    assert!(!b.tick(50).contains(&Id::TradeRequest));
    a.act(Action::Turn(6));
    b.act(Action::Turn(2));
    a.tick(500);
    b.tick(500);
    for p in [&mut a, &mut b] {
        p.server.current_stats.as_mut().unwrap().gold = 1000;
        p.client.play.user.as_mut().unwrap().gold = 1000;
        p.server.save_character().unwrap();
    }
    (a, b)
}

fn invite(a: &mut Pair, b: &mut Pair) {
    let sent = a.act(Action::Trade);
    let received = b.tick(50);
    assert!(
        received.contains(&Id::TradeRequest),
        "{sent:?}, {received:?}, {:?}",
        a.client.play.messages
    );
    assert!(b.act(Action::Reply(true)).contains(&Id::TradeAccept));
    assert!(a.tick(50).contains(&Id::TradeAccept));
}

#[test]
fn two_sided_trade_flushes_both_wallets_and_items_before_confirmation() {
    let h = Setup::new();
    let (mut a, mut b) = pair(&h);
    let (n, uid) = tradable(&a);
    let (_, other) = tradable(&b);
    assert_ne!(uid, other);
    assert!(!has(&b, uid));
    let original = a.client.play.bag.inventory.clone();
    let invalid = login::CDepositTradeItem {
        from: n as i32,
        to: 0,
    }
    .encode()
    .unwrap();
    a.send(invalid);
    assert_eq!(a.client.play.bag.inventory, original);
    invite(&mut a, &mut b);
    assert!(a
        .act(Action::OfferItem(n, 0))
        .contains(&Id::UserSlotsRefresh));
    assert!(b.tick(50).contains(&Id::TradeItem));
    assert_eq!(
        a.client.play.social.offered[0].as_ref().unwrap().unique_id,
        uid
    );
    assert_eq!(
        b.client.play.social.their_items[0]
            .as_ref()
            .unwrap()
            .unique_id,
        uid
    );
    assert!(!has(&a, uid));
    a.act(Action::Retrieve(0, n));
    assert!(has(&a, uid));
    a.act(Action::OfferItem(n, 0));
    a.act(Action::OfferGold(120));
    assert_eq!(a.client.play.user.as_ref().unwrap().gold, 880);
    a.send(login::CTradeGold { amount: 881 }.encode().unwrap());
    b.tick(50);
    assert_eq!(b.client.play.social.their_gold, 120);
    a.act(Action::ConfirmTrade(true));
    b.act(Action::OfferGold(30));
    a.tick(50);
    assert!(!a.client.play.social.trade_locked);
    assert!(!b
        .act(Action::ConfirmTrade(true))
        .contains(&Id::TradeConfirm));
    let final_a = a.act(Action::ConfirmTrade(true));
    assert!(
        final_a.ends_with(&[Id::GainedGold, Id::UserSlotsRefresh, Id::TradeConfirm]),
        "{final_a:?}"
    );
    // 乙尚未轮询，落盘仍必须是双方的新状态。
    let bid = b.server.current_char_index.unwrap();
    assert_eq!(
        h.store
            .load_character_stats(PEER, bid)
            .unwrap()
            .unwrap()
            .gold,
        1090
    );
    assert!(h
        .store
        .load_character_items(PEER, bid)
        .unwrap()
        .unwrap()
        .0
        .slots
        .iter()
        .flatten()
        .any(|it| it.unique_id == uid));
    let final_b = b.tick(50);
    assert!(final_b.contains(&Id::TradeConfirm));
    assert_eq!((coins(&a), coins(&b)), (910, 1090));
    assert!(has(&b, uid) && has(&b, other) && !has(&a, uid));
    a.logout();
    b.logout();
    a.enter();
    b.enter();
    assert_eq!((coins(&a), coins(&b)), (910, 1090));
    assert!(has(&b, uid) && !has(&a, uid));
}

#[test]
fn cancel_and_disconnect_return_items_and_gold_exactly_once() {
    let h = Setup::new();
    let (mut a, mut b) = pair(&h);
    for disconnect in [false, true] {
        invite(&mut a, &mut b);
        let (n, uid) = tradable(&a);
        let (m, second) = tradable(&b);
        a.act(Action::OfferItem(n, 0));
        b.act(Action::OfferItem(m, 0));
        b.tick(50);
        a.act(Action::OfferGold(95));
        b.act(Action::OfferGold(205));
        a.tick(50);
        b.tick(50);
        if disconnect {
            a.server.on_disconnect();
            a.disconnected = true;
        } else {
            assert!(a.act(Action::CancelTrade).contains(&Id::TradeCancel));
            assert_eq!(coins(&a), 1000);
            assert!(has(&a, uid));
        }
        assert!(b.tick(50).contains(&Id::TradeCancel));
        assert!(!b.tick(50).contains(&Id::GainedGold));
        assert_eq!(coins(&b), 1000);
        assert!(has(&b, second) && !has(&b, uid));
        if disconnect {
            let mut again = h.client(3);
            again.account(Request::Login, ACCOUNT, PASSWORD, "");
            again.enter();
            assert!(has(&again, uid) && !has(&again, second));
            assert_eq!(coins(&again), 1000);
        }
    }
}

#[test]
fn failed_second_sqlite_write_rolls_back_first_character() {
    let h = Setup::new();
    let (a, b) = pair(&h);
    let snapshot = |p: &Pair| CharacterAssets {
        account: p.server.account_id.clone().unwrap(),
        index: p.server.current_char_index.unwrap(),
        magics: None,
        refining: None,
        position: crystal_server_core::account::CharacterPosition {
            map_index: 1,
            x: 8,
            y: 8,
            direction: 0,
        },
        stats: p.server.current_stats.clone().unwrap(),
        inventory: Default::default(),
        equipment: Default::default(),
        refine: vec![],
    };
    let mut first = snapshot(&a);
    first.stats.gold = 57;
    let mut absent = snapshot(&b);
    absent.index = i32::MAX;
    let idx = first.index;
    assert!(h.store.save_trade(&[first, absent]).is_err());
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .gold,
        1000
    );
    assert_eq!(
        h.store
            .load_character_items(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .0
            .slots,
        a.client.play.bag.inventory
    );
}
