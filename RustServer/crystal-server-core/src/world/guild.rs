//! 每次仅复制将要修改的行会。扣费与名单事务成功后才发布内存变更和客户端回包。
mod rules;
use super::{
    configs::{guild_settings, setup_config},
    SessionId, World, WorldProvider,
};
use crate::{
    account::{CharacterAssets, CharacterStats, StoreError},
    guild::{GuildId, GuildInfo, GuildMember},
};

#[derive(Debug)]
pub enum Edit {
    Remove(String),
    Transfer(String, u8),
    Rename(u8, String),
    NewRank,
    Permission(u8, u8, bool),
}

#[derive(Debug)]
pub enum Order {
    Create(String),
    Join,
    Edit(Edit),
    Notice(Vec<String>),
    Donate(u32),
    Withdraw(u32),
    War(String),
}

pub struct Receipt {
    pub guild: GuildInfo,
    pub balance: i64,
    pub previous: Vec<String>,
    pub actor: String,
    pub members: bool,
    pub news: Option<String>,
    pub gold: Option<(u8, u32)>,
    pub changed_bag: bool,
    pub enemy: Option<String>,
}

impl<P: WorldProvider> World<P> {
    pub(super) fn expire_guild_wars(&mut self, events: &mut Vec<super::WorldEvent>) {
        let now = self.calendar_ms();
        // 固定帧仅检查最早截止时间，没有到期战争就不扫描名单。
        if self.guilds.next_war_end.is_none_or(|end| end > now) {
            return;
        }
        let mut expired = Vec::new();
        let mut next = None;
        for guild in self.guilds.guilds_mut() {
            guild.wars.retain(|&id, end| {
                if *end <= now {
                    expired.push((guild.name.clone(), GuildId(id)));
                    false
                } else {
                    next = Some(next.map_or(*end, |prev: i64| prev.min(*end)));
                    true
                }
            });
        }
        self.guilds.next_war_end = next;
        for (first, id) in expired {
            if let Some(other) = self.guilds.get_guild(id) {
                events.push(super::WorldEvent::GuildWarEnded {
                    first,
                    second: other.name.clone(),
                });
            }
        }
    }

    /// PlayerObject.GetNameColour 以观察者为准，红名和褐名优先级高于战争。
    pub fn visible_name_colour(&self, viewer: SessionId, subject: SessionId) -> i32 {
        let Some(actor) = self.players.get(&subject) else {
            return -1;
        };
        let brown = self.time_ms < actor.brown_time_ms;
        let colour = super::player::name_colour(actor.pk_points, brown);
        if actor.pk_points >= 200 || brown {
            return colour;
        }
        let Some(me) = self.players.get(&viewer) else {
            return colour;
        };
        if self.war_zone(actor) {
            return if actor.guild_name.is_empty() || me.guild_name == actor.guild_name {
                0xff008000_u32 as i32
            } else {
                0xffffa500_u32 as i32
            };
        }
        if actor.guild_name.is_empty() {
            return colour;
        }
        if me.guild_name == actor.guild_name {
            if self
                .guilds
                .get_guild_by_name(&me.guild_name)
                .is_some_and(|g| self.fighting(g))
            {
                return 0xff0000ff_u32 as i32;
            }
        } else if self.guilds_at_war(&me.guild_name, &actor.guild_name) {
            return 0xffffa500_u32 as i32;
        }
        colour
    }

    pub fn guilds_at_war(&self, first: &str, second: &str) -> bool {
        if first.is_empty() || second.is_empty() || first.eq_ignore_ascii_case(second) {
            return false;
        }
        let (Some(a), Some(b)) = (
            self.guilds.get_guild_by_name(first),
            self.guilds.get_guild_by_name(second),
        ) else {
            return false;
        };
        let now = self.calendar_ms();
        a.wars.get(&b.id.0).is_some_and(|&end| end > now)
            || b.wars.get(&a.id.0).is_some_and(|&end| end > now)
    }

    fn fighting(&self, g: &GuildInfo) -> bool {
        let now = self.calendar_ms();
        g.wars.values().any(|&end| end > now)
            || self
                .guilds
                .guilds()
                .any(|other| other.wars.get(&g.id.0).is_some_and(|&end| end > now))
    }

    pub fn active_wars(&self, name: &str) -> Vec<(String, i64)> {
        let Some(g) = self.guilds.get_guild_by_name(name) else {
            return vec![];
        };
        let now = self.calendar_ms();
        self.guilds
            .guilds()
            .filter_map(|other| {
                let end = g
                    .wars
                    .get(&other.id.0)
                    .into_iter()
                    .chain(other.wars.get(&g.id.0))
                    .max()?;
                (*end > now).then(|| (other.name.clone(), (*end - now + 59_999) / 60_000))
            })
            .collect()
    }

    pub fn guild_sessions(&self, name: &str) -> Vec<SessionId> {
        if name.is_empty() {
            return Vec::new();
        }
        self.players
            .iter()
            .filter_map(|(&sid, p)| (p.guild_name == name).then_some(sid))
            .collect()
    }

    pub fn guild_snapshot(&self, name: &str) -> Option<GuildInfo> {
        let mut g = self.get_guild_info_by_name(name)?;
        for m in g.ranks.iter_mut().flat_map(|r| &mut r.members) {
            let online = self
                .players
                .values()
                .find(|p| p.name.eq_ignore_ascii_case(&m.name) && p.guild_name == g.name);
            m.online = online.is_some();
            if let Some(p) = online {
                m.level = p.level;
            }
        }
        Some(g)
    }

    pub fn guild_admin_check(&self, sid: SessionId, create: bool) -> Result<(), &'static str> {
        let p = self.players.get(&sid).ok_or("角色不在线。")?;
        if p.dead || p.hp <= 0 || p.pk_points >= 200 || p.trade_partner.is_some() {
            return Err("当前无法办理会务。");
        }
        if create {
            if !p.guild_name.is_empty() {
                return Err("你已经加入行会。");
            }
            if p.level < u16::from(guild_settings().required_level) {
                return Err("你的等级还不足以创建行会。");
            }
        } else if !self
            .guilds
            .get_guild_by_name(&p.guild_name)
            .and_then(|g| g.rank_of(&p.name))
            .is_some_and(|r| r.index == 0)
        {
            return Err("只有会长可以申请战争。");
        }
        Ok(())
    }

    pub fn toggle_guild_invite(&mut self, sid: SessionId) -> bool {
        let Some(p) = self.players.get_mut(&sid) else {
            return false;
        };
        p.allow_guild_invite = !p.allow_guild_invite;
        if !p.allow_guild_invite {
            p.pending_guild_invite_from = None;
            p.guild_inviter = None;
        }
        p.allow_guild_invite
    }

    pub fn invite_to_guild(
        &mut self,
        sid: SessionId,
        target: &str,
    ) -> Result<(SessionId, String), &'static str> {
        let me = self
            .players
            .get(&sid)
            .filter(|p| !p.dead)
            .ok_or("当前不能邀请。")?;
        let guild = self
            .guilds
            .get_guild_by_name(&me.guild_name)
            .ok_or("尚未加入行会。")?;
        if !guild
            .rank_of(&me.name)
            .is_some_and(|r| r.options & rules::RECRUIT != 0)
        {
            return Err("没有招收成员的权限。");
        }
        if self.fighting(guild) {
            return Err("行会交战期间不能招收成员。");
        }
        if !guild.has_room() {
            return Err("行会人数已满。");
        }
        let target = self.find_session_by_name(target).ok_or("对方不在线。")?;
        let p = self.players.get_mut(&target).ok_or("对方不在线。")?;
        if !p.guild_name.is_empty() {
            return Err("对方已有行会。");
        }
        if !p.allow_guild_invite {
            return Err("请对方先允许加入行会。");
        }
        if p.guild_inviter.is_some_and(|(_, end)| end > self.time_ms) {
            return Err("对方已有待处理的行会邀请。");
        }
        p.pending_guild_invite_from = Some(guild.name.clone());
        p.guild_inviter = Some((sid, self.time_ms.saturating_add(60_000)));
        Ok((target, guild.name.clone()))
    }

    pub fn decline_guild(&mut self, sid: SessionId) {
        if let Some(p) = self.players.get_mut(&sid) {
            p.pending_guild_invite_from = None;
            p.guild_inviter = None;
        }
    }

    fn invited_guild(&self, sid: SessionId) -> Result<GuildInfo, &'static str> {
        let invalid = "行会邀请已失效。";
        let p = self.players.get(&sid).ok_or(invalid)?;
        let (from, end) = p.guild_inviter.ok_or(invalid)?;
        if !p.allow_guild_invite || self.time_ms >= end || !p.guild_name.is_empty() {
            return Err(invalid);
        }
        let me = self.players.get(&from).ok_or(invalid)?;
        if p.pending_guild_invite_from.as_ref() != Some(&me.guild_name) {
            return Err(invalid);
        }
        let g = self
            .guilds
            .get_guild_by_name(&me.guild_name)
            .ok_or(invalid)?;
        if !g
            .rank_of(&me.name)
            .is_some_and(|r| r.options & rules::RECRUIT != 0)
            || self.fighting(g)
        {
            return Err(invalid);
        }
        if !g.has_room() {
            return Err("行会人数已满。");
        }
        Ok(g.clone())
    }

    pub fn guild_order(
        &mut self,
        sid: SessionId,
        order: Order,
        account: String,
        stats: CharacterStats,
        save: impl FnOnce(&GuildInfo, Option<&CharacterAssets>, bool) -> Result<(), StoreError>,
    ) -> Result<Receipt, &'static str> {
        let p = self
            .players
            .get(&sid)
            .filter(|p| !p.dead && p.hp > 0)
            .ok_or("当前不能办理会务。")?;
        let actor = p.name.clone();
        let now = self.calendar_ms();
        let changed_bag = matches!(order, Order::Create(_));
        let members = matches!(order, Order::Create(_) | Order::Join | Order::Edit(_));
        let mut balance = stats.gold;
        if u32::try_from(balance).is_err() {
            return Err("金币数异常。");
        }
        let mut assets = matches!(
            order,
            Order::Create(_) | Order::Donate(_) | Order::Withdraw(_)
        )
        .then(|| CharacterAssets::snapshot(account, stats, p));
        let mut enemy = None;
        let mut news = None;
        let mut gold = None;
        let mut guild = match &order {
            Order::Create(name) => {
                self.guild_admin_check(sid, true)?;
                if !rules::valid_label(name) {
                    return Err("行会名称请使用 3 至 20 个汉字、字母或数字。");
                }
                if name.eq_ignore_ascii_case(&setup_config().game.newbie_guild)
                    || self.guilds.get_guild_by_name(name).is_some()
                {
                    return Err("行会名称已存在或保留。");
                }
                let mut g = self.guilds.draft(name.clone()).ok_or("行会编号已满。")?;
                g.member_cap = guild_settings()
                    .member_cap_by_level
                    .first()
                    .copied()
                    .filter(|&cap| cap > 0)
                    .unwrap_or(5);
                g
            }
            Order::Join => self.invited_guild(sid)?,
            _ => self
                .get_guild_info_by_name(&p.guild_name)
                .filter(|g| g.rank_of(&actor).is_some())
                .ok_or("尚未加入行会。")?,
        };
        let previous = if members {
            guild
                .ranks
                .iter()
                .flat_map(|r| r.members.iter().map(|m| m.name.clone()))
                .collect()
        } else {
            vec![]
        };
        guild
            .wars
            .retain(|&id, end| *end > now && self.guilds.get_guild(GuildId(id)).is_some());
        match order {
            Order::Create(_) => {
                rules::charge_creation(&self.provider, assets.as_mut().unwrap())?;
                rules::add(&mut guild, p, true, now);
            }
            Order::Join => rules::add(&mut guild, p, false, now),
            Order::Edit(edit) => {
                let busy = self.fighting(&guild);
                rules::edit(&mut guild, &actor, edit, busy)?;
                if guild.member_count == 0 && self.guild_has_castle_duty(guild.id) {
                    return Err("城主行会和已报名攻城的行会暂时不能解散。");
                }
            }
            Order::Notice(lines) => {
                if !guild
                    .rank_of(&actor)
                    .is_some_and(|r| r.options & rules::NOTICE != 0)
                {
                    return Err("没有修改公告的权限。");
                }
                if lines.len() > 200
                    || lines.iter().any(|s| s.chars().any(char::is_control))
                    || lines.iter().map(String::len).sum::<usize>() > 60_000
                {
                    return Err("行会公告内容无效或过长。");
                }
                guild.notice = lines;
                news = Some("行会公告已更新。".into());
            }
            Order::Donate(amount) | Order::Withdraw(amount) => {
                if amount == 0 || !self.player_in_safe_zone(sid) || p.trade_partner.is_some() {
                    return Err("请在安全区内办理行会资金业务。");
                }
                let deposit = matches!(order, Order::Donate(_));
                let a = assets.as_mut().unwrap();
                if deposit {
                    if balance < i64::from(amount) {
                        return Err("携带的金币不足。");
                    }
                    guild.gold = guild.gold.checked_add(amount).ok_or("行会金币已达上限。")?;
                    a.stats.gold -= i64::from(amount);
                } else {
                    if guild.rank_of(&actor).is_none_or(|r| r.index != 0) {
                        return Err("只有会长可以提取金币。");
                    }
                    guild.gold = guild.gold.checked_sub(amount).ok_or("行会资金不足。")?;
                    a.stats.gold += i64::from(amount);
                    if a.stats.gold > i64::from(u32::MAX) {
                        return Err("携带金币已达上限。");
                    }
                }
                gold = Some((u8::from(!deposit), amount));
            }
            Order::War(name) => {
                self.guild_admin_check(sid, false)?;
                let other = self
                    .guilds
                    .get_guild_by_name(&name)
                    .ok_or("未找到该行会。")?;
                if other.id == guild.id
                    || name.eq_ignore_ascii_case(&setup_config().game.newbie_guild)
                {
                    return Err("不能向该行会宣战。");
                }
                if self.guilds_at_war(&guild.name, &other.name) {
                    return Err("双方已在交战。");
                }
                let config = guild_settings();
                if config.war_time <= 0 {
                    return Err("当前不能宣战。");
                }
                guild.gold = guild
                    .gold
                    .checked_sub(config.war_cost)
                    .ok_or("行会资金不足。")?;
                guild.wars.insert(
                    other.id.0,
                    now.saturating_add(config.war_time.saturating_mul(60_000)),
                );
                gold = Some((2, config.war_cost));
                enemy = Some(other.name.clone());
                news = Some(format!(
                    "{} 已向 {} 宣战，持续 {} 分钟。",
                    guild.name, other.name, config.war_time
                ));
            }
        }
        save(&guild, assets.as_ref(), members).map_err(|e| {
            tracing::warn!(?e, sid, "行会事务未提交");
            "行会保存失败，本次操作已取消。"
        })?;
        if let Some(a) = assets {
            balance = a.stats.gold;
            self.players.get_mut(&sid).unwrap().inventory = a.inventory;
        }
        if members {
            for online in self.players.values_mut() {
                if guild.rank_of(&online.name).is_some() {
                    online.guild_name = guild.name.clone();
                    online.allow_guild_invite = false;
                    online.pending_guild_invite_from = None;
                    online.guild_inviter = None;
                } else if online.guild_name == guild.name {
                    online.guild_name.clear();
                }
            }
        }
        if guild.member_count > 0 {
            self.guilds.publish(guild.clone())
        } else {
            self.guilds.remove_guild(guild.id);
        }
        Ok(Receipt {
            guild,
            previous,
            actor,
            members,
            news,
            balance,
            gold,
            changed_bag,
            enemy,
        })
    }
}
