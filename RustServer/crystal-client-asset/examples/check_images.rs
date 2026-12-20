//! 读取服务端导出的有效内容，按客户端实际库名与图号验证资源。只读取源库。
#[path = "check_images/shadows.rs"]
mod shadows;
use crystal_client_asset::{
    classic::Library,
    effects::{plan, plan_monster},
};
use crystal_game_model::{Cast, MonsterEffect, Position};
use crystal_lib::{localization, LibFile};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
};

const HEADINGS: [(i32, i32); 16] = [
    (0, -5),
    (2, -5),
    (4, -4),
    (5, -2),
    (5, 0),
    (5, 2),
    (4, 4),
    (2, 5),
    (0, 5),
    (-2, 5),
    (-4, 4),
    (-5, 2),
    (-5, 0),
    (-5, -2),
    (-4, -4),
    (-2, -5),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().ok_or("缺少客户端 Data 路径")?;
    let report = args.next().ok_or("缺少内容清单路径")?;
    let mut bodies = BTreeMap::new();
    let bare = Library::Armour(0);
    bodies.insert(bare.filename().unwrap(), bare);
    let mut files: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut add = |lib: Library, id: usize| {
        files.entry(lib.filename().unwrap()).or_default().insert(id);
    };
    for line in fs::read_to_string(report.join("content.tsv"))?.lines() {
        let c = line.split('\t').collect::<Vec<_>>();
        if c.get(1) != Some(&"1") {
            continue;
        }
        match c[0] {
            "Npc" => add(Library::Npc(c[9].parse()?), 0),
            "Monster" => add(Library::Monster(c[6].parse()?), 0),
            "Item" => {
                let index = c[9].parse()?;
                add(Library::Item, index);
                add(Library::Ground, index);
                for gender in 0..2 {
                    match c[5] {
                        "1" => add(Library::Weapon(c[8].parse()?), gender * 416),
                        "2" => {
                            let body = Library::Armour(c[8].parse()?);
                            bodies.insert(body.filename().unwrap(), body);
                            add(body, gender * 808);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    for line in fs::read_to_string(report.join("skills.tsv"))?.lines() {
        let icon = line.split('\t').nth(1).ok_or("缺少技能图标")?.parse()?;
        add(Library::Magic, icon);
        let spell = line.split('\t').next().ok_or("缺少技能编号")?.parse()?;
        // 使用实际动画计划验证八方向动作、十六方向投射物、各级剑气和命中帧。
        let from = Position { x: 16, y: 16 };
        for level in 0..=3 {
            for (dir, (x, y)) in HEADINGS.into_iter().enumerate() {
                let cast = Cast {
                    owner: 1,
                    at: 0,
                    spell,
                    level,
                    direction: (dir / 2) as u8,
                    from,
                    to: Position {
                        x: from.x + x,
                        y: from.y + y,
                    },
                    target_id: 2,
                };
                plan(
                    cast,
                    1,
                    |_| true,
                    |a| {
                        for index in a.start..a.start + a.count {
                            add(a.library, index);
                        }
                    },
                );
            }
        }
    }
    // 原始帧表中的攻击、出土、投射物与收回动作，也要能完整解码。
    let from = Position { x: 16, y: 16 };
    for (dir, (x, y)) in HEADINGS.into_iter().enumerate() {
        let level = 0;
        let spell = 0;
        let cast = Cast {
            owner: 1,
            at: 0,
            spell,
            level,
            direction: (dir / 2) as u8,
            from,
            to: Position {
                x: from.x + x,
                y: from.y + y,
            },
            target_id: 2,
        };
        let mut check = |a: crystal_client_asset::effects::Animation| {
            for index in a.start..a.start + a.count {
                add(a.library, index);
            }
        };
        for id in [24, 28, 64, 73, 75, 77, 92, 93, 99, 100, 101, 102, 139] {
            plan_monster(MonsterEffect::Ranged(id), cast, 1, &mut check);
        }
        for owner in 1..=3 {
            plan_monster(
                MonsterEffect::Ranged(67),
                Cast { owner, ..cast },
                1,
                &mut check,
            );
        }
        for kind in [
            MonsterEffect::RedMoon,
            MonsterEffect::Hide(10),
            MonsterEffect::Hide(41),
        ] {
            plan_monster(kind, cast, 1, &mut check);
        }
    }
    for id in [
        0, 1, 10, 24, 28, 41, 61, 62, 64, 67, 69, 73, 75, 77, 92, 93, 99, 100, 101, 102, 139,
    ] {
        let book = Library::Monster(id);
        let lib = LibFile::load(root.join(book.filename().unwrap()))?;
        let actions: &[u8] = if matches!(id, 0 | 1 | 139) {
            &[0, 1, 9, 14]
        } else {
            &[9, 10, 14, 24]
        };
        for &action in actions {
            let Some(frame) = lib.frame(action) else {
                continue;
            };
            for dir in 0..8 {
                for step in 0..frame.count as usize {
                    add(book, frame.index(dir, step).ok_or("怪物帧序号溢出")?);
                }
            }
        }
    }
    for gender in 0..2 {
        add(bare, gender * 808);
        for &body in bodies.values() {
            // 与 actors::fallback 一致。走路 32、跑步 80，每种动作八个方向各六帧。
            for frame in 32..128 {
                add(body, gender * 808 + frame);
            }
        }
        for step in 344..360 {
            add(Library::Weapon(1), gender * 416 + step);
            add(Library::Armour(0), gender * 808 + step);
            add(Library::Hair(1), gender * 808 + step);
        }
        for class in 0..3 {
            for i in 0..16 {
                add(Library::Select, 20 + 20 * class + 280 * gender + i);
            }
        }
    }
    for i in (1390..1400)
        .chain(1630..1636)
        .chain(3890..3893)
        .chain(3900..3903)
    {
        add(Library::Spell(1), i);
    }
    for i in 64..69 {
        add(Library::Effect, i);
    }
    for d in 0..8 {
        for i in 0..3 {
            add(Library::Effect, d * 8 + i);
        }
    }
    for i in 304..312 {
        add(Library::Monster(69), i);
    }
    let mut audit = shadows::Audit::default();
    let mut problems = Vec::new();
    let mut ok = 0;
    let items = LibFile::load(root.join(Library::Item.filename().unwrap()))?;
    let mut fallback = Vec::new();
    for (file, frames) in &files {
        let lib = match LibFile::load(root.join(file)) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!("{file}\t{e}"));
                continue;
            }
        };
        for &index in frames {
            let decoded = if file == "dnitems.Lib" {
                crystal_client_asset::classic::ground_image(&lib, index, || Some(&items)).map(
                    |(img, substitute)| {
                        if substitute {
                            fallback.push(index);
                        }
                        img
                    },
                )
            } else {
                lib.get_image(index)
            };
            match decoded {
                Ok(image) if image.pixels_bgra.chunks_exact(4).any(|p| p[3] != 0) => {
                    ok += 1;
                    if let Some(&body) = bodies.get(file) {
                        if (32..128).contains(&(index % 808))
                            && !audit.check(file, body, index, image)
                        {
                            problems.push(format!("{file}\t{index}\t移动投影不连续或覆盖面积异常"));
                        }
                    }
                }
                Ok(_) => problems.push(format!("{file}\t{index}\t透明帧")),
                Err(e) => problems.push(format!("{file}\t{index}\t{e}")),
            }
        }
    }
    fs::write(
        report.join("shadows.tsv"),
        format!("file\tframe\tbefore\tafter\talpha128\n{}", audit.rows),
    )?;
    println!(
        "行走及跑动投影 {} 帧，高对比交替点 {} → {}",
        audit.checked, audit.before, audit.after
    );
    let title = LibFile::load(root.join("Title.Lib"))?;
    let (regions, _, _) = localization::read_atlas(include_bytes!("../../assets/zh-CN/Title.png"))?;
    for r in &regions {
        let m = title.metadata(r.id)?;
        if (r.width, r.height, r.x, r.y) != (usize::from(m.width), usize::from(m.height), m.x, m.y)
        {
            problems.push(format!("Title.Lib\t{}\t尺寸或偏移不一致", r.id));
        }
    }
    fs::write(report.join("image-fallbacks.txt"), format!("{fallback:?}"))?;
    println!("地面图使用同号背包图 {fallback:?}");
    fs::write(report.join("image-errors.tsv"), problems.join("\n"))?;
    println!(
        "图像库 {}，解码 {ok} 帧，中文覆盖 {} 帧，异常 {}",
        files.len() + 1,
        regions.len(),
        problems.len()
    );
    if !problems.is_empty() {
        return Err(format!("图像错误见 image-errors.tsv，首条 {}", problems[0]).into());
    }
    Ok(())
}
