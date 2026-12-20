//! 死亡掉落和攻击者归属，共用于近战、远程和施毒。
use crate::{
    stats::Stat,
    world::{
        configs::setup_config, map_item::MapItem, SessionId, World, WorldEvent, WorldProvider,
    },
};
use crystal_shared_proto::item_types::UserItemData;
use rand::{thread_rng, Rng};

impl<P: WorldProvider> World<P> {
    fn protected_kill(&self, attacker: SessionId, target: SessionId) -> bool {
        let Some(t) = self.players.get(&target) else {
            return true;
        };
        attacker == target
            || self.war_zone(t)
            || self
                .players
                .get(&attacker)
                .is_some_and(|a| self.guilds_at_war(&a.guild_name, &t.guild_name))
            || t.pk_points >= 200
            || self.time_ms <= t.brown_time_ms
            || self
                .provider
                .get_map_info(t.map_index)
                .is_none_or(|m| m.fight)
    }

    pub(crate) fn mark_aggressor(&mut self, attacker: SessionId, target: SessionId) {
        if !self.protected_kill(attacker, target) {
            if let Some(a) = self.players.get_mut(&attacker) {
                a.brown_time_ms = self.time_ms.saturating_add(60_000);
            }
        }
    }

    /// 直接命中和持续伤害共用死亡判定。施毒只显示伤害数字，不触发受击硬直。
    pub(crate) fn hit_player(
        &mut self,
        owner: Option<SessionId>,
        target: SessionId,
        damage: i32,
        damage_type: u8,
        direct: bool,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(t) = self
            .players
            .get_mut(&target)
            .filter(|t| !t.dead && t.hp > 0)
        else {
            return;
        };
        let damage = damage.max(0);
        if damage > 0 {
            t.hp = t.hp.saturating_sub(damage).max(0);
            t.dead = t.hp == 0;
            t.next_regen_time_ms = self.time_ms.saturating_add(10_000);
        }
        let show_struck = direct && damage > 0 && self.time_ms >= t.next_struck_time_ms;
        if show_struck {
            t.next_struck_time_ms = self.time_ms.saturating_add(500);
        }
        let map = t.map_index;
        let dead = t.dead;
        events.push(WorldEvent::ObjectStruck {
            attacker_id: owner.unwrap_or(0),
            target_id: u64::from(target),
            map_index: map,
            x: t.x,
            y: t.y,
            direction: t.direction,
            damage,
            damage_type,
            show_struck,
            health_percent: (i64::from(t.hp) * 100 / i64::from(t.stats.total.get(Stat::HP).max(1)))
                .clamp(0, 100) as u8,
        });
        if damage == 0 {
            return;
        }
        if direct {
            if let Some(attacker) = owner {
                self.mark_aggressor(attacker, target);
            }
        }
        if dead && self.finish_player_death(target, map, events) {
            if let Some(attacker) = owner.filter(|&a| !self.protected_kill(a, target)) {
                self.murder(attacker, target, events);
            }
            self.players.get_mut(&target).unwrap().brown_time_ms = self.time_ms;
        }
        if let Some(p) = self.players.get(&target) {
            events.push(WorldEvent::PlayerVitalsChanged {
                session_id: target,
                hp: p.hp,
                mp: p.mp,
            });
        }
    }

    fn murder(&mut self, sid: SessionId, target: SessionId, events: &mut Vec<WorldEvent>) {
        let victim = self.players[&target].name.clone();
        let Some(killer) = self.players.get_mut(&sid) else {
            return;
        };
        killer.pk_points = killer.pk_points.saturating_add(100);
        if killer.next_pk_decay_ms == 0 {
            killer.next_pk_decay_ms = self
                .time_ms
                .saturating_add(crate::world::player_runtime::pk_interval());
        }
        events.push(WorldEvent::PartySystemMessage {
            session_id: sid,
            message: format!("你杀死了{victim}，增加了100点PK值。"),
        });
        events.push(WorldEvent::PartySystemMessage {
            session_id: target,
            message: format!("你被{}杀害了。", killer.name),
        });
        let Some(weapon) = killer.equipment.slots.first_mut().and_then(Option::as_mut) else {
            return;
        };
        if thread_rng().gen_range(0..4) != 0 {
            return;
        }
        let limit = -i32::from(setup_config().items.max_luck.max(1));
        if let Some((_, luck)) = weapon
            .added_stats
            .entries
            .iter_mut()
            .find(|(id, _)| *id == Stat::Luck as u8)
        {
            if *luck <= limit {
                return;
            }
            *luck -= 1;
        } else {
            weapon.added_stats.entries.push((Stat::Luck as u8, -1));
        }
        self.recalc_player_equipment_stats(sid);
        events.push(WorldEvent::SpellMaterialsChanged { session_id: sid });
        events.push(WorldEvent::PartySystemMessage {
            session_id: sid,
            message: "你的武器受到了诅咒。".into(),
        });
    }

    /// Apply player death-drop logic for the given target session on the
    /// specified map. This approximates C# PlayerObject.Die ->
    /// DeathDrop/RedDeathDrop by selecting a subset of equipment and
    /// inventory items to drop on the ground near the corpse and assigning a
    /// longer expire timeout based on GameConfig.player_died_item_timeout.
    pub(crate) fn apply_player_death_drops(
        &mut self,
        target_sid: SessionId,
        map_index: i32,
        events: &mut Vec<WorldEvent>,
    ) {
        // Snapshot basic position/PK state and the player's name without
        // holding a mutable borrow so we can still mutate world structures
        // below.
        let (px, py, pk_points, player_name) = match self.players.get(&target_sid) {
            Some(p) => (p.x, p.y, p.pk_points, p.name.clone()),
            None => return,
        };

        let map_info = match self.provider.get_map_info(map_index) {
            Some(info) => info,
            None => return,
        };

        // Honour NoDropPlayer like C# Map.Info.NoDropPlayer.
        if map_info.no_drop_player {
            return;
        }

        // Use the configured PlayerDiedItemTimeOut (in seconds) from
        // Setup.ini. This is the extended timeout used by C# ItemObject for
        // player-death drops.
        let cfg = setup_config();
        let timeout_secs = cfg.game.player_died_item_timeout.max(0) as i64;
        let item_timeout_ms = timeout_secs.saturating_mul(1_000);
        let now = self.time_ms.max(0);

        let mut rng = thread_rng();
        let is_red = pk_points > 200;

        // Mirror the C# behaviour where non-red players only death-drop when
        // not in a SafeZone, while red players (PKPoints > 200) can drop
        // regardless of SafeZone.
        if !is_red && self.player_in_safe_zone(target_sid) {
            return;
        }

        // Collect candidate drops as (is_equipment, slot_index, item_clone)
        // and items that should be destroyed (BreakOnDeath) as
        // (is_equipment, slot_index).
        let mut drops: Vec<(bool, usize, UserItemData)> = Vec::new();
        let mut destroys: Vec<(bool, usize)> = Vec::new();

        const BIND_DONT_DEATHDROP: i16 = 0x0001;
        const BIND_BREAK_ON_DEATH: i16 = 0x0100;

        if let Some(p) = self.players.get(&target_sid) {
            // First, approximate C# ItemSets behaviour for the Spirit set so
            // we can mirror the logic that destroys Spirit items when the set
            // is incomplete. In the C# server this is driven by ItemSets and
            // SetComplete; here we approximate it by counting how many
            // equipped items belong to the Spirit set (ItemInfo.set ==
            // ItemSet.Spirit). If the player has at least one but fewer than
            // SPIRIT_FULL_SET_PIECES Spirit items equipped, we consider the
            // set incomplete and destroy all Spirit equipment on death.
            let mut spirit_pieces: i32 = 0;
            for opt in p.equipment.slots.iter() {
                if let Some(it) = opt {
                    if let Some(info) = self.provider.get_item_info(it.item_index) {
                        if info.set == 1 {
                            spirit_pieces += 1;
                        }
                    }
                }
            }
            const SPIRIT_FULL_SET_PIECES: i32 = 4;
            let destroy_spirit_equipment =
                spirit_pieces > 0 && spirit_pieces < SPIRIT_FULL_SET_PIECES;

            // Equipment: approximate DeathDrop/RedDeathDrop percentages and
            // BindMode semantics.
            for (idx, opt) in p.equipment.slots.iter().enumerate() {
                let item = match opt {
                    Some(it) => it,
                    None => continue,
                };

                let info = match self.provider.get_item_info(item.item_index) {
                    Some(i) => i,
                    None => continue,
                };

                // Skip DontDeathdrop-bound items and rental equivalents.
                if (info.bind & BIND_DONT_DEATHDROP) != 0 {
                    continue;
                }
                if item
                    .rental_information
                    .as_ref()
                    .map_or(false, |r| (r.binding_flags & BIND_DONT_DEATHDROP) != 0)
                {
                    continue;
                }

                // Skip wedding rings (C# item.WeddingRing != -1). We treat
                // any non-zero wedding_ring as a bound marriage ring.
                if item.wedding_ring != 0 {
                    continue;
                }

                // Skip sealed items entirely for now while the SealedInfo
                // model is not yet fully wired.
                if item.sealed_info.is_some() {
                    continue;
                }

                // Approximate C# Spirit set death behaviour: when the player
                // has an incomplete Spirit set equipped, destroy all Spirit
                // set equipment on death instead of dropping it.
                if destroy_spirit_equipment && info.set == 1 {
                    destroys.push((true, idx));
                    continue;
                }

                let break_on_death = (info.bind & BIND_BREAK_ON_DEATH) != 0
                    || item
                        .rental_information
                        .as_ref()
                        .map_or(false, |r| (r.binding_flags & BIND_BREAK_ON_DEATH) != 0);

                if break_on_death {
                    // Destroy the item on death without dropping a
                    // ground item, mirroring BindMode.BreakOnDeath.
                    destroys.push((true, idx));
                    continue;
                }

                let mut drop_count: u16 = 0;
                if item.count > 1 {
                    // Stacks: choose a random 1–8 (or 4–10 for red) percent
                    // of the stack, similar to HumanObject.DeathDrop and
                    // PlayerObject.RedDeathDrop.
                    let percent = if is_red {
                        rng.gen_range(4..=10)
                    } else {
                        rng.gen_range(1..=8)
                    } as u32;
                    let total = item.count as u32;
                    let calc = ((total * percent + 9) / 10) as u16; // ceil
                    if calc > 0 {
                        drop_count = calc.min(item.count);
                    }
                } else {
                    // Single equipment item: 1/30 for normal, 1/10 for red.
                    let chance = if is_red { 10 } else { 30 };
                    if rng.gen_range(0..chance) == 0 {
                        // For single-count rental items, approximate C#
                        // DeathDrop/RedDeathDrop behaviour by returning the
                        // item to its owner instead of dropping it on the
                        // ground.
                        if item.rental_information.is_some() {
                            let name = info.friendly_name();
                            events.push(WorldEvent::PartySystemMessage {
                                session_id: target_sid,
                                message: format!(
                                    "You died and {} has been returned to it's owner.",
                                    name
                                ),
                            });
                            destroys.push((true, idx));
                        } else {
                            drop_count = 1;
                        }
                    }
                }

                if drop_count > 0 {
                    let mut clone = item.clone();
                    clone.count = drop_count;
                    drops.push((true, idx, clone));
                }
            }

            // Inventory: similar probabilities but with a higher base chance
            // for singles in normal (1/10) and red (1/5) cases.
            for (idx, opt) in p.inventory.slots.iter().enumerate() {
                let item = match opt {
                    Some(it) => it,
                    None => continue,
                };

                let info = match self.provider.get_item_info(item.item_index) {
                    Some(i) => i,
                    None => continue,
                };

                if (info.bind & BIND_DONT_DEATHDROP) != 0 {
                    continue;
                }
                if item
                    .rental_information
                    .as_ref()
                    .map_or(false, |r| (r.binding_flags & BIND_DONT_DEATHDROP) != 0)
                {
                    continue;
                }

                if item.wedding_ring != 0 {
                    continue;
                }

                if item.sealed_info.is_some() {
                    continue;
                }

                let break_on_death = (info.bind & BIND_BREAK_ON_DEATH) != 0
                    || item
                        .rental_information
                        .as_ref()
                        .map_or(false, |r| (r.binding_flags & BIND_BREAK_ON_DEATH) != 0);

                if break_on_death {
                    destroys.push((false, idx));
                    continue;
                }

                let mut drop_count: u16 = 0;
                if item.count > 1 {
                    let percent = if is_red {
                        rng.gen_range(4..=10)
                    } else {
                        rng.gen_range(1..=8)
                    } as u32;
                    let total = item.count as u32;
                    let calc = ((total * percent + 9) / 10) as u16;
                    if calc > 0 {
                        drop_count = calc.min(item.count);
                    }
                } else {
                    // Single inventory item: 1/10 for normal, 1/5 for red.
                    let chance = if is_red { 5 } else { 10 };
                    if rng.gen_range(0..chance) == 0 {
                        if item.rental_information.is_some() {
                            let name = info.friendly_name();
                            events.push(WorldEvent::PartySystemMessage {
                                session_id: target_sid,
                                message: format!(
                                    "You died and {} has been returned to it's owner.",
                                    name
                                ),
                            });
                            destroys.push((false, idx));
                        } else {
                            drop_count = 1;
                        }
                    }
                }

                if drop_count > 0 {
                    let mut clone = item.clone();
                    clone.count = drop_count;
                    drops.push((false, idx, clone));
                }
            }
        }

        if drops.is_empty() {
            return;
        }

        // Place map items near the corpse using the same drop location search
        // as normal item drops, but with the extended death-drop timeout.
        let mut placed: Vec<(bool, usize, UserItemData)> = Vec::new();

        for (is_eq, idx, item) in drops.into_iter() {
            let info = match self.provider.get_item_info(item.item_index) {
                Some(i) => i,
                None => continue,
            };

            if let Some((dx, dy)) = self.find_drop_location(map_index, px, py, 4) {
                let entry = self.map_items.entry(map_index).or_default();
                let map_item_id = self.next_map_item_id;
                self.next_map_item_id = self.next_map_item_id.wrapping_add(1);

                entry.push(MapItem {
                    id: map_item_id,
                    map_index,
                    x: dx,
                    y: dy,
                    item_index: Some(info.index),
                    gold: 0,
                    count: item.count,
                    item: Some(item.clone()),
                    expire_time_ms: now.saturating_add(item_timeout_ms),
                });

                events.push(WorldEvent::ItemDropped {
                    object_id: map_item_id,
                    map_index,
                    x: dx,
                    y: dy,
                    item_index: info.index,
                    count: item.count,
                });

                // If this item is flagged for global drop notification,
                // approximate the C# GlobalDropNotify behaviour by sending a
                // system chat message to all online players indicating that
                // the dead player dropped this item.
                if info.global_drop_notify {
                    let base_name = info.friendly_name();
                    let name = if item.count > 1 {
                        format!("{} ({})", base_name, item.count)
                    } else {
                        base_name
                    };
                    let text = format!("{player_name}掉落了{name}。");
                    for (&sid, _) in self.players.iter() {
                        events.push(WorldEvent::PartySystemMessage {
                            session_id: sid,
                            message: text.clone(),
                        });
                    }
                }

                placed.push((is_eq, idx, item));
            }
        }

        // Finally, remove the dropped or destroyed items from the player's
        // equipment / inventory slots.
        if let Some(p) = self.players.get_mut(&target_sid) {
            // Apply stack reductions for items that produced ground drops.
            for (is_eq, idx, item) in placed.into_iter() {
                let slots = if is_eq {
                    &mut p.equipment.slots
                } else {
                    &mut p.inventory.slots
                };

                if let Some(slot_opt) = slots.get_mut(idx) {
                    if let Some(slot_item) = slot_opt {
                        if item.count >= slot_item.count {
                            *slot_opt = None;
                        } else {
                            slot_item.count = slot_item.count.saturating_sub(item.count);
                        }
                    }
                }
            }

            // Remove items flagged as BreakOnDeath regardless of whether a
            // ground drop was produced.
            for (is_eq, idx) in destroys.into_iter() {
                let slots = if is_eq {
                    &mut p.equipment.slots
                } else {
                    &mut p.inventory.slots
                };

                if let Some(slot_opt) = slots.get_mut(idx) {
                    *slot_opt = None;
                }
            }
        }
    }
}
