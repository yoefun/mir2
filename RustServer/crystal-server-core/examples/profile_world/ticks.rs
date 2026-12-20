//! 真实数据的离线采样，使用内存会话，不连接网络、不写账号库。
use crystal_server_core::world::{
    Job, RuntimeDatabase, World, WorldCommand, WorldConfig, WorldProvider,
};
use crystal_shared_proto::map_types::WorldMapSetupData;
use std::{collections::HashSet, hint::black_box, path::Path, time::Instant};

const STEP_MS: i64 = 50;
const WARMUP: usize = 60;
const SAMPLES: usize = 300;

fn stats(mut data: Vec<u128>) -> String {
    data.sort_unstable();
    let at = |q: usize| data[(data.len() * q).div_ceil(100) - 1] as f64 / 1000.;
    format!("{:.2} / {:.2} / {:.2}", at(50), at(95), at(99))
}

pub fn run(db: &RuntimeDatabase, root: &Path, count: usize) -> Result<(), String> {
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
    let mut world = World::new(db.clone(), config).with_skill_seed(176);
    let mut known = vec![HashSet::new(); count];
    // 固定落点序列，使两次运行有相同的玩家密度。刷怪和漫游仍使用正式的随机分布。
    let mut random = 176u32;
    let mut points = HashSet::new();
    let mut next = || {
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        random >> 8
    };
    for i in 0..count {
        let key = ["0", "3"][i % 2];
        let index = db
            .get_map_info_by_file_name(key)
            .ok_or("缺少地图定义")?
            .index;
        let map = world.get_or_load_map(index).ok_or("缺少地图文件")?;
        let (x, y) = (0..10_000)
            .find_map(|_| {
                let x = (next() % u32::from(map.width.max(1))) as u16;
                let y = (next() % u32::from(map.height.max(1))) as u16;
                (map.is_walkable(x, y) && points.insert((index, x, y))).then_some((x, y))
            })
            .ok_or("找不到可行走的采样点")?;
        world.handle_command(WorldCommand::StartGame {
            session_id: i as u32 + 1,
            character_index: i as i32 + 1,
            name: format!("旅人{i}"),
            map_index: index,
            x: x.into(),
            y: y.into(),
            direction: 0,
            job: Job::Warrior,
            gender: 0,
            level: 40,
            experience: 0,
            magics: vec![],
        });
    }
    let monsters = ["0", "3"]
        .iter()
        .map(|file| world.monster_count_on_map_by_file_name(file))
        .sum::<i32>();
    if monsters <= 0 {
        return Err("没有实际怪物可供采样".into());
    }
    let mut updates = Vec::with_capacity(SAMPLES);
    let mut visibility = Vec::with_capacity(SAMPLES);
    let mut events = 0;
    let mut observed = 0;
    for step in 1..=WARMUP + SAMPLES {
        let start = Instant::now();
        let frames = world.update(step as i64 * STEP_MS);
        let elapsed = start.elapsed().as_nanos();
        let start = Instant::now();
        for (i, previous) in known.iter_mut().enumerate() {
            let (visible, added) = world.monster_view_changes(i as u32 + 1, 16, previous);
            observed += black_box(added).len();
            *previous = visible;
        }
        let views = start.elapsed().as_nanos();
        events += black_box(frames).len();
        if step > WARMUP {
            updates.push(elapsed);
            visibility.push(views);
        }
    }
    println!("比奇与盟重，{count} 人，{monsters} 只怪，{SAMPLES} 次更新，事件 {events}，首次进入视野或重现 {observed} 次");
    println!(
        "耗时 P50 / P95 / P99（微秒）  世界更新 {}  全员怪物视野 {}",
        stats(updates),
        stats(visibility)
    );
    Ok(())
}
