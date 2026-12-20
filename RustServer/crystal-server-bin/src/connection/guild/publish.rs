//! 名单、公告、金币只发给所属行会。附近其他玩家只能看到头顶行会名称。
use super::{packets, LoginConnection};
use crystal_server_core::world::{guild::Receipt, RuntimeDatabase, SessionId, World};
use crystal_shared_proto::{guild::SGuildStorageGoldChange, scene::SObjectGuildNameChanged};

impl LoginConnection {
    pub(in crate::connection) fn publish_siege_funds(
        &self,
        world: &World<RuntimeDatabase>,
        guild: &crystal_server_core::guild::GuildInfo,
        amount: u32,
        out: &mut Vec<Vec<u8>>,
    ) {
        let sessions = world.guild_sessions(&guild.name);
        if let Some(raw) = packets::encode(
            SGuildStorageGoldChange {
                change_type: 3,
                amount,
                name: "沙巴克".into(),
            }
            .encode(),
        ) {
            self.guild_broadcast(&sessions, raw, out);
        }
        for sid in sessions {
            if let Some(rank) = world.player_name(sid).and_then(|name| guild.rank_of(&name)) {
                if let Some(raw) = packets::status(Some((guild, rank))) {
                    self.guild_broadcast(&[sid], raw, out);
                }
            }
        }
    }

    pub(in crate::connection) fn guild_broadcast(
        &self,
        sessions: &[SessionId],
        raw: Vec<u8>,
        out: &mut Vec<Vec<u8>>,
    ) {
        let mut boxes = self.outboxes.lock().unwrap();
        for &sid in sessions {
            if sid == self.session_id {
                out.push(raw.clone());
            } else {
                boxes.entry(sid).or_default().push(raw.clone());
            }
        }
    }

    /// 进入世界时给本人补发当前职务、资金、公告和战争，其他人只更新在线标记。
    pub(in crate::connection) fn guild_presence(
        &self,
        name: &str,
        joined: bool,
        out: &mut Vec<Vec<u8>>,
    ) {
        if name.is_empty() {
            return;
        }
        let world = self.world.lock().unwrap();
        let Some(g) = world.guild_snapshot(name) else {
            return;
        };
        if joined {
            let Some(actor) = world.player_name(self.session_id) else {
                return;
            };
            let Some(rank) = g.rank_of(&actor) else {
                return;
            };
            out.extend(packets::status(Some((&g, rank))));
            out.extend(packets::notice(&g));
            let wars = world.active_wars(name);
            if !wars.is_empty() {
                out.extend(packets::encode(crate::tick::player_colour(
                    &world,
                    self.session_id,
                    self.session_id,
                )));
            }
            for (enemy, remaining) in wars {
                out.extend(packets::chat(format!(
                    "正与 {enemy} 交战，剩余 {remaining} 分钟。"
                )));
            }
        }
        if let Some(raw) = packets::roster(&g) {
            self.guild_broadcast(&world.guild_sessions(name), raw, out);
        }
    }

    pub(super) fn publish_guild(
        &self,
        world: &World<RuntimeDatabase>,
        receipt: &Receipt,
        out: &mut Vec<Vec<u8>>,
    ) {
        let name = &receipt.guild.name;
        let sessions = world.guild_sessions(name);
        if let Some((change_type, amount)) = receipt.gold {
            if let Some(raw) = packets::encode(
                SGuildStorageGoldChange {
                    change_type,
                    amount,
                    name: receipt.actor.clone(),
                }
                .encode(),
            ) {
                self.guild_broadcast(&sessions, raw, out);
            }
        }
        if receipt.members {
            let mut summaries = self.player_summaries.lock().unwrap();
            let mut updates = Vec::new();
            for (&sid, visual) in summaries.iter_mut() {
                let Some(rank) = receipt.guild.rank_of(&visual.name) else {
                    if visual.guild_name == *name
                        && receipt
                            .previous
                            .iter()
                            .any(|old| old.eq_ignore_ascii_case(&visual.name))
                    {
                        visual.guild_name.clear();
                        visual.guild_rank_name.clear();
                        updates.push((sid, String::new()));
                    }
                    continue;
                };
                if visual.guild_name != *name {
                    visual.guild_name.clone_from(name);
                    updates.push((sid, name.clone()));
                }
                visual.guild_rank_name.clone_from(&rank.name);
            }
            drop(summaries);
            for (sid, guild_name) in updates {
                if guild_name.is_empty() {
                    if let Some(raw) = packets::status(None) {
                        self.guild_broadcast(&[sid], raw, out);
                    }
                }
                let Some((map, x, y, _)) = world.player_position(sid) else {
                    continue;
                };
                let viewers = world.sessions_in_range_for_map(map, x, y, Self::DATA_RANGE);
                if let Some(raw) = packets::encode(
                    SObjectGuildNameChanged {
                        object_id: sid,
                        guild_name,
                    }
                    .encode(),
                ) {
                    self.guild_broadcast(&viewers, raw, out);
                }
            }
        }
        if let Some(g) = world.guild_snapshot(name) {
            for rank in &g.ranks {
                let players = rank
                    .members
                    .iter()
                    .filter(|m| m.online)
                    .filter_map(|m| world.find_session_by_name(&m.name))
                    .collect::<Vec<_>>();
                if !players.is_empty() {
                    if let Some(raw) = packets::status(Some((&g, rank))) {
                        self.guild_broadcast(&players, raw, out);
                    }
                }
            }
            if receipt.members || receipt.gold.is_none() {
                if let Some(raw) = packets::notice(&g) {
                    self.guild_broadcast(&sessions, raw, out);
                }
            }
            if receipt.members {
                if let Some(raw) = packets::roster(&g) {
                    self.guild_broadcast(&sessions, raw, out);
                }
            }
        }
        if let Some(raw) = receipt.news.clone().and_then(packets::chat) {
            if let Some(enemy) = receipt.enemy.as_ref() {
                self.guild_broadcast(&world.guild_sessions(enemy), raw.clone(), out);
                crate::tick::war_colours(world, name, enemy, |sid, result| {
                    if let Some(bytes) = packets::encode(result) {
                        self.guild_broadcast(&[sid], bytes, out);
                    }
                });
            }
            self.guild_broadcast(&sessions, raw, out);
        }
    }
}
