use super::*;
use crystal_server_core::world::commerce::Order;
use crystal_shared_proto::{
    item::CBuyItemBack,
    npc::{CRepairItem, CSellItem},
};
const SHOP: &str = "[@MAIN]
#SAY
<商店/@BuySell> <普通修理/@Repair> <特殊修理/@SRepair>
[@BUYSELL]
#SAY
<回购/@BuyBack> <返回/@Main>
[@BUYBACK]
#SAY
<返回/@Main>
[@REPAIR]
#SAY
<返回/@Main>
[@SREPAIR]
#SAY
<返回/@Main>
[Types]
1
[Trade]
WoodenSword";

fn damage(h: &Setup, p: &mut Pair, missing: u16) -> usize {
    let mut world = h.world.lock().unwrap();
    let (mut bag, equipment) = world.player_items(1).unwrap();
    let index = bag
        .slots
        .iter()
        .position(|i| i.as_ref().is_some_and(|i| i.item_index == 221))
        .unwrap();
    let weapon = bag.slots[index].as_mut().unwrap();
    weapon.current_dura = weapon.max_dura - missing;
    world.set_player_items(1, bag, equipment);
    drop(world);
    let mut packets = vec![];
    p.server.refresh_bag(&mut packets);
    p.receive(packets);
    index
}

#[test]
fn normal_and_special_repair_acknowledge_before_payment_and_enforce_types() {
    let h = Setup::new();
    let mut p = h.player();
    balance(&mut p, 10000);
    open(&h, &mut p, SHOP);
    let slot = damage(&h, &mut p, 3000);
    let weapon = p.client.play.bag.inventory[slot].clone().unwrap();
    let repair = CRepairItem {
        unique_id: weapon.unique_id,
    }
    .encode()
    .unwrap();
    assert_eq!(p.send(repair), [Id::RepairItem]);
    p.act(Action::Call("@REPAIR".into()));
    let other = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .position(|i| i.as_ref().is_some_and(|i| i.item_index != 221))
        .unwrap();
    let denied = p.act(Action::Repair(other));
    assert_eq!(denied.first(), Some(&Id::RepairItem));
    assert!(!denied.contains(&Id::LoseGold));
    balance(&mut p, 0);
    assert!(!p.act(Action::Repair(slot)).contains(&Id::ItemRepaired));
    balance(&mut p, 10000);
    assert_eq!(
        p.act(Action::Repair(slot)),
        [Id::RepairItem, Id::LoseGold, Id::ItemRepaired]
    );
    let repaired = p.client.play.bag.inventory[slot].as_ref().unwrap();
    assert_eq!(
        (repaired.max_dura, repaired.current_dura),
        (weapon.max_dura - 100, weapon.max_dura - 100)
    );
    let gold = p.client.play.user.as_ref().unwrap().gold;
    assert!(gold < 10000);
    assert!(!p.act(Action::Repair(slot)).contains(&Id::LoseGold));
    p.act(Action::Call("@MAIN".into()));
    p.act(Action::Call("@SREPAIR".into()));
    damage(&h, &mut p, 3000);
    assert_eq!(
        p.act(Action::Repair(slot)),
        [Id::RepairItem, Id::LoseGold, Id::ItemRepaired]
    );
    assert_eq!(
        p.client.play.user.as_ref().unwrap().gold,
        p.server.current_stats.as_ref().unwrap().gold as u32
    );
    assert!(p.client.play.user.as_ref().unwrap().gold < gold);
    p.logout();
    p.enter();
    let repaired = p.client.play.bag.inventory[slot].as_ref().unwrap();
    assert_eq!(
        (repaired.max_dura, repaired.current_dura),
        (weapon.max_dura - 100, weapon.max_dura - 100)
    );
}

#[test]
fn repurchase_preserves_wear_only_on_correct_page_and_cannot_repeat() {
    let h = Setup::new();
    let mut p = h.player();
    balance(&mut p, 10000);
    open(&h, &mut p, SHOP);
    let slot = damage(&h, &mut p, 1300);
    let item = p.client.play.bag.inventory[slot].clone().unwrap();
    p.act(Action::Call("@BUYSELL".into()));
    let ids = p.act(Action::Sell(slot));
    assert_eq!(ids, [Id::SellItem, Id::GainedGold, Id::UserSlotsRefresh]);
    let previous = p.client.play.user.as_ref().unwrap().gold;
    let direct = || {
        CBuyItemBack {
            unique_id: item.unique_id,
            count: 1,
        }
        .encode()
        .unwrap()
    };
    assert!(p.send(direct()).is_empty());
    assert_eq!(
        p.act(Action::Call("@BUYBACK".into())),
        [Id::NpcResponse, Id::NpcGoods]
    );
    let offer = &p.client.play.merchant.goods[0];
    assert_eq!(offer.item, item);
    let price = offer.price;
    assert_eq!(previous, 10000 + price / 2);
    assert_eq!(
        p.act(Action::Buy(0)),
        [Id::LoseGold, Id::UserSlotsRefresh, Id::NpcGoods]
    );
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, previous - price);
    assert!(p
        .client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .any(|i| i == &item));
    assert!(p.client.play.merchant.goods.is_empty());
    assert!(!p.send(direct()).contains(&Id::LoseGold));
}

#[test]
fn stacks_partial_sale_partial_repurchase_expiry_and_rollback() {
    let h = Setup::new();
    let mut p = h.player();
    balance(&mut p, 20000);
    let script = SHOP.replace("1\n[Trade]\nWoodenSword", "13\n[Trade]\n(HP)DrugSmall 5");
    open(&h, &mut p, &script);
    let npc = h.db.npc_infos.first().unwrap();
    let info = h.db.get_item_info(658).unwrap();
    let book = p.server.npc_book(npc).unwrap();
    let index = p.server.current_char_index.unwrap();
    let before = p.client.play.bag.inventory.clone();
    p.act(Action::Call("@BUYSELL".into()));
    let good = &p.client.play.merchant.goods[0];
    assert_eq!(good.item.count, 5);
    assert_eq!(good.price, info.price * 5);
    let uid = good.item.unique_id;
    {
        let mut world = h.world.lock().unwrap();
        let mut attempts = 0;
        let result = world.merchant_order(
            1,
            npc,
            &book,
            Order::Buy(uid, 5),
            ACCOUNT.into(),
            p.server.current_stats.clone().unwrap(),
            |_, _, _, _| {
                attempts += 1;
                Err(StoreError::Io(std::io::Error::other("模拟提交异常")))
            },
        );
        assert_eq!(attempts, 1);
        assert!(result.is_err());
        assert_eq!(world.player_items(1).unwrap().0.slots, before);
    }
    assert!(p.act(Action::Buy(0)).contains(&Id::LoseGold));
    assert_eq!(
        p.client.play.user.as_ref().unwrap().gold,
        20000 - info.price * 5
    );
    let stock = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .find(|i| i.item_index == 658 && i.count >= 5)
        .unwrap();
    let initial = stock.unique_id;
    let request = CSellItem {
        unique_id: initial,
        count: 3,
    }
    .encode()
    .unwrap();
    assert!(p.send(request).contains(&Id::GainedGold));
    p.act(Action::Call("@BUYBACK".into()));
    let sold = &p.client.play.merchant.goods[0].item;
    assert_eq!(sold.count, 3);
    assert_ne!(sold.unique_id, initial);
    let buy = CBuyItemBack {
        unique_id: sold.unique_id,
        count: 1,
    }
    .encode()
    .unwrap();
    assert!(p.send(buy.clone()).contains(&Id::LoseGold));
    assert_eq!(p.client.play.merchant.goods[0].item.count, 2);
    assert_eq!(
        h.store
            .load_character_items(ACCOUNT, index)
            .unwrap()
            .unwrap()
            .0
            .slots,
        p.client.play.bag.inventory
    );
    p.tick(3_600_000);
    assert!(!p.send(buy).contains(&Id::LoseGold));
    assert!(h
        .world
        .lock()
        .unwrap()
        .buyback_items_for(1, npc.map_index, npc.index)
        .is_empty());
}
