//! 真实路线、地图与服务端更新。隔离野怪，避免刷怪随机位置改变巡逻优先级。
use crystal_game_model::locale::{display, Kind};
use crystal_server_core::world::{
    monster::routes::read_patrol, Job, World, WorldCommand, WorldConfig, WorldDatabase, WorldEvent,
    WorldProvider,
};
use std::{collections::HashSet, fmt::Write, path::Path};

pub fn audit(
    db: &WorldDatabase,
    config: &WorldConfig,
    output: Option<&Path>,
) -> Result<(), String> {
    let mut sample = WorldDatabase {
        monster_infos: db.monster_infos.clone(),
        ..Default::default()
    };
    for map in db
        .map_infos
        .iter()
        .filter(|m| m.respawns.iter().any(|s| !s.route_path.is_empty()))
    {
        let mut map = map.clone();
        map.respawns.retain(|s| !s.route_path.is_empty());
        sample.map_infos.push(map);
    }
    let mut world = World::new(sample.clone().into_runtime(), config.clone());
    let mut records =
        String::from("地图\t怪物\t原刷新编号\t起点X\t起点Y\t初始方向\t路线\t路点数\n");
    let mut paths = 0;
    let mut waypoints = 0;
    for (i, map) in sample.map_infos.iter().enumerate() {
        let map_index = map.index;
        let terrain = world
            .get_or_load_map(map_index)
            .ok_or_else(|| format!("无法加载 {}", map.title))?;
        let (x, y) = (0..i32::from(terrain.width))
            .flat_map(|x| (0..i32::from(terrain.height)).map(move |y| (x, y)))
            .find(|&(x, y)| terrain.valid_point(x, y))
            .ok_or_else(|| format!("{} 无可通行地点", map.title))?;
        world.handle_command(WorldCommand::StartGame {
            session_id: i as u32 + 1,
            character_index: i as i32 + 1,
            name: format!("巡查{i}"),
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
        let initial = world.monsters_for_map(map_index);
        let moves = world
            .update(world.current_time_ms() + 500)
            .into_iter()
            .filter_map(|e| match e {
                WorldEvent::ObjectLocation {
                    object_id,
                    map_index: index,
                    ..
                } if index == map_index => Some(object_id),
                _ => None,
            })
            .collect::<HashSet<_>>();
        for r in &map.respawns {
            let route = &r.route_path;
            let info = db
                .get_monster_info(r.monster_index)
                .ok_or_else(|| format!("{route} 找不到巡逻怪物"))?;
            let points = read_patrol(&config.routes_path, route)
                .ok_or_else(|| format!("无可用路线 {route}"))?;
            if let Some(p) = points.iter().find(|p| !terrain.valid_point(p.x, p.y)) {
                return Err(format!("{route} 路点 {},{} 不通", p.x, p.y));
            }
            let guard = initial
                .iter()
                .find(|m| {
                    m.monster_index == r.monster_index && (m.x, m.y) == (r.location_x, r.location_y)
                })
                .ok_or_else(|| format!("{route} 守卫未刷出"))?;
            if r.direction < 8 && guard.direction != r.direction {
                return Err(format!("{route} 初始方向与刷新表不符"));
            }
            let waits = (points[0].x, points[0].y) == (guard.x, guard.y) && points[0].delay_ms > 0;
            if !waits
                && points.iter().any(|p| (p.x, p.y) != (guard.x, guard.y))
                && !moves.contains(&guard.id)
            {
                return Err(format!("{route} 守卫没有开始巡逻"));
            }
            paths += 1;
            waypoints += points.len();
            writeln!(
                &mut records,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                display(Kind::Map, map.index, &map.title),
                display(Kind::Monster, info.index, &info.name),
                r.respawn_index,
                guard.x,
                guard.y,
                guard.direction,
                route,
                points.len()
            )
            .unwrap();
        }
    }
    if paths == 0 {
        return Err("经典地图未加载巡逻记录".into());
    }
    if let Some(dir) = output {
        std::fs::write(dir.join("patrol.tsv"), records).map_err(|e| e.to_string())?;
    }
    println!(
        "实景守卫巡逻 {} 张地图，{paths} 条路线，{waypoints} 个路点",
        sample.map_infos.len()
    );
    Ok(())
}
