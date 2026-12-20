//! C# Map.CreateMine、HumanObject.Attack / GetMinePayout / CompleteMine。
//! 仅记录被开采的坐标。矿脉由当前地图和局部覆盖区决定，不给整张地图分配 MineSpot 数组。
use super::{
    configs::{MineSetConfig, MinesConfig},
    map::MapInfo,
    SessionId, Spell, World, WorldEvent, WorldProvider,
};
use crate::{
    item::{create_fresh_user_item, next_item_id},
    stats::Stat,
};
use crystal_game_model::Position;
use rand::Rng;
use std::collections::{BTreeMap, HashMap};

type Cell = (i32, i32, i32);

#[derive(Debug, Default, Clone)]
struct Spot {
    stones: u8,
    regen: i64,
}

#[derive(Debug, Clone)]
enum Due {
    Strike(Cell, u8),
    Clear(Cell),
    Reclaim(Cell),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Mining {
    config: MinesConfig,
    spots: HashMap<Cell, Spot>,
    rubble: HashMap<Cell, i64>,
    due: BTreeMap<i64, Vec<Due>>,
}

impl Mining {
    pub(super) fn new(config: MinesConfig) -> Self {
        Self {
            config,
            ..Default::default()
        }
    }
    fn schedule(&mut self, at: i64, due: Due) {
        self.due.entry(at).or_default().push(due);
    }
}

impl MinesConfig {
    pub fn at(&self, info: &MapInfo, pos: Position) -> Option<&MineSetConfig> {
        self.mines.get(zone(info, pos, self.mines.len())?)
    }
}

/// 局部矿区后写覆盖先写。零号区用来挖空整图矿脉，右边界和下边界均不含在内。
fn zone(info: &MapInfo, pos: Position, count: usize) -> Option<usize> {
    let mut index = info.mine_index;
    for z in info.mine_zones.iter().rev() {
        if usize::from(z.mine) > count {
            continue;
        }
        let r = i32::from(z.size);
        if (-r..r).contains(&pos.x.saturating_sub(z.location_x))
            && (-r..r).contains(&pos.y.saturating_sub(z.location_y))
        {
            index = z.mine;
            break;
        }
    }
    usize::from(index).checked_sub(1).filter(|&i| i < count)
}

fn roll_ore<'a>(set: &'a MineSetConfig, rng: &mut impl Rng) -> Option<(&'a str, u16)> {
    if set.total_slots == 0 {
        return None;
    }
    let slot = rng.gen_range(0..set.total_slots);
    // 原表是包含两端的区间，空槽应保留，不归一化权重。
    let entry = set
        .drops
        .iter()
        .find(|d| (d.min_slot..=d.max_slot).contains(&slot))?;
    let mut purity = u32::from(entry.min_dura);
    if entry.max_dura > entry.min_dura {
        purity += u32::from(rng.gen_range(0..entry.max_dura - entry.min_dura));
    }
    if entry.bonus_chance > 0
        && entry.max_bonus_dura > 0
        && rng.gen_range(0..100u8) <= entry.bonus_chance
    {
        purity += u32::from(rng.gen_range(0..entry.max_bonus_dura));
    }
    Some((
        &entry.item_name,
        (purity * 1000).min(u32::from(u16::MAX)) as u16,
    ))
}

impl<P: WorldProvider> World<P> {
    pub(super) fn mine_wall(
        &mut self,
        session_id: SessionId,
        front: Position,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get(&session_id) else {
            return;
        };
        let Some(pick) = p
            .equipment
            .slots
            .first()
            .and_then(Option::as_ref)
            .filter(|i| i.current_dura > 0)
        else {
            return;
        };
        let Some(tool) = self
            .provider
            .get_item_info(pick.item_index)
            .filter(|i| i.can_mine)
        else {
            return;
        };
        let (map_index, x, y, direction) = (p.map_index, p.x, p.y, p.direction);
        let Some(map) = self.get_or_load_map(map_index) else {
            return;
        };
        let (Ok(tx), Ok(ty)) = (u16::try_from(front.x), u16::try_from(front.y)) else {
            return;
        };
        if map.cell(tx, ty).is_none() || map.is_walkable(tx, ty) {
            return;
        }
        let Some(set) = self.mining.config.at(&map.info, front) else {
            return;
        };
        if set.max_stones == 0 {
            return;
        }
        let key = (map_index, front.x, front.y);
        let spot = self.mining.spots.entry(key).or_default();
        if spot.stones == 0 {
            // 首次敲击或额度耗尽后，严格超过再生时间才补充。补充这一次不发奖。
            if self.time_ms > spot.regen {
                spot.regen = self
                    .time_ms
                    .saturating_add(i64::from(set.spot_regen_rate) * 60_000);
                spot.stones = self.skill_rng.gen_range(0..set.max_stones);
                let at = spot.regen.saturating_add(1);
                self.mining.schedule(at, Due::Reclaim(key));
            }
            return;
        }
        spot.stones -= 1;
        let accuracy = tool
            .stats
            .entries
            .iter()
            .chain(&pick.added_stats.entries)
            .filter(|(key, _)| *key == Stat::Accuracy as u8)
            .fold(0i32, |v, (_, bonus)| v.saturating_add(*bonus));
        let rate = i32::from(set.hit_rate).saturating_add(accuracy.saturating_mul(10));
        if self.skill_rng.gen_range(0..100) >= rate {
            return;
        }
        let payout =
            i32::from(set.drop_rate).saturating_add(p.stats.total.get(Stat::MineRatePercent));
        let ore = if self.skill_rng.gen_range(0..100) < payout
            && p.inventory.slots.iter().any(Option::is_none)
        {
            roll_ore(set, &mut self.skill_rng).and_then(|(name, purity)| {
                self.provider
                    .get_item_info_by_name(name)
                    .map(|info| (info.index, purity))
            })
        } else {
            None
        };
        let cell = (map_index, x, y);
        let expiry = self.time_ms.saturating_add(300_000);
        let spell = Spell::Rubble as u8;
        if self.mining.rubble.insert(cell, expiry).is_none() {
            self.add_map_spell(map_index, x, y, spell, 0, false);
            events.push(WorldEvent::MapSpellAdded {
                map_index,
                x,
                y,
                spell,
                direction: 0,
                param: false,
            });
        }
        self.mining.schedule(
            self.time_ms.saturating_add(400),
            Due::Strike(cell, direction),
        );
        self.mining.schedule(expiry, Due::Clear(cell));

        if let Some((index, purity)) = ore {
            if !self.grant_quest_drop(session_id, index) {
                if let (Some(info), Some(player)) = (
                    self.provider.get_item_info(index),
                    self.players.get_mut(&session_id),
                ) {
                    if info.item_type != 34 {
                        let mut item = create_fresh_user_item(info, next_item_id(), 1);
                        if info.item_type == 14 {
                            item.current_dura = purity;
                        }
                        if Self::insert_goods(&mut player.inventory, info, item.clone()).is_ok() {
                            events.push(WorldEvent::PlayerGainedItem { session_id, item });
                        }
                    }
                }
            }
        }
        let wear = self.skill_rng.gen_range(5..20);
        self.wear_pick(session_id, wear, events);
    }

    pub(super) fn process_mining(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        while self
            .mining
            .due
            .first_key_value()
            .is_some_and(|(&t, _)| t <= now)
        {
            let (due, tasks) = self.mining.due.pop_first().unwrap();
            for task in tasks {
                match task {
                    Due::Reclaim(key) => {
                        if self
                            .mining
                            .spots
                            .get(&key)
                            .is_some_and(|s| s.stones == 0 && s.regen < due)
                        {
                            self.mining.spots.remove(&key);
                        }
                    }
                    Due::Clear(key @ (map_index, x, y)) => {
                        if self.mining.rubble.get(&key) != Some(&due) {
                            continue;
                        }
                        self.mining.rubble.remove(&key);
                        let spell = Spell::Rubble as u8;
                        self.remove_map_spell(map_index, x, y, spell);
                        events.push(WorldEvent::MapSpellRemoved {
                            map_index,
                            x,
                            y,
                            spell,
                        });
                    }
                    Due::Strike((map_index, x, y), direction) => {
                        if let Some(rock) = self.grow_rubble(map_index, x, y) {
                            events.push(WorldEvent::MineStrike {
                                map_index,
                                x,
                                y,
                                direction,
                                object_id: rock.id,
                                stage: rock.direction,
                            });
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::configs::MineDropConfig;
    use rand::{rngs::StdRng, SeedableRng};

    #[test]
    fn ore_ranges_preserve_empty_slots_exclusive_purity_and_saturate_large_bonuses() {
        let mut set = MineSetConfig {
            name: "矿区".into(),
            spot_regen_rate: 1,
            max_stones: 50,
            hit_rate: 100,
            drop_rate: 100,
            total_slots: 0,
            drops: vec![MineDropConfig {
                item_name: "IronOre".into(),
                min_slot: 1,
                max_slot: 1,
                min_dura: 3,
                max_dura: 6,
                bonus_chance: 0,
                max_bonus_dura: 0,
            }],
        };
        let mut rng = StdRng::seed_from_u64(176);
        assert!(roll_ore(&set, &mut rng).is_none());
        set.total_slots = 1;
        assert!(roll_ore(&set, &mut rng).is_none());
        set.total_slots = 2;
        let rolls = (0..256)
            .map(|_| roll_ore(&set, &mut rng).map(|(_, purity)| purity))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(rolls, [None, Some(3000), Some(4000), Some(5000)].into());
        let d = &mut set.drops[0];
        d.min_slot = 0;
        d.min_dura = 200;
        d.max_dura = 200;
        d.bonus_chance = 100;
        d.max_bonus_dura = 255;
        assert_eq!(roll_ore(&set, &mut rng), Some(("IronOre", u16::MAX)));
    }
}
