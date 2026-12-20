//! 组队不写入角色存档。名单按加入顺序保存，第一个在线成员为队长。
//! 在一次世界状态变更中生成通知和名单快照，连接层不再重新猜测请求是否成功。
use super::{SessionId, World, WorldEvent, WorldProvider};
use std::collections::HashMap;

pub type PartyId = u32;
pub use crystal_game_model::classic::MAX_GROUP_SIZE;

#[derive(Clone, Debug)]
pub struct Party {
    pub id: PartyId,
    pub leader: SessionId,
    pub members: Vec<SessionId>,
}

#[derive(Clone, Debug)]
pub struct PartyManager {
    pub next_id: PartyId,
    pub parties: HashMap<PartyId, Party>,
}

impl Default for PartyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PartyManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            parties: HashMap::new(),
        }
    }

    fn create(&mut self, leader: SessionId) -> PartyId {
        while self.parties.contains_key(&self.next_id) {
            self.next_id = self.next_id.wrapping_add(1).max(1);
        }
        let id = self.next_id;
        self.next_id = id.wrapping_add(1).max(1);
        self.parties.insert(
            id,
            Party {
                id,
                leader,
                members: vec![leader],
            },
        );
        id
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub id: SessionId,
    pub name: String,
    pub map: i32,
    pub x: i32,
    pub y: i32,
    pub health: Vec<MemberHealth>,
}

#[derive(Clone, Debug)]
pub struct MemberHealth {
    pub id: u32,
    pub percent: u8,
    pub expire: u8,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug)]
pub struct Departure {
    pub id: SessionId,
    pub name: String,
    pub remaining: Vec<SessionId>,
}

#[derive(Clone, Debug)]
pub enum PartyChange {
    Switched(bool),
    Invited { to: SessionId, by: String },
    Joined(Vec<Member>),
    Left { departure: Departure, kicked: bool },
}

fn message(id: SessionId, text: impl Into<String>) -> WorldEvent {
    WorldEvent::PartySystemMessage {
        session_id: id,
        message: text.into(),
    }
}

impl<P: WorldProvider> World<P> {
    pub fn party_for(&self, id: SessionId) -> Option<&Party> {
        self.parties.parties.get(&self.players.get(&id)?.party_id?)
    }

    pub fn leave_party(&mut self, id: SessionId) -> Option<Departure> {
        let leaver = self.players.get_mut(&id)?;
        let party_id = leaver.party_id.take()?;
        let party = self.parties.parties.get_mut(&party_id)?;
        let name = leaver.name.clone();
        party.members.retain(|&other| other != id);
        let remaining = party.members.clone();
        if remaining.len() < 2 {
            self.parties.parties.remove(&party_id);
            for other in &remaining {
                if let Some(player) = self
                    .players
                    .get_mut(other)
                    .filter(|p| p.party_id == Some(party_id))
                {
                    player.party_id = None;
                }
            }
        } else {
            party.leader = remaining[0];
        }
        Some(Departure {
            id,
            name,
            remaining,
        })
    }

    pub(super) fn switch_group(
        &mut self,
        id: SessionId,
        allow: bool,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.allow_group = allow;
        events.push(WorldEvent::PartyChanged(PartyChange::Switched(allow)));
        if !allow {
            player.pending_group_invite_from = None;
            if let Some(departure) = self.leave_party(id) {
                events.push(WorldEvent::PartyChanged(PartyChange::Left {
                    departure,
                    kicked: false,
                }));
            }
        }
    }

    pub(super) fn invite_to_party(
        &mut self,
        id: SessionId,
        name: &str,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(inviter) = self.players.get_mut(&id) else {
            return;
        };
        if inviter.next_group_invite_time_ms > self.time_ms {
            return;
        }
        // PlayerObject.AddMember 在检查权限和名字前开始冷却，失败也消耗本次机会。
        inviter.next_group_invite_time_ms = self
            .time_ms
            .saturating_add(self.setup.game.group_invite_delay_ms);
        let by = inviter.name.clone();
        let result = self.check_invitation(id, name.trim());
        match result {
            Ok(to) => {
                self.players.get_mut(&to).unwrap().pending_group_invite_from = Some(id);
                self.switch_group(id, true, events);
                events.push(WorldEvent::PartyChanged(PartyChange::Invited { to, by }));
            }
            Err(error) => events.push(message(id, error)),
        }
    }

    fn check_invitation(&self, id: SessionId, name: &str) -> Result<SessionId, String> {
        if let Some(party) = self.party_for(id) {
            if party.leader != id {
                return Err("你不是队长，不能邀请其他玩家加入队伍。".into());
            }
            if party.members.len() >= MAX_GROUP_SIZE {
                return Err("你的队伍人数已经达到上限。".into());
            }
        }
        if name.is_empty() {
            return Err("请输入玩家名字。".into());
        }
        let to = self
            .find_session_by_name(name)
            .ok_or_else(|| format!("未找到玩家 {name}。"))?;
        let target = &self.players[&to];
        if id == to {
            Err("你不能把自己加入队伍。".into())
        } else if !target.allow_group {
            Err(format!("{name} 未开启允许组队。"))
        } else if target.party_id.is_some() {
            Err(format!("{name} 已经在其他队伍中了。"))
        } else if target.pending_group_invite_from.is_some() {
            Err(format!("{name} 已经在处理另一位玩家的组队邀请。"))
        } else {
            Ok(to)
        }
    }

    pub(super) fn kick_from_party(
        &mut self,
        id: SessionId,
        name: &str,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(party) = self.party_for(id) else {
            events.push(message(id, "你当前不在任何队伍中。"));
            return;
        };
        if party.leader != id {
            events.push(message(id, "你不是队长，不能将成员移出队伍。"));
            return;
        }
        let name = name.trim();
        let Some(&target) = party.members.iter().find(|sid| {
            self.players
                .get(*sid)
                .is_some_and(|p| p.name.eq_ignore_ascii_case(name))
        }) else {
            events.push(message(id, format!("玩家 {name} 不在你的队伍中。")));
            return;
        };
        if let Some(departure) = self.leave_party(target) {
            events.push(WorldEvent::PartyChanged(PartyChange::Left {
                departure,
                kicked: true,
            }));
        }
    }

    pub(super) fn respond_to_party(
        &mut self,
        id: SessionId,
        accept: bool,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(target) = self.players.get_mut(&id) else {
            return;
        };
        // 无论同意、拒绝还是邀请已失效，原邀请都只能消费一次。
        let Some(from) = target.pending_group_invite_from.take() else {
            events.push(message(id, "你当前没有收到任何组队邀请。"));
            return;
        };
        if !accept {
            events.push(message(
                from,
                format!("{} 拒绝了你的组队邀请。", target.name),
            ));
            return;
        }
        if target.party_id.is_some() || !target.allow_group {
            events.push(message(id, "你当前无法加入其他队伍。"));
            return;
        }
        let Some(inviter) = self.players.get(&from) else {
            events.push(message(id, "组队发起者已下线。"));
            return;
        };
        if !inviter.allow_group {
            events.push(message(
                id,
                format!("{} 当前未开启允许组队。", inviter.name),
            ));
            return;
        }
        let party_id = if let Some(party) = self.party_for(from) {
            if party.leader != from {
                events.push(message(
                    id,
                    format!("{} 已经不是该队伍的队长了。", inviter.name),
                ));
                return;
            }
            if party.members.len() >= MAX_GROUP_SIZE {
                events.push(message(
                    id,
                    format!("{} 的队伍人数已经达到上限。", inviter.name),
                ));
                return;
            }
            party.id
        } else {
            let pid = self.parties.create(from);
            self.players.get_mut(&from).unwrap().party_id = Some(pid);
            pid
        };
        self.players.get_mut(&id).unwrap().party_id = Some(party_id);
        let party = self.parties.parties.get_mut(&party_id).unwrap();
        party.members.push(id);
        let joined = self.join_snapshot(party_id, id);
        events.push(WorldEvent::PartyChanged(PartyChange::Joined(joined)));
    }

    fn join_snapshot(&self, party_id: PartyId, newcomer: SessionId) -> Vec<Member> {
        let map = self.players[&newcomer].map_index;
        let mut members = self.parties.parties[&party_id]
            .members
            .iter()
            .filter_map(|&id| {
                let p = self.players.get(&id)?;
                let mut health = Vec::new();
                if p.map_index == map {
                    if let Some((x, y, percent)) = self.health_at(map, id) {
                        health.push(MemberHealth {
                            id,
                            percent,
                            expire: self.revealed_seconds(id).unwrap_or(5),
                            x,
                            y,
                        });
                    }
                }
                Some(Member {
                    id,
                    name: p.name.clone(),
                    map: p.map_index,
                    x: p.x,
                    y: p.y,
                    health,
                })
            })
            .collect::<Vec<_>>();
        // 只扫描新成员所在地图一次，避免给每位队员遍历所有怪物。
        if let Some(monsters) = self.monsters.get(&map) {
            for pet in monsters.iter().filter(|m| m.is_pet && !m.dead) {
                let Some(owner) = members
                    .iter_mut()
                    .find(|p| p.map == map && Some(p.id) == pet.owner_session_id)
                else {
                    continue;
                };
                let Some(info) = self.provider.get_monster_info(pet.monster_index) else {
                    continue;
                };
                let percent =
                    (i64::from(pet.hp) * 100 / i64::from(pet.max_hp(info))).clamp(0, 100) as u8;
                let id = pet.id as u32;
                owner.health.push(MemberHealth {
                    id,
                    percent,
                    expire: self.revealed_seconds(id).unwrap_or(5),
                    x: pet.x,
                    y: pet.y,
                });
            }
        }
        members
    }
}
