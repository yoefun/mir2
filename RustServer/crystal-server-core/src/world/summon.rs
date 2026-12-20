//! 骷髅和神兽的召唤、召回及宠物经验。
use crate::{
    stats::{Stat, Stats},
    world::{
        configs::pet_template,
        monster::{MonsterAiState, MonsterInstance},
        types::PetKind,
        Job, SessionId, Spell, World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;

impl<P: WorldProvider> World<P> {
    fn summon_site(&self, sid: SessionId) -> Option<Position> {
        let p = self.players.get(&sid)?;
        let map = self.get_or_load_map(p.map_index)?;
        let from = Position { x: p.x, y: p.y };
        [0, 1, 7, 2, 6, 3, 5, 4]
            .into_iter()
            .filter_map(|d| from.step((p.direction + d) % 8))
            .find(|to| {
                map.valid_point(to.x, to.y) && !self.is_cell_blocked(p.map_index, to.x, to.y)
            })
    }

    pub fn spawn_pet_for_player(
        &mut self,
        session_id: SessionId,
        pet_kind: PetKind,
    ) -> Option<u64> {
        let spell = match pet_kind {
            PetKind::TaoistShinsu => Spell::SummonShinsu,
            PetKind::TaoistSkeleton => Spell::SummonSkeleton,
            _ => return None, // 经典版不下发圣兽和弓手宠物
        };
        let p = self
            .players
            .get(&session_id)
            .filter(|p| !p.dead && p.job == Job::Taoist)?;
        let pet_level = p
            .magics
            .iter()
            .find(|m| m.spell == spell as u8)?
            .level
            .min(3);
        let max_pet_level = if pet_kind == PetKind::TaoistShinsu {
            1 + pet_level * 2
        } else {
            4 + pet_level
        };
        let (map_index, direction) = (p.map_index, p.direction);
        let Position { x, y } = self.summon_site(session_id)?;
        let mut count = 0;
        for m in self
            .monsters
            .values()
            .flatten()
            .filter(|m| m.is_pet && m.hp > 0 && m.owner_session_id == Some(session_id))
        {
            count += 1;
            if m.pet_kind == Some(pet_kind) || count >= 2 {
                return None;
            }
        }
        let template = pet_template(pet_kind)?;
        let info = self
            .provider
            .get_monster_info(template.monster_index)
            .or_else(|| {
                self.provider
                    .get_monster_info_by_name(template.monster_name)
            })?;
        let monster_index = info.index;
        let hp = info.stats.get(Stat::HP).max(1) + i32::from(pet_level) * 20;
        self.next_monster_id = self.next_monster_id.wrapping_add(1);
        let mut instance = MonsterInstance {
            id: self.next_monster_id,
            monster_index,
            map_index,
            x,
            y,
            home_x: x,
            home_y: y,
            direction,
            hp,
            pet_level,
            pet_experience: 0,
            max_pet_level,
            is_pet: true,
            owner_session_id: Some(session_id),
            pet_kind: Some(pet_kind),
            respawn_index: 0,
            spawn_slot: None,
            ai_state: MonsterAiState::Idle,
            target_session_id: None,
            next_move_time_ms: self.time_ms.saturating_add(500),
            fear_until_ms: 0,
            next_attack_time_ms: self.time_ms.saturating_add(500),
            search_time_ms: 0,
            roam_time_ms: 0,
            route_index: 0,
            route_wait_until_ms: 0,
            alone: false,
            alone_time_ms: 0,
            shock_time_ms: 0,
            rage_time_ms: 0,
            hallucination_time_ms: 0,
            buff_stats: Stats::default(),
            buffs: Vec::new(),
            special_mode: false,
            special_mode_until_ms: 0,
            special_mode_action_time_ms: 0,
            dead: false,
            harvested: false,
            dead_until_ms: 0,
            tame_until_ms: 0,
            poisons: Vec::new(),
            current_poison_mask: 0,
        };

        instance.refresh_bonus_stats();
        self.add_monster_to_occupancy(instance.id, map_index, x, y);
        self.monsters.entry(map_index).or_default().push(instance);
        self.players.get_mut(&session_id)?.main_pet_id = Some(self.next_monster_id);
        Some(self.next_monster_id)
    }

    pub fn recall_pet_for_player(
        &mut self,
        sid: SessionId,
        kind: PetKind,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        let Some(p) = self.players.get(&sid).filter(|p| !p.dead) else {
            return false;
        };
        let map = p.map_index;
        let Some((old, i)) = self.monsters.iter().find_map(|(&map, ms)| {
            ms.iter()
                .position(|m| {
                    m.hp > 0
                        && m.is_pet
                        && m.owner_session_id == Some(sid)
                        && m.pet_kind == Some(kind)
                })
                .map(|i| (map, i))
        }) else {
            return false;
        };
        let Some(Position { x, y }) = self.summon_site(sid) else {
            return false;
        };
        let mut pet = self.monsters.get_mut(&old).unwrap().swap_remove(i);
        self.remove_monster_from_occupancy(pet.id, old, pet.x, pet.y);
        pet.x = x;
        pet.y = y;
        pet.home_x = x;
        pet.home_y = y;
        pet.map_index = map;
        pet.target_session_id = None;
        pet.ai_state = MonsterAiState::Idle;
        pet.next_move_time_ms = self.time_ms.saturating_add(500);
        self.add_monster_to_occupancy(pet.id, map, x, y);
        events.push(WorldEvent::ObjectLocation {
            object_id: pet.id,
            map_index: map,
            x,
            y,
            direction: pet.direction,
        });
        self.monsters.entry(map).or_default().push(pet);
        true
    }

    pub(super) fn train_pets(&mut self, sid: SessionId, amount: u32, events: &mut Vec<WorldEvent>) {
        let Some(p) = self.players.get(&sid) else {
            return;
        };
        let Some(list) = self.monsters.get_mut(&p.map_index) else {
            return;
        };
        for m in list.iter_mut().filter(|m| {
            m.owner_session_id == Some(sid)
                && m.hp > 0
                && m.pet_level < m.max_pet_level
                && p.x.abs_diff(m.x).max(p.y.abs_diff(m.y)) <= 16
        }) {
            let mult = if matches!(
                m.pet_kind,
                Some(PetKind::TaoistSkeleton | PetKind::TaoistShinsu)
            ) {
                3
            } else {
                1
            };
            m.pet_experience = m.pet_experience.saturating_add(amount.saturating_mul(mult));
            let need = (u32::from(m.pet_level) + 1) * 20_000;
            if m.pet_experience < need {
                continue;
            }
            m.pet_experience -= need;
            m.pet_level += 1;
            m.refresh_bonus_stats();
            let Some(info) = self.provider.get_monster_info(m.monster_index) else {
                continue;
            };
            let max = m.max_hp(info);
            m.hp = m.hp.saturating_add(20).min(max);
            events.push(WorldEvent::MonsterHealed {
                monster_id: m.id,
                map_index: p.map_index,
                x: m.x,
                y: m.y,
                amount: 20,
                new_hp: m.hp,
                health_percent: (i64::from(m.hp) * 100 / i64::from(max)) as u8,
                show_healing_effect: false,
            });
        }
    }
}
