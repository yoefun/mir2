//! 入口和返回点分开，避免一落地就站在反向传送格。坐标对应随库地形。
use crate::world::{
    map::{MapInfo, MovementInfo},
    WorldDatabase,
};
use crystal_game_model::classic::rooms::ROOMS;

type Point = (i32, i32);
struct Gate {
    source: &'static str,
    door: Point,
    outside: Point,
    arrival: Point,
    exit: Point,
    guard: Point,
}

// 依次为桃源之门、困惑殿堂、地狱烈焰、堕落坟场、死亡神殿、深渊魔域、钳虫巢穴。
// 沃玛森林旧入口 (320,56) 在 Jev 地形上是城墙，选用相邻可走的 (319,57)。
const GATES: [Gate; 7] = [
    Gate {
        source: "D717",
        door: (83, 25),
        outside: (82, 26),
        arrival: (118, 63),
        exit: (119, 63),
        guard: (83, 25),
    },
    Gate {
        source: "C17600",
        door: (57, 96),
        outside: (58, 96),
        arrival: (27, 39),
        exit: (27, 40),
        guard: (15, 20),
    },
    Gate {
        source: "0",
        door: (428, 474),
        outside: (427, 473),
        arrival: (45, 77),
        exit: (44, 77),
        guard: (78, 48),
    },
    Gate {
        source: "1",
        door: (319, 57),
        outside: (318, 57),
        arrival: (24, 62),
        exit: (23, 62),
        guard: (71, 38),
    },
    Gate {
        source: "4",
        door: (205, 218),
        outside: (205, 219),
        arrival: (11, 25),
        exit: (10, 25),
        guard: (18, 13),
    },
    Gate {
        source: "1",
        door: (215, 312),
        outside: (216, 312),
        arrival: (16, 21),
        exit: (15, 21),
        guard: (78, 74),
    },
    Gate {
        source: "11",
        door: (362, 326),
        outside: (362, 327),
        arrival: (17, 27),
        exit: (17, 28),
        guard: (15, 16),
    },
];

fn movement(from: i32, p: Point, to: i32, q: Point, need_hole: bool) -> MovementInfo {
    MovementInfo {
        map_index: from,
        source_x: p.0,
        source_y: p.1,
        dest_map_index: to,
        dest_x: q.0,
        dest_y: q.1,
        need_hole,
        need_move: false,
        conquest_index: 0,
        show_on_big_map: false,
        icon: 0,
    }
}

pub(super) fn ready(db: &WorldDatabase) -> bool {
    GATES.iter().all(|g| {
        g.source == ROOMS[0].key
            || db.map_infos.iter().any(|m| {
                m.file_name == g.source
                    && !m
                        .movements
                        .iter()
                        .any(|p| (p.source_x, p.source_y) == g.door)
            })
    })
}

pub(super) fn install(db: &mut WorldDatabase, bee: i32) {
    for (slot, (room, gate)) in ROOMS.iter().zip(&GATES).enumerate() {
        let source = db
            .map_infos
            .iter_mut()
            .find(|m| m.file_name == gate.source)
            .expect("checked all gate sources before installing");
        let peach = slot == 0;
        source.movements.push(movement(
            source.index,
            gate.door,
            room.index,
            gate.arrival,
            peach,
        ));
        let mut inside = MapInfo {
            index: room.index,
            file_name: room.key.into(),
            title: room.title.into(),
            no_mount: true,
            no_reincarnation: true,
            movements: vec![movement(
                room.index,
                gate.exit,
                source.index,
                gate.outside,
                false,
            )],
            ..Default::default()
        };
        if peach {
            // 石墓尸王在七层钻出后留下限时洞口，沿用矿区 NeedHole 判定。
            super::spawn(source, room.index, gate.guard, 1, 0, 120);
            super::spawn(&mut inside, 17607, (80, 76), 8, 45, 30);
            super::spawn(&mut inside, 17608, (71, 80), 12, 45, 15);
            super::spawn(&mut inside, bee, (75, 75), 22, 55, 10);
        } else {
            super::spawn(&mut inside, room.index, gate.guard, 1, 0, 360);
        }
        db.map_infos.push(inside);
    }
}
