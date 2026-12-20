//! 不依赖图形设备的双端验收。从 TCP 帧边界驱动正式连接处理器和客户端。
use super::*;
use crystal_client_net::{
    play::{Action, Target},
    session::{Phase, Request, Session},
};
use crystal_game_model::{terrain::Terrain, Position};
use crystal_server_core::world::{magic::UserMagic, map, World, WorldConfig, WorldDatabase, WorldProvider};
use crystal_server_db::AsyncAccountStore;
use crystal_server_net::ConnectionHandler;
use crystal_shared_proto::{
    login::{self, ServerPacketId as Id},
    map_types::WorldMapSetupData,
    packet::RawPacket,
};
use std::{fs, path::Path, time::Duration};
use tempfile::TempDir;
mod consumables;
mod content;
mod guild;
mod inventory;
mod mine;
mod npc;
mod party;
mod quests;
mod skills;
mod trade;

const ACCOUNT: &str = "Mir176";
const PASSWORD: &str = "pass123";
const ROLE: &str = "比奇小侠";

struct Setup {
    db: RuntimeDatabase,
    setup: Arc<SessionSetup>,
    config: WorldConfig,
    world: Arc<Mutex<World<RuntimeDatabase>>>,
    store: Arc<dyn AccountStore>,
    accounts: Arc<Mutex<HashMap<String, u32>>>,
    summaries: Arc<Mutex<HashMap<u32, PlayerVisual>>>,
    boxes: Outboxes,
    active: Arc<AtomicU32>,
    tmp: TempDir,
}

fn field() -> Vec<u8> {
    let mut bytes = vec![0u8; 8 + 24 * 24 * 26];
    bytes[..8].copy_from_slice(&[1, 0, b'C', b'#', 24, 0, 24, 0]);
    // 西边第二格是墙，原地跑步失败。东边第三格为传送门。
    bytes[8 + (6 * 24 + 8) * 26 + 5] = 0x20;
    bytes
}

impl Setup {
    fn new() -> Self {
        Self::with_quests(false)
    }

    fn with_quests(quests: bool) -> Self {
        Self::configure(quests, |_| {})
    }

    fn configure(quests: bool, customize: impl FnOnce(&mut WorldDatabase)) -> Self {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        for file in ["0.map", "3.map"] {
            fs::write(root.join(file), field()).unwrap();
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crystal-server-core/tests/fixtures/jev/Server.MirDB");
        let mut db = WorldDatabase {
            item_infos: map::load_item_infos_from_mirdb(&path).unwrap(),
            magic_infos: map::load_magic_infos_from_mirdb(&path).unwrap(),
            map_infos: map::load_map_infos_from_mirdb(&path).unwrap(),
            monster_infos: map::load_monster_infos_from_mirdb(&path).unwrap(),
            npc_infos: map::load_npc_infos_from_mirdb(&path).unwrap(),
            ..Default::default()
        };
        if quests {
            db.quest_infos = map::load_quest_infos_from_mirdb(&path).unwrap();
            db.quest_infos.retain(|q| q.id.0 <= 6);
            db.npc_infos.retain(|n| [1, 3, 4, 5, 7].contains(&n.index));
            let errors = db.load_quest_scripts(&path.parent().unwrap().join("Envir"));
            assert!(errors.is_empty(), "{errors:?}");
        }
        db.apply_classic_rules();
        db.buff_infos = world::buff::load_default_buff_infos(false);
        db.map_infos
            .retain(|m| matches!(m.file_name.as_str(), "0" | "3"));
        let src = db.get_map_info_by_file_name("0").unwrap().index;
        let dst = db.get_map_info_by_file_name("3").unwrap().index;
        for map in &mut db.map_infos {
            map.safe_zones = vec![map::SafeZoneInfo {
                location_x: 8,
                location_y: 8,
                size: 2,
                start_point: map.index == src,
            }];
            map.movements.clear();
            map.respawns.clear();
            if map.index == src {
                map.movements.push(map::MovementInfo {
                    map_index: src,
                    source_x: 11,
                    source_y: 8,
                    dest_map_index: dst,
                    dest_x: 2,
                    dest_y: 4,
                    need_hole: false,
                    need_move: false,
                    conquest_index: 0,
                    show_on_big_map: false,
                    icon: 0,
                });
            }
        }
        if quests {
            assert_eq!(db.quest_infos.len(), 6);
            for npc in &mut db.npc_infos {
                npc.map_index = src;
                npc.location_x = 2 + npc.index;
                npc.location_y = 11;
                npc.min_lev = 0;
                npc.max_lev = 0;
                npc.time_visible = false;
            }
        } else {
            db.npc_infos.truncate(1);
        }
        let npc = &mut db.npc_infos[0];
        npc.map_index = src;
        npc.name = "比奇商人".into();
        npc.file_name = "TestShop".into();
        npc.location_x = 8;
        npc.location_y = 9;
        npc.min_lev = 0;
        npc.max_lev = 0;
        npc.rate = 100;
        npc.time_visible = false;
        npc.collect_quest_indexes.clear();
        npc.finish_quest_indexes.clear();
        customize(&mut db);
        let config = WorldConfig::new(
            root,
            root.join("Envir/Routes"),
            1,
            20,
            1.0,
            0,
            WorldMapSetupData {
                enabled: false,
                icons: vec![],
            },
            false,
            false,
        );
        let db = db.into_runtime();
        let world = Arc::new(Mutex::new(
            World::new(db.clone(), config.clone()).with_skill_seed(176),
        ));
        let store = Arc::new(
            AsyncAccountStore::open(root.join("accounts.db"), Duration::from_secs(120)).unwrap(),
        );
        Self {
            setup: Arc::new(SessionSetup::new(&db, config.clone()).unwrap()),
            db,
            config,
            world,
            store,
            tmp,
            accounts: Default::default(),
            summaries: Default::default(),
            boxes: Default::default(),
            active: Default::default(),
        }
    }
    /// 与正式服务端一样，以 Maps 的同级 Configs 目录读取世界配置。
    fn configure_ini(&mut self, file: &str, data: &str) {
        let root = self.tmp.path();
        self.config.map_path = root.join("Maps");
        fs::create_dir_all(&self.config.map_path).unwrap();
        fs::create_dir_all(root.join("Configs")).unwrap();
        for name in ["0.map", "3.map"] {
            fs::copy(root.join(name), self.config.map_path.join(name)).unwrap();
        }
        fs::write(root.join("Configs").join(file), data).unwrap();
        self.setup = Arc::new(SessionSetup::new(&self.db, self.config.clone()).unwrap());
        *self.world.lock().unwrap() =
            World::new(self.db.clone(), self.config.clone()).with_skill_seed(176);
    }

    fn client(&self, id: u32) -> Pair {
        let server = LoginConnection::new(
            id,
            self.store.clone(),
            self.db.clone(),
            self.setup.clone(),
            self.world.clone(),
            Arc::new(world::configs::exp_table().clone()),
            self.summaries.clone(),
            Default::default(),
            self.boxes.clone(),
            self.accounts.clone(),
            self.active.clone(),
            10000,
        );
        Pair {
            server,
            client: Session::default(),
            now: 0,
            disconnected: false,
        }
    }
    fn player(&self) -> Pair {
        let mut pair = self.client(1);
        pair.register(ACCOUNT);
        pair.create(ROLE, 0);
        pair.enter();
        pair
    }
}

struct Pair {
    server: LoginConnection,
    client: Session,
    now: u64,
    disconnected: bool,
}

impl Drop for Pair {
    fn drop(&mut self) {
        if !self.disconnected && !std::thread::panicking() {
            self.server.on_disconnect();
        }
    }
}

fn decode(b: &[u8]) -> RawPacket {
    let (p, tail) = RawPacket::decode(b).unwrap();
    assert!(tail.is_empty(), "unexpected trailing bytes");
    p
}

impl Pair {
    fn receive(&mut self, frames: Vec<Vec<u8>>) -> Vec<Id> {
        let mut ids = Vec::new();
        for bytes in frames {
            let packet = decode(&bytes);
            let id = Id::from_i16(packet.id).unwrap();
            ids.push(id);
            if let Some(reply) = self
                .client
                .receive(packet, self.now)
                .unwrap_or_else(|e| panic!("decode {id:?}: {e}"))
            {
                ids.extend(self.send(reply));
            }
        }
        ids
    }
    fn send(&mut self, p: RawPacket) -> Vec<Id> {
        let frames = self.server.handle_packet(decode(&p.encode()));
        self.receive(frames)
    }
    fn account(&mut self, req: Request, name: &str, pass: &str, new: &str) -> Vec<Id> {
        if let Some(p) = self.client.account(req, name, pass, new).unwrap() {
            self.send(p)
        } else {
            let frames = self.server.on_connect();
            self.receive(frames)
        }
    }
    fn register(&mut self, name: &str) {
        let ids = self.account(Request::Register, name, PASSWORD, "");
        assert_eq!(ids, [Id::Connected, Id::ClientVersion, Id::NewAccount]);
        assert_eq!(self.client.phase, Phase::Login);
        self.account(Request::Login, name, PASSWORD, "");
        assert_eq!(self.client.phase, Phase::Select, "{}", self.client.status);
    }
    fn create(&mut self, name: &str, class: u8) {
        let pkt = self.client.create(name, class, 0).unwrap();
        assert_eq!(self.send(pkt), [Id::NewCharacterSuccess]);
    }
    fn enter(&mut self) -> Vec<Id> {
        let pkt = self.client.enter().unwrap();
        let ids = self.send(pkt);
        assert_eq!(self.client.phase, Phase::Playing, "{}", self.client.status);
        ids
    }
    fn act(&mut self, action: Action) -> Vec<Id> {
        if let Some(pkt) = self.client.play.action(action, self.now).unwrap() {
            self.send(pkt)
        } else {
            vec![]
        }
    }
    fn tick(&mut self, ms: u64) -> Vec<Id> {
        let events = {
            let mut world = self.server.world.lock().unwrap();
            self.now = world.current_time_ms() as u64 + ms;
            crate::simulation::advance(&mut world, self.now as i64, self.server.store.as_ref())
        };
        crate::tick::dispatch(
            &self.server.world,
            &self.server.outboxes,
            events,
        );
        let frames = self.server.poll_outbound();
        self.receive(frames)
    }
    fn logout(&mut self) {
        let packet = self.client.logout().unwrap();
        assert_eq!(self.send(packet), [Id::LogOutSuccess]);
        assert!(self.client.play.user.is_none());
        assert_eq!(self.server.stage, Stage::Select);
    }
}

#[test]
fn account_version_password_and_character_boundaries() {
    let h = Setup::new();
    let mut p = h.client(1);
    assert!(p.send(login::CWalk { direction: 0 }.encode()).is_empty());
    assert!(p
        .client
        .account(Request::Login, "ab", PASSWORD, "")
        .is_err());
    p.account(Request::Register, ACCOUNT, PASSWORD, "");
    p.account(Request::Register, ACCOUNT, PASSWORD, "");
    assert!(p.client.status.contains("已被注册"));
    p.account(Request::Login, ACCOUNT, "wrong1", "");
    assert_eq!(p.client.phase, Phase::Login);
    p.account(Request::Change, ACCOUNT, PASSWORD, "new123");
    p.account(Request::Login, ACCOUNT, "new123", "");
    assert_eq!(p.client.phase, Phase::Select);
    for (name, gender, class, expected) in [
        ("小侠", 0, 0, 1),
        (ROLE, 2, 0, 2),
        (ROLE, 0, 3, 3),
        (ROLE, 0, 4, 3),
    ] {
        let raw = login::CNewCharacter {
            name: name.into(),
            gender,
            class,
        }
        .encode()
        .unwrap();
        let frames = p.server.handle_packet(raw);
        assert_eq!(frames.len(), 1);
        assert_eq!(
            login::SNewCharacter::decode(&decode(&frames[0]).payload)
                .unwrap()
                .result,
            expected
        );
    }
    p.create(ROLE, 0);
    p.create("法师甲", 1);
    p.create("道士甲", 2);
    p.create("角色四", 0);
    assert!(p.client.create("角色五", 0, 0).is_err());
    assert!(p.client.delete("角色一").is_err());
    let del = p.client.delete("角色四").unwrap();
    assert_eq!(p.send(del), [Id::DeleteCharacterSuccess]);
    assert_eq!(p.client.roles.len(), 3);
    assert_eq!(h.store.list_characters(ACCOUNT).unwrap().len(), 3);
}

#[test]
fn unavailable_map_refuses_entry_before_mutating_world_or_client() {
    let h = Setup::new();
    fs::remove_file(h.tmp.path().join("0.map")).unwrap();
    let mut p = h.client(1);
    p.register(ACCOUNT);
    p.create(ROLE, 0);
    let start = p.client.enter().unwrap();
    assert_eq!(p.send(start), [Id::StartGame]);
    assert_eq!(p.client.phase, Phase::Select);
    assert_eq!(p.server.stage, Stage::Select);
    assert!(p.server.current_char_index.is_none());
    assert!(h.world.lock().unwrap().player_position(1).is_none());
}

#[test]
fn start_order_starter_items_and_no_expansion_packets() {
    let h = Setup::new();
    let mut p = h.client(1);
    p.register(ACCOUNT);
    p.create(ROLE, 0);
    let ids = p.enter();
    let mut ordered = ids.iter();
    for id in [
        Id::StartGame,
        Id::NewItemInfo,
        Id::MapInformation,
        Id::UserInformation,
        Id::HealthChanged,
        Id::UserSlotsRefresh,
    ] {
        assert!(ordered.any(|i| *i == id), "missing or out of order {id:?}");
    }
    for id in [
        Id::NewHero,
        Id::HeroInformation,
        Id::ManageHeroes,
        Id::GameShopInfo,
        Id::NewRecipeInfo,
        Id::ReceiveMail,
        Id::Rankings,
    ] {
        assert!(!ids.contains(&id), "{id:?}");
    }
    assert_eq!(p.client.play.map.file, "0");
    let user = p.client.play.user.as_ref().unwrap();
    assert_eq!(user.name, ROLE);
    assert!(user.hp > 0 && !user.has_hero);
    let bag = &p.client.play.bag;
    assert_eq!(bag.info.len(), h.db.item_infos.len());
    assert_eq!(bag.inventory.len(), 46);
    assert_eq!(bag.equipment.len(), 14);
    assert!(bag
        .inventory
        .iter()
        .flatten()
        .any(|item| bag.name(item.item_index) == "木剑"));
    assert!(p
        .send(RawPacket {
            id: login::ClientPacketId::NewHero as i16,
            payload: Vec::new()
        })
        .is_empty());
    assert!(p.send(login::CWalk { direction: 255 }.encode()).is_empty());
}

#[test]
fn run_is_atomic_obeys_occupancy_and_crosses_intermediate_portal() {
    let h = Setup::new();
    let mut p = h.player();
    let start = Position { x: 8, y: 8 };
    assert_eq!(p.client.play.motion.pos, start);
    p.act(Action::Step(6, true));
    assert_eq!(p.client.play.motion.pos, start);
    p.tick(600);
    p.act(Action::Step(4, false)); // NPC
    assert_eq!(p.client.play.motion.pos, start);
    p.tick(600);
    p.act(Action::Step(2, true));
    assert_eq!(p.client.play.motion.pos, Position { x: 10, y: 8 });
    let fast = p.send(login::CRun { direction: 2 }.encode());
    assert!(!fast.contains(&Id::MapChanged));
    assert!(!p.tick(599).contains(&Id::MapChanged));
    let ids = p.tick(1);
    assert!(ids.contains(&Id::MapChanged), "{ids:?}");
    assert_eq!(p.client.play.map.file, "3");
    assert_eq!(p.client.play.motion.pos, Position { x: 2, y: 4 });
    assert!(p.client.play.travel.is_none());
}

#[test]
fn path_and_inventory_survive_immediate_logout_and_disconnect() {
    let h = Setup::new();
    let mut p = h.player();
    let terrain = Terrain::parse(field()).unwrap();
    let point = Position { x: 8, y: 4 };
    p.act(Action::Navigate(Target::Tile(point), true));
    for _ in 0..2 {
        let pkt = p.client.play.advance(&terrain, p.now).unwrap().unwrap();
        assert_eq!(pkt.id, login::ClientPacketId::Run as i16);
        p.send(pkt);
        p.tick(600);
    }
    assert_eq!(p.client.play.motion.pos, point);
    let sword = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .position(|s| s.as_ref().is_some_and(|i| i.item_index == 221))
        .unwrap();
    p.act(Action::Use(sword));
    assert_eq!(
        p.client.play.bag.equipment[0].as_ref().unwrap().item_index,
        221
    );
    p.logout();
    p.enter();
    assert_eq!(p.client.play.motion.pos, point);
    assert_eq!(
        p.client.play.bag.equipment[0].as_ref().unwrap().item_index,
        221
    );
    p.act(Action::Unequip(0));
    assert!(p.client.play.bag.equipment[0].is_none());
    p.act(Action::Step(0, false));
    drop(p);
    assert!(h.accounts.lock().unwrap().is_empty());
    assert!(h.world.lock().unwrap().player_position(1).is_none());
    assert_eq!(h.active.load(std::sync::atomic::Ordering::Relaxed), 0);
    let mut p = h.client(2);
    p.account(Request::Login, ACCOUNT, PASSWORD, "");
    p.enter();
    assert_eq!(p.client.play.motion.pos, Position { x: 8, y: 3 });
    assert!(p.client.play.bag.equipment[0].is_none());
    assert_eq!(
        p.client
            .play
            .bag
            .inventory
            .iter()
            .flatten()
            .filter(|it| it.item_index == 221)
            .count(),
        1
    );
}

#[test]
fn two_clients_chat_visibility_and_range_isolation() {
    let h = Setup::new();
    let mut a = h.player();
    let mut b = h.client(2);
    b.register("Mage002");
    b.create("法师乙", 1);
    b.enter();
    a.tick(50);
    b.tick(50);
    assert!(a.client.play.nearby.contains_key(&2));
    assert!(b.client.play.nearby.contains_key(&1));
    assert_eq!(a.act(Action::Chat("你好，比奇城".into())), [Id::ObjectChat]);
    b.tick(50);
    for client in [&a, &b] {
        assert_eq!(
            client.client.play.messages.back().unwrap(),
            "比奇小侠: 你好，比奇城"
        );
    }
    assert!(a
        .client
        .play
        .action(Action::Chat("龙".repeat(81)), 0)
        .is_err());
    a.act(Action::Step(2, true));
    a.tick(600);
    a.act(Action::Step(2, false));
    assert_eq!(a.client.play.map.file, "3");
    b.tick(700);
    assert!(!b.client.play.nearby.contains_key(&1));
    let count = b.client.play.messages.len();
    a.act(Action::Chat("盟重".into()));
    b.tick(100);
    assert_eq!(b.client.play.messages.len(), count);
}

#[test]
fn learned_skills_keep_order_hide_expansions_and_preserve_old_save() {
    let h = Setup::new();
    let mut p = h.client(1);
    p.register(ACCOUNT);
    p.create(ROLE, 1);
    let role = p.client.selected.unwrap();
    let mut a = UserMagic::new(31);
    a.key = 1;
    a.experience = 9;
    let mut b = UserMagic::new(36);
    b.key = 2;
    b.level = 1;
    h.store
        .save_character_magics(
            ACCOUNT,
            role,
            &[a, b, UserMagic::new(41), UserMagic::new(121)],
        )
        .unwrap();
    h.store.flush_character(ACCOUNT, role).unwrap();
    p.enter();
    assert_eq!(p.client.play.magics.len(), 2);
    assert_eq!(
        p.client
            .play
            .magics
            .iter()
            .find(|m| m.spell == 31)
            .unwrap()
            .experience,
        9
    );
    assert!(p.client.play.action(Action::Bind(41, 1), 0).is_err());
    assert!(p.client.play.action(Action::Bind(36, 9), 0).is_err());
    p.act(Action::Bind(36, 1));
    p.logout();
    let saved = h.store.load_character_magics(ACCOUNT, role).unwrap();
    assert_eq!(saved.len(), 4);
    assert_eq!(saved.iter().find(|m| m.spell == 36).unwrap().key, 1);
    assert_eq!(saved.iter().find(|m| m.spell == 31).unwrap().key, 0);
    p.enter();
    assert_eq!(p.client.play.magics.len(), 2);
}

fn shop(h: &Setup, p: &mut Pair) {
    let path = h.tmp.path().join("Envir/NPCs");
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("TestShop.txt"),"[@Main]\n#SAY\n欢迎光临！\n<Buy/@BuySell> <仓库/@Storage> <英雄/@CreateHero>\n<Close/@exit>\n\
        [@BuySell]\n#SAY\n请选择商品\n<Back/@Main>\n\
        [@Storage]\n#SAY\n请存取物品\n<Back/@Main>\n\
        [TRADE]\nDisabledExtension 1\nWoodenSword 1\n").unwrap();
    let npc = npc_object_id(h.db.npc_infos[0].index);
    p.tick(50);
    assert!(p.client.play.nearby.contains_key(&npc));
    p.client.play.merchant.id = Some(npc);
    assert!(p.act(Action::Call("@Storage".into())).is_empty());
    assert_eq!(p.act(Action::Call("@MAIN".into())), [Id::NpcResponse]);
    assert_eq!(p.client.play.merchant.choices.len(), 2);
    assert_eq!(p.client.play.merchant.page[0], "欢迎光临！");
}

#[test]
fn merchant_requires_dialog_preserves_script_rows_and_rejects_full_bag_before_payment() {
    let h = Setup::new();
    let mut p = h.player();
    shop(&h, &mut p);
    assert_eq!(
        p.act(Action::Call("@BuySell".into())),
        [Id::NpcResponse, Id::NpcGoods, Id::NpcSell]
    );
    let goods = &p.client.play.merchant.goods;
    assert_eq!(goods.len(), 1);
    assert_eq!(goods[0].item.unique_id as u32, 2);
    assert_eq!(goods[0].item.item_index, 221);
    let price = goods[0].price;
    assert!(price > 0);
    p.server.current_stats.as_mut().unwrap().gold = 0;
    assert!(!p.act(Action::Buy(0)).contains(&Id::LoseGold));
    p.server.current_stats.as_mut().unwrap().gold = 100000;
    p.client.play.user.as_mut().unwrap().gold = 100000;
    let slots = p.client.play.bag.inventory.clone();
    let idx = (6..slots.len()).find(|&i| slots[i].is_none()).unwrap();
    assert_eq!(p.act(Action::Buy(0)), [Id::LoseGold, Id::UserSlotsRefresh]);
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, 100000 - price);
    assert_eq!(
        p.client.play.bag.inventory[idx]
            .as_ref()
            .unwrap()
            .item_index,
        221
    );
    assert!(p.act(Action::Sell(idx)).contains(&Id::SellItem));
    assert!(p.client.play.bag.inventory[idx].is_none());
    let before = p.server.current_stats.as_ref().unwrap().gold;
    assert_eq!(before, p.client.play.user.as_ref().unwrap().gold as i64);
    let mut world = h.world.lock().unwrap();
    let (mut inventory, equipment) = world.player_items(1).unwrap();
    let sample = inventory
        .slots
        .iter()
        .flatten()
        .find(|i| i.item_index == 221)
        .unwrap()
        .clone();
    for (i, slot) in inventory.slots.iter_mut().enumerate() {
        if slot.is_none() {
            let mut item = sample.clone();
            item.unique_id = 50000 + i as u64;
            *slot = Some(item);
        }
    }
    world.set_player_items(1, inventory, equipment);
    drop(world);
    let ids = p.act(Action::Buy(0));
    assert!(!ids.contains(&Id::LoseGold));
    assert_eq!(p.server.current_stats.as_ref().unwrap().gold, before);
    assert_eq!(p.client.play.messages.back().unwrap(), "背包已满");
}

#[test]
fn storage_requires_active_page_and_persists_on_both_sides() {
    let h = Setup::new();
    let mut p = h.player();
    shop(&h, &mut p);
    let idx = p
        .client
        .play
        .bag
        .inventory
        .iter()
        .position(|s| s.as_ref().is_some_and(|i| i.item_index == 221))
        .unwrap();
    let store = login::CStoreItem {
        from: idx as i32,
        to: 0,
    }
    .encode()
    .unwrap();
    p.send(store.clone());
    assert!(p.client.play.bag.inventory[idx].is_some());
    assert_eq!(
        p.act(Action::Call("@Storage".into())),
        [Id::NpcResponse, Id::UserStorage, Id::NPCStorage]
    );
    assert_eq!(p.client.play.bag.storage.len(), 80);
    assert!(p.act(Action::Store(idx)).contains(&Id::UserSlotsRefresh));
    assert!(p.client.play.bag.inventory[idx].is_none());
    assert_eq!(
        p.client.play.bag.storage[0].as_ref().unwrap().item_index,
        221
    );
    p.logout();
    p.enter();
    let id = npc_object_id(h.db.npc_infos[0].index);
    p.client.play.merchant.id = Some(id);
    p.act(Action::Call("@Main".into()));
    p.act(Action::Call("@Storage".into()));
    assert_eq!(
        p.client.play.bag.storage[0].as_ref().unwrap().item_index,
        221
    );
    p.act(Action::Take(0));
    assert!(p.client.play.bag.storage[0].is_none());
    assert_eq!(
        p.client
            .play
            .bag
            .inventory
            .iter()
            .flatten()
            .filter(|i| i.item_index == 221)
            .count(),
        1
    );
    p.act(Action::Call("@EXIT".into()));
    assert!(p.server.current_storage_npc_id.is_none());
    assert!(h
        .store
        .load_account_storage(ACCOUNT)
        .unwrap()
        .unwrap()
        .slots[0]
        .is_none());
}
