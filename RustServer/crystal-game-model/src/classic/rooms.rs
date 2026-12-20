//! 本地 Jev 没有这七张经典地图的定义。复用两端已有的地形，不加载模板地图的玩法数据。
//! key 是服务端脚本键，terrain 是原客户端能读取的文件名。角色存档只引用 index。
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub index: i32,
    pub key: &'static str,
    pub terrain: &'static str,
    pub title: &'static str,
}

pub const ROOMS: [Room; 7] = [
    Room {
        index: 17600,
        key: "C17600",
        terrain: "11yearvilliage",
        title: "桃源之门",
    },
    Room {
        index: 17601,
        key: "C17601",
        terrain: "D710A",
        title: "困惑殿堂",
    },
    Room {
        index: 17602,
        key: "C17602",
        terrain: "D2083",
        title: "地狱烈焰",
    },
    Room {
        index: 17603,
        key: "C17603",
        terrain: "R03",
        title: "堕落坟场",
    },
    Room {
        index: 17604,
        key: "C17604",
        terrain: "0157A",
        title: "死亡神殿",
    },
    Room {
        index: 17605,
        key: "C17605",
        terrain: "D024A",
        title: "深渊魔域",
    },
    Room {
        index: 17606,
        key: "C17606",
        terrain: "D10071",
        title: "钳虫巢穴",
    },
];

pub fn room(index: i32) -> Option<&'static Room> {
    ROOMS.iter().find(|r| r.index == index)
}

/// 只能在指定的经典地图编号下加载复用的地形。模板本身不在可用地图清单内。
pub fn terrain_allowed(index: i32, file: &str) -> bool {
    // 自定义库可能已用掉预留编号，此时原有经典地图仍允许读取。
    super::map_available(file) || room(index).is_some_and(|r| r.terrain.eq_ignore_ascii_case(file))
}

#[test]
fn borrowed_terrain_is_bound_to_one_room_and_does_not_enable_its_source() {
    use std::collections::HashSet;
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    let mut maps = HashSet::new();
    for r in ROOMS {
        assert!(ids.insert(r.index) && maps.insert(r.terrain) && names.insert(r.key));
        assert!(!super::map_available(r.terrain));
        assert!(!super::map_available(r.key));
        assert!(terrain_allowed(r.index, r.terrain));
        assert!(!terrain_allowed(1, r.terrain));
        assert!(terrain_allowed(r.index, "0"));
        assert!(!terrain_allowed(r.index, &format!("../{}", r.terrain)));
    }
    assert!(terrain_allowed(1, "0"));
}
