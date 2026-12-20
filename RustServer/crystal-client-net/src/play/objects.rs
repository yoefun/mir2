use super::*;
use crystal_game_model::locale::{label, Kind};
use crystal_shared_proto::npc::{SNpcImageUpdate, SObjectNpc};

/// 宠物名的括号内是主人名，保持原样。先查完整名字，避免切开含括号的怪物名。
fn monster_name(name: String) -> String {
    let translated = label(Kind::Monster, &name);
    if translated != name {
        return translated.to_owned();
    }
    if let Some((base, owner)) = name.split_once('(').filter(|(_, o)| o.ends_with(')')) {
        let translated = label(Kind::Monster, base);
        if translated != base {
            return format!("{translated}({owner}");
        }
    }
    name
}

impl Play {
    fn add(
        &mut self,
        id: u32,
        kind: ObjectKind,
        name: String,
        at: Position,
        dir: u8,
        hidden: bool,
        dead: bool,
    ) {
        if self.is_me(id) {
            return;
        }
        let mut motion = Motion::default();
        motion.set(at, dir, if dead { Pose::Dead } else { Pose::Idle }, 0);
        self.nearby.insert(
            id,
            Actor {
                guild_name: String::new(),
                name_colour_argb: -1,
                kind,
                name,
                motion,
                guard_slash: None,
                hidden,
                health: None,
                health_until: 0,
                quests: vec![],
                condition: Condition::default(),
            },
        );
    }

    fn move_object(&mut self, m: SObjectTurnWalkRun, pose: Pose, now: u64) {
        let location = pos(m.location_x, m.location_y);
        if self.is_me(m.object_id) {
            self.location(location, m.direction, now, false);
        } else if let Some(obj) = self.nearby.get_mut(&m.object_id) {
            if pose != Pose::Idle || location != obj.motion.pos {
                obj.guard_slash = None;
            }
            obj.motion.set(location, m.direction, pose, now);
        }
    }

    pub(super) fn pose(&mut self, id: u32, dir: Option<u8>, pose: Pose, now: u64) {
        let motion = if self.is_me(id) {
            &mut self.motion
        } else if let Some(o) = self.nearby.get_mut(&id) {
            o.guard_slash = None;
            &mut o.motion
        } else {
            return;
        };
        if !motion.pose.is_corpse() || pose == Pose::Idle {
            motion.set(motion.pos, dir.unwrap_or(motion.dir), pose, now);
        }
    }

    pub(super) fn swing_effect(
        &mut self,
        owner: u32,
        from: Position,
        spell: u8,
        level: u8,
        direction: u8,
        now: u64,
    ) {
        if matches!(spell, 2 | 3 | 4 | 8) {
            self.queue_cast(Cast {
                at: now,
                owner,
                from,
                spell,
                level,
                direction,
                target_id: 0,
                to: from,
            });
        }
    }

    fn queue_cast(&mut self, cast: Cast) {
        if classic::skill(cast.spell).is_none() || cast.direction > 7 {
            return;
        }
        self.queue_animation(cast);
    }

    // 地图效果单独校验后共用有界动画队列，不注册为玩家可用技能。
    fn queue_animation(&mut self, cast: Cast) {
        if self.casts.len() >= 48 {
            self.casts.pop_front();
        }
        self.casts.push_back(cast);
    }

    pub(super) fn apply_object(&mut self, id: Id, b: &[u8], now: u64) -> io::Result<bool> {
        match id {
            Id::PlayerUpdate => {
                let m = SPlayerUpdate::decode(b)?;
                if let Some(Actor {
                    kind: ObjectKind::Player { armour, weapon, .. },
                    ..
                }) = self.nearby.get_mut(&m.object_id)
                {
                    *armour = m.armour;
                    *weapon = m.weapon;
                }
            }
            Id::ObjectPlayer => {
                let m = SObjectPlayer::decode(b)?;
                if classic::playable(m.class, m.gender) {
                    let kind = ObjectKind::Player {
                        class: m.class,
                        gender: m.gender,
                        hair: m.hair,
                        armour: m.armour,
                        weapon: m.weapon,
                    };
                    self.add(
                        m.object_id,
                        kind,
                        m.name,
                        pos(m.location_x, m.location_y),
                        m.direction,
                        m.hidden,
                        m.dead,
                    );
                    if let Some(o) = self.nearby.get_mut(&m.object_id) {
                        o.guild_name = m.guild_name;
                        o.name_colour_argb = m.name_colour_argb;
                        o.condition = Condition {
                            poison: m.poison,
                            shield: m.effect == 6 || m.buffs.contains(&24),
                        };
                    }
                }
            }
            Id::ObjectMonster => {
                let m = SObjectMonster::decode(b)?;
                self.add(
                    m.object_id,
                    ObjectKind::Monster(m.image),
                    monster_name(m.name),
                    pos(m.location_x, m.location_y),
                    m.direction,
                    m.hidden,
                    m.dead,
                );
                if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    if m.dead && m.skeleton {
                        o.motion.set(o.motion.pos, m.direction, Pose::Skeleton, now);
                    }
                    o.condition.poison = m.poison;
                }
            }
            Id::ObjectNpc => {
                let m = SObjectNpc::decode(b)?;
                self.add(
                    m.object_id,
                    ObjectKind::Npc(m.image),
                    label(Kind::Npc, &m.name).into(),
                    pos(m.location_x, m.location_y),
                    m.direction,
                    false,
                    false,
                );
                if let Some(npc) = self.nearby.get_mut(&m.object_id) {
                    npc.quests = m.quest_ids
                }
            }
            Id::NPCImageUpdate => {
                let m = SNpcImageUpdate::decode(b)?;
                if let Some(npc) = self.nearby.get_mut(&m.object_id) {
                    npc.kind = ObjectKind::Npc(m.image);
                }
            }
            Id::ObjectItem => {
                let m = SObjectItem::decode(b)?;
                self.add(
                    m.object_id,
                    ObjectKind::Item(m.image),
                    label(Kind::Item, &m.name).into(),
                    pos(m.location_x, m.location_y),
                    0,
                    false,
                    false,
                );
            }
            Id::ObjectGold => {
                let m = SObjectGold::decode(b)?;
                self.add(
                    m.object_id,
                    ObjectKind::Gold(m.gold),
                    format!("金币 × {}", m.gold),
                    pos(m.location_x, m.location_y),
                    0,
                    false,
                    false,
                );
            }
            Id::MapEffect => {
                let m = SMapEffect::decode(b)?;
                if m.effect == 12 && m.value < 8 {
                    let from = pos(m.location_x, m.location_y);
                    self.queue_animation(Cast {
                        owner: 0,
                        from,
                        to: from,
                        target_id: 0,
                        direction: m.value,
                        spell: 201,
                        level: 0,
                        at: now,
                    });
                }
            }
            Id::ObjectSpell => {
                let m = SObjectSpell::decode(b)?;
                if matches!(m.spell, 39 | 73 | 200) || (m.spell == 201 && m.direction > 0) {
                    // 火墙、困魔咒、掘地僵尸洞口和挖矿碎石。初始碎石不可见。
                    self.add(
                        m.object_id,
                        ObjectKind::Spell(m.spell),
                        String::new(),
                        pos(m.location_x, m.location_y),
                        m.direction,
                        false,
                        false,
                    );
                }
            }
            Id::ObjectRemove => {
                let oid = SObjectRemove::decode(b)?.object_id;
                self.nearby.remove(&oid);
                if Some(oid) == self.target {
                    self.target = None;
                    self.stop();
                }
                if self.merchant.id == Some(oid) {
                    self.merchant = Merchant::default();
                }
            }
            Id::ObjectHarvest => self.move_object(SObjectHarvest::decode(b)?.0, Pose::Harvest, now),
            Id::ObjectHarvested => {
                self.move_object(SObjectHarvested::decode(b)?.0, Pose::Skeleton, now)
            }
            Id::ObjectTurn => self.move_object(SObjectTurn::decode(b)?.0, Pose::Idle, now),
            Id::ObjectWalk => self.move_object(SObjectWalk::decode(b)?.0, Pose::Walk, now),
            Id::ObjectRun => self.move_object(SObjectRun::decode(b)?.0, Pose::Run, now),
            Id::ObjectPushed | Id::ObjectDash => {
                let m = if id == Id::ObjectPushed {
                    SObjectPushed::decode(b)?.0
                } else {
                    SObjectDash::decode(b)?.0
                };
                if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    o.motion
                        .displace(pos(m.location_x, m.location_y), m.direction, now);
                }
            }
            Id::ColourChanged => {
                let colour = SColourChanged::decode(b)?;
                if let Some(user) = &mut self.user {
                    user.name_colour_argb = colour.name_colour_argb;
                }
            }
            Id::ObjectColourChanged => {
                let m = SObjectColourChanged::decode(b)?;
                if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    o.name_colour_argb = m.name_colour_argb;
                }
            }
            Id::ObjectName => {
                let name = SObjectName::decode(b)?;
                if let Some(object) = self.nearby.get_mut(&name.object_id) {
                    object.name = if matches!(object.kind, ObjectKind::Monster(_)) {
                        monster_name(name.name)
                    } else {
                        name.name
                    };
                }
            }
            Id::ObjectDashFail => self.move_object(SObjectDashFail::decode(b)?.0, Pose::Idle, now),
            Id::ObjectHidden | Id::ObjectHide | Id::ObjectShow => {
                let (oid, hidden) = match id {
                    Id::ObjectHide => (SObjectHide::decode(b)?.object_id, true),
                    Id::ObjectShow => (SObjectShow::decode(b)?.object_id, false),
                    _ => {
                        let m = SObjectHidden::decode(b)?;
                        (m.object_id, m.hidden)
                    }
                };
                self.show_or_hide(id, oid, hidden, now);
            }
            Id::ObjectHealth => {
                let m = SObjectHealth::decode(b)?;
                if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    o.health = Some(m.percent.min(100));
                    o.health_until = now
                        .saturating_add(u64::from(m.expire) * 1000)
                        .max(o.health_until);
                }
            }
            Id::ObjectRangeAttack => self.ranged_attack(SObjectRangeAttack::decode(b)?, now),
            Id::ObjectAttack => {
                let m = SObjectAttack::decode(b)?;
                if let Some(actor) = self.nearby.get_mut(&m.object_id).filter(|a| {
                    matches!(a.kind, ObjectKind::Monster(0 | 1))
                        && !a.hidden
                        && !a.motion.pose.is_corpse()
                        && m.direction < 8
                }) {
                    let mut strike = actor.motion;
                    strike.set(
                        pos(m.location_x, m.location_y),
                        m.direction,
                        Pose::Swing,
                        now,
                    );
                    actor.guard_slash = Some(strike);
                    return Ok(true);
                }
                let pose = if m.attack_type == 1
                    && self
                        .nearby
                        .get(&m.object_id)
                        .is_some_and(|actor| actor.kind == ObjectKind::Monster(61))
                {
                    Pose::Swing2
                } else {
                    Pose::Swing
                };
                self.pose(m.object_id, Some(m.direction), pose, now);
                if !self.is_me(m.object_id) {
                    self.swing_effect(
                        m.object_id,
                        pos(m.location_x, m.location_y),
                        m.spell,
                        m.level,
                        m.direction,
                        now,
                    );
                }
            }
            Id::Magic => {
                let m = SMagic::decode(b)?;
                if let Some(owner) = self.user.as_ref().map(|u| u.object_id).filter(|_| m.cast) {
                    self.queue_cast(Cast {
                        at: now,
                        owner,
                        spell: m.spell,
                        level: m.level,
                        direction: self.motion.dir,
                        from: self.motion.pos,
                        target_id: m.target_id,
                        to: pos(m.target_x, m.target_y),
                    });
                }
            }
            Id::ObjectMagic => {
                let m = SObjectMagic::decode(b)?;
                if m.cast
                    && (m.self_broadcast || !self.is_me(m.object_id))
                    && classic::skill(m.spell).is_some()
                {
                    self.pose(m.object_id, Some(m.direction), Pose::Cast, now);
                    self.queue_cast(Cast {
                        at: now,
                        owner: m.object_id,
                        spell: m.spell,
                        level: m.level,
                        direction: m.direction,
                        from: pos(m.location_x, m.location_y),
                        target_id: m.target_id,
                        to: pos(m.target_x, m.target_y),
                    });
                }
            }
            Id::ObjectStruck => {
                let m = SObjectStruck::decode(b)?;
                self.pose(m.object_id, Some(m.direction), Pose::Hit, now);
            }
            Id::Struck => {
                SStruck::decode(b)?;
                if !self.dead {
                    self.motion
                        .set(self.motion.pos, self.motion.dir, Pose::Hit, now);
                }
            }
            Id::DamageIndicator => {
                let m = SDamageIndicator::decode(b)?;
                let on_self = self.is_me(m.object_id);
                let location = if on_self {
                    self.motion.pos
                } else if let Some(o) = self.nearby.get(&m.object_id) {
                    o.motion.pos
                } else {
                    return Ok(true);
                };
                if self.effects.len() >= 24 {
                    self.effects.pop_front();
                }
                self.effects.push_back(Effect {
                    pos: location,
                    on_self,
                    missed: m.damage_type == 1,
                    amount: m.damage,
                    at: now,
                });
            }
            Id::ObjectDied => {
                let m = SObjectDied::decode(b)?;
                self.pose(m.object_id, Some(m.direction), Pose::Dead, now);
                if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    o.condition = Condition::default();
                    o.health = Some(0)
                }
                if self.target == Some(m.object_id) {
                    self.target = None;
                    self.stop()
                }
            }
            Id::ObjectRevived => {
                let oid = SObjectRevived::decode(b)?.object_id;
                if let Some(o) = self.nearby.get_mut(&oid) {
                    o.health = Some(100);
                    o.condition = Condition::default();
                }
                self.pose(oid, None, Pose::Idle, now)
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[test]
fn pets_keep_owner_suffix_and_custom_monster_names_are_not_trimmed() {
    for (server, expected) in [
        ("Shinsu1(无名1)", "神兽(无名1)"),
        ("BoneFamiliar(小二)", "骷髅(小二)"),
        ("AxeSkeleton0(Deer)", "掷斧骷髅(Deer)"),
        ("Deer1", "鹿"),
        ("玩家自定义1(某人)", "玩家自定义1(某人)"),
        ("Shinsu1(未闭合", "Shinsu1(未闭合"),
    ] {
        assert_eq!(monster_name(server.to_owned()), expected);
    }
}
