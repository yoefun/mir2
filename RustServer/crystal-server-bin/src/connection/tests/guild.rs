use super::*;
use crystal_client_net::play::{GuildAction as Op, GuildPrompt, Invitation};
use crystal_server_core::{item::create_fresh_user_item, world::npc_script::Book};
use crystal_shared_proto::guild::{CGuildInvite, CGuildNameReturn, CGuildWarReturn};

const FIRST: &str = "比奇兄弟会";
const SECOND: &str = "盟重同盟会";
const OTHER: &str = "盟重少侠";
mod siege;

fn install_npc(db: &mut WorldDatabase, slot: usize, id: i32, file: &str) {
    let npc = &mut db.npc_infos[slot];
    npc.index = id;
    npc.file_name = file.into();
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
}

fn palace() -> Setup {
    Setup::configure(false, |db| {
        install_npc(db, 0, 44, "BichonProvince/BichonWall/Administrator")
    })
}

fn player(h: &Setup, sid: u32) -> Pair {
    let (account, name) = match sid {
        1 => (ACCOUNT, ROLE),
        2 => ("Mir177", OTHER),
        _ => ("Mir178", "旁观少侠"),
    };
    let mut p = h.client(sid);
    p.register(account);
    p.create(name, 0);
    let index = p.client.selected.unwrap();
    h.store.update_character_level(account, index, 40).unwrap();
    h.store.flush_character(account, index).unwrap();
    drop(p);
    let mut p = h.client(sid);
    p.account(Request::Login, account, PASSWORD, "");
    p.enter();
    h.world
        .lock()
        .unwrap()
        .set_player_level_and_experience(sid, 40, 0)
        .unwrap();
    balance(&mut p, 1_100_000);
    p
}

fn balance(p: &mut Pair, value: u32) {
    p.server.current_stats.as_mut().unwrap().gold = i64::from(value);
    p.client.play.user.as_mut().unwrap().gold = value;
}

fn horn(h: &Setup, p: &mut Pair) {
    material(h, p, 870);
}

fn material(h: &Setup, p: &mut Pair, id: i32) {
    let sid = p.server.session_id;
    let mut world = h.world.lock().unwrap();
    let (mut bag, eq) = world.player_items(sid).unwrap();
    bag.slots[30] = Some(create_fresh_user_item(
        h.db.get_item_info(id).unwrap(),
        100000 + u64::from(sid) + id as u64 * 100,
        1,
    ));
    world.set_player_items(sid, bag, eq);
    drop(world);
    let mut frames = vec![];
    p.server.refresh_bag(&mut frames);
    p.receive(frames);
}

fn poll(p: &mut Pair) -> Vec<Id> {
    let frames = p.server.poll_outbound();
    p.receive(frames)
}

fn talk(p: &mut Pair, choice: GuildPrompt) -> Vec<Id> {
    p.tick(50);
    p.client.play.merchant.id = Some(npc_object_id(44));
    assert!(p
        .act(Action::Call("@MAIN".into()))
        .contains(&Id::NpcResponse));
    let key = match choice {
        GuildPrompt::Create => "@CREATEGUILD",
        GuildPrompt::War => "@REQUESTWAR",
    };
    assert!(
        p.client.play.merchant.choices.iter().any(|(_, k)| k == key),
        "{:?}",
        p.client.play.merchant.choices
    );
    p.act(Action::Call(key.into()))
}

fn answer(p: &mut Pair, prompt: GuildPrompt, name: &str) -> Vec<Id> {
    assert_eq!(p.client.play.social.guild_prompt, Some(prompt));
    p.act(Action::Guild(Op::Answer(prompt, name.to_owned())))
}

fn found(h: &Setup, p: &mut Pair, name: &str) {
    horn(h, p);
    assert!(talk(p, GuildPrompt::Create).contains(&Id::GuildNameRequest));
    let packets = answer(p, GuildPrompt::Create, name);
    assert!(
        packets.contains(&Id::GuildStatus),
        "{packets:?} {:?}",
        p.client.play.messages
    );
    assert!(packets.contains(&Id::GuildMemberChange));
    assert!(packets.contains(&Id::LoseGold));
    assert!(p.client.play.bag.inventory[30].is_none());
    let me = p.client.play.user.as_ref().unwrap();
    assert_eq!(me.gold, 100000);
    assert_eq!(me.guild_name, name);
    assert_eq!(me.guild_rank, "会长");
    assert!(p.client.play.social.ranks[0].members[0].online);
}

fn join(a: &mut Pair, b: &mut Pair) {
    b.act(Action::Chat("@ALLOWGUILD".into()));
    a.act(Action::Guild(Op::Recruit(OTHER.into())));
    assert!(poll(b).contains(&Id::GuildInvite));
    assert_eq!(
        b.client.play.social.invite,
        Some(Invitation::Guild(FIRST.into()))
    );
    assert!(b.act(Action::Reply(true)).contains(&Id::GuildStatus));
    assert!(poll(a).contains(&Id::GuildMemberChange));
    assert_eq!(b.client.play.user.as_ref().unwrap().guild_rank, "成员");
    assert_eq!(a.client.play.social.guild.as_ref().unwrap().member_count, 2);
}

#[test]
fn palace_requires_dialog_level_horn_and_gold_then_charges_exactly_once() {
    let h = palace();
    let mut p = h.player();
    p.act(Action::Chat("/gm on".into()));
    assert!(!p.server.is_gm);
    p.act(Action::Chat("/level 40".into()));
    assert_eq!(h.world.lock().unwrap().player_level(1), Some(1));
    assert!(!talk(&mut p, GuildPrompt::Create).contains(&Id::GuildNameRequest));
    h.world
        .lock()
        .unwrap()
        .set_player_level_and_experience(1, 22, 0)
        .unwrap();
    balance(&mut p, 1_100_000);
    let raw = CGuildNameReturn { name: FIRST.into() }.encode().unwrap();
    assert!(!p.send(raw.clone()).contains(&Id::GuildStatus));
    assert!(!p
        .act(Action::Chat("/createguild 比奇兄弟会".into()))
        .contains(&Id::GuildStatus));
    talk(&mut p, GuildPrompt::Create);
    assert!(!answer(&mut p, GuildPrompt::Create, FIRST).contains(&Id::LoseGold));
    assert_eq!(p.server.current_stats.as_ref().unwrap().gold, 1_100_000);
    horn(&h, &mut p);
    assert!(!p.send(raw.clone()).contains(&Id::GuildStatus));
    balance(&mut p, 999999);
    talk(&mut p, GuildPrompt::Create);
    assert!(!answer(&mut p, GuildPrompt::Create, FIRST).contains(&Id::LoseGold));
    assert!(p.client.play.bag.inventory[30].is_some());
    balance(&mut p, 1_100_000);
    talk(&mut p, GuildPrompt::Create);
    assert!(!answer(&mut p, GuildPrompt::Create, "坏 名字").contains(&Id::LoseGold));
    assert!(h.store.load_all_guilds().unwrap().is_empty());
    found(&h, &mut p, FIRST);
    assert!(!p.send(raw).contains(&Id::LoseGold));
    let index = p.server.current_char_index.unwrap();
    assert_eq!(
        h.store.load_character_guild(ACCOUNT, index).unwrap(),
        Some((FIRST.into(), 0))
    );
    assert!(h
        .store
        .load_character_items(ACCOUNT, index)
        .unwrap()
        .unwrap()
        .0
        .slots[30]
        .is_none());
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, index)
            .unwrap()
            .unwrap()
            .gold,
        100000
    );
    p.logout();
    assert!(!h.store.delete_character(ACCOUNT, index).unwrap());
    let guilds = h.store.load_all_guilds().unwrap();
    assert_eq!(guilds.len(), 1);
    h.world.lock().unwrap().init_guilds_from_db(guilds);
    assert!(p.enter().contains(&Id::GuildStatus));
    assert_eq!(p.client.play.user.as_ref().unwrap().guild_rank, "会长");
    p.act(Action::Chat("@退出行会".into()));
    assert!(p.client.play.social.guild.is_none());
    assert!(p.client.play.social.ranks.is_empty());
    assert!(h.store.load_all_guilds().unwrap().is_empty());
}

#[test]
fn failed_guild_creation_or_donation_preserves_members_funds_and_items() {
    let h = palace();
    let mut p = player(&h, 1);
    horn(&h, &mut p);
    let idx = p.server.current_char_index.unwrap();
    p.server.save_character().unwrap();
    let db = rusqlite::Connection::open(h.tmp.path().join("accounts.db")).unwrap();
    db.execute_batch("CREATE TRIGGER reject_guild BEFORE INSERT ON guilds BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    talk(&mut p, GuildPrompt::Create);
    let packets = answer(&mut p, GuildPrompt::Create, FIRST);
    assert!(!packets.contains(&Id::LoseGold));
    assert!(p.client.play.bag.inventory[30].is_some());
    assert_eq!(p.server.current_stats.as_ref().unwrap().gold, 1100000);
    assert!(h
        .store
        .load_character_guild(ACCOUNT, idx)
        .unwrap()
        .is_none());
    assert!(h
        .store
        .load_character_items(ACCOUNT, idx)
        .unwrap()
        .unwrap()
        .0
        .slots[30]
        .is_some());
    assert!(h
        .world
        .lock()
        .unwrap()
        .get_guild_info_by_name(FIRST)
        .is_none());
    db.execute_batch("DROP TRIGGER reject_guild;").unwrap();
    found(&h, &mut p, FIRST);
    db.execute_batch("CREATE TRIGGER reject_price BEFORE UPDATE ON guilds BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(!p
        .act(Action::Guild(Op::Donate(500)))
        .contains(&Id::LoseGold));
    assert_eq!(p.server.current_stats.as_ref().unwrap().gold, 100000);
    assert_eq!(
        h.store
            .load_character_stats(ACCOUNT, idx)
            .unwrap()
            .unwrap()
            .gold,
        100000
    );
    assert_eq!(
        h.world
            .lock()
            .unwrap()
            .get_guild_info_by_name(FIRST)
            .unwrap()
            .gold,
        0
    );
}

#[test]
fn guild_invite_requires_consent_unexpired_offer_and_current_recruit_rights() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    let accept = CGuildInvite {
        accept_invite: true,
    }
    .encode()
    .unwrap();
    assert!(!b.send(accept.clone()).contains(&Id::GuildStatus));
    let offer = Action::Guild(Op::Recruit(OTHER.into()));
    a.act(offer.clone());
    assert!(!poll(&mut b).contains(&Id::GuildInvite));
    b.act(Action::Chat("@允许加入行会".into()));
    a.act(offer.clone());
    assert!(poll(&mut b).contains(&Id::GuildInvite));
    b.act(Action::Reply(false));
    assert!(!b.send(accept.clone()).contains(&Id::GuildStatus));
    a.act(offer.clone());
    assert!(poll(&mut b).contains(&Id::GuildInvite));
    b.tick(60_000);
    assert!(!b.act(Action::Reply(true)).contains(&Id::GuildStatus));
    a.act(offer);
    assert!(poll(&mut b).contains(&Id::GuildInvite));
    a.logout();
    assert!(!b.act(Action::Reply(true)).contains(&Id::GuildStatus));
    assert!(b.client.play.social.guild.is_none());
    assert_eq!(h.store.load_all_guilds().unwrap()[0].member_count, 1);
}

#[test]
fn guild_roster_permissions_private_chat_and_offline_removal_survive_reconnect() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    let mut outside = player(&h, 3);
    found(&h, &mut a, FIRST);
    join(&mut a, &mut b);
    poll(&mut outside);
    assert_eq!(outside.client.play.nearby[&2].guild_name, FIRST);
    assert!(outside.client.play.social.guild.is_none());
    assert!(outside.client.play.social.ranks.is_empty());
    a.act(Action::Chat("!~ 今晚集合".into()));
    assert!(poll(&mut b).contains(&Id::Chat));
    poll(&mut outside);
    assert!(b
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains("今晚集合")));
    assert!(!outside
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains("今晚集合")));
    let notice = Action::Guild(Op::Publish(vec!["兄弟齐心".into(), "今晚集合".into()]));
    assert!(!b.act(notice.clone()).contains(&Id::GuildNoticeChange));
    assert!(!b
        .act(Action::Guild(Op::Remove(ROLE.into())))
        .contains(&Id::GuildMemberChange));
    assert!(!a
        .act(Action::Chat("@退出行会".into()))
        .contains(&Id::GuildMemberChange));
    for op in [
        Op::AddRank,
        Op::Rename(1, "白虎堂主".into()),
        Op::Permission(1, 6, true),
        Op::Transfer(OTHER.into(), 1),
    ] {
        assert!(a.act(Action::Guild(op)).contains(&Id::GuildMemberChange));
        assert!(poll(&mut b).contains(&Id::GuildMemberChange));
    }
    assert_eq!(b.client.play.user.as_ref().unwrap().guild_rank, "白虎堂主");
    assert!(b.act(notice).contains(&Id::GuildNoticeChange));
    assert!(poll(&mut a).contains(&Id::GuildNoticeChange));
    assert_eq!(a.client.play.social.notice, ["兄弟齐心", "今晚集合"]);
    assert!(!poll(&mut outside).contains(&Id::GuildNoticeChange));
    assert!(a
        .act(Action::Guild(Op::Members))
        .contains(&Id::GuildMemberChange));
    assert_eq!(b.client.play.social.ranks[1].options, 64);
    let idx = b.server.current_char_index.unwrap();
    b.logout();
    assert!(poll(&mut a).contains(&Id::GuildMemberChange));
    assert!(!a.client.play.social.ranks[1].members[0].online);
    assert!(b.enter().contains(&Id::GuildMemberChange));
    assert_eq!(b.client.play.user.as_ref().unwrap().guild_rank, "白虎堂主");
    assert_eq!(b.client.play.social.notice, ["兄弟齐心", "今晚集合"]);
    poll(&mut a);
    assert!(a.client.play.social.ranks[1].members[0].online);
    b.logout();
    assert!(a
        .act(Action::Guild(Op::Remove(OTHER.into())))
        .contains(&Id::GuildMemberChange));
    assert!(h
        .store
        .load_character_guild("Mir177", idx)
        .unwrap()
        .is_none());
    assert!(!b.enter().contains(&Id::GuildStatus));
    assert!(b.client.play.user.as_ref().unwrap().guild_name.is_empty());
}

#[test]
fn guild_funds_are_private_balanced_and_limited_to_safe_zones() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    join(&mut a, &mut b);
    let deposit = Action::Guild(Op::Donate(50000));
    let withdraw = Action::Guild(Op::Withdraw(50000));
    let ids = b.act(deposit.clone());
    assert_eq!(&ids[..2], &[Id::LoseGold, Id::GuildStorageGoldChange]);
    assert!(poll(&mut a).contains(&Id::GuildStorageGoldChange));
    assert_eq!(a.client.play.social.guild.as_ref().unwrap().gold, 50000);
    assert_eq!(b.client.play.user.as_ref().unwrap().gold, 1050000);
    assert!(!b.act(withdraw.clone()).contains(&Id::GainedGold));
    let map = a.server.current_map_index;
    skills::travel(&h, &mut a, map, 16, 12);
    assert!(!a.act(withdraw.clone()).contains(&Id::GainedGold));
    assert!(!a.act(deposit).contains(&Id::LoseGold));
    skills::travel(&h, &mut a, map, 9, 9);
    assert!(a.act(withdraw.clone()).contains(&Id::GainedGold));
    assert_eq!(a.client.play.user.as_ref().unwrap().gold, 150000);
    assert!(!a.act(withdraw).contains(&Id::GainedGold));
    assert_eq!(h.store.load_all_guilds().unwrap()[0].gold, 0);
    assert!(poll(&mut b).contains(&Id::GuildStorageGoldChange));
    assert_eq!(b.client.play.social.guild.as_ref().unwrap().gold, 0);
}

#[test]
fn guild_war_is_bilateral_paid_once_and_never_implicit_between_different_guilds() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    found(&h, &mut b, SECOND);
    poll(&mut a);
    assert!(!h.world.lock().unwrap().guilds_at_war(FIRST, SECOND));
    assert!(talk(&mut a, GuildPrompt::War).contains(&Id::GuildRequestWar));
    assert!(!answer(&mut a, GuildPrompt::War, SECOND).contains(&Id::GuildStorageGoldChange));
    a.act(Action::Guild(Op::Donate(65_000)));
    assert!(!a
        .send(
            CGuildWarReturn {
                name: SECOND.into()
            }
            .encode()
            .unwrap()
        )
        .contains(&Id::GuildStorageGoldChange));
    talk(&mut a, GuildPrompt::War);
    assert!(!answer(&mut a, GuildPrompt::War, FIRST).contains(&Id::GuildStorageGoldChange));
    talk(&mut a, GuildPrompt::War);
    assert!(answer(&mut a, GuildPrompt::War, SECOND).contains(&Id::GuildStorageGoldChange));
    let other = poll(&mut b);
    assert!(other.contains(&Id::Chat));
    assert_eq!(
        a.client.play.nearby[&2].name_colour_argb,
        0xffffa500_u32 as i32
    );
    assert_eq!(
        b.client.play.nearby[&1].name_colour_argb,
        0xffffa500_u32 as i32
    );
    assert_eq!(
        b.client.play.user.as_ref().unwrap().name_colour_argb,
        0xff0000ff_u32 as i32
    );
    assert!(!other.contains(&Id::GuildStorageGoldChange));
    assert!(h.world.lock().unwrap().guilds_at_war(SECOND, FIRST));
    assert!(!b
        .act(Action::Chat("@LEAVEGUILD".into()))
        .contains(&Id::GuildStatus));
    talk(&mut a, GuildPrompt::War);
    assert!(!answer(&mut a, GuildPrompt::War, SECOND).contains(&Id::GuildStorageGoldChange));
    assert_eq!(a.client.play.social.guild.as_ref().unwrap().gold, 35000);
    let guilds = h.store.load_all_guilds().unwrap();
    h.world.lock().unwrap().init_guilds_from_db(guilds);
    assert!(h.world.lock().unwrap().guilds_at_war(FIRST, SECOND));
    b.logout();
    b.enter();
    assert!(b
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains(FIRST) && m.contains("交战")));
    a.tick(180 * 60000);
    assert!(poll(&mut b).contains(&Id::Chat));
    assert_eq!(b.client.play.user.as_ref().unwrap().name_colour_argb, -1);
    assert!(a
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains("行会战已结束")));
    assert!(!h.world.lock().unwrap().guilds_at_war(SECOND, FIRST));
    assert!(b
        .act(Action::Chat("@LEAVEGUILD".into()))
        .contains(&Id::GuildStatus));
}

#[test]
fn enemy_mode_requires_declared_war_obeys_safe_zones_and_never_charges_pk_for_wartime_kills() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    found(&h, &mut a, FIRST);
    found(&h, &mut b, SECOND);
    let home = a.server.current_map_index;
    let field = h.db.get_map_info_by_file_name("3").unwrap().index;
    skills::arm(&h);
    a.act(Action::Mode(3));
    skills::travel(&h, &mut a, field, 12, 13);
    skills::travel(&h, &mut b, field, 13, 13);
    a.tick(2000);
    assert!(a.send(skills::swing(0)).contains(&Id::UserLocation));
    a.tick(2000);
    assert!(!poll(&mut b).contains(&Id::Struck));
    skills::travel(&h, &mut a, home, 8, 8);
    skills::travel(&h, &mut b, home, 9, 8);
    assert!(a
        .act(Action::Guild(Op::Donate(30000)))
        .contains(&Id::LoseGold));
    talk(&mut a, GuildPrompt::War);
    assert!(answer(&mut a, GuildPrompt::War, SECOND).contains(&Id::GuildStorageGoldChange));
    a.tick(2000);
    assert!(a.send(skills::swing(0)).contains(&Id::UserLocation));
    a.tick(2000);
    assert!(!poll(&mut b).contains(&Id::Struck));
    skills::travel(&h, &mut a, field, 12, 13);
    skills::travel(&h, &mut b, field, 13, 13);
    a.tick(2000);
    poll(&mut b);
    assert_eq!(
        a.client.play.nearby[&2].name_colour_argb,
        0xffffa500_u32 as i32
    );
    h.world.lock().unwrap().set_player_hp_mp(2, 1, 0).unwrap();
    a.send(skills::swing(0));
    assert!(a.tick(300).contains(&Id::ObjectDied));
    assert!(poll(&mut b).contains(&Id::Death));
    assert_eq!(h.world.lock().unwrap().player_pk_points(1), Some(0));
    assert_eq!(
        a.client.play.user.as_ref().unwrap().name_colour_argb,
        0xff0000ff_u32 as i32
    );
}

#[test]
fn legacy_guild_rebuilds_roster_from_membership_without_changing_character_or_guild_id() {
    let h = palace();
    let mut a = player(&h, 1);
    let mut b = player(&h, 2);
    let ai = a.server.current_char_index.unwrap();
    let bi = b.server.current_char_index.unwrap();
    a.logout();
    b.logout();
    let mut old = crystal_server_core::guild::GuildManager::new()
        .create_guild(FIRST.into())
        .clone();
    old.id.0 = 147;
    old.member_count = 2;
    old.gold = 8700;
    old.notice = vec!["旧公告".into()];
    assert!(old.ranks.is_empty());
    h.store.save_guild(&old).unwrap();
    h.store.save_character_guild(ACCOUNT, ai, FIRST, 0).unwrap();
    h.store
        .save_character_guild("Mir177", bi, FIRST, 1)
        .unwrap();
    h.store.flush_character(ACCOUNT, ai).unwrap();
    h.store.flush_character("Mir177", bi).unwrap();
    let guilds = h.store.load_all_guilds().unwrap();
    assert_eq!(guilds[0].id.0, 147);
    assert_eq!(guilds[0].rank_of(ROLE).unwrap().index, 0);
    assert_eq!(guilds[0].rank_of(OTHER).unwrap().index, 1);
    h.world.lock().unwrap().init_guilds_from_db(guilds);
    a.enter();
    b.enter();
    assert_eq!(b.client.play.user.as_ref().unwrap().guild_rank, "成员");
    assert_eq!(a.client.play.social.guild.as_ref().unwrap().gold, 8700);
    assert_eq!(a.client.play.social.notice, ["旧公告"]);
    a.act(Action::Guild(Op::AddRank));
    assert_eq!(h.store.load_all_guilds().unwrap()[0].id.0, 147);
    assert_eq!(
        h.store.load_character_guild("Mir177", bi).unwrap(),
        Some((FIRST.into(), 2))
    );
}
