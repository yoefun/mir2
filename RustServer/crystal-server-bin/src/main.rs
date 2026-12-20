use std::{
    io,
    net::SocketAddr,
    sync::{Arc, Mutex, atomic::{AtomicU32, Ordering}},
    thread,
    time::Duration,
};
use std::collections::HashMap;

use crate::connection::{LoginConnection, PlayerVisual};
use crystal_shared_proto::item_types::UserItemData;

use crystal_server_net::{run_server, ConnectionHandler, HandlerFactory};
use crystal_server_core::world::{self, WorldConfig, WorldDatabase, WorldProvider, configs};
use crystal_server_core::account::AccountStore;
use crystal_server_db::AsyncAccountStore;

use crystal_shared_proto::scene::SChat;
use serde::{Deserialize, Serialize};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

mod config;
mod connection;
mod admin_config;
mod logging;
mod simulation;
mod tick;

#[derive(Serialize)]
struct AdminMetrics {
    players: u32,
    monsters: u32,
    connections: u32,
    blocked_ips: u32,
    uptime_seconds: u64,
    cycle_delay_ms: u32,
}

#[derive(Serialize)]
struct AdminPlayerInfo {
    id: u32,
    name: String,
    level: u32,
    class: String,
    gender: String,
    map: String,
}

#[derive(Deserialize)]
struct AdminBroadcast {
    message: String,
}

#[derive(Deserialize)]
struct AdminWorldSettings {
    spawn_multiplier: u16,
    respawn_base_spawn_rate_minutes: u8,
    drop_rate: f32,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let config_file=std::path::absolute(config::config_path()?)?;
    let base=config_file.parent().unwrap_or_else(||std::path::Path::new("."));
    let cfg = config::load_server_config(&config_file)?;
    let data_root=cfg.server_mirdb_path.parent().unwrap_or(base);
    world::content::set_server_root(if base.join("Configs").is_dir(){base}else{data_root}.to_owned())?;

    let filter = EnvFilter::new(cfg.log_filter.as_deref().unwrap_or("info"));

    let shared_logs = logging::SharedLogs::new();
    let log_layer = logging::LogBufferLayer::new(shared_logs.clone());
    let fmt_layer = tracing_subscriber::fmt::layer();

    tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(log_layer)
        .init();

    if let Some(pack_path) = &cfg.content_pack_path {
        match world::content::load_content_pack(pack_path) {
            Ok(()) => {
                tracing::info!("[core] Loaded content pack from {}", pack_path.display());
            }
            Err(e) => {
                tracing::warn!(
                    "[core] Failed to load content pack from {}: {} (continuing with filesystem)",
                    pack_path.display(),
                    e
                );
            }
        }
    }

    let admin_cfg = match admin_config::load_admin_config(base.join("admin.toml")) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!("failed to load admin.toml, admin console integration disabled: {}", e);
            None
        }
    };

    let addr: SocketAddr = cfg.listen_addr;
    let timeout_ms = cfg.timeout_ms;
    // Use an asynchronous account store that batches writes and flushes them
    // periodically to reduce latency on the connection threads. Keep the
    // interval relatively small so that logout/character-switch flows see
    // the latest position/stats almost immediately on the next StartGame.
    let flush_interval = Duration::from_millis(500);
    let store: Arc<dyn AccountStore> = Arc::new(
        AsyncAccountStore::open(&cfg.accounts_db_path, flush_interval)
            .expect("failed to open accounts sqlite database"),
    );

    // Load MapInfoList from the C# Server.MirDB database so we can use
    // real map metadata to drive map loading and packets. This keeps
    // compatibility with the existing C# server's database format.
    let mut world_db = WorldDatabase::new();

    let find_exports_path=|rel:&std::path::Path| {
        let file=base.join(rel);
        if file.is_file(){return Some(file);}
        let file=cfg.server_mirdb_path.parent()?.join(rel);
        file.is_file().then_some(file)
    };
    // MapInfoList – prefer exports over MirDB.
    let exports_map_rel = std::path::Path::new("Exports").join("MapInfos.bin");
    let exports_map_path = find_exports_path(&exports_map_rel)
        .unwrap_or_else(|| base.join("Exports/MapInfos.bin"));
    match world::map::load_map_infos_from_exports(&exports_map_path) {
        Ok(maps) => {
            tracing::debug!(
                "[core] Loaded {} MapInfo entries from exports {}",
                maps.len(),
                exports_map_path.display()
            );
            world_db.map_infos = maps;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (MapInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_map_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(maps) => {
                    tracing::debug!(
                        "[core] Loaded {} MapInfo entries from Server.MirDB",
                        maps.len()
                    );
                    world_db.map_infos = maps;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (MapInfoList): {} (continuing with empty DB)",
                        e
                    );
                }
            }
        }
    }

    // 1.76 不加载元宝商城，保留原始数据读取路径供兼容性校验。
    /*
    // Load GameShopList so that the game shop can use the same data as the
    // original C# server's Envir.GameShopList, keeping the mir.db format as
    // the single source of truth for shop entries.
    let exports_shop_rel = std::path::Path::new("Exports").join("GameShopItems.bin");
    let exports_shop_path = find_exports_path(&exports_shop_rel)
        .unwrap_or_else(|| base.join("Exports/GameShopItems.bin"));
    match world::map::load_game_shop_items_from_exports(&exports_shop_path) {
        Ok(shop_items) => {
            tracing::debug!(
                "[core] Loaded {} GameShopItem entries from exports {}",
                shop_items.len(),
                exports_shop_path.display()
            );
            world_db.game_shop_items = shop_items;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (GameShopList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_game_shop_items_from_mirdb(&cfg.server_mirdb_path) {
                Ok(shop_items) => {
                    tracing::debug!(
                        "[core] Loaded {} GameShopItem entries from Server.MirDB",
                        shop_items.len()
                    );
                    world_db.game_shop_items = shop_items;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (GameShopList): {} (continuing without GameShop DB)",
                        e
                    );
                }
            }
        }
    }

    */
    // ConquestInfoList – prefer exports over MirDB.
    let exports_conquest_rel = std::path::Path::new("Exports").join("ConquestInfos.bin");
    let exports_conquest_path = find_exports_path(&exports_conquest_rel)
        .unwrap_or_else(|| base.join("Exports/ConquestInfos.bin"));
    match world::map::load_conquest_infos_from_exports(&exports_conquest_path) {
        Ok(conquests) => {
            tracing::debug!(
                "[core] Loaded {} ConquestInfo entries from exports {}",
                conquests.len(),
                exports_conquest_path.display()
            );
            world_db.conquest_infos = conquests;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (ConquestInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_conquest_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(conquests) => {
                    tracing::debug!(
                        "[core] Loaded {} ConquestInfo entries from Server.MirDB",
                        conquests.len()
                    );
                    world_db.conquest_infos = conquests;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (ConquestInfoList): {} (continuing without Conquest DB)",
                        e
                    );
                }
            }
        }
    }

    // Load ItemInfoList so that systems like NPC shops can construct
    // concrete UserItemData payloads for goods, mirroring C# Envir.ItemInfoList.
    // Prefer content-pack-friendly exports over Server.MirDB.
    // When present, Exports/ItemInfos.bin contains: i32 count + count ItemInfoData records.
    let exports_item_rel = std::path::Path::new("Exports").join("ItemInfos.bin");
    let exports_item_path = find_exports_path(&exports_item_rel)
        .unwrap_or_else(|| base.join("Exports/ItemInfos.bin"));

    match world::map::load_item_infos_from_exports(&exports_item_path) {
        Ok(items) => {
            tracing::debug!(
                "[core] Loaded {} ItemInfo entries from exports {}",
                items.len(),
                exports_item_path.display()
            );
            world_db.item_infos = items;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (ItemInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );

            match world::map::load_item_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(items) => {
                    tracing::debug!(
                        "[core] Loaded {} ItemInfo entries from Server.MirDB",
                        items.len()
                    );
                    world_db.item_infos = items;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (ItemInfoList): {} (continuing without Item DB)",
                        e
                    );
                }
            }
        }
    }

    // Load MonsterInfoList so combat logic can access real monster definitions.
    // Prefer exports over Server.MirDB.
    let exports_monster_rel = std::path::Path::new("Exports").join("MonsterInfos.bin");
    let exports_monster_path = find_exports_path(&exports_monster_rel)
        .unwrap_or_else(|| base.join("Exports/MonsterInfos.bin"));
    match world::map::load_monster_infos_from_exports(&exports_monster_path) {
        Ok(monsters) => {
            tracing::debug!(
                "[core] Loaded {} MonsterInfo entries from exports {}",
                monsters.len(),
                exports_monster_path.display()
            );
            world_db.monster_infos = monsters;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (MonsterInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_monster_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(monsters) => {
                    tracing::debug!(
                        "[core] Loaded {} MonsterInfo entries from Server.MirDB",
                        monsters.len()
                    );
                    world_db.monster_infos = monsters;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (MonsterInfoList): {} (continuing with empty monster list)",
                        e
                    );
                }
            }
        }
    }

    // Load monster drop tables from text files, mirroring the C# behaviour where
    for issue in world_db.load_drops(&cfg.drops_path){
        tracing::warn!(%issue,"无法导入掉落表");
    }

    let exports_npc_rel = std::path::Path::new("Exports").join("NpcInfos.bin");
    let exports_npc_path = find_exports_path(&exports_npc_rel)
        .unwrap_or_else(|| base.join("Exports/NpcInfos.bin"));
    match world::map::load_npc_infos_from_exports(&exports_npc_path) {
        Ok(npcs) => {
            tracing::debug!(
                "[core] Loaded {} NPCInfo entries from exports {}",
                npcs.len(),
                exports_npc_path.display()
            );
            world_db.npc_infos = npcs;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (NPCInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_npc_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(npcs) => {
                    tracing::debug!(
                        "[core] Loaded {} NPCInfo entries from Server.MirDB",
                        npcs.len()
                    );
                    world_db.npc_infos = npcs;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (NPCInfoList): {} (continuing with empty NPC list)",
                        e
                    );
                }
            }
        }
    }

    let exports_quest_rel = std::path::Path::new("Exports").join("QuestInfos.bin");
    let exports_quest_path = find_exports_path(&exports_quest_rel)
        .unwrap_or_else(|| base.join("Exports/QuestInfos.bin"));
    match world::map::load_quest_infos_from_exports(&exports_quest_path) {
        Ok(quests) => {
            tracing::debug!(
                "[core] Loaded {} QuestInfo entries from exports {}",
                quests.len(),
                exports_quest_path.display()
            );
            world_db.quest_infos = quests;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (QuestInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_quest_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(quests) => {
                    tracing::debug!(
                        "[core] Loaded {} QuestInfo entries from Server.MirDB",
                        quests.len()
                    );
                    world_db.quest_infos = quests;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (QuestInfoList): {} (continuing without Quest DB)",
                        e
                    );
                }
            }
        }
    }

    // Load MagicInfoList so that the combat/skill system can access real spell
    // definitions (costs, ranges, power, etc.). Prefer exports over Server.MirDB.
    let exports_magic_rel = std::path::Path::new("Exports").join("MagicInfos.bin");
    let exports_magic_path = find_exports_path(&exports_magic_rel)
        .unwrap_or_else(|| base.join("Exports/MagicInfos.bin"));
    match world::map::load_magic_infos_from_exports(&exports_magic_path) {
        Ok(magics) => {
            tracing::debug!(
                "[core] Loaded {} MagicInfo entries from exports {}",
                magics.len(),
                exports_magic_path.display()
            );
            world_db.magic_infos = magics;
        }
        Err(e_exports) => {
            tracing::debug!(
                "[core] Failed to load exports (MagicInfoList): {} (falling back to Server.MirDB)",
                e_exports
            );
            match world::map::load_magic_infos_from_mirdb(&cfg.server_mirdb_path) {
                Ok(magics) => {
                    tracing::debug!(
                        "[core] Loaded {} MagicInfo entries from Server.MirDB",
                        magics.len()
                    );
                    world_db.magic_infos = magics;
                }
                Err(e) => {
                    tracing::debug!(
                        "[core] Failed to load Server.MirDB (MagicInfoList): {} (continuing without Magic DB)",
                        e
                    );
                }
            }
        }
    }

    let buff_infos = world::buff::load_default_buff_infos(cfg.game_master_effect);
    tracing::debug!("[core] Loaded {} Buffs.", buff_infos.len());
    world_db.buff_infos = buff_infos;

    // 1.76 不注册合成配方。配方解析仍由独立 golden 测试验证。
    /*
    match world::recipe::load_recipes_from_dir(&cfg.recipes_path, &world_db.item_infos) {
        Ok(recipes) => {
            tracing::debug!(
                "[core] Loaded {} Recipes from {}",
                recipes.len(),
                cfg.recipes_path.display()
            );
            world_db.recipe_infos = recipes;
        }
        Err(e) => {
            tracing::debug!(
                "[core] Failed to load Recipes from {}: {} (continuing without Recipe DB)",
                cfg.recipes_path.display(),
                e
            );
        }
    }
    */
    let envir = cfg.routes_path.parent().filter(|p| p.join("Quests").is_dir())
        .map(std::path::Path::to_owned).unwrap_or_else(|| data_root.join("Envir"));
    let import = world_db.load_quest_scripts(&envir);
    for issue in import { tracing::debug!(%issue, "任务或 NPC 脚本未导入"); }
    world_db.apply_classic_rules();
    tracing::info!("1.76 内容加载完成，地图 {}，物品 {}，NPC {}，技能 {}，任务 {}",
        world_db.map_infos.len(),world_db.item_infos.len(),world_db.npc_infos.len(),world_db.magic_infos.len(), world_db.quest_infos.len());
    let world_db = world_db.into_runtime();

    let world_map_setup = configs::world_map_setup().clone();

    // Map directory and spawn settings come from configuration, mirroring
    // C# Settings.MapPath and Envir.SpawnMultiplier / RespawnTick.BaseSpawnRate.
    // SafeZoneBorder/SafeZoneHealing are also configurable to match Setup.ini.
    let world_config = WorldConfig::new(
        &cfg.maps_path,
        &cfg.routes_path,
        cfg.spawn_multiplier,
        cfg.respawn_base_spawn_rate_minutes,
        cfg.drop_rate,
        cfg.teleport_to_npc_cost,
        world_map_setup,
        cfg.safe_zone_border,
        cfg.safe_zone_healing,
    );

    // Global world instance shared by all connections, mirroring the single-world
    // design of the original C# server. After construction, load any persisted
    // guild definitions from the account store so that guilds survive restarts.
    let setup = Arc::new(connection::SessionSetup::new(&world_db, world_config.clone())?);
    let mut world = world::World::new(world_db.clone(), world_config);
    let guilds = store.load_all_guilds()
        .map_err(|e| io::Error::other(format!("加载行会存档失败，已停止启动以避免覆盖原有行会。{e:?}")))?;
    world.init_guilds_from_db(guilds);
    if let Some(state) = store.load_siege()
        .map_err(|e| io::Error::other(format!("读取沙巴克资料失败。{e:?}")))? {
        world.restore_siege(state).map_err(io::Error::other)?;
    }
    let world = Arc::new(Mutex::new(world));

    // Per-session outbound packet queues, shared by connection handlers and
    // the world tick thread that emits monster movement and other events.
    let outboxes: connection::Outboxes=Default::default();

    // Track which account_id is currently bound to which session_id so we can
    // mirror the C# behaviour where a second login for the same account
    // disconnects the previous session.
    let online_accounts: Arc<Mutex<HashMap<String, world::SessionId>>> =
        Arc::new(Mutex::new(HashMap::new()));

    // Bevy 负责固定步长调度，世界规则和网络 I/O 各自独立。
    {
        let world_for_tick = Arc::clone(&world);
        let queues = Arc::clone(&outboxes);
        let tick_store = Arc::clone(&store);
        thread::Builder::new().name("mir-world".into()).spawn(move || {
            simulation::run(Arc::clone(&world_for_tick), tick_store, move |events| {
                tick::dispatch(&world_for_tick, &queues, events);
            });
        })?;
    }

    // Load experience table from world::configs so we can compute
    // MaxExperience in the same way as the C# Settings.ExperienceList.
    let exp_table: Arc<Vec<i64>> = Arc::new(configs::exp_table().clone());

    let player_summaries: Arc<Mutex<HashMap<world::SessionId, PlayerVisual>>> =
        Arc::new(Mutex::new(HashMap::new()));

    let chat_item_cache: Arc<Mutex<HashMap<u64, UserItemData>>> = Arc::new(Mutex::new(HashMap::new()));

    let next_session_id = Arc::new(AtomicU32::new(1));

    let active_connections = Arc::new(AtomicU32::new(0));

    let factory: HandlerFactory = Arc::new({
        let store = Arc::clone(&store);
        let world_db = world_db.clone();
        let setup = Arc::clone(&setup);
        let world = Arc::clone(&world);
        let exp_table = Arc::clone(&exp_table);
        let player_summaries = Arc::clone(&player_summaries);
        let chat_item_cache = Arc::clone(&chat_item_cache);
        let next_session_id = Arc::clone(&next_session_id);
        let outboxes = Arc::clone(&outboxes);
        let online_accounts = Arc::clone(&online_accounts);
        let active_connections = Arc::clone(&active_connections);
        let timeout_ms = timeout_ms;
        move || {
            let session_id = next_session_id.fetch_add(1, Ordering::Relaxed);
            Box::new(LoginConnection::new(
                session_id,
                Arc::clone(&store),
                world_db.clone(),
                Arc::clone(&setup),
                Arc::clone(&world),
                Arc::clone(&exp_table),
                Arc::clone(&player_summaries),
                Arc::clone(&chat_item_cache),
                Arc::clone(&outboxes),
                Arc::clone(&online_accounts),
                Arc::clone(&active_connections),
                timeout_ms,
            )) as Box<dyn ConnectionHandler>
        }
    });

    if let Some(admin_cfg) = admin_cfg.clone() {
        let client = reqwest::Client::new();
        let world_for_metrics = Arc::clone(&world);
        let active_for_metrics = Arc::clone(&active_connections);
        let token = admin_cfg.admin_token.clone();
        let base = format!("http://{}", admin_cfg.admin_listen_addr);
        let metrics_url = format!("{}/internal/metrics", base);

        tokio::spawn(async move {
            loop {
                let snapshot = {
                    let w = world_for_metrics.lock().unwrap();
                    let conn_count = active_for_metrics.load(Ordering::Relaxed);
                    w.snapshot_metrics(conn_count)
                };

                let payload = AdminMetrics {
                    players: snapshot.players,
                    monsters: snapshot.monsters,
                    connections: snapshot.connections,
                    blocked_ips: snapshot.blocked_ips,
                    uptime_seconds: snapshot.uptime_seconds,
                    cycle_delay_ms: snapshot.cycle_delay_ms,
                };

                let res = client
                    .post(&metrics_url)
                    .header("X-Admin-Token", &token)
                    .json(&payload)
                    .send()
                    .await;

                if let Err(e) = res {
                    tracing::debug!("failed to post metrics to admin: {}", e);
                }

                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });

        let client = reqwest::Client::new();
        let world_for_settings = Arc::clone(&world);
        let token = admin_cfg.admin_token.clone();
        let world_settings_url = format!("{}/internal/world-settings", base);

        tokio::spawn(async move {
            loop {
                let res = client
                    .get(&world_settings_url)
                    .header("X-Admin-Token", &token)
                    .send()
                    .await;

                match res {
                    Ok(resp) => {
                        match resp.json::<AdminWorldSettings>().await {
                            Ok(ws) => {
                                let mut w = world_for_settings.lock().unwrap();
                                w.set_spawn_config(
                                    ws.spawn_multiplier,
                                    ws.respawn_base_spawn_rate_minutes,
                                    ws.drop_rate,
                                );
                            }
                            Err(e) => {
                                tracing::debug!("failed to decode world settings from admin: {}", e);
                            }
                        }
                    }
                    Err(e) => {
                        tracing::debug!("failed to fetch world settings from admin: {}", e);
                    }
                }

                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });

        let client = reqwest::Client::new();
        let world_for_players = Arc::clone(&world);
        let world_db_for_players = world_db.clone();
        let player_summaries_for_players = Arc::clone(&player_summaries);
        let token = admin_cfg.admin_token.clone();
        let players_url = format!("{}/internal/players", base);

        tokio::spawn(async move {
            loop {
                let core_players = {
                    let w = world_for_players.lock().unwrap();
                    w.snapshot_players()
                };

                let summaries = {
                    let map = player_summaries_for_players.lock().unwrap();
                    map.clone()
                };

                let mut payload: Vec<AdminPlayerInfo> = Vec::new();
                for p in core_players {
                    let visual = summaries.get(&p.session_id);
                    let (name, class_id, gender_id, level) = if let Some(v) = visual {
                        (v.name.clone(), v.class, v.gender, v.level)
                    } else {
                        (format!("Player{}", p.session_id), p.job.as_u8(), 0_u8, p.level)
                    };

                    let class_str = world::Job::from_u8(class_id)
                        .unwrap_or(p.job)
                        .to_string();

                    let gender_str = match gender_id {
                        0 => "Male",
                        1 => "Female",
                        _ => "Unknown",
                    }
                    .to_string();

                    let map_name = world_db_for_players
                        .get_map_info(p.map_index)
                        .map(|m| m.title.clone())
                        .unwrap_or_else(|| format!("Map{}", p.map_index));

                    payload.push(AdminPlayerInfo {
                        id: p.session_id,
                        name,
                        level: level as u32,
                        class: class_str,
                        gender: gender_str,
                        map: map_name,
                    });
                }

                let res = client
                    .post(&players_url)
                    .header("X-Admin-Token", &token)
                    .json(&payload)
                    .send()
                    .await;

                if let Err(e) = res {
                    tracing::debug!("failed to post players to admin: {}", e);
                }

                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });

        let client = reqwest::Client::new();
        let logs_shared = shared_logs.clone();
        let token = admin_cfg.admin_token.clone();
        let logs_url = format!("{}/internal/logs", base);
        let debug_logs_url = format!("{}/internal/debug-logs", base);
        let chat_logs_url = format!("{}/internal/chat-logs", base);

        #[derive(Serialize)]
        struct AdminLogEntry {
            message: String,
        }

        tokio::spawn(async move {
            loop {
                let (logs_vec, debug_vec, chat_vec) = logs_shared.snapshot();

                let logs_payload: Vec<AdminLogEntry> =
                    logs_vec.into_iter().map(|m| AdminLogEntry { message: m }).collect();
                let debug_payload: Vec<AdminLogEntry> = debug_vec
                    .into_iter()
                    .map(|m| AdminLogEntry { message: m })
                    .collect();
                let chat_payload: Vec<AdminLogEntry> = chat_vec
                    .into_iter()
                    .map(|m| AdminLogEntry { message: m })
                    .collect();

                let res_logs = client
                    .post(&logs_url)
                    .header("X-Admin-Token", &token)
                    .json(&logs_payload)
                    .send()
                    .await;
                if let Err(e) = res_logs {
                    tracing::debug!("failed to post logs to admin: {}", e);
                }

                let res_debug = client
                    .post(&debug_logs_url)
                    .header("X-Admin-Token", &token)
                    .json(&debug_payload)
                    .send()
                    .await;
                if let Err(e) = res_debug {
                    tracing::debug!("failed to post debug logs to admin: {}", e);
                }

                let res_chat = client
                    .post(&chat_logs_url)
                    .header("X-Admin-Token", &token)
                    .json(&chat_payload)
                    .send()
                    .await;
                if let Err(e) = res_chat {
                    tracing::debug!("failed to post chat logs to admin: {}", e);
                }

                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });

        let client = reqwest::Client::new();
        let world_for_broadcast = Arc::clone(&world);
        let outboxes_for_broadcast = Arc::clone(&outboxes);
        let token = admin_cfg.admin_token.clone();
        let broadcasts_url = format!("{}/internal/broadcasts", base);

        // ChatType.Shout2 from Shared/Enums.cs
        const CHAT_TYPE_SHOUT2: u8 = 14;

        tokio::spawn(async move {
            loop {
                let res = client
                    .get(&broadcasts_url)
                    .header("X-Admin-Token", &token)
                    .send()
                    .await;

                let Ok(resp) = res else {
                    if let Err(e) = res {
                        tracing::debug!("failed to fetch broadcasts from admin: {}", e);
                    }
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                };

                let parsed = resp.json::<Vec<AdminBroadcast>>().await;
                let broadcasts = match parsed {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::debug!("failed to decode broadcasts from admin: {}", e);
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        continue;
                    }
                };

                if !broadcasts.is_empty() {
                    let sessions: Vec<world::SessionId> = {
                        let w = world_for_broadcast.lock().unwrap();
                        w.snapshot_players()
                            .into_iter()
                            .map(|p| p.session_id)
                            .collect()
                    };

                    if !sessions.is_empty() {
                        for b in broadcasts {
                            let msg = b.message.trim();
                            if msg.is_empty() {
                                continue;
                            }

                            let pkt = SChat {
                                message: msg.to_string(),
                                chat_type: CHAT_TYPE_SHOUT2,
                            };

                            if let Ok(raw) = pkt.encode() {
                                let encoded = raw.encode();
                                let mut outboxes = outboxes_for_broadcast.lock().unwrap();
                                for sid in &sessions {
                                    outboxes
                                        .entry(*sid)
                                        .or_default()
                                        .push(encoded.clone());
                                }
                            }
                        }
                    }
                }

                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }

    tracing::info!("1.76 服务端已启动，监听 {}", addr);

    run_server(addr, factory, cfg.max_ip, cfg.ip_block_seconds).await
}
