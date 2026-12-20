use super::{
    items::{list_len, read_slots, Slots},
    *,
};
use crystal_shared_proto::{
    guild::{SGuildInvite, SGuildNoticeChange, SGuildStatus},
    io::{read_bool, read_i32_le, read_string},
    social::*,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invitation {
    Group(String),
    Trade(String),
    Guild(String),
}

#[derive(Debug)]
pub struct Friend {
    pub index: i32,
    pub name: String,
    pub blocked: bool,
    pub online: bool,
}

#[derive(Default)]
pub struct Social {
    pub guild: Option<SGuildStatus>,
    pub notice: Vec<String>,
    pub allow_group: bool,
    pub group: Vec<String>,
    pub friends: Vec<Friend>,
    pub invite: Option<Invitation>,
    pub trade: Option<String>,
    pub offered: Slots,
    pub(super) offer_pending: Option<(usize, usize)>,
    pub their_gold: u32,
    pub their_items: Slots,
    pub trade_locked: bool,
    pub quests: BTreeMap<i32, Quest>,
    pub active: BTreeMap<i32, Vec<String>>,
    pub completed: Vec<i32>,
    pub ready: std::collections::BTreeSet<i32>,
    pub inspect: Option<SPlayerInspect>,
}

impl Play {
    pub(super) fn apply_social(&mut self, id: Id, b: &[u8]) -> io::Result<bool> {
        match id {
            Id::GuildInvite => {
                self.social.invite = Some(Invitation::Guild(SGuildInvite::decode(b)?.name))
            }
            Id::GuildStatus => {
                let guild = SGuildStatus::decode(b)?;
                if let Some(me) = &mut self.user {
                    me.guild_name = guild.guild_name.clone();
                    me.guild_rank = guild.guild_rank_name.clone();
                }
                self.social.guild = Some(guild);
            }
            Id::GuildNoticeChange => self.social.notice = SGuildNoticeChange::decode(b)?.notice,
            Id::SwitchGroup => self.social.allow_group = SSwitchGroup::decode(b)?.allow_group,
            Id::GroupInvite => {
                self.social.invite = Some(Invitation::Group(SGroupInvite::decode(b)?.name))
            }
            Id::AddMember => {
                let name = SAddMember::decode(b)?.name;
                if !self.social.group.contains(&name) {
                    self.social.group.push(name.clone());
                    self.message(format!("{name} 加入队伍"));
                }
            }
            Id::DeleteMember => {
                let name = SDeleteMember::decode(b)?.name;
                self.social.group.retain(|n| n != &name);
                self.message(format!("{name} 离开队伍"));
            }
            Id::DeleteGroup => self.social.group.clear(),
            Id::FriendUpdate => {
                let mut r = b;
                let mut friends = Vec::new();
                for _ in 0..list_len(&mut r, 2048)? {
                    let index = read_i32_le(&mut r)?;
                    let name = read_string(&mut r)?;
                    let _memo = read_string(&mut r)?;
                    friends.push(Friend {
                        index,
                        name,
                        blocked: read_bool(&mut r)?,
                        online: read_bool(&mut r)?,
                    });
                }
                self.social.friends = friends;
            }
            Id::TradeRequest => {
                self.social.invite = Some(Invitation::Trade(STradeRequest::decode(b)?.name))
            }
            Id::TradeAccept => {
                self.social.trade = Some(STradeAccept::decode(b)?.name);
                self.social.offered = vec![None; 10];
                self.social.offer_pending = None;
                self.social.their_gold = 0;
                self.social.their_items.clear();
                self.social.trade_locked = false;
            }
            Id::TradeItem => {
                let mut r = b;
                self.social.their_items = read_slots(&mut r)?;
                self.social.trade_locked = false;
            }
            Id::TradeGold => {
                self.social.their_gold = STradeGold::decode(b)?.amount;
                self.social.trade_locked = false;
            }
            Id::TradeConfirm => {
                self.social.trade = None;
                self.message("交易完成");
            }
            Id::TradeCancel => {
                let m = STradeCancel::decode(b)?;
                self.social.trade_locked = false;
                if !m.unlock {
                    self.social.trade = None;
                    self.message("交易已取消");
                }
            }
            Id::PlayerInspect => {
                let m = SPlayerInspect::decode(b)?;
                if !m.is_hero && classic::playable(m.class, m.gender) {
                    self.social.inspect = Some(m);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
