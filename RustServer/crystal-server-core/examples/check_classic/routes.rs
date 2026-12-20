use crystal_game_model::terrain::{CellAttribute, Terrain};
use crystal_server_core::world::{WorldDatabase, WorldProvider};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

pub type Transport = (i32, String, Option<(i32, i32)>);
type Room = (i32, u32);

struct Areas {
    width: i32,
    height: i32,
    cells: Vec<u32>,
    largest: u32,
}

impl Areas {
    /// 祖玛阁同一个文件有多间互不连通的房间。用与移动相同的八方向判定逐一标记。
    fn scan(t: Terrain<Vec<u8>>) -> Self {
        let width = i32::from(t.width());
        let height = i32::from(t.height());
        let mut cells = t
            .attributes()
            .map(|attr| {
                if attr == CellAttribute::Walk {
                    u32::MAX
                } else {
                    0
                }
            })
            .collect::<Vec<_>>();
        let mut pending = Vec::new();
        let (mut largest, mut size, mut current) = (0, 0, 0);
        for i in 0..cells.len() {
            if cells[i] != u32::MAX {
                continue;
            }
            current += 1;
            pending.push(i as i32);
            cells[i] = current;
            let mut count = 0;
            while let Some(pos) = pending.pop() {
                count += 1;
                let (x, y) = (pos / height, pos % height);
                for dx in -1..=1 {
                    if !(0..width).contains(&(x + dx)) {
                        continue;
                    }
                    for dy in -1..=1 {
                        if !(0..height).contains(&(y + dy)) {
                            continue;
                        }
                        let j = pos + dx * height + dy;
                        if cells[j as usize] == u32::MAX {
                            cells[j as usize] = current;
                            pending.push(j);
                        }
                    }
                }
            }
            if count > size {
                size = count;
                largest = current
            }
        }
        Self {
            width,
            height,
            cells,
            largest,
        }
    }
    fn at(&self, x: i32, y: i32) -> u32 {
        if x < 0 || x >= self.width || y < 0 || y >= self.height {
            0
        } else {
            self.cells[(x * self.height + y) as usize]
        }
    }
}

fn audit_mining(
    db: &WorldDatabase,
    root: &Path,
    out: Option<&Path>,
    grids: &BTreeMap<i32, Areas>,
    seen: &BTreeSet<Room>,
) -> io::Result<()> {
    use crystal_game_model::Position;
    use crystal_server_core::world::configs::{load_mines_config, load_refine_config};
    let config = load_mines_config(&root.join("Configs/Mines.ini"));
    let refine = load_refine_config(&root.join("Configs/RefineSystem.ini"));
    let ore = db
        .get_item_info_by_name(&refine.ore.ore_name)
        .filter(|i| i.item_type == 14)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "武器升级所需矿石未启用"))?;
    let mut sellers = BTreeSet::new();
    for npc in &db.npc_infos {
        let g = &grids[&npc.map_index];
        if !seen.contains(&(npc.map_index, g.at(npc.location_x, npc.location_y))) {
            continue;
        }
        if let Some(book) = db.npc_books.get(&npc.index) {
            for (name, _) in &book.goods {
                if let Some(item) = db
                    .get_item_info_by_name(name)
                    .filter(|i| i.can_mine && i.durability > 0)
                {
                    sellers.insert((npc.index, item.index));
                }
            }
        }
    }
    assert!(!sellers.is_empty(), "找不到能出售挖矿工具的可达商人");
    let mut rows = vec!["地图\t矿区\t站立X\t站立Y\t朝向\t升级材料ID".to_string()];
    for map in db
        .map_infos
        .iter()
        .filter(|m| m.mine_index > 0 || !m.mine_zones.is_empty())
    {
        let g = &grids[&map.index];
        // 保存每张矿图上至少一组可从出生点到达、朝墙可挖出升级材料的坐标。
        'site: for x in 0..g.width {
            for y in 0..g.height {
                let wall = Position { x, y };
                if g.at(x, y) != 0 {
                    continue;
                }
                let Some(set) = config.at(map, wall) else {
                    continue;
                };
                if set.max_stones < 2
                    || set.hit_rate == 0
                    || set.drop_rate == 0
                    || !set.drops.iter().any(|d| {
                        d.item_name.eq_ignore_ascii_case(&ore.name)
                            && d.min_slot < set.total_slots
                            && d.min_slot <= d.max_slot
                    })
                {
                    continue;
                }
                for direction in 0..8 {
                    let Some(stand) = wall.step((direction + 4) % 8) else {
                        continue;
                    };
                    let room = g.at(stand.x, stand.y);
                    if room == 0 || !seen.contains(&(map.index, room)) {
                        continue;
                    }
                    rows.push(format!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        map.file_name, set.name, stand.x, stand.y, direction, ore.index
                    ));
                    break 'site;
                }
            }
        }
    }
    assert!(rows.len() > 1, "未找到可达的武器升级矿石来源");
    println!(
        "可购买挖矿工具的商人 {}，{} 的可达矿图 {}",
        sellers.len(),
        ore.name,
        rows.len() - 1
    );
    if let Some(dir) = out {
        fs::write(dir.join("mining.tsv"), rows.join("\n"))?;
    }
    Ok(())
}

pub fn audit(
    db: &WorldDatabase,
    root: &Path,
    out: Option<&Path>,
    transport: BTreeSet<Transport>,
) -> io::Result<()> {
    let mut edges: BTreeMap<Room, Vec<Room>> = BTreeMap::new();
    let mut errors = Vec::new();
    let mut details = Vec::new();
    let mut grids = BTreeMap::new();
    let mut queue = Vec::new();
    for map in &db.map_infos {
        let terrain = Terrain::parse(fs::read(
            root.join("Maps").join(format!("{}.map", map.terrain_file())),
        )?)?;
        let grid = Areas::scan(terrain);
        for zone in map.safe_zones.iter().filter(|s| s.start_point) {
            queue.push((map.index, grid.at(zone.location_x, zone.location_y)));
        }
        for spawn in &map.respawns {
            if db
                .get_monster_info(spawn.monster_index)
                .is_some_and(|m| m.ai == 24)
            {
                details.push(format!(
                    "掘地僵尸 {} {} {},{} {} {} {}",
                    map.file_name,
                    spawn.monster_index,
                    spawn.location_x,
                    spawn.location_y,
                    spawn.count,
                    spawn.spread,
                    spawn.delay
                ));
            }
        }
        grids.insert(map.index, grid);
    }
    let mut links = 0;
    for map in &db.map_infos {
        for m in &map.movements {
            if m.need_hole
                && !map.respawns.iter().any(|s| {
                    s.count > 0
                        && s.location_x.abs_diff(m.source_x) <= u32::from(s.spread)
                        && s.location_y.abs_diff(m.source_y) <= u32::from(s.spread)
                        && db
                            .get_monster_info(s.monster_index)
                            .is_some_and(|monster| monster.ai == 24)
                })
            {
                errors.push(format!(
                    "{} {},{} 缺少掘地僵尸",
                    map.file_name, m.source_x, m.source_y
                ));
            }
            let to = db.get_map_info(m.dest_map_index).unwrap();
            let from = grids[&map.index].at(m.source_x, m.source_y);
            let dest = grids[&to.index].at(m.dest_x, m.dest_y);
            let line = format!(
                "{} {},{} -> {} {},{} rooms={from}/{dest} hole={} conquest={} need_move={}",
                map.file_name,
                m.source_x,
                m.source_y,
                to.file_name,
                m.dest_x,
                m.dest_y,
                m.need_hole,
                m.conquest_index,
                m.need_move
            );
            details.push(line.clone());
            if from == 0 || dest == 0 {
                errors.push(line);
                continue;
            }
            links += 1;
            if m.conquest_index == 0 && !m.need_move {
                edges
                    .entry((map.index, from))
                    .or_default()
                    .push((to.index, dest))
            }
        }
    }
    for (npc_id, file, loc) in transport {
        let npc = db.get_npc_info(npc_id).unwrap();
        let map = db.get_map_info_by_file_name(&file).unwrap();
        let grid = &grids[&map.index];
        let room = loc.map_or(grid.largest, |(x, y)| grid.at(x, y));
        let origin = &grids[&npc.map_index];
        let start = origin.at(npc.location_x, npc.location_y);
        if room == 0 {
            errors.push(format!("NPC MOVE {file} {loc:?}"));
            continue;
        }
        edges
            .entry((
                npc.map_index,
                if start == 0 { origin.largest } else { start },
            ))
            .or_default()
            .push((map.index, room));
    }
    let mut seen = BTreeSet::new();
    while let Some(current) = queue.pop() {
        if seen.insert(current) {
            queue.extend(edges.get(&current).into_iter().flatten());
        }
    }
    audit_mining(db, root, out, &grids, &seen)?;
    audit_sabuk(db, out, &grids, &seen)?;
    super::bosses::audit(db, out, |map, x, y| {
        let room = grids[&map].at(x, y);
        room != 0 && seen.contains(&(map, room))
    })
    .map_err(io::Error::other)?;
    let reached = seen.iter().map(|&(id, _)| id).collect::<BTreeSet<_>>();
    let isolated: Vec<_> = db
        .map_infos
        .iter()
        .filter(|m| !reached.contains(&m.index))
        .map(|m| m.file_name.as_str())
        .collect();
    for map in &db.map_infos {
        for m in &map.movements {
            let room = grids[&map.index].at(m.source_x, m.source_y);
            if !seen.contains(&(map.index, room)) {
                errors.push(format!(
                    "未达 {} {} {} {}",
                    map.file_name, m.source_x, m.source_y, room
                ));
            }
        }
    }
    println!(
        "有效传送点 {links}，失效 {}，从出生点可达 {}/{}，不可达 {isolated:?}",
        errors.len(),
        reached.len(),
        db.map_infos.len()
    );
    if let Some(out) = out {
        fs::write(out.join("routes.txt"), details.join("\n"))?;
        fs::write(out.join("routes-errors.txt"), errors.join("\n"))?;
    }
    assert!(
        !db.map_infos.is_empty() && isolated.is_empty(),
        "存在孤立地图 {isolated:?}"
    );
    assert!(errors.is_empty(), "存在无效传送点 {errors:?}");
    Ok(())
}

fn audit_sabuk(
    db: &WorldDatabase,
    out: Option<&Path>,
    grids: &BTreeMap<i32, Areas>,
    seen: &BTreeSet<Room>,
) -> io::Result<()> {
    let c = db
        .conquest_infos
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("Sabuk Wall") && c.game == 3 && c.conquest_type == 0)
        .expect("缺少沙巴克皇宫争夺战配置");
    let mut report = Vec::new();
    let accessible = |map, x, y| seen.contains(&(map, grids[&map].at(x, y)));
    for (monster_name, item) in [("WoomaTaurus", "WoomaHorn"), ("ZumaTaurus", "ZumaRelic")] {
        let monster = db.get_monster_info_by_name(monster_name).expect("缺少教主");
        let info = db.get_item_info_by_name(item).expect("缺少行会材料");
        assert!(
            db.obtainable_items(&[monster.index].into_iter().collect())
                .contains(&info.index),
            "{monster_name} 不能掉落 {item}"
        );
        let mut found = false;
        for map in &db.map_infos {
            for spawn in map
                .respawns
                .iter()
                .filter(|s| s.monster_index == monster.index && s.count > 0)
            {
                let (x, y) = (spawn.location_x, spawn.location_y);
                let radius = i32::from(spawn.spread);
                if (x - radius..=x + radius)
                    .any(|px| (y - radius..=y + radius).any(|py| accessible(map.index, px, py)))
                {
                    found = true;
                    report.push(format!(
                        "掉落\t{}\t{x}\t{y}\t{monster_name}\t{item}",
                        map.file_name
                    ));
                }
            }
        }
        assert!(found, "教主刷新区不可达 {monster_name}");
    }
    for file in [
        "BichonProvince/BichonWall/Administrator",
        "MongchonProvince/SabukWall/Conquest",
    ] {
        let npc = db
            .npc_infos
            .iter()
            .find(|n| n.file_name.eq_ignore_ascii_case(file))
            .expect("缺少攻城办理人");
        let (x, y) = (npc.location_x, npc.location_y);
        assert!(
            (x - 1..=x + 1).any(|px| (y - 1..=y + 1).any(|py| accessible(npc.map_index, px, py))),
            "攻城办理人不可达 {file}"
        );
        report.push(format!(
            "会务\t{}\t{x}\t{y}\t{}\t{file}",
            db.get_map_info(npc.map_index).unwrap().file_name,
            npc.index
        ));
    }
    let field = db.get_map_info(c.map_index).unwrap();
    let mut entrances = [0, 0];
    for m in field
        .movements
        .iter()
        .filter(|m| m.dest_map_index == c.palace_index)
    {
        if !accessible(field.index, m.source_x, m.source_y)
            || !accessible(c.palace_index, m.dest_x, m.dest_y)
        {
            continue;
        }
        let reserved = m.conquest_index > 0;
        if reserved {
            assert_eq!(m.conquest_index, c.id.0);
        }
        entrances[usize::from(reserved)] += 1;
        report.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            if reserved {
                "城主入口"
            } else {
                "普通入口"
            },
            field.file_name,
            m.source_x,
            m.source_y,
            m.dest_x,
            m.dest_y
        ));
    }
    assert!(entrances.iter().all(|n| *n > 0), "缺少有效的皇宫入口");
    println!(
        "沃玛号角和祖玛头像可掉落，沙巴克皇宫入口 {} 个，城主专用 {} 个",
        entrances[0], entrances[1]
    );
    if let Some(out) = out {
        fs::write(out.join("sabuk.tsv"), report.join("\n"))?;
    }
    Ok(())
}
