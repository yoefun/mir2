use std::collections::HashSet;

use crystal_server_core::world;
use crystal_server_core::world::types::{Monster, PetKind};
use crystal_server_core::world::WorldProvider;
use crystal_shared_proto::scene::{
    SObjectHealth, SObjectMonster, SObjectNpc, SObjectRemove, SObjectSpell, SSpellToggle,
};
use crystal_shared_proto::user::{SObjectHide, SObjectPlayer, SPlayerUpdate};

use super::LoginConnection;

impl LoginConnection {
    pub(super) fn sync_ground(
        &mut self,
        effects: Vec<world::ground::GroundEffect>,
        out: &mut Vec<Vec<u8>>,
    ) {
        if effects.is_empty() && self.known_ground.is_empty() {
            return;
        }
        let visible = effects.iter().map(|e| e.id).collect::<HashSet<_>>();
        for &object_id in self.known_ground.difference(&visible) {
            if let Ok(raw) = (SObjectRemove { object_id }).encode() {
                out.push(Self::encode_raw(raw));
            }
        }
        for e in effects {
            if self.known_ground.contains(&e.id) {
                continue;
            }
            let packet = SObjectSpell {
                object_id: e.id,
                location_x: e.x,
                location_y: e.y,
                spell: e.spell,
                direction: e.direction,
                param: e.param,
            };
            if let Ok(raw) = packet.encode() {
                out.push(Self::encode_raw(raw));
            }
        }
        self.known_ground = visible;
    }

    pub(crate) fn update_visibility(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.current_map_index == 0 {
            return;
        }
        let range = Self::DATA_RANGE;
        let map_index = self.current_map_index;
        let (now_ms, visible_monster_ids, added, removed, npcs, effects, loot) = {
            let world = self.world.lock().unwrap();
            let (visible, added) =
                world.monster_view_changes(self.session_id, range as u32, &self.known_monsters);
            let removed = self.known_monsters.difference(&visible)
                .map(|&id| (id as u32, world.monster_buried(map_index, id)))
                .collect::<Vec<_>>();
            (
                world.current_time_ms(),
                visible,
                added,
                removed,
                world.npc_indices_in_view(self.session_id, range as u32),
                world.ground_in_view(self.session_id, range as u32),
                self.loot_view
                    .changes(&world, self.session_id, range as u32),
            )
        };

        for (monster, revealed) in &added {
            if let Some(info) = self.world_db.get_monster_info(monster.monster_index) {
                // As in send_monsters_for_map, mark summoned pets and
                // include the owner's name in the pet's display name.
                let (name, name_colour_argb, extra) = if monster.is_pet {
                    let base_name = info.name.clone();

                    let owner_name = monster.owner_session_id.and_then(|sid| {
                        let map = self.player_summaries.lock().ok()?;
                        map.get(&sid).map(|p| p.name.clone())
                    });

                    let name = match owner_name {
                        Some(owner) if !owner.is_empty() => {
                            format!("{}({})", base_name, owner)
                        }
                        _ => base_name,
                    };

                    let owner_colour = monster.owner_session_id.and_then(|sid| {
                        let map = self.player_summaries.lock().ok()?;
                        map.get(&sid).map(|p| p.name_colour_argb)
                    });

                    let name_colour_argb = owner_colour.unwrap_or(-1);

                    (name, name_colour_argb, true)
                } else {
                    (info.name.clone(), -1, false)
                };

                // debug!(
                //     "update_visibility: session_id={} new monster id={} index={} name={} is_pet={} map={} pos=({}, {})",
                //     self.session_id,
                //     monster.id,
                //     monster.monster_index,
                //     info.name,
                //     monster.is_pet,
                //     map_index,
                //     monster.x,
                //     monster.y
                // );

                // Mirror the pet image override used in
                // send_monsters_for_map so that Taoist pets use the
                // correct Monster enum IDs for client-side animations.
                let image: u16 = if monster.is_pet {
                    match monster.pet_kind {
                        Some(PetKind::TaoistShinsu) => {
                            if monster.special_mode {
                                Monster::Shinsu1.as_u16()
                            } else {
                                Monster::Shinsu.as_u16()
                            }
                        }
                        Some(PetKind::TaoistHolyDeva) => Monster::HolyDeva.as_u16(),
                        Some(PetKind::TaoistSkeleton) => Monster::BoneFamiliar.as_u16(),
                        _ => info.image,
                    }
                } else {
                    info.image
                };

                let packet = SObjectMonster {
                    object_id: monster.id as u32,
                    name,
                    name_colour_argb,
                    location_x: monster.x,
                    location_y: monster.y,
                    image,
                    direction: monster.direction,
                    effect: info.effect,
                    ai: info.ai,
                    light: info.light,
                    dead: monster.dead,
                    skeleton: monster.harvested,
                    poison: monster.current_poison_mask,
                    hidden: false,
                    shock_time: if monster.shock_time_ms > 0 {
                        monster.shock_time_ms.saturating_sub(now_ms).max(0)
                    } else {
                        0
                    },
                    binding_shot_center: false,
                    extra,
                    extra_byte: 0,
                    buffs: Vec::new(),
                };
                if let Ok(raw) = packet.encode() {
                    out.push(Self::encode_raw(raw));
                }

                // 心灵启示进行中途进入视野的玩家只收到剩余时长。宠物始终带初始血量。
                if let Some(expire) = revealed.or_else(|| monster.is_pet.then_some(5)) {
                    let max = monster.max_hp(info);
                    let health = SObjectHealth {
                        object_id: monster.id as u32,
                        percent: (i64::from(monster.hp) * 100 / i64::from(max)).clamp(0, 100) as u8,
                        expire,
                    };
                    if let Ok(pkt) = health.encode() {
                        out.push(Self::encode_raw(pkt));
                    }
                }
            }
        }

        for (object_id, hides) in removed {
            // 钻地动作在客户端自行移除对象，不能预先发送 ObjectRemove。
            let packet = if hides {
                SObjectHide { object_id }.encode()
            } else {
                SObjectRemove { object_id }.encode()
            };
            if let Ok(raw) = packet {
                out.push(Self::encode_raw(raw));
            }
        }
        self.sync_ground(effects, out);
        self.send_loot(loot, out);
        self.known_monsters = visible_monster_ids;

        // NPCs in view.
        let mut visible_npc_ids: HashSet<i32> = HashSet::new();

        for i in npcs {
            if let Some(npc) = self.world_db.npc_infos.get(i) {
                visible_npc_ids.insert(npc.index);

                if !self.known_npcs.contains(&npc.index) {
                    let npc_object_id = super::npc_object_id(npc.index);
                    let packet = SObjectNpc {
                        object_id: npc_object_id,
                        name: npc.name.clone(),
                        name_colour_argb: 0xFF00FF00u32 as i32,
                        image: npc.image,
                        colour_argb: 0,
                        location_x: npc.location_x,
                        location_y: npc.location_y,
                        direction: 0,
                        quest_ids: self.npc_quest_ids(npc, out),
                    };
                    if let Ok(raw) = packet.encode() {
                        out.push(Self::encode_raw(raw));
                    }
                }
            }
        }

        // NPCs leaving view.
        let removed_npcs: Vec<i32> = self
            .known_npcs
            .iter()
            .filter(|id| !visible_npc_ids.contains(id))
            .cloned()
            .collect();

        for id in removed_npcs {
            let pkt = SObjectRemove {
                object_id: super::npc_object_id(id),
            };
            if let Ok(raw) = pkt.encode() {
                out.push(Self::encode_raw(raw));
            }
        }

        if self
            .open_npc
            .as_ref()
            .is_some_and(|(id, _)| !visible_npc_ids.contains(id))
        {
            self.close_forge_page(out);
            self.clear_npc();
        }
        self.known_npcs = visible_npc_ids;

        // 经典版不生成英雄与坐骑。角色外观在重新计算装备属性时缓存。
        let players = {
            let world = self.world.lock().unwrap();
            world
                .players_in_view_for_map(
                    map_index,
                    self.current_x,
                    self.current_y,
                    range,
                    Some(self.session_id),
                )
                .into_iter()
                .filter_map(|(sid, x, y, dir)| {
                    Some((sid, x, y, dir, world.player_appearance(sid)?))
                })
                .collect::<Vec<_>>()
        };
        let mut visible = HashSet::with_capacity(players.len());
        for (sid, x, y, direction, looks) in players {
            visible.insert(sid);
            let world::inventory::equipment::Appearance {
                weapon,
                weapon_effect,
                armour,
                light,
                wing_effect,
            } = looks;
            if let Some(old) = self.known_players.get_mut(&sid) {
                if *old != looks {
                    let update = SPlayerUpdate {
                        object_id: sid,
                        light,
                        weapon,
                        weapon_effect,
                        armour,
                        wing_effect,
                    };
                    if let Ok(raw) = update.encode() {
                        *old = looks;
                        out.push(Self::encode_raw(raw));
                    }
                }
                continue;
            }
            let Some(snap) = self.player_summaries.lock().unwrap().get(&sid).cloned() else {
                continue;
            };
            let (hidden, (dead, poison, shield), name_colour_argb, toggles, percent) = {
                let world = self.world.lock().unwrap();
                let Some((hp, _)) = world.player_current_hp_mp(sid) else {
                    continue;
                };
                let max = world.player_max_hp_mp(sid).map_or(1, |v| v.0.max(1));
                (
                    world.player_hidden(sid),
                    world.player_condition(sid),
                    world.visible_name_colour(self.session_id, sid),
                    world.player_spell_toggles(sid),
                    (i64::from(hp) * 100 / i64::from(max)).clamp(0, 100) as u8,
                )
            };
            let player = SObjectPlayer {
                object_id: sid,
                name: snap.name,
                guild_name: snap.guild_name,
                guild_rank_name: snap.guild_rank_name,
                name_colour_argb,
                class: snap.class,
                gender: snap.gender,
                level: snap.level,
                location_x: x,
                location_y: y,
                direction,
                hair: snap.hair,
                light,
                weapon,
                weapon_effect,
                armour,
                poison,
                dead,
                hidden,
                effect: if shield { 6 } else { 0 },
                wing_effect,
                extra: false,
                mount_type: -1,
                riding_mount: false,
                fishing: false,
                transform_type: 0,
                element_orb_effect: 0,
                element_orb_lvl: 0,
                element_orb_max: 0,
                buffs: Vec::new(),
                level_effects: 0,
            };
            let Ok(raw) = player.encode() else {
                continue;
            };
            out.push(Self::encode_raw(raw));
            self.known_players.insert(sid, looks);
            for spell in toggles {
                if let Ok(raw) = (SSpellToggle {
                    object_id: sid,
                    spell,
                    can_use: true,
                })
                .encode()
                {
                    out.push(Self::encode_raw(raw));
                }
            }
            if let Ok(raw) = (SObjectHealth {
                object_id: sid,
                percent,
                expire: 30,
            })
            .encode()
            {
                out.push(Self::encode_raw(raw));
            }
        }
        self.known_players.retain(|&sid, _| {
            if visible.contains(&sid) {
                return true;
            }
            if let Ok(raw) = (SObjectRemove { object_id: sid }).encode() {
                out.push(Self::encode_raw(raw));
            }
            false
        });
    }
}
