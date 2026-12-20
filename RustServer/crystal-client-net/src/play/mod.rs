//! 会话内的权威快照和动作计划。头部坐标为地图格，渲染层自行插值。
mod actions;
mod attributes;
pub use attributes::Attributes;
mod guild;
pub use guild::{GuildAction, GuildPrompt};
mod items;
mod stack;
pub use crystal_shared_proto::item::ItemGrid;
mod monsters;
mod objects;
mod quests;
mod social;
mod status;
pub use actions::{Action, Target};
use crystal_game_model::{classic, movement::MOVE_DELAY_MS, Position};
use crystal_shared_proto::{login::ServerPacketId as Id, magic::*, map::*, user::*};
pub use items::{Bag, Merchant, Offer, Service};
pub use quests::Quest;
pub use social::{Invitation, MemberLocation, Social};
pub use status::{Buff, Condition};
use std::{
    collections::{HashMap, VecDeque},
    io,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pose {
    #[default]
    Idle,
    Walk,
    Run,
    Swing,
    Swing2,
    Shoot,
    Rise,
    Cast,
    Hit,
    Harvest,
    Dead,
    Skeleton,
}

impl Pose {
    pub fn is_corpse(self) -> bool {
        matches!(self, Self::Dead | Self::Skeleton)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Motion {
    pub from: Position,
    pub pos: Position,
    pub dir: u8,
    pub pose: Pose,
    pub since: u64,
    pub duration: u64,
}

impl Motion {
    fn set(&mut self, pos: Position, dir: u8, pose: Pose, now: u64) {
        self.from = self.pos;
        self.pos = pos;
        self.dir = dir.min(7);
        self.since = now;
        self.pose = pose;
        self.duration = match pose {
            Pose::Walk | Pose::Run => MOVE_DELAY_MS - 50,
            Pose::Hit => 250,
            Pose::Swing | Pose::Swing2 | Pose::Shoot | Pose::Cast => 500,
            Pose::Rise => 1500,
            Pose::Harvest => classic::HARVEST_DELAY_MS,
            Pose::Dead => 900,
            Pose::Skeleton => 0,
            Pose::Idle => 0,
        };
        if !matches!(pose, Pose::Run | Pose::Walk) || self.from.distance(pos) > 2 {
            self.from = pos;
        }
    }

    // 服务端每格各发一包。保留这一帧的第一个起点，合并连续推退和野蛮冲撞。
    fn displace(&mut self, pos: Position, dir: u8, now: u64) {
        let continuing = self.pose == Pose::Run && self.since == now && self.dir == dir;
        let from = if continuing { self.from } else { self.pos };
        self.set(pos, dir, Pose::Run, now);
        self.from = from;
        self.duration = 300;
    }

    pub fn progress(&self, now_ms: u64) -> f32 {
        if self.duration == 0 {
            return 1.;
        }
        (now_ms.saturating_sub(self.since) as f32 / self.duration as f32).min(1.)
    }

    pub fn visual_position(&self, now_ms: u64) -> (f32, f32) {
        let f = self.progress(now_ms);
        (
            self.from.x as f32 * (1. - f) + self.pos.x as f32 * f,
            self.from.y as f32 * (1. - f) + self.pos.y as f32 * f,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Player {
        class: u8,
        gender: u8,
        hair: u8,
        armour: i16,
        weapon: i16,
    },
    Monster(u16),
    Npc(u16),
    Item(u16),
    Gold(u32),
    Spell(u8),
}

#[derive(Debug)]
pub struct Actor {
    pub guild_name: String,
    pub name_colour_argb: i32,
    pub kind: ObjectKind,
    pub name: String,
    pub motion: Motion,
    guard_slash: Option<Motion>,
    pub hidden: bool,
    pub health: Option<u8>,
    pub health_until: u64,
    pub quests: Vec<i32>,
    pub condition: Condition,
}

impl Actor {
    /// 守卫回位包与攻击包可同帧到达。仅显示出刀动画，碰撞和选格始终读真实坐标。
    pub fn display_motion(&self, now: u64) -> Motion {
        if self.motion.pose == Pose::Idle {
            if let Some(strike) = self.guard_slash.filter(|s| s.progress(now) < 1.) {
                return strike;
            }
        }
        self.motion
    }

    pub fn blocking(&self) -> bool {
        !self.hidden
            && !self.motion.pose.is_corpse()
            && matches!(
                self.kind,
                ObjectKind::Player { .. } | ObjectKind::Monster(_) | ObjectKind::Npc(_)
            )
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct MapState {
    pub index: i32,
    pub file: String,
    pub title: String,
    pub mini_map: u16,
    pub music: u16,
}

impl MapState {
    pub fn display_name(&self) -> &str {
        use crystal_game_model::locale::{display, Kind};
        classic::map_title(&self.file)
            .unwrap_or_else(|| display(Kind::Map, self.index, &self.title))
    }
}

#[derive(Debug, Clone)]
pub struct Effect {
    pub pos: Position,
    pub on_self: bool,
    pub missed: bool,
    pub amount: i32,
    pub at: u64,
}

pub use crystal_game_model::{Cast, MonsterEffect};

#[derive(Default)]
pub struct Play {
    pub map: MapState,
    pub user: Option<SUserInformation>,
    pub attributes: Attributes,
    pub motion: Motion,
    pub dead: bool,
    pub condition: Condition,
    pub buffs: std::collections::BTreeMap<u8, Buff>,
    pub nearby: HashMap<u32, Actor>,
    pub messages: VecDeque<String>,
    pub magics: Vec<ClientMagic>,
    pub bag: Bag,
    pub merchant: Merchant,
    pub social: Social,
    pub effects: VecDeque<Effect>,
    pub casts: VecDeque<Cast>,
    pub monster_effects: VecDeque<(MonsterEffect, Cast)>,
    pub target: Option<u32>,
    pub mode: u8,
    pub pet_mode: u8,
    pub toggled: Vec<u8>,
    pub cooldowns: HashMap<u8, u64>,
    pub map_epoch: u64,
    pub revision: u64,
    pub travel: Option<Target>,
    pub(crate) route: VecDeque<u8>,
    pub(crate) expected: Option<(Position, u64)>,
    pub(crate) next_move: u64,
    pub(crate) next_attack: u64,
    pub(crate) next_spell: u64,
    pub(crate) running: bool,
    pub(crate) goal: Option<Position>,
}

fn pos(x: i32, y: i32) -> Position {
    Position { x, y }
}

impl Play {
    pub fn message(&mut self, msg: impl Into<String>) {
        if self.messages.len() >= 100 {
            self.messages.pop_front();
        }
        self.messages.push_back(msg.into());
        self.revision = self.revision.wrapping_add(1);
    }

    fn change_map(&mut self, index: i32, file: String, title: String, mini_map: u16, music: u16) {
        self.stop();
        self.expected = None;
        self.next_move = 0;
        self.nearby.clear();
        self.social.guild_prompt = None;
        self.effects.clear();
        self.casts.clear();
        self.monster_effects.clear();
        self.target = None;
        self.merchant = Merchant::default();
        self.map_epoch = self.map_epoch.wrapping_add(1);
        self.map = MapState {
            index,
            file,
            title,
            mini_map,
            music,
        };
    }

    fn location(&mut self, location: Position, dir: u8, now: u64, snap: bool) {
        let expected = self.expected.take();
        let distance = location.distance(self.motion.pos);
        let correction = snap || expected.is_some_and(|(end, _)| end != location);
        if correction {
            self.stop();
        }
        let pose = if self.dead {
            Pose::Dead
        } else if correction {
            Pose::Idle
        } else {
            match distance {
                1 => Pose::Walk,
                2 => Pose::Run,
                _ => Pose::Idle,
            }
        };
        if let Some(user) = self.user.as_mut() {
            user.location_x = location.x;
            user.location_y = location.y;
            user.direction = dir;
        }
        // 原地动作的坐标确认可能与施法/攻击响应同帧到达。
        if !correction
            && distance == 0
            && self.motion.progress(now) < 1.
            && matches!(
                self.motion.pose,
                Pose::Swing | Pose::Cast | Pose::Harvest | Pose::Hit | Pose::Dead
            )
        {
            self.motion.dir = dir.min(7);
            return;
        }
        self.motion.set(location, dir, pose, now);
    }

    pub fn apply(&mut self, id: Id, b: &[u8], now: u64) -> io::Result<()> {
        match id {
            Id::MapInformation => {
                let m = SMapInformation::decode(b)?;
                self.change_map(m.map_index, m.file_name, m.title, m.mini_map, m.music);
            }
            Id::MapChanged => {
                let m = SMapChanged::decode(b)?;
                self.change_map(m.map_index, m.file_name, m.title, m.mini_map, m.music);
                self.location(pos(m.location_x, m.location_y), m.direction, now, true);
            }
            Id::UserInformation => {
                let p = SUserInformation::decode(b)?;
                if !classic::playable(p.class, p.gender) {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "未开放的职业"));
                }
                self.attributes = Attributes::default();
                self.magics.clear();
                for magic in &p.magics {
                    let m = ClientMagic::decode(&mut magic.as_slice())?;
                    if classic::owns_skill(p.class, m.spell) {
                        self.magics.push(m)
                    }
                }
                self.dead = p.hp <= 0;
                self.location(pos(p.location_x, p.location_y), p.direction, now, true);
                self.nearby.remove(&p.object_id);
                self.user = Some(p);
            }
            Id::BaseStatsInfo => {
                self.attributes = Attributes::read(b, self.user.as_ref().map(|p| p.class))?;
            }
            Id::UserLocation => {
                let m = SUserLocation::decode(b)?;
                self.location(pos(m.location_x, m.location_y), m.direction, now, false);
            }
            Id::UserDash | Id::UserDashFail | Id::Pushed => {
                let (x, y, dir) = match id {
                    Id::UserDash => {
                        let m = SUserDash::decode(b)?;
                        (m.location_x, m.location_y, m.direction)
                    }
                    Id::UserDashFail => {
                        let m = SUserDashFail::decode(b)?;
                        (m.location_x, m.location_y, m.direction)
                    }
                    _ => {
                        let m = SPushed::decode(b)?;
                        (m.location_x, m.location_y, m.direction)
                    }
                };
                let before = self.motion;
                let end = pos(x, y);
                self.location(end, dir, now, true);
                if id != Id::UserDashFail && !self.dead && before.pos != end {
                    self.motion = before;
                    self.motion.displace(end, dir, now);
                }
                self.next_move = now.saturating_add(600);
            }
            Id::MagicCast => {
                let spell = SMagicCast::decode(b)?.spell;
                if let Some(m) = self.magics.iter().find(|m| m.spell == spell) {
                    self.cooldowns
                        .insert(spell, now.saturating_add(m.delay.max(0) as u64));
                }
            }
            Id::HealthChanged => {
                let health = SHealthChanged::decode(b)?;
                if let Some(user) = &mut self.user {
                    user.hp = health.hp;
                    user.mp = health.mp;
                }
            }
            Id::Death => {
                let m = SDeath::decode(b)?;
                self.dead = true;
                self.condition = Condition::default();
                self.buffs.retain(|&kind, _| matches!(kind, 1 | 114));
                self.location(pos(m.location_x, m.location_y), m.direction, now, true);
                self.message("你已重伤，按回城复活重新出发");
            }
            Id::Revived => {
                self.dead = false;
                self.condition.poison = 0;
                self.motion
                    .set(self.motion.pos, self.motion.dir, Pose::Idle, now);
                self.message("你已复活");
            }
            Id::GainExperience => {
                let amount = SGainExperience::decode(b)?.amount;
                if let Some(p) = &mut self.user {
                    p.experience = p.experience.saturating_add(amount.into());
                }
                self.message(format!("获得 {amount} 点经验"));
            }
            Id::LevelChanged => {
                let m = SLevelChanged::decode(b)?;
                if let Some(p) = &mut self.user {
                    p.level = m.level;
                    p.experience = m.experience;
                    p.max_experience = m.max_experience;
                }
                self.message(format!("升至 {} 级", m.level));
            }
            Id::GainedGold => {
                let amount = SGainedGold::decode(b)?.gold;
                if let Some(p) = &mut self.user {
                    p.gold = p.gold.saturating_add(amount);
                }
                self.message(format!("获得 {amount} 金币"));
            }
            Id::LoseGold => {
                let amount = SLoseGold::decode(b)?.gold;
                if let Some(p) = &mut self.user {
                    p.gold = p.gold.saturating_sub(amount);
                }
            }
            Id::ChangeAMode => self.mode = SChangeAMode::decode(b)?.mode,
            Id::ChangePMode => self.pet_mode = SChangePMode::decode(b)?.mode,
            Id::Chat => self.message(SChat::decode(b)?.message),
            Id::ObjectChat => self.message(SObjectChat::decode(b)?.text),
            Id::SendOutputMessage => self.message(SSendOutputMessage::decode(b)?.message),
            Id::NewMagic => {
                let m = ClientMagic::decode(&mut SNewMagic::decode(b)?.magic_bytes.as_slice())?;
                if self
                    .user
                    .as_ref()
                    .is_some_and(|p| classic::owns_skill(p.class, m.spell))
                {
                    self.magics.retain(|other| other.spell != m.spell);
                    self.message(format!("学会了{}", m.name));
                    self.magics.push(m);
                }
            }
            Id::MagicLeveled => {
                let m = SMagicLeveled::decode(b)?;
                if self.is_me(m.object_id) {
                    if let Some(entry) = self.magics.iter_mut().find(|x| x.spell == m.spell) {
                        entry.level = m.level;
                        entry.experience = m.experience;
                    }
                }
            }
            Id::MagicDelay => {
                let m = SMagicDelay::decode(b)?;
                if self.is_me(m.object_id) {
                    if let Some(entry) = self.magics.iter_mut().find(|skill| skill.spell == m.spell)
                    {
                        entry.delay = m.delay.max(0);
                    }
                }
            }
            Id::RemoveMagic => {
                if let Ok(slot) = usize::try_from(SRemoveMagic::decode(b)?.place_id) {
                    if slot < self.magics.len() {
                        self.magics.remove(slot);
                    }
                }
            }
            Id::SpellToggle => {
                let m = SSpellToggle::decode(b)?;
                if self.is_me(m.object_id) && classic::skill(m.spell).is_some() {
                    self.toggled.retain(|&v| v != m.spell);
                    if m.can_use {
                        if m.spell == 8 {
                            self.cooldowns.insert(8, now.saturating_add(10_000));
                        }
                        self.toggled.push(m.spell)
                    }
                }
            }
            _ if self.apply_status(id, b, now)? => (),
            _ if self.apply_object(id, b, now)? => return Ok(()),
            _ if self.apply_items(id, b)? => (),
            // 队员移动仅更新坐标和小地图，不触发弹窗的销毁和重建。
            Id::GroupMembersMap | Id::SendMemberLocation => {
                return self.apply_member_position(id, b)
            }
            _ if self.apply_social(id, b)? => (),
            _ if self.apply_guild(id, b)? => (),
            _ if self.apply_quests(id, b)? => (),
            _ => return Ok(()),
        }
        self.refresh_attributes(id);
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub fn is_me(&self, id: u32) -> bool {
        self.user.as_ref().is_some_and(|p| p.object_id == id)
    }
}
