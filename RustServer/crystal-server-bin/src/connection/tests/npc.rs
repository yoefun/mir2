use super::*;
use crystal_server_core::{
    account::StoreError,
    world::npc_script::{Book, Facts},
};
use crystal_shared_proto::login::CCallNPC;

mod forge;
mod shop;

const SAILOR: &str = "[@MAIN]
#IF
CHECKPKPOINT > 199
#SAY
红名不能乘船。
#ELSEACT
GOTO @Main-1
[@Main-1]
#SAY
<<乘船/@Trip>> <英雄/@CreateHero/Green> <白谷/@White>
<石壁/@Wall> <被占/@Occupied> <过桥/@Bridge>
[@Trip]
#IF
CHECKGOLD > 2000
#ACT
TAKEGOLD 2000
MOVE 3 12 14
#ELSESAY
金币不足
<返回/@Main>
[@Bridge]
#IF
CHECKGOLD > 1999
#ACT
MOVE 0 12 14
TAKEGOLD 2000
#ELSEACT
GOTO @Gold
[@Gold]
#SAY
金币不足
[@White]
#ACT
MOVE WHITEVILLAGE 1 3
[@Wall]
#ACT
MOVE 0 6 8
TAKEGOLD 2000
[@Occupied]
#ACT
MOVE 0 8 9
TAKEGOLD 2000
[@Secret]
#ACT
MOVE 3 0 0";

fn open(h: &Setup, p: &mut Pair, script: &str) {
    let root = h.tmp.path().join("Envir/NPCs");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("TestShop.txt"), script).unwrap();
    p.tick(50);
    p.client.play.merchant.id = Some(npc_object_id(h.db.npc_infos[0].index));
    assert_eq!(p.act(Action::Call("@MAIN".into())), [Id::NpcResponse]);
}

fn balance(p: &mut Pair, gold: u32) {
    p.server.current_stats.as_mut().unwrap().gold = i64::from(gold);
    p.client.play.user.as_mut().unwrap().gold = gold;
}

#[test]
fn paid_move_checks_menu_map_occupancy_and_persists_only_success() {
    let h = Setup::new();
    let mut p = h.player();
    balance(&mut p, 2000);
    open(&h, &mut p, SAILOR);
    let choices = &p.client.play.merchant.choices;
    assert_eq!(choices.len(), 4, "{choices:?}");
    assert!(choices.contains(&("乘船".into(), "@TRIP".into())));
    assert!(p.act(Action::Call("@Secret".into())).is_empty());
    let raw = CCallNPC {
        object_id: LoginConnection::DEFAULT_NPC_ID,
        key: "@Trip".into(),
    }
    .encode()
    .unwrap();
    assert!(p.send(raw).is_empty());
    assert_eq!(p.act(Action::Call("@Trip".into())), [Id::NpcResponse]);
    assert_eq!(p.client.play.merchant.page, ["金币不足"]);
    for key in ["@Wall", "@Occupied"] {
        p.act(Action::Call("@Main".into()));
        let refused = p.act(Action::Call(key.into()));
        assert!(!refused.contains(&Id::LoseGold) && !refused.contains(&Id::MapChanged));
        assert_eq!(p.client.play.user.as_ref().unwrap().gold, 2000);
        assert_eq!(p.client.play.motion.pos, Position { x: 8, y: 8 });
    }
    balance(&mut p, 2001);
    p.act(Action::Call("@Main".into()));
    let ids = p.act(Action::Call("@Trip".into()));
    assert!(ids.starts_with(&[Id::LoseGold, Id::MapChanged]), "{ids:?}");
    assert_eq!(p.client.play.map.file, "3");
    assert_eq!(p.client.play.motion.pos, Position { x: 12, y: 14 });
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 1);
    let idx = p.server.current_char_index.unwrap();
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .gold,
        1
    );
    let pos = h
        .store
        .load_character_position(ACCOUNT, idx)
        .unwrap()
        .unwrap();
    assert_eq!((pos.x, pos.y), (12, 14));
    assert!(p.server.open_npc.is_none());
    drop(p);
    let mut reconnected = h.client(2);
    reconnected.account(Request::Login, ACCOUNT, PASSWORD, "");
    reconnected.enter();
    assert_eq!(reconnected.client.play.user.as_ref().unwrap().gold, 1);
    assert_eq!(reconnected.client.play.map.file, "3");
    assert_eq!(
        reconnected.client.play.motion.pos,
        Position { x: 12, y: 14 }
    );
}

#[test]
fn same_map_move_and_commit_failure_leave_occupancy_consistent() {
    let h = Setup::new();
    let mut p = h.player();
    balance(&mut p, 2000);
    open(&h, &mut p, SAILOR);
    let book = p.server.npc_book(&h.db.npc_infos[0]).unwrap();
    {
        let mut world = h.world.lock().unwrap();
        let original = world.player_position(1);
        let mut commits = 0;
        let result = world.npc_action(1, &book, "@bridge", 2000, |next, _, balance| {
            commits += 1;
            assert_eq!((next.x, next.y, balance), (12, 14, 0));
            Err(StoreError::Io(std::io::Error::other("测试回滚")))
        });
        assert!(result.is_err());
        assert_eq!(commits, 1);
        assert_eq!(world.player_position(1), original);
    }
    let ids = p.act(Action::Call("@Bridge".into()));
    assert!(ids.starts_with(&[Id::LoseGold, Id::MapChanged]), "{ids:?}");
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 0);
    assert_eq!(p.client.play.map.file, "0");
    assert_eq!(p.client.play.motion.pos, Position { x: 12, y: 14 });
}

#[test]
fn scripts_preserve_red_name_and_guards_and_do_not_execute_partial_actions() {
    let facts = Facts {
        gold: 1999,
        pk: 200,
        level: 7,
        quest: &|id, active| id == 19 && active,
        items: &|_| 0,
    };
    let parse = |s: &str| Book::parse("Test", &s.lines().map(String::from).collect::<Vec<_>>());
    let book = parse(SAILOR);
    assert_eq!(
        book.resolve("@MAIN", &facts).unwrap().lines,
        ["红名不能乘船。"]
    );
    let mut facts = Facts { pk: 199, ..facts };
    assert_eq!(book.resolve("@MAIN", &facts).unwrap().key, "@MAIN-1");
    let failed = book.resolve("@Bridge", &facts).unwrap();
    assert_eq!(
        (failed.key.as_str(), failed.fee, failed.destination),
        ("@GOLD", 0, None)
    );
    facts.gold = 2000;
    assert_eq!(book.resolve("@Bridge", &facts).unwrap().fee, 2000);
    for script in [
        "GOTO @x",
        "TAKEGOLD 1",
        "MOVE 3 2 4\nGOTO @x",
        "TAKEGOLD -9\nMOVE 3 2 4",
        "TAKEGOLD 2001\nMOVE 3 1 1",
        "MOVE 3 1 1\nUNKNOWN 1",
        "GOTO @CreateHero",
        "SET [99999999] 1",
    ] {
        assert!(
            parse(&format!("[@x]\n#ACT\n{script}\n[@CreateHero]\n#SAY\n扩展"))
                .resolve("@X", &facts)
                .is_none(),
            "{script}"
        );
    }
    let flags =
        parse("[@x]\n#IF\nLEVEL >= 7\nCHECKQUEST 19 Active\n#ACT\nSET [524] 1\n#ELSESAY\n未接");
    assert_eq!(flags.resolve("@X", &facts).unwrap().flags, [524]);
    assert!(parse("[@X]\n#IF\nUNKNOWN\n#ELSEACT\nMOVE 0 1 1")
        .resolve("@X", &facts)
        .is_none());
}

#[test]
fn exchange_requires_bullion_checks_overflow_and_never_grants_twice() {
    let h = Setup::new();
    let mut p = h.player();
    open(&h,&mut p,"[@Main]\n#SAY\n<金条/@GBar>\n[@GBar]\n#IF\nCHECKITEM GoldBar 1\n#ACT\nTAKEITEM GoldBar 1\nGIVEGOLD 998000\n#ELSESAY\n缺少金条");
    assert_eq!(p.act(Action::Call("@GBar".into())), [Id::NpcResponse]);
    assert_eq!(p.client.play.merchant.page, ["缺少金条"]);
    let has_bar = || {
        h.world
            .lock()
            .unwrap()
            .player_item_count_by_name(1, "GoldBar")
    };
    {
        let mut world = h.world.lock().unwrap();
        let (mut bag, equipment) = world.player_items(1).unwrap();
        let slot = bag.slots.iter_mut().find(|s| s.is_none()).unwrap();
        let info = h.db.get_item_info_by_name("GoldBar").unwrap();
        *slot = Some(crystal_server_core::item::create_fresh_user_item(
            info, 922321, 1,
        ));
        world.set_player_items(1, bag, equipment);
    }
    balance(&mut p, u32::MAX);
    p.act(Action::Call("@MAIN".into()));
    assert!(!p
        .act(Action::Call("@GBAR".into()))
        .contains(&Id::GainedGold));
    assert_eq!(has_bar(), 1);
    balance(&mut p, 42);
    p.act(Action::Call("@MAIN".into()));
    let ids = p.act(Action::Call("@GBAR".into()));
    assert!(
        ids.starts_with(&[Id::UserSlotsRefresh, Id::GainedGold]),
        "{ids:?}"
    );
    assert_eq!(has_bar(), 0);
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 998042);
    assert!(p.act(Action::Call("@GBAR".into())).is_empty());
    p.logout();
    p.enter();
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 998042);
    assert_eq!(has_bar(), 0);
}
