//! 真实内容查询的可选微基准。使用同一份只读数据和原始表，以中位数减小调度抖动。
//! cargo run --release -p crystal-server-core --example profile_world -- <Server.MirDB 所在目录>
#[path = "profile_world/ticks.rs"]
mod ticks;
use crystal_server_core::world::{buff, map, WorldDatabase, WorldProvider};
use std::{env, hint::black_box, path::PathBuf, time::Instant};

fn median(mut f: impl FnMut(), count: usize) -> f64 {
    let mut samples = [0; 9];
    for ns in &mut samples {
        let start = Instant::now();
        for _ in 0..count {
            f();
        }
        *ns = start.elapsed().as_nanos();
    }
    samples.sort_unstable();
    samples[4] as f64 / count as f64
}
fn queries(db: &impl WorldProvider) -> usize {
    let mut hits = 0;
    for map in db.map_infos() {
        hits += black_box(db.get_map_info(black_box(map.index))).is_some() as usize;
    }
    for item in db.item_infos() {
        hits += black_box(db.get_item_info(black_box(item.index))).is_some() as usize;
    }
    for monster in db.monster_infos() {
        hits += black_box(db.get_monster_info(black_box(monster.index))).is_some() as usize;
    }
    for npc in db.npc_infos() {
        hits += black_box(db.get_npc_info(black_box(npc.index))).is_some() as usize;
    }
    for s in db.magic_infos() {
        hits += black_box(db.get_magic_info(black_box(s.spell))).is_some() as usize;
    }
    for q in db.quest_infos() {
        hits += black_box(db.get_quest_info(black_box(q.id.0))).is_some() as usize;
    }
    for b in db.buff_infos() {
        hits += black_box(db.get_buff_info(black_box(b.buff_type))).is_some() as usize;
    }
    hits
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::args_os().nth(1).ok_or("缺少服务端内容目录")?);
    let path = root.join("Server.MirDB");
    let mut db = WorldDatabase {
        map_infos: map::load_map_infos_from_mirdb(&path)?,
        item_infos: map::load_item_infos_from_mirdb(&path)?,
        monster_infos: map::load_monster_infos_from_mirdb(&path)?,
        npc_infos: map::load_npc_infos_from_mirdb(&path)?,
        magic_infos: map::load_magic_infos_from_mirdb(&path)?,
        quest_infos: map::load_quest_infos_from_mirdb(&path)?,
        conquest_infos: map::load_conquest_infos_from_mirdb(&path)?,
        buff_infos: buff::load_default_buff_infos(false),
        ..Default::default()
    };
    let _ = db.load_quest_scripts(&root.join("Envir"));
    let _ = db.load_drops(&root.join("Envir/Drops"));
    db.apply_classic_rules();
    let rows = db.map_infos.len()
        + db.item_infos.len()
        + db.monster_infos.len()
        + db.npc_infos.len()
        + db.magic_infos.len()
        + db.quest_infos.len()
        + db.buff_infos.len();
    if rows == 0 {
        return Err("无可用内容".into());
    }
    let runtime = db.into_runtime();
    if env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--ticks")) {
        for sessions in [2, 32, 256] {
            ticks::run(&runtime, &root, sessions)?;
        }
        return Ok(());
    }
    let original: &WorldDatabase = &runtime;
    assert_eq!(queries(original), rows);
    assert_eq!(queries(&runtime), rows);
    let linear = median(
        || {
            black_box(queries(original));
        },
        256,
    );
    let indexed = median(
        || {
            black_box(queries(&runtime));
        },
        256,
    );
    let copy = median(
        || {
            black_box(original.clone());
        },
        10,
    );
    let share = median(
        || {
            black_box(runtime.clone());
        },
        10_000,
    );
    println!(
        "{rows} 次编号查询，中位数（微秒）  原表 {:.2}  索引 {:.2}",
        linear / 1000.,
        indexed / 1000.
    );
    println!("单次克隆，中位数（纳秒）  数据库 {copy:.1}  共享快照 {share:.1}");
    Ok(())
}
