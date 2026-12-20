//! 比奇皇宫受理建会和宣战。连接只转换协议与展示状态，规则和事务见 world::guild。
mod packets;
mod publish;

use super::LoginConnection;
use crystal_server_core::world::guild::{Edit, Order};
use crystal_shared_proto::{
    guild::*,
    scene::{SGainedGold, SLoseGold},
};

impl LoginConnection {
    pub(super) fn guild_prompt(&mut self, key: &str, out: &mut Vec<Vec<u8>>) {
        let create = key == "@CREATEGUILD";
        let access = self
            .world
            .lock()
            .unwrap()
            .guild_admin_check(self.session_id, create);
        if let Err(reason) = access {
            self.clear_npc();
            self.send_system_chat(reason, out);
            return;
        }
        out.push(Self::encode_raw(if create {
            SGuildNameRequest.encode()
        } else {
            SGuildRequestWar.encode()
        }));
    }

    fn guild_reply(&mut self, key: &str, name: String, out: &mut Vec<Vec<u8>>) {
        // 仅接受刚刚打开的会务页面。取消、失败或成功都会消费一次确认。
        if self.serving(&[key]).is_none() {
            self.send_system_chat("请先与比奇皇宫的管理员交谈。", out);
            return;
        }
        self.clear_npc();
        if name.is_empty() {
            return;
        }
        self.guild_action(
            if key == "@CREATEGUILD" {
                Order::Create(name)
            } else {
                Order::War(name)
            },
            out,
        )
    }

    pub(super) fn handle_guild_name_return(
        &mut self,
        msg: CGuildNameReturn,
        out: &mut Vec<Vec<u8>>,
    ) {
        self.guild_reply("@CREATEGUILD", msg.name, out)
    }

    pub(super) fn handle_guild_war_return(&mut self, msg: CGuildWarReturn, out: &mut Vec<Vec<u8>>) {
        self.guild_reply("@REQUESTWAR", msg.name, out)
    }

    fn guild_action(&mut self, order: Order, out: &mut Vec<Vec<u8>>) {
        let (Some(account), Some(stats)) = (self.account_id.clone(), self.current_stats.clone())
        else {
            return;
        };
        let before = stats.gold;
        let mut world = self.world.lock().unwrap();
        let result = world.guild_order(
            self.session_id,
            order,
            account,
            stats,
            |g, assets, members| self.store.save_guild_state(g, assets, members),
        );
        let receipt = match result {
            Ok(r) => r,
            Err(reason) => {
                drop(world);
                self.send_system_chat(reason, out);
                return;
            }
        };
        let delta = receipt.balance - before;
        if let Some(stats) = self.current_stats.as_mut() {
            stats.gold = receipt.balance
        }
        if delta < 0 {
            out.extend(packets::encode(
                SLoseGold {
                    gold: (-delta) as u32,
                }
                .encode(),
            ))
        }
        if delta > 0 {
            out.extend(packets::encode(SGainedGold { gold: delta as u32 }.encode()))
        }
        // 仍持有世界锁，保证并发会费和名单变更按提交顺序排队。
        self.publish_guild(&world, &receipt, out);
        drop(world);
        if receipt.changed_bag {
            self.refresh_bag(out)
        }
    }

    pub(super) fn handle_edit_guild_member(
        &mut self,
        msg: CEditGuildMember,
        out: &mut Vec<Vec<u8>>,
    ) {
        let CEditGuildMember {
            change_type,
            rank_index,
            name,
            rank_name,
        } = msg;
        let edit = match change_type {
            0 => {
                let mut world = self.world.lock().unwrap();
                match world.invite_to_guild(self.session_id, &name) {
                    Ok((target, guild)) => {
                        if let Some(raw) = packets::encode(SGuildInvite { name: guild }.encode()) {
                            self.outboxes
                                .lock()
                                .unwrap()
                                .entry(target)
                                .or_default()
                                .push(raw);
                            self.send_system_chat("已发送行会邀请，等待对方接受。", out);
                        }
                    }
                    Err(reason) => self.send_system_chat(reason, out),
                }
                return;
            }
            1 => Edit::Remove(name),
            2 => Edit::Transfer(name, rank_index),
            3 => Edit::Rename(rank_index, rank_name),
            4 => Edit::NewRank,
            5 => {
                let Ok(bit) = rank_name.parse::<u8>() else {
                    return;
                };
                let Ok(enable) = name.to_ascii_lowercase().parse::<bool>() else {
                    return;
                };
                Edit::Permission(rank_index, bit, enable)
            }
            _ => return,
        };
        self.guild_action(Order::Edit(edit), out)
    }

    pub(super) fn handle_guild_invite(&mut self, msg: CGuildInvite, out: &mut Vec<Vec<u8>>) {
        if msg.accept_invite {
            self.guild_action(Order::Join, out)
        } else {
            self.world.lock().unwrap().decline_guild(self.session_id)
        }
    }

    pub(super) fn handle_request_guild_info(&self, msg: CRequestGuildInfo, out: &mut Vec<Vec<u8>>) {
        let world = self.world.lock().unwrap();
        let Some(name) = world
            .player_guild_name(self.session_id)
            .filter(|n| !n.is_empty())
        else {
            return;
        };
        let Some(g) = world.guild_snapshot(&name) else {
            return;
        };
        if !world
            .player_name(self.session_id)
            .is_some_and(|actor| g.rank_of(&actor).is_some())
        {
            return;
        }
        match msg.info_type {
            0 => out.extend(packets::notice(&g)),
            1 => out.extend(packets::roster(&g)),
            _ => {}
        }
    }

    pub(super) fn handle_edit_guild_notice(
        &mut self,
        msg: CEditGuildNotice,
        out: &mut Vec<Vec<u8>>,
    ) {
        self.guild_action(Order::Notice(msg.notice), out)
    }

    pub(super) fn handle_guild_storage_gold_change(
        &mut self,
        msg: CGuildStorageGoldChange,
        out: &mut Vec<Vec<u8>>,
    ) {
        let order = match msg.change_type {
            0 => Order::Donate(msg.amount),
            1 => Order::Withdraw(msg.amount),
            _ => return,
        };
        self.guild_action(order, out)
    }

    pub(super) fn guild_chat_command(&mut self, text: &str, out: &mut Vec<Vec<u8>>) -> bool {
        if text.eq_ignore_ascii_case("@ALLOWGUILD") || text == "@允许加入行会" {
            let allow = self
                .world
                .lock()
                .unwrap()
                .toggle_guild_invite(self.session_id);
            self.send_system_chat(
                if allow {
                    "允许接收行会邀请。"
                } else {
                    "拒绝接收行会邀请。"
                },
                out,
            );
        } else if text.eq_ignore_ascii_case("@LEAVEGUILD") || text == "@退出行会" {
            let name = self.world.lock().unwrap().player_name(self.session_id);
            if let Some(name) = name {
                self.guild_action(Order::Edit(Edit::Remove(name)), out)
            }
        } else if let Some(body) = text.strip_prefix("!~") {
            let body = body.trim();
            if body.is_empty() || body.chars().count() > 255 || body.chars().any(char::is_control) {
                return true;
            }
            let world = self.world.lock().unwrap();
            let Some(guild) = world
                .player_guild_name(self.session_id)
                .filter(|g| !g.is_empty())
            else {
                self.send_system_chat("尚未加入行会。", out);
                return true;
            };
            if let Some(name) = world.player_name(self.session_id) {
                if let Some(raw) = packets::chat(format!("[{name}] {body}")) {
                    let members = world.guild_sessions(&guild);
                    self.guild_broadcast(&members, raw, out);
                }
            }
        } else {
            return false;
        }
        true
    }
}
