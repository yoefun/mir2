//! 仅从已经过可见性与菜单授权检查的 NPC 对话进入，不另设聊天捷径。
use super::LoginConnection;
use crystal_server_core::world::{npc::NpcInfo, npc_script::Response, siege::SiegeOrder};
use crystal_shared_proto::scene::{SChat, SLoseGold};

impl LoginConnection {
    pub(super) fn siege_page(
        &mut self,
        npc: &NpcInfo,
        requested: &str,
        response: &mut Response,
        out: &mut Vec<Vec<u8>>,
    ) {
        if response.denied {
            return;
        }
        let file = &npc.file_name;
        let palace = SiegeOrder::administrator(file);
        let officer = SiegeOrder::officer(file);
        if !palace && !officer {
            return;
        }
        let key = response.key.as_str();
        if (palace && key == "@REQUESTCASTLEWAR") || (officer && key == "@MAIN") {
            let world = self.world.lock().unwrap();
            let mut lines = world.siege_bulletin();
            if officer {
                let can_manage = world.siege_manage(self.session_id);
                if let Some(state) = world.siege_state() {
                    lines.push(format!("商铺税率    {}%", state.tax));
                    if can_manage {
                        lines.push(format!("可提取税金    {} 金币", state.treasury));
                    }
                }
                if !can_manage {
                    response
                        .lines
                        .retain(|line| !line.contains("@Tax") && !line.contains("@Withdrawal"));
                }
            }
            lines.append(&mut response.lines);
            response.lines = lines;
            return;
        }
        let Some(order) = SiegeOrder::from_page(file, key) else {
            return;
        };
        // 只接受玩家点选的确认键，禁止脚本 GOTO 在玩家没有确认时扣费。
        if key != requested {
            response.lines = vec!["请重新选择操作。".into(), "<返回/@Main>".into()];
            return;
        }
        let (Some(account), Some(stats)) = (self.account_id.clone(), self.current_stats.clone())
        else {
            return;
        };
        let mut world = self.world.lock().unwrap();
        match world.siege_order(
            self.session_id,
            npc,
            order,
            account,
            stats,
            |state, change| self.store.save_siege(state, change),
        ) {
            Ok(receipt) => {
                if let Some((guild, amount)) = receipt.transfer {
                    self.publish_siege_funds(&world, &guild, amount, out);
                } else {
                    let targets = self
                        .player_summaries
                        .lock()
                        .unwrap()
                        .keys()
                        .copied()
                        .collect::<Vec<_>>();
                    if let Ok(raw) = (SChat {
                        message: receipt.message.clone(),
                        chat_type: 2,
                    })
                    .encode()
                    {
                        self.guild_broadcast(&targets, Self::encode_raw(raw), out);
                    }
                }
                drop(world);
                if receipt.paid > 0 {
                    self.current_stats.as_mut().unwrap().gold -= i64::from(receipt.paid);
                    if let Ok(raw) = (SLoseGold { gold: receipt.paid }).encode() {
                        out.push(Self::encode_raw(raw));
                    }
                    self.refresh_bag(out);
                }
                response.lines = vec![receipt.message, "<返回/@Main>".into()];
            }
            Err(reason) => {
                response.denied = true;
                response.lines = vec![reason.into(), "<返回/@Main>".into()];
            }
        }
    }
}
