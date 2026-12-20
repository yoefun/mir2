//! 读取服务端导出的有效内容，按客户端实际库名与图号验证资源。只读取源库。
use crystal_client_asset::{classic::Library, effects::plan};
use crystal_game_model::{Cast, Position};
use crystal_lib::{localization, LibFile};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().ok_or("缺少客户端 Data 路径")?;
    let report = args.next().ok_or("缺少内容清单路径")?;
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
                        "2" => add(Library::Armour(c[8].parse()?), gender * 808),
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
            for (dir, (x, y)) in [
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
            ]
            .into_iter()
            .enumerate()
            {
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
    for gender in 0..2 {
        add(Library::Armour(0), gender * 808);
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
                Ok(image) if image.pixels_bgra.chunks_exact(4).any(|p| p[3] != 0) => ok += 1,
                Ok(_) => problems.push(format!("{file}\t{index}\t透明帧")),
                Err(e) => problems.push(format!("{file}\t{index}\t{e}")),
            }
        }
    }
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
