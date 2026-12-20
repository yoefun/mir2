//! 沙巴克皇宫争夺。地图、位置和生死由世界检查，按日历转换时段，不依赖引擎或客户端的计时。
mod orders;
mod state;
use super::{PlayerState, SessionId, World, WorldEvent, WorldProvider};
use crate::{
    account::{CharacterAssets, StoreError},
    guild::{GuildId, GuildInfo},
    quest::QuestJournal,
};
pub use orders::{SiegeOrder, SiegeReceipt};
pub(crate) use state::Sabuk;
pub use state::{Battle, SiegeState};

/// 会费、攻城材料、商店价差要和它们对应的攻城记录一起提交。
pub enum SiegeWrite<'a> {
    State,
    Character(&'a CharacterAssets, u16, &'a QuestJournal),
    Guild(&'a GuildInfo),
}

impl<P: WorldProvider> World<P> {
    pub fn siege_state(&self) -> Option<&SiegeState> {
        self.sabuk.as_ref().map(|s| &s.state)
    }

    pub fn restore_siege(&mut self, state: SiegeState) -> Result<(), &'static str> {
        let Some(siege) = self.sabuk.as_mut() else {
            return Err("缺少沙巴克攻城地图。");
        };
        if !state.valid() {
            return Err("攻城时间、归属或税率有误。");
        }
        let exists = |id: GuildId| self.guilds.get_guild(id).is_some();
        if state.owner.is_some_and(|id| !exists(id))
            || state
                .battle
                .is_some_and(|b| !exists(b.challenger) || b.defender.is_some_and(|id| !exists(id)))
        {
            return Err("存档中的攻城行会不存在。");
        }
        siege.state = state;
        siege.started = false;
        siege.next_check = 0;
        Ok(())
    }

    pub(super) fn guild_has_castle_duty(&self, id: GuildId) -> bool {
        self.siege_state()
            .is_some_and(|s| s.owner == Some(id) || s.battle.is_some_and(|b| b.participant(id)))
    }

    pub fn owns_conquest(&self, index: i32, guild: &str) -> bool {
        self.sabuk.as_ref().is_some_and(|s| {
            s.layout.id.0 == index
                && s.state
                    .owner
                    .and_then(|id| self.guilds.get_guild(id))
                    .is_some_and(|g| g.name == guild)
        })
    }

    pub fn war_zone(&self, player: &PlayerState) -> bool {
        self.sabuk.as_ref().is_some_and(|s| {
            s.state.battle.is_some_and(|b| b.active(self.calendar_ms()))
                && s.contains(player.map_index, player.x, player.y)
        })
    }

    fn guild_label(&self, id: Option<GuildId>) -> &str {
        id.and_then(|id| self.guilds.get_guild(id))
            .map_or("暂无", |g| &g.name)
    }

    pub fn siege_bulletin(&self) -> Vec<String> {
        let Some(state) = self.siege_state() else {
            return vec!["沙巴克攻城暂未开放。".into()];
        };
        let mut lines = vec![format!(
            "沙巴克占领行会    {}",
            self.guild_label(state.owner)
        )];
        if let Some(b) = state.battle.filter(|b| b.end_ms > self.calendar_ms()) {
            lines.push(format!(
                "攻城行会    {}",
                self.guild_label(Some(b.challenger))
            ));
            lines.push(format!("北京时间    {}", b.date()));
            if b.active(self.calendar_ms()) {
                lines.push("正在攻城，守住皇宫！".into())
            }
        } else {
            lines.push("暂无攻城安排。".into());
        }
        lines
    }

    pub fn siege_manage(&self, sid: SessionId) -> bool {
        let Some(p) = self.players.get(&sid) else {
            return false;
        };
        self.siege_state()
            .and_then(|s| s.owner)
            .and_then(|id| self.guilds.get_guild(id))
            .is_some_and(|g| {
                g.name == p.guild_name && g.rank_of(&p.name).is_some_and(|r| r.index == 0)
            })
    }

    fn holder(&self, palace: i32, b: Battle) -> Option<GuildId> {
        // 对齐 ConquestGame.Classic。空殿、多人争夺或无行会的存活角色均不能触发易主。
        let mut live = self
            .players
            .values()
            .filter(|p| p.map_index == palace && !p.dead && p.hp > 0);
        let first = live.next()?;
        let guild = self.guilds.get_guild_by_name(&first.guild_name)?;
        (b.participant(guild.id) && live.all(|p| p.guild_name == guild.name)).then_some(guild.id)
    }

    fn inform(&self, events: &mut Vec<WorldEvent>, message: String) {
        events.extend(
            self.players
                .keys()
                .map(|&session_id| WorldEvent::PartySystemMessage {
                    session_id,
                    message: message.clone(),
                }),
        );
    }

    /// 每秒检查一次皇宫，开战与结束精确至固定帧。保存失败时保留上一个已提交的城主并重试。
    pub fn advance_siege(
        &mut self,
        events: &mut Vec<WorldEvent>,
        mut save: impl FnMut(&SiegeState) -> Result<(), StoreError>,
    ) {
        let now = self.calendar_ms();
        let Some(siege) = self.sabuk.as_mut() else {
            return;
        };
        let Some(b) = siege.state.battle else {
            return;
        };
        if now < b.start_ms || now < siege.next_check {
            return;
        }
        let ending = now >= b.end_ms;
        siege.next_check = if ending {
            now.saturating_add(1000)
        } else {
            now.saturating_add(1000).min(b.end_ms)
        };
        let starting = !ending && !siege.started;
        let palace = siege.layout.palace_index;
        let mut next = siege.state.clone();
        siege.started = true;
        if starting {
            self.inform(
                events,
                format!(
                    "沙巴克攻城战开始，{} 正在攻城。",
                    self.guild_label(Some(b.challenger))
                ),
            );
        }
        let message = if ending {
            next.battle = None;
            match next.owner {
                Some(id) => format!(
                    "沙巴克攻城战结束，{} 占领沙巴克。",
                    self.guild_label(Some(id))
                ),
                None => "沙巴克攻城战结束，皇宫仍未被占领。".to_owned(),
            }
        } else {
            let Some(id) = self.holder(palace, b).filter(|&id| Some(id) != next.owner) else {
                return;
            };
            next.owner = Some(id);
            format!("{} 已占领沙巴克皇宫。", self.guild_label(Some(id)))
        };
        if let Err(error) = save(&next) {
            tracing::error!(?error, "沙巴克归属未能保存，将重试");
            return;
        }
        let siege = self.sabuk.as_mut().unwrap();
        siege.state = next;
        siege.started = !ending;
        self.inform(events, message);
    }
}
