//! 将 Bevy 固定帧产生的事件交给连接层。整个批次使用同一份视野，写队列时不持有世界锁。
use crate::connection::{outbox::Outbox, LoginConnection, Outboxes};
use crystal_server_core::world::{RuntimeDatabase, SessionId, World, WorldEvent};
use crystal_shared_proto::{
    magic::{SObjectEffect, SObjectRangeAttack},
    packet::RawPacket,
    scene::*,
    user::{scene_object::SObjectPoisoned, SPoisoned},
};
use std::{collections::HashMap, io, sync::Mutex};

type Game = World<RuntimeDatabase>;

pub(crate) fn player_colour(w: &Game, viewer: u32, subject: u32) -> io::Result<RawPacket> {
    let name_colour_argb = w.visible_name_colour(viewer, subject);
    if viewer == subject {
        SColourChanged { name_colour_argb }.encode()
    } else {
        SObjectColourChanged {
            object_id: subject,
            name_colour_argb,
        }
        .encode()
    }
}

pub(crate) fn war_colours(
    w: &Game,
    first: &str,
    second: &str,
    mut send: impl FnMut(u32, io::Result<RawPacket>),
) {
    // 只有双方成员的相对颜色改变。旁观者继续看到红名、褐名等普通标记。
    let mut players = w.guild_sessions(first);
    players.extend(w.guild_sessions(second));
    for &subject in &players {
        let Some((map, x, y, _)) = w.player_position(subject) else {
            continue;
        };
        for &viewer in &players {
            if w.player_position(viewer).is_some_and(|(m, vx, vy, _)| {
                map == m && (x - vx).abs().max((y - vy).abs()) <= LoginConnection::DATA_RANGE
            }) {
                send(viewer, player_colour(w, viewer, subject));
            }
        }
    }
}

#[derive(Default)]
struct Batch(HashMap<SessionId, Outbox>);

impl Batch {
    fn one(&mut self, sid: u32, p: io::Result<RawPacket>) {
        if let Ok(p) = p {
            self.0.entry(sid).or_default().push(p.encode());
        }
    }

    fn many(&mut self, viewers: &[u32], p: io::Result<RawPacket>) {
        if viewers.is_empty() {
            return;
        }
        if let Ok(p) = p {
            let bytes = p.encode();
            for &sid in viewers {
                self.0.entry(sid).or_default().push(bytes.clone());
            }
        }
    }

    fn personal(&mut self, sid: u32, event: WorldEvent) {
        self.0.entry(sid).or_default().personal(event);
    }

    fn strike(
        &mut self,
        viewers: &[u32],
        object_id: u32,
        attacker_id: u32,
        x: i32,
        y: i32,
        direction: u8,
        damage: i32,
        damage_type: u8,
        percent: u8,
        show_struck: bool,
        expire: u8,
    ) {
        if show_struck {
            let struck = SObjectStruck {
                object_id,
                attacker_id,
                location_x: x,
                location_y: y,
                direction,
            };
            if viewers.contains(&object_id) {
                self.one(object_id, SStruck { attacker_id }.encode());
                let others = viewers
                    .iter()
                    .copied()
                    .filter(|&v| v != object_id)
                    .collect::<Vec<_>>();
                self.many(&others, struck.encode());
            } else {
                self.many(viewers, struck.encode());
            }
        }
        self.many(
            viewers,
            SDamageIndicator {
                object_id,
                damage,
                damage_type,
            }
            .encode(),
        );
        self.many(
            viewers,
            SObjectHealth {
                object_id,
                percent,
                expire,
            }
            .encode(),
        );
    }

    fn event(&mut self, w: &Game, event: WorldEvent) {
        use WorldEvent::*;
        let near = |map, x, y| w.sessions_in_range_for_map(map, x, y, LoginConnection::DATA_RANGE);
        match event {
            GuildWarEnded { first, second } => {
                for (guild, enemy) in [(&first, &second), (&second, &first)] {
                    self.many(
                        &w.guild_sessions(guild),
                        SChat {
                            chat_type: 8,
                            message: format!("与 {enemy} 的行会战已结束。"),
                        }
                        .encode(),
                    );
                }
                war_colours(w, &first, &second, |sid, p| self.one(sid, p));
            }
            MineStrike {
                object_id,
                map_index,
                x,
                y,
                direction,
                stage,
            } => {
                let viewers = near(map_index, x, y);
                self.many(
                    &viewers,
                    crystal_shared_proto::map::SMapEffect {
                        location_x: x,
                        location_y: y,
                        effect: 12,
                        value: direction,
                    }
                    .encode(),
                );
                self.many(
                    &viewers,
                    SObjectSpell {
                        object_id,
                        location_x: x,
                        location_y: y,
                        spell: 201,
                        direction: stage,
                        param: false,
                    }
                    .encode(),
                );
            }
            ObjectHarvest {
                object_id,
                map_index,
                x,
                y,
                direction,
                completed,
            } => {
                let mut viewers = near(map_index, x, y);
                let pos = SObjectTurnWalkRun {
                    object_id,
                    location_x: x,
                    location_y: y,
                    direction,
                };
                if completed {
                    self.many(&viewers, SObjectHarvested(pos).encode());
                } else {
                    viewers.retain(|&id| id != object_id);
                    self.many(&viewers, SObjectHarvest(pos).encode());
                }
            }
            ObjectPushed {
                object_id,
                map_index,
                x,
                y,
                direction,
            } => {
                self.many(
                    &near(map_index, x, y),
                    SObjectPushed(SObjectTurnWalkRun {
                        object_id: object_id as u32,
                        location_x: x,
                        location_y: y,
                        direction,
                    })
                    .encode(),
                );
            }
            PlayerPushed {
                session_id,
                map_index,
                x,
                y,
                direction,
            } => {
                let mut others = near(map_index, x, y);
                others.retain(|&id| id != session_id);
                self.many(
                    &others,
                    SObjectPushed(SObjectTurnWalkRun {
                        object_id: session_id,
                        location_x: x,
                        location_y: y,
                        direction,
                    })
                    .encode(),
                );
                self.personal(session_id, event);
            }
            ObjectName {
                object_id,
                map_index,
                x,
                y,
                name,
            } => self.many(
                &near(map_index, x, y),
                SObjectName {
                    object_id: object_id as u32,
                    name,
                }
                .encode(),
            ),
            ObjectLocation {
                object_id,
                map_index,
                x,
                y,
                direction,
            } => {
                let viewers = near(map_index, x, y);
                if !viewers.is_empty() {
                    self.many(
                        &viewers,
                        SObjectWalk(SObjectTurnWalkRun {
                            object_id: object_id as u32,
                            location_x: x,
                            location_y: y,
                            direction,
                        })
                        .encode(),
                    );
                }
            }
            ObjectShow {
                object_id,
                map_index,
                x,
                y,
            } => self.many(
                &near(map_index, x, y),
                SObjectShow {
                    object_id: object_id as u32,
                }
                .encode(),
            ),
            ObjectHide {
                object_id,
                map_index,
                x,
                y,
            } => self.many(
                &near(map_index, x, y),
                SObjectHide {
                    object_id: object_id as u32,
                }
                .encode(),
            ),
            ObjectHidden {
                object_id,
                map_index,
                x,
                y,
                hidden,
            } => self.many(
                &near(map_index, x, y),
                SObjectHidden { object_id, hidden }.encode(),
            ),
            ItemDropped {
                map_index, x, y, ..
            }
            | GoldDropped {
                map_index, x, y, ..
            }
            | MapItemRemoved {
                map_index, x, y, ..
            } => {
                for sid in near(map_index, x, y) {
                    self.0.entry(sid).or_default().loot();
                }
            }
            GuardAttack {
                object_id,
                map_index,
                origin,
                facing,
                strike,
                direction,
            } => {
                let viewers = near(map_index, origin.x, origin.y);
                let object_id = object_id as u32;
                self.many(
                    &viewers,
                    SObjectAttack {
                        object_id,
                        location_x: strike.x,
                        location_y: strike.y,
                        direction,
                        spell: 0,
                        level: 0,
                        attack_type: 0,
                    }
                    .encode(),
                );
                self.many(
                    &viewers,
                    SObjectTurn(SObjectTurnWalkRun {
                        object_id,
                        location_x: origin.x,
                        location_y: origin.y,
                        direction: facing,
                    })
                    .encode(),
                );
            }
            ObjectAttack {
                session_id,
                map_index,
                x,
                y,
                direction,
                spell,
                level,
                attack_type,
            } => {
                self.many(
                    &near(map_index, x, y),
                    SObjectAttack {
                        object_id: session_id,
                        location_x: x,
                        location_y: y,
                        direction,
                        spell,
                        level,
                        attack_type,
                    }
                    .encode(),
                );
            }
            ObjectRangeAttack {
                object_id,
                map_index,
                x,
                y,
                direction,
                target_id,
                target_x,
                target_y,
                spell,
                level,
                attack_type,
            } => {
                self.many(
                    &near(map_index, x, y),
                    SObjectRangeAttack {
                        object_id: object_id as u32,
                        location_x: x,
                        location_y: y,
                        direction,
                        target_id: target_id as u32,
                        target_x,
                        target_y,
                        attack_type,
                        spell,
                        level,
                    }
                    .encode(),
                );
            }
            ObjectStruck {
                attacker_id,
                target_id,
                map_index,
                x,
                y,
                direction,
                damage,
                damage_type,
                health_percent,
                show_struck,
            } => {
                let expire = w.revealed_seconds(target_id as u32).unwrap_or(5);
                self.strike(
                    &near(map_index, x, y),
                    target_id as u32,
                    attacker_id,
                    x,
                    y,
                    direction,
                    damage,
                    damage_type,
                    health_percent,
                    show_struck,
                    expire,
                );
            }
            MonsterDied {
                object_id,
                map_index,
                x,
                y,
                direction,
            } => self.many(
                &near(map_index, x, y),
                SObjectDied {
                    object_id: object_id as u32,
                    location_x: x,
                    location_y: y,
                    direction,
                    death_type: 0,
                }
                .encode(),
            ),
            MonsterHitPlayer {
                attacker_monster_id,
                session_id,
                map_index,
                x,
                y,
                direction,
                damage,
                damage_type,
                health_percent,
                show_struck,
            } => {
                let viewers = near(map_index, x, y);
                // 怪物和守卫在 AI 决定攻击时已发送 ObjectAttack，这里只派发命中。
                self.strike(
                    &viewers,
                    session_id,
                    attacker_monster_id as u32,
                    x,
                    y,
                    direction,
                    damage,
                    damage_type,
                    health_percent,
                    show_struck,
                    2,
                );
                if let Some((hp, mp)) = w.player_current_hp_mp(session_id) {
                    self.personal(session_id, PlayerVitalsChanged { session_id, hp, mp });
                }
            }
            PlayerDied { session_id } => {
                if let Some((map, x, y, direction)) = w.player_position(session_id) {
                    let mut others = near(map, x, y);
                    others.retain(|&id| id != session_id);
                    self.many(
                        &others,
                        SObjectDied {
                            object_id: session_id,
                            location_x: x,
                            location_y: y,
                            direction,
                            death_type: 0,
                        }
                        .encode(),
                    );
                    self.one(
                        session_id,
                        SDeath {
                            location_x: x,
                            location_y: y,
                            direction,
                        }
                        .encode(),
                    );
                    self.personal(session_id, event);
                }
            }
            Poisoned { session_id, poison } => {
                self.one(session_id, SPoisoned { poison }.encode());
                if let Some((map, x, y, _)) = w.player_position(session_id) {
                    self.many(
                        &near(map, x, y),
                        SObjectPoisoned {
                            object_id: session_id,
                            poison,
                        }
                        .encode(),
                    );
                }
            }
            ObjectPoisoned {
                object_id,
                map_index,
                x,
                y,
                poison,
            } => {
                self.many(
                    &near(map_index, x, y),
                    SObjectPoisoned {
                        object_id: object_id as u32,
                        poison,
                    }
                    .encode(),
                );
            }
            HealthRevealed {
                object_id,
                map_index,
                x,
                y,
                percent,
                expire,
            } => {
                self.many(
                    &near(map_index, x, y),
                    SObjectHealth {
                        object_id,
                        percent,
                        expire,
                    }
                    .encode(),
                );
            }
            MonsterHealed {
                monster_id,
                map_index,
                x,
                y,
                health_percent,
                show_healing_effect,
                ..
            } => {
                let viewers = near(map_index, x, y);
                let object_id = monster_id as u32;
                self.many(
                    &viewers,
                    SObjectHealth {
                        object_id,
                        percent: health_percent,
                        expire: 5,
                    }
                    .encode(),
                );
                if show_healing_effect {
                    self.many(
                        &viewers,
                        SObjectEffect {
                            object_id,
                            effect: 3,
                            effect_type: 0,
                            delay_time: 0,
                            time: 0,
                        }
                        .encode(),
                    );
                }
            }
            Struck {
                attacker_session_id,
                ..
            } => self.personal(attacker_session_id, event),
            // 个人事件在连接线程调用与即时指令相同的处理器。涉及存档、背包、传送或二次广播。
            // 赤月的地刺在攻击帧一并排队，所有观察者都先看到标记再收到命中。
            ObjectEffect {
                session_id,
                effect: 4,
            } => {
                if let Some((map, x, y, _)) = w.player_position(session_id) {
                    self.many(
                        &near(map, x, y),
                        SObjectEffect {
                            object_id: session_id,
                            effect: 4,
                            effect_type: 0,
                            delay_time: 0,
                            time: 0,
                        }
                        .encode(),
                    );
                }
            }
            ReputationChanged { session_id, .. }
            | DurabilityChanged { session_id, .. }
            | GainExperience { session_id, .. }
            | PlayerLevelChanged { session_id, .. }
            | MagicLeveled { session_id, .. }
            | MagicDelay { session_id, .. }
            | SpellToggle { session_id, .. }
            | PlayerVitalsChanged { session_id, .. }
            | PlayerHealed { session_id, .. }
            | SpellMaterialsChanged { session_id }
            | PartySystemMessage { session_id, .. }
            | ObjectEffect { session_id, .. }
            | InTrapRock { session_id, .. }
            | AddBuff { session_id, .. }
            | RemoveBuff { session_id, .. }
            | PauseBuff { session_id, .. }
            | TeleportToBindRequested { session_id, .. }
            | PlayerGainedItem { session_id, .. }
            | PlayerGainedGold { session_id, .. }
            | MapChanged { session_id, .. }
            | UserLocation { session_id, .. } => {
                if w.player_position(session_id).is_some() {
                    self.personal(session_id, event)
                }
            }
            // 地面法术由连接可见性差量同步。其余为即时指令回复或未开放的扩展。
            MapSpellAdded { .. }
            | MapSpellRemoved { .. }
            | UserDash { .. }
            | UserDashFail { .. }
            | ObjectMagic { .. }
            | Magic { .. }
            | MagicCast { .. }
            | ReincarnationRequested { .. }
            | ReincarnationCancelled { .. }
            | QuestShared { .. }
            | PartyChanged(_)
            | PlayerGainedCredit { .. } => {}
        }
    }
}

pub(crate) fn dispatch(world: &Mutex<Game>, boxes: &Outboxes, events: Vec<WorldEvent>) {
    if events.is_empty() {
        return;
    }
    let mut batch = Batch::default();
    {
        let w = world.lock().unwrap();
        for e in events {
            batch.event(&w, e);
        }
    }
    batch.enqueue(boxes);
}

/// 同步命令也使用固定帧的可见性和收件人规则。返回本连接的回包以保持原有顺序。
pub(crate) fn immediate(
    world: &Mutex<Game>,
    boxes: &Outboxes,
    sid: u32,
    event: WorldEvent,
) -> Outbox {
    let mut batch = Batch::default();
    batch.event(&world.lock().unwrap(), event);
    let local = batch.0.remove(&sid).unwrap_or_default();
    batch.enqueue(boxes);
    local
}

impl Batch {
    fn enqueue(self, boxes: &Outboxes) {
        if self.0.is_empty() {
            return;
        }
        let mut out = boxes.lock().unwrap();
        for (sid, queue) in self.0 {
            out.entry(sid).or_default().append(queue);
        }
    }
}
