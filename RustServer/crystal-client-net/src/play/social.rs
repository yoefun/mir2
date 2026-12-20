use super::{
    items::{list_len, read_slots, Slots},
    *,
};
use crystal_shared_proto::{
    guild::{Rank, SGuildStatus},
    io::{read_bool, read_i32_le, read_string},
    social::*,
    user::group::{SGroupMembersMap, SSendMemberLocation},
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

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MemberLocation {
    pub map: String,
    pub position: Option<Position>,
}

#[derive(Default)]
pub struct Social {
    pub guild: Option<SGuildStatus>,
    pub guild_prompt: Option<GuildPrompt>,
    pub ranks: Vec<Rank>,
    pub notice: Vec<String>,
    pub allow_group: bool,
    pub group: Vec<String>,
    pub locations: BTreeMap<String, MemberLocation>,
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
    fn clear_group(&mut self) {
        if !self.social.group.is_empty() {
            self.message("你已离开队伍。".to_owned());
        }
        self.social.group.clear();
        self.social.locations.clear();
    }

    pub(super) fn apply_member_position(&mut self, id: Id, b: &[u8]) -> io::Result<()> {
        if id == Id::GroupMembersMap {
            let m = SGroupMembersMap::decode(b)?;
            if let Some(entry) = self.social.locations.get_mut(&m.player_name) {
                entry.map = m.player_map;
                entry.position = None;
            }
        } else {
            let m = SSendMemberLocation::decode(b)?;
            if let Some(entry) = self.social.locations.get_mut(&m.member_name) {
                entry.position = Some(pos(m.member_location_x, m.member_location_y));
            }
        }
        Ok(())
    }

    pub(super) fn apply_social(&mut self, id: Id, b: &[u8]) -> io::Result<bool> {
        match id {
            Id::SwitchGroup => {
                self.social.allow_group = SSwitchGroup::decode(b)?.allow_group;
                if !self.social.allow_group {
                    self.clear_group();
                    if matches!(self.social.invite, Some(Invitation::Group(_))) {
                        self.social.invite = None;
                    }
                }
            }
            Id::GroupInvite => {
                self.social.invite = Some(Invitation::Group(SGroupInvite::decode(b)?.name))
            }
            Id::AddMember => {
                let name = SAddMember::decode(b)?.name;
                if self.social.group.len() < classic::MAX_GROUP_SIZE
                    && !self.social.group.contains(&name)
                {
                    self.social
                        .locations
                        .insert(name.clone(), MemberLocation::default());
                    self.social.group.push(name.clone());
                    self.message(format!("{name} 加入队伍"));
                }
            }
            Id::DeleteMember => {
                let name = SDeleteMember::decode(b)?.name;
                if self.social.locations.remove(&name).is_some() {
                    self.social.group.retain(|n| n != &name);
                    self.message(format!("{name} 离开队伍"));
                }
            }
            Id::DeleteGroup => self.clear_group(),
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
