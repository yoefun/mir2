//! 以地图、格子为单位存放掉落物。游戏时间用于归属保护和消失期限。
mod orders;
mod visibility;
pub use orders::{Order, Receipt};
pub use visibility::LootView;

use super::{drop::DropRewardInfo, SessionId, World, WorldEvent, WorldProvider};
use crystal_game_model::locale::{display, Kind};
use crystal_shared_proto::item_types::{ItemInfoData, UserItemData};

pub fn loot_name(info: &ItemInfoData) -> String {
    let name = display(Kind::Item, info.index, &info.name);
    if name == info.name {
        info.friendly_name()
    } else {
        name.to_owned()
    }
}
use std::collections::HashMap;

const OWNER_MS: i64 = 60_000;

#[derive(Clone, Debug)]
pub(super) struct LootConfig {
    pub ordinary_ms: i64,
    pub death_ms: i64,
    max_monster_gold: u32,
}
impl LootConfig {
    pub fn load(map_dir: &std::path::Path) -> Self {
        let cfg = map_dir
            .parent()
            .map(|p| p.join("Configs/Setup.ini"))
            .filter(|p| p.is_file())
            .map(|p| super::configs::load_setup_config(&p));
        let cfg = cfg
            .as_ref()
            .unwrap_or_else(|| super::configs::setup_config());
        Self {
            ordinary_ms: i64::from(cfg.game.item_timeout.max(0)) * 60_000,
            death_ms: i64::from(cfg.game.player_died_item_timeout.max(0)) * 60_000,
            max_monster_gold: cfg.drop_gold.max_drop_gold.max(1),
        }
    }
}

#[derive(Clone, Debug)]
enum Contents {
    Gold(u32),
    Fresh(i32),
    Item(Box<UserItemData>),
}

#[derive(Clone, Debug)]
struct MapItem {
    id: u64,
    contents: Contents,
    owner: Option<(SessionId, i64)>,
    expires: i64,
}

impl MapItem {
    fn event(&self, map_index: i32, x: i32, y: i32) -> WorldEvent {
        let object_id = self.id;
        let (item_index, count) = match &self.contents {
            Contents::Gold(gold) => {
                return WorldEvent::GoldDropped {
                    object_id,
                    map_index,
                    x,
                    y,
                    gold: *gold,
                }
            }
            Contents::Item(item) => (item.item_index, item.count),
            Contents::Fresh(id) => (*id, 1),
        };
        WorldEvent::ItemDropped {
            object_id,
            map_index,
            x,
            y,
            item_index,
            count,
        }
    }
    fn removed(&self, map_index: i32, x: i32, y: i32) -> WorldEvent {
        WorldEvent::MapItemRemoved {
            object_id: self.id,
            map_index,
            x,
            y,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct MapLoot {
    cells: HashMap<(i32, i32), Vec<MapItem>>,
    revision: u64,
    next_expiry: Option<i64>,
}

impl MapLoot {
    pub fn count_at(&self, x: i32, y: i32) -> usize {
        self.cells.get(&(x, y)).map_or(0, Vec::len)
    }
    fn insert(&mut self, x: i32, y: i32, item: MapItem) {
        self.revision = self.revision.wrapping_add(1);
        self.next_expiry = Some(self.next_expiry.unwrap_or(i64::MAX).min(item.expires));
        self.cells.entry((x, y)).or_default().push(item);
    }
    fn remove(&mut self, x: i32, y: i32, index: usize) -> MapItem {
        let cell = self
            .cells
            .get_mut(&(x, y))
            .expect("拾取期间持有世界独占访问权");
        let item = cell.remove(index);
        if cell.is_empty() {
            self.cells.remove(&(x, y));
        }
        self.revision = self.revision.wrapping_add(1);
        item
    }

    fn expire(&mut self, map: i32, now: i64, events: &mut Vec<WorldEvent>) {
        if !self.next_expiry.is_some_and(|t| now > t) {
            return;
        }
        let mut next = None;
        let before = events.len();
        self.cells.retain(|&(x, y), cell| {
            cell.retain(|item| {
                if now > item.expires {
                    events.push(item.removed(map, x, y));
                    return false;
                }
                next = Some(next.unwrap_or(i64::MAX).min(item.expires));
                true
            });
            !cell.is_empty()
        });
        self.next_expiry = next;
        if events.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

impl<P: WorldProvider> World<P> {
    pub(super) fn process_map_items(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        for (&map, items) in &mut self.map_items {
            items.expire(map, now, events);
        }
    }

    fn place_loot(
        &mut self,
        map: i32,
        pos: (i32, i32),
        contents: Contents,
        owner: Option<SessionId>,
        life: i64,
    ) -> WorldEvent {
        let (x, y) = pos;
        let item = MapItem {
            id: self.next_map_item_id,
            contents,
            owner: owner.map(|id| (id, self.time_ms.saturating_add(OWNER_MS))),
            expires: self.time_ms.saturating_add(life),
        };
        self.next_map_item_id = self.next_map_item_id.wrapping_add(1);
        let event = item.event(map, x, y);
        self.map_items.entry(map).or_default().insert(x, y, item);
        event
    }

    pub(super) fn place_player_item(
        &mut self,
        map: i32,
        pos: (i32, i32),
        item: UserItemData,
        death: bool,
    ) -> WorldEvent {
        let life = if death {
            self.loot_config.death_ms
        } else {
            self.loot_config.ordinary_ms
        };
        self.place_loot(map, pos, Contents::Item(Box::new(item)), None, life)
    }

    pub(crate) fn scatter_loot(
        &mut self,
        sid: SessionId,
        map: i32,
        x: i32,
        y: i32,
        monster: i32,
        loot: DropRewardInfo,
        events: &mut Vec<WorldEvent>,
    ) {
        let life = self.loot_config.ordinary_ms;
        let mut gold = loot.gold;
        // 每次最多放一个格子的金币堆。周围没有合法落点时立即停止，避免无效搜索。
        while gold != 0 {
            let Some(at) = self.find_drop_location(map, x, y, 4) else {
                break;
            };
            let amount = gold.min(self.loot_config.max_monster_gold);
            gold -= amount;
            events.push(self.place_loot(map, at, Contents::Gold(amount), Some(sid), life));
        }
        for id in loot.items {
            let Some(info) = self.provider.get_item_info(id) else {
                continue;
            };
            let announcement = info.global_drop_notify.then(|| {
                let name = self
                    .provider
                    .get_monster_info(monster)
                    .map(|m| display(Kind::Monster, m.index, &m.name))
                    .unwrap_or("怪物");
                format!("{name}掉落了{}。", loot_name(info))
            });
            let Some(at) = self.find_drop_location(map, x, y, 4) else {
                break;
            };
            events.push(self.place_loot(map, at, Contents::Fresh(id), Some(sid), life));
            if let Some(message) = announcement {
                events.extend(self.players.keys().map(|&session_id| {
                    WorldEvent::PartySystemMessage {
                        session_id,
                        message: message.clone(),
                    }
                }));
            }
        }
    }
}

#[test]
fn player_death_loot_survives_ordinary_expiry_without_resetting_earlier_deadlines() {
    use crate::world::{map, WorldConfig, WorldDatabase};
    use crystal_shared_proto::map_types::WorldMapSetupData;
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jev");
    let infos = map::load_item_infos_from_mirdb(&fixture.join("Server.MirDB")).unwrap();
    let weapon = infos.iter().find(|i| i.index == 221).unwrap();
    let config = WorldConfig::new(
        fixture.join("Maps"),
        fixture.join("Envir/Routes"),
        1,
        20,
        1.,
        0,
        WorldMapSetupData {
            enabled: false,
            icons: vec![],
        },
        false,
        false,
    );
    let mut world = World::new(WorldDatabase::default(), config);
    world.loot_config.ordinary_ms = 30 * 60000;
    world.loot_config.death_ms = 120 * 60000;
    let start = world.current_time_ms();
    for (id, death) in [(9, true), (10, false)] {
        let item = crate::item::create_fresh_user_item(weapon, id, 1);
        world.place_player_item(1, (7, 7), item, death);
    }
    let mut events = vec![];
    world.process_map_items(start + 30 * 60000 + 1, &mut events);
    assert_eq!(events.len(), 1);
    let left = &world.map_items[&1].cells[&(7, 7)];
    assert_eq!(left.len(), 1);
    assert!(matches!(&left[0].contents,Contents::Item(it) if it.unique_id==9));
    world.process_map_items(start + 120 * 60000, &mut events);
    assert_eq!(events.len(), 1);
    world.process_map_items(start + 120 * 60000 + 1, &mut events);
    assert_eq!(events.len(), 2);
    assert!(world.map_items[&1].cells.is_empty());
    assert_eq!(world.map_items[&1].next_expiry, None);
}
