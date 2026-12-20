use super::*;

const SECOND: &str = "月光剑士";
const THIRD: &str = "青衣道人";

fn guest(h: &Setup, id: u32, name: &str) -> Pair {
    let mut p = h.client(id);
    p.register(&format!("Party{id:03}"));
    p.create(name, 2);
    p.enter();
    p
}

fn join(leader: &mut Pair, member: &mut Pair, name: &str) {
    leader.act(Action::Invite(name.to_string()));
    assert!(member.tick(0).contains(&Id::GroupInvite));
    assert!(member.act(Action::Reply(true)).contains(&Id::AddMember));
    assert!(leader.tick(0).contains(&Id::AddMember));
}

#[test]
fn two_member_kick_disbands_for_both_and_the_old_leader_can_be_invited() {
    let h = Setup::new();
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    join(&mut a, &mut b, SECOND);
    assert!(a
        .act(Action::Kick(SECOND.into()))
        .contains(&Id::DeleteGroup));
    assert!(b.tick(0).contains(&Id::DeleteGroup));
    for p in [&a, &b] {
        assert!(p.client.play.social.group.is_empty());
        assert!(h
            .world
            .lock()
            .unwrap()
            .party_members_for_session(p.server.session_id)
            .is_none());
    }
    join(&mut b, &mut a, ROLE);
    assert_eq!(a.client.play.social.group, [SECOND, ROLE]);
}

#[test]
fn switching_off_clears_both_rosters_and_inviting_switches_the_leader_back_on() {
    let h = Setup::new();
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    join(&mut a, &mut b, SECOND);
    assert!(b.act(Action::SwitchGroup).contains(&Id::SwitchGroup));
    assert!(b.client.play.social.group.is_empty());
    assert!(!b.client.play.social.allow_group);
    assert!(a.tick(0).contains(&Id::DeleteGroup));
    join(&mut b, &mut a, ROLE);
    assert!(b.client.play.social.allow_group);
}

#[test]
fn invite_cooldown_applies_to_rejections_without_replaying_a_pending_dialog() {
    let mut h = Setup::new();
    h.configure_ini("Setup.ini", "[Game]\nGroupInviteDelay=725\n");
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    a.act(Action::Invite(ROLE.into()));
    a.tick(724);
    a.act(Action::Invite(SECOND.into()));
    assert!(!b.tick(0).contains(&Id::GroupInvite));
    a.tick(1);
    a.act(Action::Invite(SECOND.into()));
    assert!(b.tick(0).contains(&Id::GroupInvite));
    a.act(Action::Invite(SECOND.into()));
    assert!(!b.tick(0).contains(&Id::GroupInvite));
    b.act(Action::Reply(false));
    a.tick(0);
    assert!(a
        .client
        .play
        .messages
        .iter()
        .any(|m| m.contains("拒绝了你的组队邀请")));
    a.tick(725);
    join(&mut a, &mut b, SECOND);
    let replay = b.send(
        login::CGroupInvite {
            accept_invite: true,
        }
        .encode()
        .unwrap(),
    );
    assert!(!replay.contains(&Id::AddMember));
    assert!(!a.tick(0).contains(&Id::AddMember));
}

fn count(ids: &[Id], packet: Id) -> usize {
    ids.iter().filter(|&&id| id == packet).count()
}

#[test]
fn newcomers_get_an_ordered_list_while_existing_members_get_one_delta_and_nearby_health() {
    let h = Setup::configure(false, |db| {
        for map in &mut db.map_infos {
            map.big_map = 1;
        }
    });
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    let mut outsider = guest(&h, 4, "散客甲");
    a.tick(50);
    b.tick(0);
    c.tick(0);
    outsider.tick(0);
    join(&mut a, &mut b, SECOND);
    a.tick(2000);
    a.act(Action::Invite(THIRD.to_string()));
    assert!(c.tick(0).contains(&Id::GroupInvite));
    let ids = c.act(Action::Reply(true));
    let party_frames: Vec<_> = ids
        .into_iter()
        .filter(|id| {
            matches!(
                id,
                Id::AddMember | Id::GroupMembersMap | Id::SendMemberLocation | Id::ObjectHealth
            )
        })
        .collect();
    assert_eq!(
        party_frames,
        [
            Id::AddMember,
            Id::ObjectHealth,
            Id::AddMember,
            Id::ObjectHealth,
            Id::AddMember,
            Id::GroupMembersMap,
            Id::GroupMembersMap,
            Id::GroupMembersMap,
            Id::SendMemberLocation,
            Id::SendMemberLocation,
            Id::SendMemberLocation
        ]
    );
    assert!(c.client.play.nearby[&1].health.is_some());
    for member in [&mut a, &mut b] {
        let frames = member.tick(0);
        for id in [
            Id::AddMember,
            Id::GroupMembersMap,
            Id::SendMemberLocation,
            Id::ObjectHealth,
        ] {
            assert_eq!(count(&frames, id), 1, "{id:?} {frames:?}");
        }
        assert!(member.client.play.nearby[&3].health.is_some());
    }
    for member in [&a, &b, &c] {
        assert_eq!(member.client.play.social.group, [ROLE, SECOND, THIRD]);
        let locations = &member.client.play.social.locations;
        assert_eq!(locations.len(), 3);
        for (name, player) in [(ROLE, &a), (SECOND, &b), (THIRD, &c)] {
            assert_eq!(locations[name].map, "比奇省");
            assert_eq!(
                locations[name].position,
                Some(player.client.play.motion.pos)
            );
        }
    }
    let peer = outsider.tick(0);
    assert!(!peer.iter().any(|id| matches!(
        id,
        Id::AddMember | Id::ObjectHealth | Id::GroupMembersMap | Id::SendMemberLocation
    )));
    assert!(outsider.client.play.social.group.is_empty());
}

#[test]
fn moving_and_crossing_a_portal_update_only_that_members_coordinates_and_map() {
    let h = Setup::configure(false, |db| {
        for map in &mut db.map_infos {
            map.big_map = 1;
        }
    });
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    join(&mut a, &mut b, SECOND);
    a.tick(2000);
    join(&mut a, &mut c, THIRD);
    b.tick(0);
    a.act(Action::Step(2, true));
    for other in [&mut b, &mut c] {
        let frames = other.tick(0);
        assert_eq!(count(&frames, Id::SendMemberLocation), 1, "{frames:?}");
        assert_eq!(count(&frames, Id::GroupMembersMap), 0);
        assert_eq!(
            other.client.play.social.locations[ROLE].position,
            Some(Position { x: 10, y: 8 })
        );
    }
    a.tick(600);
    a.act(Action::Step(2, false));
    assert_eq!(a.client.play.map.file, "3");
    for other in [&mut b, &mut c] {
        let frames = other.tick(0);
        assert_eq!(count(&frames, Id::SendMemberLocation), 1, "{frames:?}");
        assert_eq!(count(&frames, Id::GroupMembersMap), 1);
        assert!(
            frames.iter().position(|&id| id == Id::GroupMembersMap)
                < frames.iter().position(|&id| id == Id::SendMemberLocation)
        );
        let loc = &other.client.play.social.locations[ROLE];
        assert_eq!(loc.map, a.client.play.map.display_name());
        assert_eq!(loc.position, Some(Position { x: 2, y: 4 }));
        assert_eq!(other.client.play.social.locations[SECOND].map, "比奇省");
    }
    a.tick(600);
    a.act(Action::Turn(2));
    assert!(!b.tick(0).contains(&Id::SendMemberLocation));
}

#[test]
fn leader_disconnect_promotes_the_next_member_and_last_logout_dissolves_the_party() {
    let h = Setup::new();
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    join(&mut a, &mut b, SECOND);
    a.tick(2000);
    join(&mut a, &mut c, THIRD);
    b.tick(0);
    assert!(!b
        .act(Action::Kick(THIRD.into()))
        .contains(&Id::DeleteMember));
    assert!(!c.tick(0).contains(&Id::DeleteGroup));
    drop(a);
    for member in [&mut b, &mut c] {
        assert!(member.tick(0).contains(&Id::DeleteMember));
        assert_eq!(member.client.play.social.group, [SECOND, THIRD]);
        assert!(!member.client.play.social.locations.contains_key(ROLE));
    }
    assert_eq!(h.world.lock().unwrap().party_for(3).unwrap().leader, 2);
    c.logout();
    assert!(b.tick(0).contains(&Id::DeleteGroup));
    assert!(h.world.lock().unwrap().party_for(2).is_none());
    assert!(b.client.play.social.locations.is_empty());
    c.enter();
    assert!(c.client.play.social.group.is_empty());
    assert!(c.client.play.social.locations.is_empty());
}

#[test]
fn invitations_do_not_survive_logout_or_a_change_of_leadership() {
    let h = Setup::new();
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    a.act(Action::Invite(SECOND.into()));
    assert!(b.tick(0).contains(&Id::GroupInvite));
    join(&mut c, &mut a, ROLE);
    assert!(!b.act(Action::Reply(true)).contains(&Id::AddMember));
    assert!(b.client.play.social.group.is_empty());
    c.tick(2000);
    c.act(Action::Invite(SECOND.into()));
    assert!(b.tick(0).contains(&Id::GroupInvite));
    c.logout();
    c.enter();
    assert!(!b.act(Action::Reply(true)).contains(&Id::AddMember));
    assert!(h.world.lock().unwrap().party_for(3).is_none());
    assert!(b.client.play.social.locations.is_empty());
}

#[test]
fn two_outstanding_invites_cannot_both_claim_the_fifteenth_seat() {
    let mut h = Setup::new();
    h.configure_ini("Setup.ini", "[Game]\nGroupInviteDelay=0\n");
    let mut a = h.player();
    let mut members = Vec::new();
    for i in 2..=14 {
        let name = format!("队友{i:02}");
        let mut p = guest(&h, i, &name);
        join(&mut a, &mut p, &name);
        members.push(p);
    }
    let mut last = guest(&h, 15, SECOND);
    let mut other = guest(&h, 16, THIRD);
    for (name, p) in [(SECOND, &mut last), (THIRD, &mut other)] {
        a.act(Action::Invite(name.into()));
        assert!(p.tick(0).contains(&Id::GroupInvite));
    }
    assert_eq!(count(&last.act(Action::Reply(true)), Id::AddMember), 15);
    assert!(!other.act(Action::Reply(true)).contains(&Id::AddMember));
    assert!(other
        .client
        .play
        .messages
        .iter()
        .any(|s| s.contains("人数已经达到上限")));
    assert!(other.client.play.social.group.is_empty());
    for p in members.iter_mut().chain([&mut a, &mut last]) {
        p.tick(0);
        assert_eq!(p.client.play.social.group.len(), 15);
        assert_eq!(p.client.play.social.locations.len(), 15);
        assert_eq!(p.client.play.social.group.last().unwrap(), SECOND);
    }
    a.act(Action::Invite(THIRD.into()));
    assert!(!other.tick(0).contains(&Id::GroupInvite));
    a.act(Action::Kick(SECOND.into()));
    last.tick(0);
    assert!(last.client.play.social.group.is_empty());
    join(&mut a, &mut other, THIRD);
    assert_eq!(other.client.play.social.group.len(), 15);
}

#[test]
fn quest_kills_count_at_sixteen_tiles_but_not_at_seventeen_or_on_another_map() {
    let h = Setup::with_quests(true);
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    let mut d = guest(&h, 4, "云游僧人");
    for p in [&mut a, &mut b, &mut c, &mut d] {
        assert!(p.act(Action::AcceptQuest(5)).contains(&Id::ChangeQuest));
    }
    join(&mut a, &mut b, SECOND);
    a.tick(2000);
    join(&mut a, &mut c, THIRD);
    a.tick(2000);
    join(&mut a, &mut d, "云游僧人");
    let area = a.server.current_map_index;
    let other = h.db.get_map_info_by_file_name("3").unwrap().index;
    for (p, map, x) in [
        (&mut a, area, 4),
        (&mut b, area, 20),
        (&mut c, area, 21),
        (&mut d, other, 4),
    ] {
        skills::travel(&h, p, map, x, 6);
        assert_eq!(p.client.play.motion.pos, Position { x, y: 6 });
    }
    assert!(h.world.lock().unwrap().apply_quest_kill_for_player(1, 30));
    for (p, expected) in [
        (&mut a, true),
        (&mut b, true),
        (&mut c, false),
        (&mut d, false),
    ] {
        p.tick(0);
        assert_eq!(
            p.client.play.social.active[&5]
                .iter()
                .any(|s| s.contains("1/10")),
            expected
        );
    }
    b.logout();
    b.enter();
    assert!(b.client.play.social.active[&5]
        .iter()
        .any(|s| s.contains("1/10")));
}

#[test]
fn kill_experience_uses_this_world_rate_and_only_living_teammates_on_the_same_map() {
    use crystal_server_core::stats::Stat;
    let mut h = Setup::configure(false, |db| {
        let target = db.monster_infos.iter_mut().find(|m| m.index == 39).unwrap();
        target.level = 1;
        target.experience = 20;
        target.stats.set(Stat::HP, 1);
        target.stats.set(Stat::Agility, 0);
        target.move_speed = 60_000;
        target.view_range = 0;
        let map = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == "0")
            .unwrap();
        map.respawns.push(map::RespawnInfo {
            monster_index: 39,
            location_x: 9,
            location_y: 8,
            count: 1,
            spread: 0,
            delay: 30,
            random_delay: 0,
            direction: 0,
            route_path: String::new(),
            respawn_index: 7,
            save_respawn_time: false,
            respawn_ticks: 0,
        });
    });
    h.configure_ini("Setup.ini", "[Game]\nGroupInviteDelay=0\nExpRate=2\n");
    let mut a = h.player();
    let mut b = guest(&h, 2, SECOND);
    let mut c = guest(&h, 3, THIRD);
    join(&mut a, &mut b, SECOND);
    join(&mut a, &mut c, THIRD);
    let mut dead = guest(&h, 4, "阵亡队友");
    join(&mut a, &mut dead, "阵亡队友");
    h.world.lock().unwrap().set_player_hp_mp(4, 0, 0).unwrap();
    let other = h.db.get_map_info_by_file_name("3").unwrap().index;
    skills::travel(&h, &mut c, other, 8, 8);
    skills::arm(&h);
    a.act(Action::Attack(2));
    let frames = a.tick(350);
    assert!(frames.contains(&Id::ObjectDied), "{frames:?}");
    assert_eq!(count(&frames, Id::GainExperience), 1);
    assert_eq!(count(&b.tick(0), Id::GainExperience), 1);
    assert!(!c.tick(0).contains(&Id::GainExperience));
    assert!(!dead.tick(0).contains(&Id::GainExperience));
    assert_eq!(h.world.lock().unwrap().player_experience(4), Some(0));
    for (p, expected) in [(&mut a, 26), (&mut b, 26), (&mut c, 0)] {
        assert_eq!(p.client.play.user.as_ref().unwrap().experience, expected);
        p.logout();
        p.enter();
        assert_eq!(p.client.play.user.as_ref().unwrap().experience, expected);
    }
}
