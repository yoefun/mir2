//! 只有世界层确认的队伍变化才能生成通知。编码、分发时不持有世界锁。
use super::{LoginConnection, Stage};
use crystal_game_model::{
    classic::map_title,
    locale::{display, Kind},
};
use crystal_server_core::world::{
    party::{Departure, Member, PartyChange},
    SessionId, WorldCommand, WorldProvider,
};
use crystal_shared_proto::{
    login::{CAddMember, CDelMember, CGroupInvite, CSwitchGroup},
    packet::RawPacket,
    scene::SObjectHealth,
    user::group::{
        SAddMember, SDeleteGroup, SDeleteMember, SGroupInvite, SGroupMembersMap,
        SSendMemberLocation, SSwitchGroup,
    },
};

#[derive(Default)]
struct Updates(Vec<(SessionId, Vec<u8>)>);

impl Updates {
    fn send(&mut self, to: SessionId, packet: std::io::Result<RawPacket>) {
        match packet {
            Ok(packet) => self.0.push((to, packet.encode())),
            Err(error) => tracing::warn!(?error, "组队消息编码失败"),
        }
    }

    fn flush(self, conn: &LoginConnection, out: &mut Vec<Vec<u8>>) {
        if self.0.is_empty() {
            return;
        }
        let mut queues = conn.outboxes.lock().unwrap();
        for (sid, bytes) in self.0 {
            if sid == conn.session_id {
                out.push(bytes);
            } else {
                queues.entry(sid).or_default().push(bytes);
            }
        }
    }

    fn add(&mut self, to: SessionId, member: &Member) {
        self.send(
            to,
            SAddMember {
                name: member.name.clone(),
            }
            .encode(),
        );
    }

    fn location(&mut self, to: SessionId, name: &str, x: i32, y: i32) {
        self.send(
            to,
            SSendMemberLocation {
                member_name: name.to_owned(),
                member_location_x: x,
                member_location_y: y,
            }
            .encode(),
        );
    }

    fn health(&mut self, viewer: &Member, target: &Member) {
        let near = |x: i32, y: i32| {
            viewer.x.abs_diff(x).max(viewer.y.abs_diff(y)) <= LoginConnection::DATA_RANGE as u32
        };
        if viewer.map != target.map || !near(target.x, target.y) {
            return;
        }
        for object in &target.health {
            if near(object.x, object.y) {
                self.send(
                    viewer.id,
                    SObjectHealth {
                        object_id: object.id,
                        percent: object.percent,
                        expire: object.expire,
                    }
                    .encode(),
                );
            }
        }
    }

    fn left(&mut self, departure: Departure, kicked: bool) {
        if kicked {
            self.send(departure.id, Ok(SDeleteGroup.encode()));
        }
        let disband = departure.remaining.len() < 2;
        for sid in departure.remaining {
            if disband {
                self.send(sid, Ok(SDeleteGroup.encode()));
            } else {
                self.send(
                    sid,
                    SDeleteMember {
                        name: departure.name.clone(),
                    }
                    .encode(),
                );
            }
        }
    }
}

impl LoginConnection {
    fn party_command(&mut self, command: WorldCommand, out: &mut Vec<Vec<u8>>) {
        if self.stage == Stage::InGame {
            let events = self.world.lock().unwrap().handle_command(command);
            self.handle_world_events(events, out);
        }
    }

    pub(crate) fn handle_switch_group(&mut self, msg: CSwitchGroup, out: &mut Vec<Vec<u8>>) {
        self.party_command(
            WorldCommand::SetAllowGroup {
                session_id: self.session_id,
                allow: msg.allow_group,
            },
            out,
        );
    }

    pub(crate) fn handle_add_member(&mut self, msg: CAddMember, out: &mut Vec<Vec<u8>>) {
        self.party_command(
            WorldCommand::InviteToParty {
                session_id: self.session_id,
                target_name: msg.name,
            },
            out,
        );
    }

    pub(crate) fn handle_del_member(&mut self, msg: CDelMember, out: &mut Vec<Vec<u8>>) {
        self.party_command(
            WorldCommand::KickFromParty {
                session_id: self.session_id,
                target_name: msg.name,
            },
            out,
        );
    }

    pub(crate) fn handle_group_invite(&mut self, msg: CGroupInvite, out: &mut Vec<Vec<u8>>) {
        self.party_command(
            WorldCommand::RespondPartyInvite {
                session_id: self.session_id,
                accept: msg.accept_invite,
            },
            out,
        );
    }

    fn party_map(&self, updates: &mut Updates, to: SessionId, name: &str, map: i32) {
        if let Some(info) = self.world_db.get_map_info(map) {
            let title =
                map_title(&info.file_name).unwrap_or_else(|| display(Kind::Map, map, &info.title));
            updates.send(
                to,
                SGroupMembersMap {
                    player_name: name.to_owned(),
                    player_map: title.to_owned(),
                }
                .encode(),
            );
        }
    }

    fn has_big_map(&self, map: i32) -> bool {
        self.world_db
            .get_map_info(map)
            .is_some_and(|info| info.big_map > 0)
    }

    fn joined(&self, updates: &mut Updates, members: &[Member]) {
        let Some((new, previous)) = members.split_last() else {
            return;
        };
        // 对齐 PlayerObject.GroupInvite。建队时队长先看到自己，之后仅新人接收完整名单。
        if let [leader] = previous {
            updates.add(leader.id, leader);
            self.party_map(updates, leader.id, &leader.name, leader.map);
            updates.location(leader.id, &leader.name, leader.x, leader.y);
        }
        for member in previous {
            updates.add(member.id, new);
            updates.add(new.id, member);
            updates.health(member, new);
            updates.health(new, member);
        }
        updates.add(new.id, new);
        for member in previous {
            self.party_map(updates, member.id, &new.name, new.map);
            self.party_map(updates, new.id, &member.name, member.map);
        }
        self.party_map(updates, new.id, &new.name, new.map);
        for member in previous {
            if self.has_big_map(member.map) {
                updates.location(member.id, &new.name, new.x, new.y);
                updates.location(new.id, &member.name, member.x, member.y);
            }
        }
        updates.location(new.id, &new.name, new.x, new.y);
    }

    pub(super) fn party_changed(&self, event: PartyChange, out: &mut Vec<Vec<u8>>) {
        let mut updates = Updates::default();
        match event {
            PartyChange::Switched(allow_group) => {
                updates.send(self.session_id, SSwitchGroup { allow_group }.encode());
            }
            PartyChange::Invited { to, by } => {
                updates.send(to, SGroupInvite { name: by }.encode());
            }
            PartyChange::Left { departure, kicked } => updates.left(departure, kicked),
            PartyChange::Joined(members) => self.joined(&mut updates, &members),
        }
        updates.flush(self, out);
    }

    pub(super) fn notify_party_exit(&self, departure: Departure) {
        let mut updates = Updates::default();
        updates.left(departure, false);
        updates.flush(self, &mut Vec::new());
    }

    /// 入队时已有完整名单。走动只需同步实际移动者，跨图另发新地图名。
    pub(super) fn broadcast_group_position(&self, changed_map: bool, out: &mut Vec<Vec<u8>>) {
        let (name, recipients) = {
            let world = self.world.lock().unwrap();
            let Some(party) = world.party_for(self.session_id) else {
                return;
            };
            let Some(name) = world.player_name(self.session_id) else {
                return;
            };
            let recipients = party
                .members
                .iter()
                .filter_map(|&sid| {
                    let (map, ..) = world.player_position(sid)?;
                    Some((sid, map))
                })
                .collect::<Vec<_>>();
            (name, recipients)
        };
        let mut updates = Updates::default();
        for (sid, map) in recipients {
            if changed_map {
                self.party_map(&mut updates, sid, &name, self.current_map_index);
            }
            if sid == self.session_id || self.has_big_map(map) {
                updates.location(sid, &name, self.current_x, self.current_y);
            }
        }
        updates.flush(self, out);
    }
}
