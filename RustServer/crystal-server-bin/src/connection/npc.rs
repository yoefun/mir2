use std::io;
use crystal_game_model::locale::{display,Kind};
use crystal_server_core::{account::CharacterAssets,world::{self,WorldProvider}};
use crystal_shared_proto::{
    io::{write_bool,write_f32_le,write_i32_le},
    item::SCraftItem,
    item_types::{AwakeData,ItemInfoData,StatsMap,UserItemData},
    login::{CCallNPC,SDisconnect},
    npc::{CCraftItem,CReplaceWedRing},
    scene::SNpcResponse,
    user::{SGainedGold,SLoseGold},
};
use super::{LoginConnection,Stage};

impl LoginConnection {
    pub(crate) fn normalize_npc_key(key: &str) -> String {
        let mut s = key.trim().to_ascii_uppercase();
        if s.starts_with('[') && s.ends_with(']') && s.len() >= 3 {
            s = s[1..s.len() - 1].to_string();
        }
        if !s.starts_with('@') {
            s = format!("@{}", s);
        }
        s
    }

    // 1.76 不分发制作，保留原协议拒绝回包。
    pub(crate) fn handle_craft_item(&mut self, _msg: CCraftItem, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        let resp = SCraftItem { success: false };
        if let Ok(raw) = resp.encode() {
            out.push(Self::encode_raw(raw));
        }
    }

    /// Expand simple NPC dialog placeholders such as <$USERNAME>, <$LEVEL>,
    /// <$MAP>, <$HP>, <$GAMEGOLD> and <$PARCELAMOUNT> in the given page
    /// lines. This mirrors the C# NPCSegment.ReplaceValue behaviour for a
    /// subset of placeholders that are currently supported by the Rust
    /// server.
    fn expand_npc_placeholders(&self, lines: Vec<String>, npc_name: Option<&str>) -> Vec<String> {
        if !lines.iter().any(|line|line.contains("<$")) {
            return lines;
        }

        // First check which placeholders are actually present to avoid
        // unnecessary DB/world lookups.
        let need_username = lines.iter().any(|l| l.contains("<$USERNAME>"));
        let need_level = lines.iter().any(|l| l.contains("<$LEVEL>"));
        let need_class = lines.iter().any(|l| l.contains("<$CLASS>"));
        let need_map = lines.iter().any(|l| l.contains("<$MAP>"));
        let need_x = lines.iter().any(|l| l.contains("<$X_COORD>"));
        let need_y = lines.iter().any(|l| l.contains("<$Y_COORD>"));
        let need_hp = lines.iter().any(|l| l.contains("<$HP>"));
        let need_maxhp = lines.iter().any(|l| l.contains("<$MAXHP>"));
        let need_mp = lines.iter().any(|l| l.contains("<$MP>"));
        let need_maxmp = lines.iter().any(|l| l.contains("<$MAXMP>"));
        let need_gold = lines.iter().any(|l| l.contains("<$GAMEGOLD>"));
        let need_credit = lines.iter().any(|l| l.contains("<$CREDIT>"));
        let need_pk = lines.iter().any(|l| l.contains("<$PKPOINT>"));
        let need_date = lines.iter().any(|l| l.contains("<$DATE>"));
        let need_usercount = lines.iter().any(|l| l.contains("<$USERCOUNT>"));
        let need_parcel = lines.iter().any(|l| l.contains("<$PARCELAMOUNT>"));
        let need_npcname = lines.iter().any(|l| l.contains("<$NPCNAME>"));
        let need_roll_result = lines.iter().any(|l| l.contains("<$ROLLRESULT>"));

        // Equipment slot placeholders.
        let need_armour = lines.iter().any(|l| l.contains("<$ARMOUR>"));
        let need_weapon = lines.iter().any(|l| l.contains("<$WEAPON>"));
        let need_ring_l = lines.iter().any(|l| l.contains("<$RING_L>"));
        let need_ring_r = lines.iter().any(|l| l.contains("<$RING_R>"));
        let need_bracelet_l = lines.iter().any(|l| l.contains("<$BRACELET_L>"));
        let need_bracelet_r = lines.iter().any(|l| l.contains("<$BRACELET_R>"));
        let need_necklace = lines.iter().any(|l| l.contains("<$NECKLACE>"));
        let need_belt = lines.iter().any(|l| l.contains("<$BELT>"));
        let need_boots = lines.iter().any(|l| l.contains("<$BOOTS>"));
        let need_helmet = lines.iter().any(|l| l.contains("<$HELMET>"));
        let need_amulet = lines.iter().any(|l| l.contains("<$AMULET>"));
        let need_stone = lines.iter().any(|l| l.contains("<$STONE>"));
        let need_torch = lines.iter().any(|l| l.contains("<$TORCH>"));
        let need_mount = lines.iter().any(|l| l.contains("<$MOUNT>"));
        let need_mount_loyalty = lines.iter().any(|l| l.contains("<$MOUNTLOYALTY>"));

        // Guild / guild war placeholders.
        let need_guild_war_time = lines.iter().any(|l| l.contains("<$GUILDWARTIME>"));
        let need_guild_war_fee = lines.iter().any(|l| l.contains("<$GUILDWARFEE>"));
        let need_guild_name = lines.iter().any(|l| l.contains("<$GUILDNAME>"));
        let need_agit_guild_name = lines.iter().any(|l| l.contains("<$AGITGUILDNAME>"));
        let need_guild_rental_days_left =
            lines.iter().any(|l| l.contains("<$GUILDGTRENTALDAYSLEFT>"));
        let need_guild_extend_fee =
            lines.iter().any(|l| l.contains("<$GUILDEXTENDFEE>"));
        let need_guild_rent_fee =
            lines.iter().any(|l| l.contains("<$GUILDRENTFEE>"));

        // Character summary based values: USERNAME, LEVEL, CLASS.
        let mut username: Option<String> = None;
        let mut level: Option<String> = None;
        let mut class_name: Option<String> = None;
        if need_username || need_level || need_class {
            if let Some(char_idx) = self.current_char_index {
                if let Some(ch) = self.characters.iter().find(|c| c.index == char_idx) {
                    if need_username {
                        username = Some(ch.name.clone());
                    }
                    if need_level {
                        level = Some(ch.level.to_string());
                    }
                    if need_class {
                        let cname = match ch.class {
                            0 => "Warrior",
                            1 => "Wizard",
                            2 => "Taoist",
                            3 => "Assassin",
                            _ => "Unknown",
                        };
                        class_name = Some(cname.to_string());
                    }
                }
            }
        }

        // Map/position placeholders.
        let mut map_name: Option<String> = None;
        let mut x_str: Option<String> = None;
        let mut y_str: Option<String> = None;
        if need_map || need_x || need_y {
            if need_map {
                if let Some(info) = self
                    .world_db
                    .map_infos
                    .iter()
                    .find(|m| m.index == self.current_map_index)
                {
                    map_name = Some(info.file_name.clone());
                }
            }
            if need_x {
                x_str = Some(self.current_x.to_string());
            }
            if need_y {
                y_str = Some(self.current_y.to_string());
            }
        }

        // HP/MP from the world PlayerState.
        let mut hp_str: Option<String> = None;
        let mut maxhp_str: Option<String> = None;
        let mut mp_str: Option<String> = None;
        let mut maxmp_str: Option<String> = None;
        if need_hp || need_maxhp || need_mp || need_maxmp {
            let world = self.world.lock().unwrap();
            if need_hp || need_mp {
                if let Some((hp, mp)) = world.player_current_hp_mp(self.session_id) {
                    if need_hp {
                        hp_str = Some(hp.to_string());
                    }
                    if need_mp {
                        mp_str = Some(mp.to_string());
                    }
                }
            }
            if need_maxhp || need_maxmp {
                if let Some((max_hp, max_mp)) = world.player_max_hp_mp(self.session_id) {
                    if need_maxhp {
                        maxhp_str = Some(max_hp.to_string());
                    }
                    if need_maxmp {
                        maxmp_str = Some(max_mp.to_string());
                    }
                }
            }
        }

        // Account-level stats (gold/credit) from CharacterStats.
        let mut gold_str: Option<String> = None;
        let mut credit_str: Option<String> = None;
        if (need_gold || need_credit) && self.current_stats.is_some() {
            if let Some(stats) = &self.current_stats {
                if need_gold {
                    gold_str = Some(stats.gold.to_string());
                }
                if need_credit {
                    credit_str = Some(stats.credit.to_string());
                }
            }
        }

        // PK points from world PlayerState; if not available defaults to 0.
        let mut pk_str: Option<String> = None;
        if need_pk {
            let world = self.world.lock().unwrap();
            let pk = world.player_pk_points(self.session_id).unwrap_or(0);
            pk_str = Some(pk.to_string());
        }

        // Date and usercount are global, independent of character.
        let mut date_str: Option<String> = None;
        if need_date {
            let now = chrono::Local::now();
            date_str = Some(now.format("%Y-%m-%d").to_string());
        }

        let mut usercount_str: Option<String> = None;
        if need_usercount {
            let summaries = self.player_summaries.lock().unwrap();
            usercount_str = Some(summaries.len().to_string());
        }

        // Parcel amount from stored mail, mirroring GetMailAwaitingCollectionAmount.
        let mut parcel_str: Option<String> = None;
        if need_parcel {
            if let (Some(ref account_id), Some(char_idx)) =
                (self.account_id.as_ref(), self.current_char_index)
            {
                if let Ok(mails) = self.store.load_character_mail(account_id, char_idx) {
                    let count = mails.iter().filter(|m| !m.collected).count();
                    parcel_str = Some(count.to_string());
                }
            }
        }

        // NPC name from the provided hint, with underscores replaced by spaces
        // to match C# NPCNAME behaviour.
        let npc_name_str: Option<String> = if need_npcname {
            npc_name.map(|n| n.replace('_', " "))
        } else {
            None
        };

        let mut roll_result_str: Option<String> = None;
        if need_roll_result {
            let world = self.world.lock().unwrap();
            let val = world.get_player_npc_data(self.session_id, "NPCRollResult");
            roll_result_str = Some(val.unwrap_or_else(|| "Not Rolled".to_string()));
        }

        // Equipment-slot placeholders: look up the current equipment from the
        // world and then resolve the ItemInfoData name as a FriendlyName.
        let mut armour_str: Option<String> = None;
        let mut weapon_str: Option<String> = None;
        let mut ring_l_str: Option<String> = None;
        let mut ring_r_str: Option<String> = None;
        let mut bracelet_l_str: Option<String> = None;
        let mut bracelet_r_str: Option<String> = None;
        let mut necklace_str: Option<String> = None;
        let mut belt_str: Option<String> = None;
        let mut boots_str: Option<String> = None;
        let mut helmet_str: Option<String> = None;
        let mut amulet_str: Option<String> = None;
        let mut stone_str: Option<String> = None;
        let mut torch_str: Option<String> = None;
        let mut mount_str: Option<String> = None;
        let mut mount_loyalty_str: Option<String> = None;

        if need_armour
            || need_weapon
            || need_ring_l
            || need_ring_r
            || need_bracelet_l
            || need_bracelet_r
            || need_necklace
            || need_belt
            || need_boots
            || need_helmet
            || need_amulet
            || need_stone
            || need_torch
            || need_mount
            || need_mount_loyalty
        {
            let world = self.world.lock().unwrap();
            if let Some((_, equipment)) = world.player_items(self.session_id) {
                let slot_name = |slot: usize, empty: &str| -> String {
                    if let Some(item) = equipment.slots.get(slot).and_then(|s| s.as_ref()) {
                        if let Some(info) = self.world_db.item_infos.iter().find(|i| i.index == item.item_index) {
                            return display(Kind::Item,info.index,&info.name).into();
                        }
                    }
                    empty.to_string()
                };

                if need_armour {
                    armour_str = Some(slot_name(1, "未装备"));
                }
                if need_weapon {
                    weapon_str = Some(slot_name(0, "未装备"));
                }
                if need_ring_l {
                    ring_l_str = Some(slot_name(7, "未装备"));
                }
                if need_ring_r {
                    ring_r_str = Some(slot_name(8, "未装备"));
                }
                if need_bracelet_l {
                    bracelet_l_str = Some(slot_name(5, "未装备"));
                }
                if need_bracelet_r {
                    bracelet_r_str = Some(slot_name(6, "未装备"));
                }
                if need_necklace {
                    necklace_str = Some(slot_name(4, "未装备"));
                }
                if need_belt {
                    belt_str = Some(slot_name(10, "未装备"));
                }
                if need_boots {
                    boots_str = Some(slot_name(11, "未装备"));
                }
                if need_helmet {
                    helmet_str = Some(slot_name(2, "未装备"));
                }
                if need_amulet {
                    amulet_str = Some(slot_name(9, "未装备"));
                }
                if need_stone {
                    stone_str = Some(slot_name(12, "未装备"));
                }
                if need_torch {
                    torch_str = Some(slot_name(3, "未装备"));
                }
                if need_mount {
                    mount_str = Some(slot_name(13, "未装备"));
                }
                if need_mount_loyalty {
                    if let Some(item) = equipment.slots.get(13).and_then(|s| s.as_ref()) {
                        mount_loyalty_str =
                            Some(format!("{} ({})", item.current_dura, item.max_dura));
                    } else {
                        mount_loyalty_str = Some("No Mount".to_string());
                    }
                }
            }
        }

        // Guild-related placeholders.
        let mut guild_war_time_str: Option<String> = None;
        let mut guild_war_fee_str: Option<String> = None;
        let mut guild_name_str: Option<String> = None;
        let mut agit_guild_name_str: Option<String> = None;
        let mut guild_rental_days_left_str: Option<String> = None;
        let mut guild_extend_fee_str: Option<String> = None;
        let mut guild_rent_fee_str: Option<String> = None;

        if need_guild_war_time || need_guild_war_fee {
            let cfg = world::configs::guild_settings();
            if need_guild_war_time {
                guild_war_time_str = Some(cfg.war_time.to_string());
            }
            if need_guild_war_fee {
                guild_war_fee_str = Some(cfg.war_cost.to_string());
            }
        }

        // Global GT rent fee does not depend on the player's guild state.
        if need_guild_rent_fee {
            let scfg = crate::world::configs::setup_config::setup_config();
            guild_rent_fee_str = Some(scfg.game.buy_gt_gold.to_string());
        }

        if need_guild_name
            || need_agit_guild_name
            || need_guild_rental_days_left
            || need_guild_extend_fee
        {
            let world = self.world.lock().unwrap();
            let player_guild = world
                .player_guild_name(self.session_id)
                .unwrap_or_default();

            if need_guild_name {
                if player_guild.is_empty() {
                    guild_name_str = Some("No Guild".to_string());
                } else {
                    guild_name_str = Some(format!("{} Guild", player_guild));
                }
            }

            if need_agit_guild_name {
                if player_guild.is_empty() {
                    agit_guild_name_str = Some("NO GUILD".to_string());
                } else {
                    agit_guild_name_str = Some(player_guild.clone());
                }
            }

            if need_guild_rental_days_left {
                if player_guild.is_empty() {
                    guild_rental_days_left_str = Some("0".to_string());
                } else if let Some(guild) = world.get_guild_info_by_name(&player_guild) {
                    let now_ticks = Self::unix_ms_to_dotnet_binary(Self::now_millis());
                    const TICKS_PER_DAY: i64 = 24 * 60 * 60 * 10_000_000;
                    let delta = guild.gt_rent_ticks - now_ticks;
                    let days = if TICKS_PER_DAY > 0 {
                        delta / TICKS_PER_DAY
                    } else {
                        0
                    };
                    guild_rental_days_left_str = Some(days.to_string());
                } else {
                    guild_rental_days_left_str = Some("0".to_string());
                }
            }

            if need_guild_extend_fee {
                if player_guild.is_empty() {
                    guild_extend_fee_str = Some("None".to_string());
                } else if let Some(guild) = world.get_guild_info_by_name(&player_guild) {
                    let now_ticks = Self::unix_ms_to_dotnet_binary(Self::now_millis());
                    if guild.has_gt(now_ticks) {
                        // Convert stored .NET ticks into a human-readable local
                        // date/time string, approximating C# GTRent.ToString().
                        let rent_ms = Self::dotnet_binary_to_unix_ms(guild.gt_rent_ticks);
                        let expire_str = if rent_ms <= 0 {
                            "Never".to_string()
                        } else if let Some(dt_utc) =
                            chrono::DateTime::<chrono::Utc>::from_timestamp_millis(rent_ms)
                        {
                            let dt_local: chrono::DateTime<chrono::Local> =
                                dt_utc.with_timezone(&chrono::Local);
                            dt_local.format("%Y-%m-%d %H:%M:%S").to_string()
                        } else {
                            rent_ms.to_string()
                        };

                        let scfg = crate::world::configs::setup_config::setup_config();
                        guild_extend_fee_str = Some(format!(
                            "Expire On: {} ,Extend fee: {}",
                            expire_str, scfg.game.extend_gt_gold,
                        ));
                    } else {
                        guild_extend_fee_str = Some("None".to_string());
                    }
                } else {
                    guild_extend_fee_str = Some("None".to_string());
                }
            }
        }

        // Apply replacements line by line.
        let mut out_lines = Vec::with_capacity(lines.len());
        for mut line in lines {
            if let Some(ref v) = username {
                if line.contains("<$USERNAME>") {
                    line = line.replace("<$USERNAME>", v);
                }
            }
            if let Some(ref v) = level {
                if line.contains("<$LEVEL>") {
                    line = line.replace("<$LEVEL>", v);
                }
            }
            if let Some(ref v) = class_name {
                if line.contains("<$CLASS>") {
                    line = line.replace("<$CLASS>", v);
                }
            }
            if let Some(ref v) = map_name {
                if line.contains("<$MAP>") {
                    line = line.replace("<$MAP>", v);
                }
            }
            if let Some(ref v) = x_str {
                if line.contains("<$X_COORD>") {
                    line = line.replace("<$X_COORD>", v);
                }
            }
            if let Some(ref v) = y_str {
                if line.contains("<$Y_COORD>") {
                    line = line.replace("<$Y_COORD>", v);
                }
            }
            if let Some(ref v) = hp_str {
                if line.contains("<$HP>") {
                    line = line.replace("<$HP>", v);
                }
            }
            if let Some(ref v) = maxhp_str {
                if line.contains("<$MAXHP>") {
                    line = line.replace("<$MAXHP>", v);
                }
            }
            if let Some(ref v) = mp_str {
                if line.contains("<$MP>") {
                    line = line.replace("<$MP>", v);
                }
            }
            if let Some(ref v) = maxmp_str {
                if line.contains("<$MAXMP>") {
                    line = line.replace("<$MAXMP>", v);
                }
            }
            if let Some(ref v) = gold_str {
                if line.contains("<$GAMEGOLD>") {
                    line = line.replace("<$GAMEGOLD>", v);
                }
            }
            if let Some(ref v) = credit_str {
                if line.contains("<$CREDIT>") {
                    line = line.replace("<$CREDIT>", v);
                }
            }
            if let Some(ref v) = pk_str {
                if line.contains("<$PKPOINT>") {
                    line = line.replace("<$PKPOINT>", v);
                }
            }
            if let Some(ref v) = date_str {
                if line.contains("<$DATE>") {
                    line = line.replace("<$DATE>", v);
                }
            }
            if let Some(ref v) = usercount_str {
                if line.contains("<$USERCOUNT>") {
                    line = line.replace("<$USERCOUNT>", v);
                }
            }
            if let Some(ref v) = parcel_str {
                if line.contains("<$PARCELAMOUNT>") {
                    line = line.replace("<$PARCELAMOUNT>", v);
                }
            }
            if let Some(ref v) = npc_name_str {
                if line.contains("<$NPCNAME>") {
                    line = line.replace("<$NPCNAME>", v);
                }
            }

            if let Some(ref v) = roll_result_str {
                if line.contains("<$ROLLRESULT>") {
                    line = line.replace("<$ROLLRESULT>", v);
                }
            }

            if let Some(ref v) = guild_war_time_str {
                if line.contains("<$GUILDWARTIME>") {
                    line = line.replace("<$GUILDWARTIME>", v);
                }
            }
            if let Some(ref v) = guild_war_fee_str {
                if line.contains("<$GUILDWARFEE>") {
                    line = line.replace("<$GUILDWARFEE>", v);
                }
            }
            if let Some(ref v) = guild_name_str {
                if line.contains("<$GUILDNAME>") {
                    line = line.replace("<$GUILDNAME>", v);
                }
            }
            if let Some(ref v) = agit_guild_name_str {
                if line.contains("<$AGITGUILDNAME>") {
                    line = line.replace("<$AGITGUILDNAME>", v);
                }
            }
            if let Some(ref v) = guild_rental_days_left_str {
                if line.contains("<$GUILDGTRENTALDAYSLEFT>") {
                    line = line.replace("<$GUILDGTRENTALDAYSLEFT>", v);
                }
            }

            if let Some(ref v) = guild_extend_fee_str {
                if line.contains("<$GUILDEXTENDFEE>") {
                    line = line.replace("<$GUILDEXTENDFEE>", v);
                }
            }

            if let Some(ref v) = guild_rent_fee_str {
                if line.contains("<$GUILDRENTFEE>") {
                    line = line.replace("<$GUILDRENTFEE>", v);
                }
            }

            if let Some(ref v) = armour_str {
                if line.contains("<$ARMOUR>") {
                    line = line.replace("<$ARMOUR>", v);
                }
            }
            if let Some(ref v) = weapon_str {
                if line.contains("<$WEAPON>") {
                    line = line.replace("<$WEAPON>", v);
                }
            }
            if let Some(ref v) = ring_l_str {
                if line.contains("<$RING_L>") {
                    line = line.replace("<$RING_L>", v);
                }
            }
            if let Some(ref v) = ring_r_str {
                if line.contains("<$RING_R>") {
                    line = line.replace("<$RING_R>", v);
                }
            }
            if let Some(ref v) = bracelet_l_str {
                if line.contains("<$BRACELET_L>") {
                    line = line.replace("<$BRACELET_L>", v);
                }
            }
            if let Some(ref v) = bracelet_r_str {
                if line.contains("<$BRACELET_R>") {
                    line = line.replace("<$BRACELET_R>", v);
                }
            }
            if let Some(ref v) = necklace_str {
                if line.contains("<$NECKLACE>") {
                    line = line.replace("<$NECKLACE>", v);
                }
            }
            if let Some(ref v) = belt_str {
                if line.contains("<$BELT>") {
                    line = line.replace("<$BELT>", v);
                }
            }
            if let Some(ref v) = boots_str {
                if line.contains("<$BOOTS>") {
                    line = line.replace("<$BOOTS>", v);
                }
            }
            if let Some(ref v) = helmet_str {
                if line.contains("<$HELMET>") {
                    line = line.replace("<$HELMET>", v);
                }
            }
            if let Some(ref v) = amulet_str {
                if line.contains("<$AMULET>") {
                    line = line.replace("<$AMULET>", v);
                }
            }
            if let Some(ref v) = stone_str {
                if line.contains("<$STONE>") {
                    line = line.replace("<$STONE>", v);
                }
            }
            if let Some(ref v) = torch_str {
                if line.contains("<$TORCH>") {
                    line = line.replace("<$TORCH>", v);
                }
            }
            if let Some(ref v) = mount_str {
                if line.contains("<$MOUNT>") {
                    line = line.replace("<$MOUNT>", v);
                }
            }

            if let Some(ref v) = mount_loyalty_str {
                if line.contains("<$MOUNTLOYALTY>") {
                    line = line.replace("<$MOUNTLOYALTY>", v);
                }
            }

            out_lines.push(line);
        }

        out_lines
    }

    /// Build the raw goods_bytes payload for an SNpcGoods packet, mirroring the
    /// C# ServerPackets.NPCGoods.WritePacket layout:
    ///   count (i32)
    ///   repeated UserItem.Save(writer) blobs
    ///   Rate (f32)
    ///   Type (PanelType as byte)
    ///   HideAddedStats (bool)
    pub(crate) fn build_npc_goods_bytes(
        goods: &[UserItemData],
        rate: f32,
        panel_type: u8,
        hide_added_stats: bool,
    ) -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();

        write_i32_le(&mut buf, goods.len() as i32)?;
        for item in goods {
            item.encode(&mut buf)?;
        }

        write_f32_le(&mut buf, rate)?;
        buf.push(panel_type);
        write_bool(&mut buf, hide_added_stats)?;

        Ok(buf)
    }

    /// Build a minimal UserItemData for a shop item from ItemInfoData, mimicking
    /// the core behaviour of C# Envir.CreateShopItem.
    pub(crate) fn make_shop_user_item(
        info: &ItemInfoData,
        unique_id: u64,
        count: u16,
    ) -> UserItemData {
        UserItemData {
            unique_id,
            item_index: info.index,
            current_dura: info.durability,
            max_dura: info.durability,
            count,
            soul_bound_id: 0,
            identified: !info.need_identify,
            cursed: false,
            slots: Vec::new(),
            gem_count: 0,
            added_stats: StatsMap { entries: Vec::new() },
            awake: AwakeData {
                awake_type: 0,
                values: Vec::new(),
            },
            refined_value: 0,
            refine_added: 0,
            refine_success_chance: 0,
            wedding_ring: 0,
            expire_info: None,
            rental_information: None,
            is_shop_item: true,
            sealed_info: None,
            gm_made: false,
        }
    }

    pub(crate) fn handle_call_npc(&mut self, msg: CCallNPC, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // Mirror C# MirConnection.CallNPC: if the key is unreasonably long,
        // treat it as a malformed packet and disconnect with reason=2.
        if msg.key.encode_utf16().count() > 30 {
            let pkt = SDisconnect { reason: 2 };
            let raw = pkt.encode();
            out.push(Self::encode_raw(raw));
            self.closing = true;
            return;
        }

        // 1.76 无脚本卷轴。禁止使用固定对象号直接进入系统脚本的传送标签。
        let Some(npc_id)=super::npc_index_from_object_id(msg.object_id) else{return};
        let key=Self::normalize_npc_key(&msg.key);
        if super::classic::blocked_command(&key){return}
        let db=self.world_db.clone();
        let Some(npc)=db.get_npc_info(npc_id) else{return};
        if !self.known_npcs.contains(&npc_id) || !self.in_npc_range(npc){
            self.close_forge_page(out);
            self.clear_npc();
            return;
        }
        if matches!(key.as_str(),"@EXIT"|"@CLOSE") {
            self.close_forge_page(out);
            self.clear_npc();
            if let Ok(raw)=(SNpcResponse{page:Vec::new()}).encode() {out.push(Self::encode_raw(raw));}
            return;
        }
        if key!="@MAIN" && !(self.open_npc.as_ref().is_some_and(|(id,_)|*id==npc_id)
            && self.npc_links.contains(&key)) {
            return;
        }
        self.close_forge_page(out);
        self.clear_npc();
        let Some(book)=self.npc_book(npc) else{
            self.send_system_chat("人物对话暂时不可用",out);
            return;
        };
        let (Some(account),Some(index),Some(stats))=(self.account_id.as_ref(),self.current_char_index,self.current_stats.as_ref()) else{return};
        let Ok(gold)=u32::try_from(stats.gold) else{return};
        let result=self.world.lock().unwrap().npc_action(self.session_id,&book,&key,gold,|p,journal,balance|{
            if p.character_index!=index{return Err(io::Error::new(io::ErrorKind::InvalidInput,"角色已切换").into())}
            let mut assets=CharacterAssets::snapshot(account.clone(),stats.clone(),p);
            assets.stats.gold=i64::from(balance);
            self.store.save_progress(&assets,p.level,journal)
        });
        let world::npc_script::Outcome{mut response,events,balance}=match result{
            Ok(ok)=>ok,
            Err(reason)=>{self.send_system_chat(reason,out);return}
        };
        if let Some(stats)=&mut self.current_stats{stats.gold=i64::from(balance)}
        if response.fee!=0 {
            if let Ok(raw)=(SLoseGold{gold:response.fee}).encode(){out.push(Self::encode_raw(raw));}
        }
        if response.destination.is_some(){
            self.handle_world_events(events,out);
            self.update_visibility(out);
            return;
        }
        if let Some((_,_,amount))=&response.exchange{
            self.refresh_bag(out);
            if let Ok(raw)=(SGainedGold{gold:*amount}).encode(){out.push(Self::encode_raw(raw));}
        }
        if !response.flags.is_empty(){self.flush_quest_updates(out);}
        self.siege_page(npc,&key,&mut response,out);
        let (page,links)=book.visible_page(&response,db.as_ref());
        self.npc_links=links;
        let page=self.expand_npc_placeholders(page,Some(display(Kind::Npc,npc.index,&npc.name)));
        if let Ok(raw)=(SNpcResponse{page}).encode(){
            if raw.payload.len()>65531 {self.clear_npc();return}
            out.push(Self::encode_raw(raw));
        }else{return}
        // 被拒的服务页仍允许“返回”，但不授予服务权限。
        if response.denied{
            self.open_npc=Some((npc_id,String::new()));
        } else if let Err(error)=self.npc_service(npc,&response.key,&book,out){
            self.close_forge_page(out);
            self.clear_npc();
            tracing::warn!(?error,npc_id,"NPC 服务加载失败");
            self.send_system_chat("服务暂时不可用",out);
        }
    }

    pub(crate) fn handle_replace_wed_ring(&mut self, msg: CReplaceWedRing, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // Check if player is dead
        let is_dead = {
            let world = self.world.lock().unwrap();
            world
                .player_current_hp_mp(self.session_id)
                .map(|(hp, _)| hp <= 0)
                .unwrap_or(true)
        };

        if is_dead {
            return;
        }

        // TODO: Check if NPC page is @REPLACEWEDRING (need to track current NPC page)
        // For now, we'll skip this check and allow the operation if other conditions are met

        // Get player equipment and inventory
        let (mut inv, mut eq) = {
            let world = self.world.lock().unwrap();
            world
                .player_items(self.session_id)
                .unwrap_or((
                    crystal_server_core::item::Inventory::new_default(),
                    crystal_server_core::item::Equipment::new_default(),
                ))
        };

        // Check if player is wearing a ring in RingL slot (index 7)
        const RING_L_SLOT: usize = 7;
        let current_ring = match eq.slots.get(RING_L_SLOT).and_then(|s| s.as_ref()) {
            Some(ring) => ring.clone(),
            None => {
                self.send_system_chat("您没有佩戴戒指。", out);
                return;
            }
        };

        // Check if current ring is a wedding ring
        if current_ring.wedding_ring == -1 {
            self.send_system_chat("您没有佩戴婚戒。", out);
            return;
        }

        // Find new ring in inventory
        let new_ring_index = match inv.slots.iter().position(|s| {
            s.as_ref().map(|i| i.unique_id == msg.unique_id).unwrap_or(false)
        }) {
            Some(idx) => idx,
            None => {
                self.send_system_chat("背包中未找到该物品。", out);
                return;
            }
        };

        let new_ring = match inv.slots[new_ring_index].as_ref() {
            Some(ring) => ring.clone(),
            None => return,
        };

        // Get item info for validation
        let new_ring_info = match WorldProvider::get_item_info(&*self.world_db, new_ring.item_index) {
            Some(info) => info,
            None => return,
        };

        // Validate new ring is a Ring type (ItemType.Ring = 3)
        if new_ring_info.item_type != 3 {
            self.send_system_chat("您不能使用此物品替换婚戒。", out);
            return;
        }

        // Check if new ring can be equipped (use equip_item_for_player to validate, but don't actually equip yet)
        // We'll validate by trying to get item info and check requirements
        let can_equip = {
            let world = self.world.lock().unwrap();
            // Get item from inventory to validate
            let item = match inv.slots[new_ring_index].as_ref() {
                Some(i) => i,
                None => return,
            };
            
            // Basic validation: check if it's a ring and can be equipped
            // The actual equip validation will be done by can_equip_item_for_player
            // For now, we'll do a simplified check
            let info = match WorldProvider::get_item_info(&*self.world_db, item.item_index) {
                Some(i) => i,
                None => return,
            };
            
            // Check item type is Ring (3)
            info.item_type == 3
        };
        
        if !can_equip {
            self.send_system_chat("您无法装备此物品。", out);
            return;
        }

        // Check bind flag: NoWeddingRing (need to check ItemInfoData.bind flags)
        // In C#, this is BindMode.NoWeddingRing, which is typically 0x0080
        const BIND_NO_WEDDING_RING: i16 = 0x0080;
        if (new_ring_info.bind & BIND_NO_WEDDING_RING) != 0 {
            self.send_system_chat("您不能使用此类型的戒指。", out);
            return;
        }

        // Calculate cost: (RequiredAmount * 10) * ReplaceWedRingCost (default 125)
        const REPLACE_WED_RING_COST: u32 = 125;
        let required_amount = new_ring_info.required_amount as u32;
        let cost = required_amount * 10 * REPLACE_WED_RING_COST;

        // Check if player has enough gold
        let stats = match self.current_stats.clone() {
            Some(s) => s,
            None => return,
        };

        if stats.gold < cost as i64 {
            self.send_system_chat("金币不足，无法替换婚戒。", out);
            return;
        }

        // Get player's married status (character index of spouse)
        // For now, we'll use the current ring's wedding_ring value as the married status
        // In a full implementation, this should come from player's marriage data
        let married = current_ring.wedding_ring;

        // Deduct gold
        let mut new_stats = stats.clone();
        new_stats.gold = new_stats.gold.saturating_sub(cost as i64);

        if let (Some(ref account_id), Some(char_idx)) =
            (self.account_id.as_ref(), self.current_char_index)
        {
            let _ = self
                .store
                .save_character_stats(account_id, char_idx, &new_stats);
        }

        self.current_stats = Some(new_stats);

        // Prepare new ring with wedding ring property
        let mut new_ring_with_wedding = new_ring.clone();
        new_ring_with_wedding.wedding_ring = married;

        // Prepare old ring without wedding ring property
        let mut old_ring_without_wedding = current_ring.clone();
        old_ring_without_wedding.wedding_ring = -1;

        // Swap rings: new ring to equipment, old ring to inventory
        eq.slots[RING_L_SLOT] = Some(new_ring_with_wedding.clone());
        inv.slots[new_ring_index] = Some(old_ring_without_wedding.clone());

        // Update world
        {
            let mut world = self.world.lock().unwrap();
            world.set_player_items(self.session_id, inv.clone(), eq.clone());
            world.recalc_player_equipment_stats(self.session_id);
        }

        // Send SLoseGold
        use crystal_shared_proto::user::status::SLoseGold;
        let lose_gold = SLoseGold { gold: cost };
        if let Ok(raw) = lose_gold.encode() {
            out.push(Self::encode_raw(raw));
        }

        // Send SEquipItem
        use crystal_shared_proto::item::SEquipItem;
        let equip_item = SEquipItem {
            grid: 1, // Inventory
            unique_id: new_ring_with_wedding.unique_id,
            to: RING_L_SLOT as i32,
            success: true,
        };
        if let Ok(raw) = equip_item.encode() {
            out.push(Self::encode_raw(raw));
        }

        // Send SRefreshItem for both rings
        use crystal_shared_proto::item::SRefreshItem;
        if let Ok(refresh_old) = SRefreshItem::from_user_item(&old_ring_without_wedding) {
            if let Ok(raw) = refresh_old.encode() {
                out.push(Self::encode_raw(raw));
            }
        }

        if let Ok(refresh_new) = SRefreshItem::from_user_item(&new_ring_with_wedding) {
            if let Ok(raw) = refresh_new.encode() {
                out.push(Self::encode_raw(raw));
            }
        }
    }
}
