use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use crystal_server_core::account::{AccountStore, CharacterSummary};
use crystal_server_core::world::{self, WorldConfig, WorldDatabase};
use crystal_server_core::world::WorldProvider;
use crystal_server_core::world::magic::{UserMagic as WorldUserMagic, encode_client_magic_bytes};
use crystal_shared_proto::io::write_bool;
use crystal_shared_proto::login::{CKeepAlive, SKeepAlive};
use crystal_shared_proto::packet::RawPacket;
use crystal_shared_proto::scene::{SMagicLeveled, SNewMagic};
use crystal_shared_proto::select::{SelectInfo, SLogOutFailed, SLogOutSuccess};
use crystal_shared_proto::user::group::{SDeleteGroup, SDeleteMember};
use crystal_shared_proto::item_types::UserItemData;

use super::{LoginConnection, PlayerVisual, Stage};

impl LoginConnection {
    pub(crate) const DATA_RANGE: i32 = 16;
    /// Synthetic object id used for the Default NPC script (00Default.txt).
    /// The client learns this id from an SDefaultNpc packet and will use it
    /// in subsequent CCallNPC requests for DefaultNPCType.UseItem,
    /// TownScroll/DungeonScroll, etc.
    pub(crate) const DEFAULT_NPC_ID: u32 = 1_500_000;

    pub(crate) fn new(
        session_id: world::SessionId,
        store: Arc<dyn AccountStore>,
        world_db: Arc<WorldDatabase>,
        world_config: WorldConfig,
        world: Arc<Mutex<world::World<WorldDatabase>>>,
        exp_table: Arc<Vec<i64>>,
        player_summaries: Arc<Mutex<HashMap<world::SessionId, PlayerVisual>>>,
        chat_item_cache: Arc<Mutex<HashMap<u64, UserItemData>>>,
        outboxes: super::Outboxes,
        online_accounts: Arc<Mutex<HashMap<String, world::SessionId>>>,
        active_connections: Arc<AtomicU32>,
        timeout_ms: u64,
    ) -> Self {
        LoginConnection {
            stage: Stage::Connected,
            session_id,
            account_id: None,
            online_accounts,
            characters: Vec::new(),
            store,
            world_db,
            world_config,
            world,
            exp_table,
            current_map_index: 0,
            current_x: 0,
            current_y: 0,
            direction: 0,
            current_char_index: None,
            current_stats: None,
            inactive_magics: Vec::new(),
            hero_spawn_state: 0,
            hero_maximum_count: 8,
            hero_next_index: 1,
            hero_current: None,
            hero_storage: vec![None; 8],
            hero_behaviour: 0,
            known_monsters: HashSet::new(),
            known_ground: HashSet::new(),
            loot_view: Default::default(),
            known_npcs: HashSet::new(),
            known_players: HashSet::new(),
            known_heroes: HashSet::new(),
            open_npc: None,
            quoted_rate: None,
            npc_links: HashSet::new(),
            current_storage_npc_id: None,
            player_summaries,
            chat_item_cache,
            outboxes,
            active_connections,
            last_active: Instant::now(),
            timeout_ms,
            closing: false,
            pending_moves: VecDeque::new(),
            last_move_kind: None,
            is_gm: false,
            gm_login: false,
            world_map_setup_sent: false,
            sent_map_infos: HashSet::new(),
            trade_partner: None,
            trade_gold_offered: 0,
            trade_locked: false,
        }
    }

    pub(crate) fn encode_raw(raw: RawPacket) -> Vec<u8> {
        raw.encode()
    }

    /// Send a NewMagic packet for the given learned magic, mirroring the
    /// C# SendMagicInfo(UserMagic) flow. This builds ClientMagic.Save(writer)
    /// bytes from MagicInfo + UserMagic and appends the Hero bool (false).
    #[allow(dead_code)]
    pub(crate) fn send_new_magic(&self, magic: &WorldUserMagic, out: &mut Vec<Vec<u8>>) {
        if let Some(info) = self.world_db.get_magic_info(magic.spell) {
            if let Ok(mut bytes) = encode_client_magic_bytes(info, magic, 0) {
                if write_bool(&mut bytes, false).is_err() {
                    return;
                }
                let pkt = SNewMagic { magic_bytes: bytes };
                let raw = pkt.encode();
                out.push(Self::encode_raw(raw));
            }
        }
    }

    /// Send a MagicLeveled packet to notify the client that a magic's level
    /// and experience have changed, mirroring C# HumanObject.MagicLeveled.
    #[allow(dead_code)]
    pub(crate) fn send_magic_leveled(
        &self,
        spell: u8,
        level: u8,
        experience: u16,
        out: &mut Vec<Vec<u8>>,
    ) {
        let pkt = SMagicLeveled {
            object_id: self.session_id,
            spell,
            level,
            experience,
        };
        if let Ok(raw) = pkt.encode() {
            out.push(Self::encode_raw(raw));
        }
    }

    pub(super) fn save_magics(&self, account_id: &str, char_idx: i32) {
        let mut magics = self.world.lock().unwrap().player_magics(self.session_id);
        magics.extend_from_slice(&self.inactive_magics);
        if let Err(error) = self.store.save_character_magics(account_id, char_idx, &magics) {
            tracing::warn!(?error, char_idx, "保存技能失败");
        }
    }

    /// 取一次世界快照，在锁外保存。主动退出和断线必须使用相同的顺序。
    pub(super) fn save_character(&self) -> Result<(), crystal_server_core::account::StoreError> {
        let (Some(account), Some(index)) = (self.account_id.as_deref(), self.current_char_index) else {
            return Ok(());
        };
        let sid = self.session_id;
        let missing=||std::io::Error::new(std::io::ErrorKind::NotFound,"找不到待保存的角色");
        let stats=self.current_stats.clone().ok_or_else(missing)?;
        let (mut assets,level,journal,mut magics)={
            let world=self.world.lock().unwrap();
            let assets=world.character_assets(sid,account.to_owned(),stats).filter(|a|a.index==index).ok_or_else(missing)?;
            (assets,world.player_level(sid).ok_or_else(missing)?,world.quest_journal(sid)?,world.player_magics(sid))
        };
        magics.extend_from_slice(&self.inactive_magics);
        assets.magics=Some(magics);
        self.store.save_progress(&assets,level,&journal)?;
        self.store.flush_character(account, index)?;
        self.store.update_character_last_access(account, index, Self::now_millis())
    }

    pub(super) fn leave_world(&mut self) {
        // Snapshot current party membership so we can notify remaining
        // members after this player is removed from the world, mirroring
        // C# PlayerObject.LeaveGroup on despawn.
        let party_members_before = {
            let world = self.world.lock().unwrap();
            world.party_members_for_session(self.session_id)
        };

        // Remove the player from the world state and occupancy tracking so
        // that disconnected characters no longer block movement.
        let guild = {
            let mut world = self.world.lock().unwrap();
            let guild = world.player_guild_name(self.session_id).unwrap_or_default();
            world.remove_player_from_world(self.session_id);
            guild
        };
        self.guild_presence(&guild, false, &mut Vec::new());

        if let Some(members_before) = party_members_before {
            let total = members_before.len();
            if total >= 2 {
                let leaver_sid = self.session_id;
                let leaving_name = members_before
                    .iter()
                    .find(|(sid, _)| *sid == leaver_sid)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_else(String::new);

                let mut outboxes = self.outboxes.lock().unwrap();
                if total > 2 && !leaving_name.is_empty() {
                    let pkt = SDeleteMember {
                        name: leaving_name.clone(),
                    };
                    if let Ok(raw) = pkt.encode() {
                        let encoded = Self::encode_raw(raw);
                        for (sid, _) in &members_before {
                            if *sid == leaver_sid {
                                continue;
                            }
                            outboxes
                                .entry(*sid)
                                .or_default()
                                .push(encoded.clone());
                        }
                    }
                } else {
                    let pkt = SDeleteGroup;
                    let encoded = Self::encode_raw(pkt.encode());
                    for (sid, _) in &members_before {
                        if *sid == leaver_sid {
                            continue;
                        }
                        outboxes
                            .entry(*sid)
                            .or_default()
                            .push(encoded.clone());
                    }
                }
            }
        }
        self.outboxes.lock().unwrap().remove(&self.session_id);
        self.player_summaries.lock().unwrap().remove(&self.session_id);
        self.current_char_index = None;
        self.current_stats = None;
        self.inactive_magics.clear();
        self.pending_moves.clear();
        self.clear_npc();
    }

    pub(crate) fn handle_log_out(&mut self, out: &mut Vec<Vec<u8>>) {
        self.close_trade(out);
        self.handle_refine_cancel(&mut Vec::new());
        if let Err(error) = self.save_character() {
            tracing::error!(?error, "角色保存失败，保留在线状态");
            out.push(Self::encode_raw(SLogOutFailed.encode()));
            return;
        }
        self.leave_world();
        if let Some(ref acc_id) = self.account_id {
            let chars: Vec<SelectInfo> = self
                .store
                .list_characters(acc_id)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| crystal_game_model::classic::playable(c.class, c.gender))
                .map(|c: CharacterSummary| SelectInfo {
                    index: c.index,
                    name: c.name,
                    level: c.level,
                    class: c.class,
                    gender: c.gender,
                    // Stored as Unix ms in the database; convert to .NET
                    // DateTime.ToBinary-compatible ticks for the legacy
                    // C# client.
                    last_access_binary: super::LoginConnection::unix_ms_to_dotnet_binary(
                        c.last_access_binary,
                    ),
                })
                .collect();
            self.characters = chars.clone();

            let resp = SLogOutSuccess { characters: chars };
            if let Ok(raw) = resp.encode() {
                out.push(Self::encode_raw(raw));
            }

            self.stage = Stage::Select;
        } else {
            let resp = SLogOutFailed;
            out.push(Self::encode_raw(resp.encode()));
        }
    }

    pub(crate) fn handle_keep_alive(&mut self, msg: CKeepAlive, out: &mut Vec<Vec<u8>>) {
        let resp = SKeepAlive { time: msg.time };
        if let Ok(raw) = resp.encode() {
            out.push(Self::encode_raw(raw));
        }

        // 1.76 无仓库租期，心跳不访问数据库或修改扩展版存档。
    }

    /// Map item grade to ARGB name colour, mirroring the C# ItemObject
    /// NameColour logic based on ItemGrade. The mapping is:
    /// None/Common -> White, Rare -> DeepSkyBlue, Legendary -> DarkOrange,
    /// Mythical -> Plum, Heroic -> Red.
    pub(crate) fn item_name_colour_for_grade(grade: u8) -> i32 {
        match grade {
            // ItemGrade.Rare
            2 => 0xFF00BFFFu32 as i32,
            // ItemGrade.Legendary
            3 => 0xFFFF8C00u32 as i32,
            // ItemGrade.Mythical
            4 => 0xFFDDA0DDu32 as i32,
            // ItemGrade.Heroic
            5 => 0xFFFF0000u32 as i32,
            // ItemGrade.None / Common / unknown -> White
            _ => 0xFFFFFFFFu32 as i32,
        }
    }
}
