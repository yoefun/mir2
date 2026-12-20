//! 用正式地图加载和刷怪流程验证定点首领。只创建内存角色，不写角色库。
use crystal_game_model::classic::rooms::ROOMS;
use crystal_server_core::world::{
    Job, World, WorldCommand, WorldConfig, WorldDatabase, WorldEvent, WorldProvider,
};
use crystal_shared_proto::map_types::WorldMapSetupData;
use std::path::Path;

pub fn audit(db: &WorldDatabase, root: &Path, output: Option<&Path>) -> Result<(), String> {
    let config = WorldConfig::new(
        root.join("Maps"),
        root.join("Envir/Routes"),
        1,
        20,
        1.0,
        0,
        WorldMapSetupData {
            enabled: false,
            icons: vec![],
        },
        false,
        false,
    );
    super::patrol::audit(db, &config, output)?;
    let mut world = World::new(db.clone().into_runtime(), config);
    let mut count = 0;
    let mut enter = |map_index, x, y| {
        world.handle_command(WorldCommand::StartGame {
            session_id: 1,
            character_index: 1,
            name: "试炼".into(),
            map_index,
            x,
            y,
            direction: 0,
            job: Job::Warrior,
            gender: 0,
            level: 40,
            experience: 0,
            magics: vec![],
        });
        world.monsters_for_map(map_index)
    };
    // 每个房间按真实入口进入。校验玩家抵达时刷出的实体，而非刷新表中的计划数量。
    for key in ["D10061", "D10062"]
        .into_iter()
        .chain(ROOMS.iter().map(|r| r.key))
    {
        let map = db
            .get_map_info_by_file_name(key)
            .ok_or_else(|| format!("缺少 {key}"))?;
        let arrival = db
            .map_infos
            .iter()
            .flat_map(|m| &m.movements)
            .find(|g| g.dest_map_index == map.index)
            .ok_or_else(|| format!("没有通往 {key} 的入口"))?;
        let living = enter(map.index, arrival.dest_x, arrival.dest_y);
        if living.is_empty() {
            return Err(format!("{key} 未加载或未刷怪"));
        }
        for r in map.respawns.iter().filter(|s| s.spread == 0) {
            let present = living
                .iter()
                .filter(|m| {
                    m.monster_index == r.monster_index
                        && m.hp > 0
                        && (m.x, m.y) == (r.location_x, r.location_y)
                })
                .count();
            if present != usize::from(r.count) {
                return Err(format!(
                    "{key} 定点怪物 {} 应刷 {}，实际 {present}",
                    r.monster_index, r.count
                ));
            }
            count += present;
        }
    }
    let tomb = db.get_map_info_by_file_name("D717").ok_or("缺少石墓七层")?;
    let door = tomb
        .movements
        .iter()
        .find(|m| m.dest_map_index == ROOMS[0].index && m.need_hole)
        .ok_or("桃源之门未设置限时洞口")?;
    let (x, y) = (door.source_x, door.source_y);
    let waiting = enter(tomb.index, x - 1, y + 1);
    if waiting.iter().any(|m| m.monster_index == 17600) {
        return Err("石墓尸王提前可见".into());
    }
    world.update(50);
    if !world
        .monsters_for_map(tomb.index)
        .iter()
        .any(|m| m.monster_index == 17600 && (m.x, m.y) == (x, y))
    {
        return Err("石墓尸王没有在入口出土".into());
    }
    if !world.update(1050).iter().any(|e| {
        matches!(e,WorldEvent::MapSpellAdded{map_index,x:a,y:b,spell:200,..}
        if (*map_index,*a,*b)==(tomb.index,x,y))
    }) {
        return Err("石墓尸王出土后未开启洞口".into());
    }
    println!("实景定点首领 {count} 只，石墓尸王出土及桃源之门开启通过");
    Ok(())
}
