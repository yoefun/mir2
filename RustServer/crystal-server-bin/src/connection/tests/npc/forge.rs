use super::*;
use crystal_client_net::play::Service;
use crystal_server_core::{item::create_fresh_user_item, stats::Stat, world::forge::Forge};
use crystal_shared_proto::{
    item_types::UserItemData,
    npc::{CCheckRefine, CDepositRefineItem, CRefineItem},
};
const WEAPON: u64 = 100_001;
const ORE: u64 = 100_002;
const RING: u64 = 100_003;

fn smith(minutes: u32) -> Setup {
    let mut h = Setup::configure(false, |db| {
        let npc = &mut db.npc_infos[0];
        npc.index = 177;
        npc.file_name = "MongchonProvince/SabukWall/Blacksmith1".into();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crystal-server-core/tests/fixtures/jev/Envir/NPCs")
            .join(&npc.file_name)
            .with_extension("txt");
        let lines = fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        db.npc_books
            .insert(npc.index, Arc::new(Book::parse(&npc.file_name, &lines)));
    });
    let root = h.tmp.path();
    h.config.map_path = root.join("Maps");
    fs::create_dir_all(&h.config.map_path).unwrap();
    fs::create_dir_all(root.join("Configs")).unwrap();
    for name in ["0.map", "3.map"] {
        fs::copy(root.join(name), h.config.map_path.join(name)).unwrap();
    }
    fs::write(
        root.join("Configs/RefineSystem.ini"),
        format!("[Config]\nTime={minutes}\nBaseChance=50\nRefineCost=76\nCritChance=0\n"),
    )
    .unwrap();
    *h.world.lock().unwrap() = World::new((*h.db).clone(), h.config.clone()).with_skill_seed(176);
    h
}

fn update_bag(h: &Setup, p: &mut Pair, edit: impl FnOnce(&mut [Option<UserItemData>])) {
    let mut w = h.world.lock().unwrap();
    let (mut bag, eq) = w.player_items(1).unwrap();
    edit(&mut bag.slots);
    w.set_player_items(1, bag, eq);
    drop(w);
    let mut frames = vec![];
    p.server.refresh_bag(&mut frames);
    p.receive(frames);
}

fn slot(p: &Pair, uid: u64) -> usize {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .position(|s| s.as_ref().is_some_and(|item| item.unique_id == uid))
        .unwrap()
}

fn equipped(h: &Setup) -> Pair {
    let mut p = h.player();
    balance(&mut p, 1000);
    update_bag(h, &mut p, |bag| {
        for (i, (id, uid)) in [(221, WEAPON), (828, ORE), (17, RING)]
            .into_iter()
            .enumerate()
        {
            let mut item = create_fresh_user_item(h.db.get_item_info(id).unwrap(), uid, 1);
            if id == 828 {
                item.current_dura = 4000;
            }
            bag[30 + i] = Some(item);
        }
    });
    p
}

fn call(p: &mut Pair, key: &str) -> Vec<Id> {
    p.act(Action::Call(key.into()))
}
fn talk(p: &mut Pair) {
    p.tick(50);
    p.client.play.merchant.id = Some(npc_object_id(177));
    assert!(call(p, "@MAIN").contains(&Id::NpcResponse));
    assert!(
        p.client
            .play
            .merchant
            .choices
            .contains(&("升级武器".to_owned(), "@REFINE".to_owned())),
        "{:?}",
        p.client.play.merchant.choices
    );
}
fn materials(p: &mut Pair) {
    talk(p);
    assert!(call(p, "@Refine").contains(&Id::NpcRefine));
    assert_eq!(p.client.play.merchant.upgrade_cost(1), Some(760));
    for id in [ORE, RING] {
        let idx = slot(p, id);
        assert_eq!(p.act(Action::DepositMaterial(idx)), [Id::DepositRefineItem]);
        assert!(p.client.play.bag.inventory[idx].is_none());
    }
    assert_eq!(p.client.play.bag.materials.iter().flatten().count(), 2);
}

#[test]
fn sabuk_upgrade_charges_once_persists_across_logout_and_can_be_collected_once() {
    let h = smith(1);
    let mut p = equipped(&h);
    let index = p.server.current_char_index.unwrap();
    materials(&mut p);
    let packets = p.act(Action::Refine(30));
    assert_eq!(
        &packets[..3],
        &[Id::RepairItem, Id::LoseGold, Id::RefineItem]
    );
    assert!(p.client.play.bag.materials.iter().all(Option::is_none));
    assert!(p.client.play.bag.inventory[30].is_none());
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 240);
    let order = h.store.load_refinement(ACCOUNT, index).unwrap().unwrap();
    assert_eq!(order.weapon.unique_id, WEAPON);
    assert_eq!(order.weapon.refined_value, 1);
    assert_eq!(order.weapon.refine_success_chance, 100);
    assert!(!p
        .send(CRefineItem { unique_id: WEAPON }.encode().unwrap())
        .contains(&Id::LoseGold));
    call(&mut p, "@Main");
    let ids = call(&mut p, "@RefineCollect");
    assert!(ids.contains(&Id::NpcCollectRefine), "{ids:?}");
    assert!(!ids.contains(&Id::GainedItem));
    p.logout();
    p.enter();
    talk(&mut p);
    call(&mut p, "@Refine");
    assert!(p.client.play.merchant.refining);
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 240);
    call(&mut p, "@Main");
    p.tick(59949);
    assert!(!call(&mut p, "@RefineCollect").contains(&Id::GainedItem));
    p.tick(1);
    call(&mut p, "@Main");
    let ids = call(&mut p, "@RefineCollect");
    let order = ids
        .iter()
        .filter(|&&id| {
            matches!(
                id,
                Id::GainedItem | Id::NpcCollectRefine | Id::UserSlotsRefresh
            )
        })
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(
        order,
        [Id::GainedItem, Id::NpcCollectRefine, Id::UserSlotsRefresh],
        "{ids:?}"
    );
    assert!(h.store.load_refinement(ACCOUNT, index).unwrap().is_none());
    call(&mut p, "@Main");
    assert!(!call(&mut p, "@RefineCollect").contains(&Id::GainedItem));
    let check = CCheckRefine { unique_id: WEAPON }.encode().unwrap();
    assert!(!p.send(check.clone()).contains(&Id::ItemUpgraded));
    call(&mut p, "@Main");
    assert!(call(&mut p, "@RefineCheck").contains(&Id::NpcCheckRefine));
    assert_eq!(p.client.play.merchant.service, Service::CheckRefine);
    let at = slot(&p, WEAPON);
    assert!(p.act(Action::CheckRefine(at)).contains(&Id::ItemUpgraded));
    assert!(!p.send(check).contains(&Id::ItemUpgraded));
    p.logout();
    p.enter();
    let items = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .filter(|it| it.unique_id == WEAPON)
        .collect::<Vec<_>>();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].refine_added, 0);
    assert_eq!(items[0].added_stats.entries, [(Stat::MaxDC as u8, 1)]);
}

#[test]
fn forged_deposits_insufficient_gold_and_interrupted_pages_return_materials() {
    let h = smith(1);
    let mut p = equipped(&h);
    let send = |p: &mut Pair, from, to| p.send(CDepositRefineItem { from, to }.encode().unwrap());
    assert_eq!(send(&mut p, 31, 0), [Id::DepositRefineItem]);
    assert_eq!(slot(&p, ORE), 31);
    talk(&mut p);
    call(&mut p, "@Refine");
    for (from, to) in [(-1, 0), (31, 16), (31, -1), (30, 0), (46, 0)] {
        send(&mut p, from, to);
    }
    assert!(p.client.play.bag.materials.iter().all(Option::is_none));
    p.act(Action::DepositMaterial(31));
    send(&mut p, 32, 0);
    assert_eq!(slot(&p, RING), 32);
    assert!(!p.act(Action::Refine(30)).contains(&Id::LoseGold));
    assert_eq!(p.act(Action::TakeMaterial(0)), [Id::RetrieveRefineItem]);
    assert!(p.client.play.bag.materials[0].is_none());
    materials(&mut p);
    balance(&mut p, 759);
    assert!(!p.act(Action::Refine(30)).contains(&Id::LoseGold));
    assert_eq!(p.client.play.bag.materials.iter().flatten().count(), 2);
    let ids = p.act(Action::CancelRefine);
    assert_eq!(
        ids.iter()
            .filter(|&&id| id == Id::RetrieveRefineItem)
            .count(),
        2
    );
    assert!(p.client.play.bag.materials.iter().all(Option::is_none));
    materials(&mut p);
    call(&mut p, "@exit");
    assert!(p.client.play.bag.materials.iter().all(Option::is_none));
    materials(&mut p);
    p.logout();
    p.enter();
    for id in [WEAPON, ORE, RING] {
        assert_eq!(
            p.client
                .play
                .bag
                .inventory
                .iter()
                .flatten()
                .filter(|item| item.unique_id == id)
                .count(),
            1
        );
    }
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 759);
}

#[test]
fn storage_failure_cannot_consume_weapon_and_full_inventory_cannot_lose_order() {
    let h = smith(1);
    let mut p = equipped(&h);
    let index = p.server.current_char_index.unwrap();
    materials(&mut p);
    let op = h.world.lock().unwrap().forge(
        1,
        h.db.get_npc_info(177),
        Forge::Start(WEAPON),
        ACCOUNT.into(),
        p.server.current_stats.clone().unwrap(),
        |_, _, _| Err(StoreError::Serde("回滚测试".into())),
    );
    assert!(op.unwrap_err().contains("保存失败"));
    assert!(h.store.load_refinement(ACCOUNT, index).unwrap().is_none());
    assert!(h.world.lock().unwrap().has_refine_materials(1));
    assert!(p.act(Action::Refine(30)).contains(&Id::LoseGold));
    update_bag(&h, &mut p, |bag| {
        for (i, s) in bag.iter_mut().enumerate() {
            if s.is_none() {
                *s = Some(create_fresh_user_item(
                    h.db.get_item_info(221).unwrap(),
                    500_000 + i as u64,
                    1,
                ));
            }
        }
    });
    p.tick(60000);
    call(&mut p, "@Main");
    let reply = call(&mut p, "@RefineCollect");
    assert!(!reply.contains(&Id::GainedItem));
    assert!(h.store.load_refinement(ACCOUNT, index).unwrap().is_some());
    update_bag(&h, &mut p, |bag| bag[31] = None);
    call(&mut p, "@Main");
    assert!(call(&mut p, "@RefineCollect").contains(&Id::GainedItem));
    assert_eq!(slot(&p, WEAPON), 31);
}

#[test]
fn zero_delay_and_failed_identification_only_destroy_the_selected_weapon() {
    let h = smith(0);
    let mut p = equipped(&h);
    materials(&mut p);
    let ids = p.act(Action::Refine(30));
    assert!(ids.contains(&Id::GainedItem), "{ids:?}");
    let at = slot(&p, WEAPON);
    update_bag(&h, &mut p, |bag| {
        bag[at].as_mut().unwrap().refine_success_chance = 0
    });
    let count = p.client.play.bag.inventory.iter().flatten().count();
    call(&mut p, "@Main");
    call(&mut p, "@RefineCheck");
    assert!(p.act(Action::CheckRefine(at)).contains(&Id::RefineItem));
    assert!(p.client.play.bag.inventory[at].is_none());
    p.logout();
    p.enter();
    assert_eq!(
        p.client.play.bag.inventory.iter().flatten().count(),
        count - 1
    );
    assert!(!p
        .client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .any(|v| v.unique_id == WEAPON));
}
