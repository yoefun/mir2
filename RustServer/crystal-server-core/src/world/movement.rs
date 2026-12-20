use super::{types::PoisonType, SessionId};
use crate::world::player::PlayerState;
use crate::world::provider::WorldProvider;
use crystal_game_model::{
    movement::{MOVE_DELAY_MS, TURN_DELAY_MS},
    Position,
};

use super::{World, WorldEvent};

impl PlayerState {
    pub(super) fn can_move_at(&self, now: i64) -> bool {
        !self.dead
            && !self.in_trap_rock
            && now >= self.next_action_time_ms
            && self.current_poison_mask
                & (PoisonType::Paralysis as u16
                    | PoisonType::LRParalysis as u16
                    | PoisonType::Frozen as u16)
                == 0
    }
}

impl<P: WorldProvider> World<P> {
    fn overloaded(&self, player: &PlayerState) -> bool {
        let mut remaining = player.stats.total.get(crate::stats::Stat::BagWeight);
        for item in player.inventory.slots.iter().flatten() {
            if let Some(info) = self.provider.get_item_info(item.item_index) {
                remaining = remaining.saturating_sub(crystal_game_model::inventory::item_weight(
                    info.item_type,
                    info.weight,
                    item.count,
                ));
                if remaining < 0 {
                    return true;
                }
            }
        }
        false
    }

    fn check_map_movement(
        &mut self,
        player: &mut PlayerState,
        tile: Position,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        let current_map_index = player.map_index;
        // Limit the lifetime of the immutable borrow from provider so that we can
        // subsequently borrow &mut self when loading maps and spawning monsters.
        let (dest_map_index, dest_x, dest_y) = {
            let Some(map_info) = self.provider.get_map_info(current_map_index) else {
                return false;
            };

            let Some(movement) = map_info
                .movements
                .iter()
                .find(|m| {
                    if m.source_x != tile.x || m.source_y != tile.y {
                        return false;
                    }

                    // NeedHole: in C# this requires a DigOutZombie/DigOutArmadillo
                    // spell object on the source cell. The Rust core does not yet
                    // track map spell instances, so we conservatively treat this as
                    // unsatisfied and skip such movements for now.
                    if m.need_hole {
                        if !self.cell_has_hole_spell(current_map_index, m.source_x, m.source_y) {
                            tracing::debug!(
                                "[move] Map movement candidate blocked: need_hole at map {} source=({}, {})",
                                current_map_index,
                                m.source_x,
                                m.source_y,
                            );
                            return false;
                        }
                    }

                    // 沙巴克城主行会专用入口。普通入口和密道仍由原地图记录决定。
                    m.conquest_index <= 0 || self.owns_conquest(m.conquest_index,&player.guild_name)
                })
            else {
                return false;
            };
            tracing::debug!(
                "[move] check_map_movement: from map {} at ({}, {}) using movement source=({}, {}) -> dest map {} at ({}, {})",
                current_map_index,
                player.x,
                player.y,
                movement.source_x,
                movement.source_y,
                movement.dest_map_index,
                movement.dest_x,
                movement.dest_y,
            );

            (movement.dest_map_index, movement.dest_x, movement.dest_y)
        };

        match self.get_or_load_map(dest_map_index) {
            Some(dest_map) => {
                if u16::try_from(dest_x).is_err() || u16::try_from(dest_y).is_err() {
                    tracing::debug!(
                        "[move] Map movement blocked: dest out of bounds ({}, {}) on map {}",
                        dest_x,
                        dest_y,
                        dest_map_index,
                    );
                    return false;
                }

                let ux = dest_x as u16;
                let uy = dest_y as u16;

                if ux >= dest_map.width || uy >= dest_map.height {
                    tracing::debug!(
                        "[move] Map movement blocked: dest out of bounds on map {} at ({}, {}), map_size=({}, {})",
                        dest_map_index,
                        dest_x,
                        dest_y,
                        dest_map.width,
                        dest_map.height,
                    );
                    return false;
                }

                if !dest_map.is_walkable(ux, uy) {
                    let attr = dest_map.cell(ux, uy).map(|c| &c.attribute);
                    tracing::debug!(
                        "[move] Map movement blocked: dest not walkable on map {} at ({}, {}), attr={:?}",
                        dest_map_index,
                        dest_x,
                        dest_y,
                        attr,
                    );
                    return false;
                }

                self.spawn_monsters_for_map(dest_map_index, &dest_map);

                let session_id = player.session_id;
                let old_x = player.x;
                let old_y = player.y;
                player.map_index = dest_map_index;
                player.x = dest_x;
                player.y = dest_y;

                self.remove_player_from_occupancy(session_id, current_map_index, old_x, old_y);
                self.add_player_to_occupancy(session_id, player.map_index, player.x, player.y);

                tracing::debug!(
                    "[move] Map movement success: session {} now on map {} at ({}, {})",
                    player.session_id,
                    player.map_index,
                    player.x,
                    player.y,
                );

                events.push(WorldEvent::MapChanged {
                    session_id: player.session_id,
                    map_index: player.map_index,
                    x: player.x,
                    y: player.y,
                    direction: player.direction,
                });
                true
            }
            None => {
                tracing::debug!(
                    "[move] Map movement failed: could not load destination map {} from ({}, {})",
                    dest_map_index,
                    player.x,
                    player.y
                );
                false
            }
        }
    }

    /// 与 HumanObject.Run 一致，第二格被挡时不能先走一格。途中的传送点
    /// 应在下一格之前生效，失败时保持原格和占位不变。
    pub(super) fn move_player(
        &mut self,
        session_id: SessionId,
        direction: u8,
        distance: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get(&session_id) else {
            return;
        };
        let map_index = p.map_index;
        let start = Position { x: p.x, y: p.y };
        let mask = p.current_poison_mask;
        let now = self.time_ms;
        let blocked = direction >= 8 || !p.can_move_at(now);

        if !blocked {
            // HumanObject.Run：超重时只走一格，客户端强行发跑步包也遵守同一限制。
            let distance = if distance == 2 && self.overloaded(p) {
                1
            } else {
                distance
            };
            let map = self.get_or_load_map(map_index);
            if distance == 2 {
                self.remove_invisibility_buffs_on_move(session_id, events);
            }
            let mut player = self.players.remove(&session_id).unwrap();
            let mut next = start;
            let mut allowed = map.is_some();
            let mut transferred = false;
            if distance == 2 {
                player.direction = direction;
            }
            if let Some(map) = map {
                for _ in 0..distance {
                    let Some(cell) = next.step(direction) else {
                        allowed = false;
                        break;
                    };
                    if !map.valid_point(cell.x, cell.y)
                        || self.is_cell_blocked(map_index, cell.x, cell.y)
                    {
                        allowed = false;
                        break;
                    }
                    next = cell;
                    player.direction = direction;
                    if self.check_map_movement(&mut player, next, events) {
                        transferred = true;
                        break;
                    }
                }
                if distance == 0 {
                    player.direction = direction;
                    self.check_map_movement(&mut player, start, events);
                } else if allowed && !transferred {
                    self.remove_player_from_occupancy(session_id, map_index, start.x, start.y);
                    self.add_player_to_occupancy(session_id, map_index, next.x, next.y);
                    player.x = next.x;
                    player.y = next.y;
                }
            }
            if allowed {
                let delay = if distance == 0 {
                    TURN_DELAY_MS
                } else {
                    MOVE_DELAY_MS
                };
                let factor = if mask & PoisonType::Slow as u16 != 0 {
                    2
                } else {
                    1
                };
                player.next_action_time_ms = now.saturating_add(delay as i64 * factor);
            }
            self.players.insert(session_id, player);
            if allowed && distance == 1 {
                self.remove_invisibility_buffs_on_move(session_id, events);
            }
            if allowed && distance > 0 && !transferred {
                self.player_steps_on_wall(session_id, map_index, next, events);
            }
        }
        let p = &self.players[&session_id];
        events.push(WorldEvent::UserLocation {
            session_id,
            map_index: p.map_index,
            x: p.x,
            y: p.y,
            direction: p.direction,
        });
    }
}
