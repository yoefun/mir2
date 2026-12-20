//! 修订 Jev Server.MirDB 中指向墙、越界或被同一入口遮蔽的记录。
//! 用文件名、入口和旧落点匹配，不依赖导入顺序。自定义的有效坐标保持不变。
use crate::world::map::{MapInfo, MovementInfo};
use std::collections::HashMap;

pub(super) fn repair(maps: &mut [MapInfo]) {
    let ids: HashMap<_, _> = maps
        .iter()
        .map(|m| (m.file_name.clone(), m.index))
        .collect();
    let files: HashMap<_, _> = ids.iter().map(|(file, id)| (*id, file.as_str())).collect();
    for map in maps {
        let file = map.file_name.as_str();
        // Jev 的定点掘地僵尸错开了入口一格。保留刷新数量和 120 分钟的间隔。
        if file == "D402"
            && map
                .movements
                .iter()
                .any(|m| m.need_hole && (m.source_x, m.source_y) == (137, 108))
        {
            for spawn in &mut map.respawns {
                if (
                    spawn.monster_index,
                    spawn.location_x,
                    spawn.location_y,
                    spawn.spread,
                    spawn.count,
                    spawn.delay,
                ) == (110, 136, 108, 0, 1, 120)
                {
                    spawn.location_x = 137;
                }
            }
        }
        let mut add = Vec::new();
        map.movements.retain_mut(|m| {
            let Some(&target) = files.get(&m.dest_map_index) else {
                return false;
            };
            let mut source = (m.source_x, m.source_y);
            let mut dest = (m.dest_x, m.dest_y);
            let mut to = target;
            match (file, source, target, dest) {
                // 重复的无效门、由别的楼层误复制的入口。
                ("0", (414, 243), "0137", (0, 0))
                | ("1", (46, 170), "4", (443, 189))
                | ("2", (299, 57), "3", (276, 751))
                | ("E601", (9, 197), "E605", (13, 64))
                | ("D604", (13, 19), "D605", (63, 83))
                | ("D605", (64, 82), "D604", (14, 20))
                | ("0157", (20, 5), "D501", (166, 216))
                | ("D401", (176, 109), "D413", (10, 9)) => return false,
                ("0", (399, 225), "0111", (10, 16)) => source = (401, 225),
                ("0", (403, 221), "0112", (10, 16)) => source = (405, 221),
                ("0132", (14, 16) | (15, 15), "0", (283, 638)) => dest = (283, 637),
                ("D011", (147, 201), "D012", (77, 198)) => source = (127, 201),
                ("D402", (93, 108) | (137, 108), "Q004", (9, 10)) if m.need_hole => dest = (10, 11),
                ("3", (551, 777), "2", (556, 77)) => source = (511, 777),
                ("3", (305, 368), "0145", (8, 19)) => dest = (8, 18),
                ("D615", (65, 82), "D614", (14, 20)) => source = (64, 82),
                ("D618", (149, 65), "D603", (13, 14)) => to = "D613",
                ("D714", (381, 181), "D713", (349, 245)) => source = (382, 181),
                ("D71621", (37, 35), "D71651", (18, 13)) => to = "D71653",
                // 赤月入口在英文库中要求额外的 ENTERMAP 脚本，经典版是普通入口。
                ("D10051", (178, 53), "D10061", (20, 25)) => m.need_move = false,
                // 祖玛阁每张图有 12 间独立房间，出入口对应四个方向。
                ("D5061", (15, 17), "D5066", (84, 71)) => source = (15, 77),
                ("D5062", (14, 16), "D71604", (34, 39)) => to = "D5064",
                ("D5065", (70, 10), "D5067", (89, 75)) => source = (7, 10),
                ("D5066", (84, 45), "D5061", (89, 71)) => source = (85, 45),
                (
                    "D5068",
                    (91, 11) | (92, 38) | (90, 70),
                    "D5071",
                    (60, 16) | (34, 44) | (9, 77),
                ) => to = "D5068",
                // 封魔谷。正确出口分别在雷霆之路和纵横道，错误方向仍回到前厅。
                ("D2004", (77, 77), "D2003", (30, 92)) => dest = (30, 82),
                ("D2007", (95, 23), "D2005", (30, 11)) => dest = (30, 31),
                ("D2007", (38, 26) | (39, 26), "D2005", (19, 22) | (20, 22)) => {
                    to = "D2008";
                    dest = (source.0 + 45, 83)
                }
                ("D2007", (20, 86) | (21, 86), "D2008", (83, 83)) => {
                    to = "D2005";
                    dest = (source.0 - 1, 22)
                }
                ("D2010", (218, 42) | (219, 42), "D2011", (86, 90) | (85, 89)) => {
                    add.push(((source.0 - 48, 36), "D2011", dest));
                    to = "D2008";
                    dest = (83, 84);
                }
                // 旧表在 527,610 重叠了三个骨魔洞入口，且第一个落点不可走。
                // 本地 5.map 的北侧洞口在 565,419。牛魔寺庙保留东侧 655,459 入口。
                ("5", (527, 610), "D2061", (153, 183)) => {
                    to = "D2051A";
                    dest = (109, 180)
                }
                ("5", (527, 610), "D2061", (153, 185)) => source = (565, 419),
                ("5", (527, 610), "D2061", (154, 186)) | ("5", (565, 419), "D2070", (34, 38)) => {
                    return false
                }
                ("D2061", (152, 186) | (153, 187), "5", (527, 610)) => dest = (566, 421),
                ("D2070", (34, 40) | (35, 19), "5", (565, 419)) => dest = (655, 460),
                ("D2075", (37, 110), "D2074", (375, 50)) => source = (38, 110),
                _ => return true,
            }
            let Some(&index) = ids.get(to) else {
                return false;
            };
            (m.source_x, m.source_y) = source;
            (m.dest_x, m.dest_y) = dest;
            m.dest_map_index = index;
            m.map_index = index;
            true
        });

        if let Some(&island) = ids.get("5") {
            if file == "D2051A"
                && map.title == "AncientPrajna_1F"
                && map.movements.iter().all(|m| m.dest_map_index != island)
            {
                add.push(((107, 182), "5", (527, 612)));
            }
        }
        let back = match (file, map.title.as_str()) {
            ("D2008", "NobleHogPalace") => Some(((84, 85), "D2007", (38, 27))),
            ("D2011", "ZumaPalace") => Some(((86, 91), "D2008", (83, 84))),
            ("D2013", "DarkDevilPalace") => Some(((21, 25), "D2008", (83, 84))),
            _ => None,
        };
        add.extend(back);
        for ((x, y), to, (dx, dy)) in add {
            let Some(&index) = ids.get(to) else { continue };
            if map
                .movements
                .iter()
                .any(|m| (m.source_x, m.source_y) == (x, y))
            {
                continue;
            }
            map.movements.push(MovementInfo {
                map_index: index,
                source_x: x,
                source_y: y,
                dest_map_index: index,
                dest_x: dx,
                dest_y: dy,
                need_hole: false,
                need_move: false,
                conquest_index: 0,
                show_on_big_map: false,
                icon: 0,
            });
        }
        // C# 和 Rust 对同一入口均采用第一个匹配项。
        let mut seen = std::collections::HashSet::new();
        map.movements.retain(|m| {
            seen.insert((
                m.source_x,
                m.source_y,
                m.need_hole,
                m.need_move,
                m.conquest_index,
            ))
        });
    }
}
