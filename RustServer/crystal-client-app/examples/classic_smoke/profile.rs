//! 仅用于实窗验收。采样 Time<Real> 的相邻更新间隔，不把硬件帧率作为通过条件。
use super::Scenario;
use bevy::prelude::*;
use crystal_client_asset::classic::PictureCache;
use crystal_client_scene::SceneState;
use std::collections::HashSet;
use std::fmt::Write;

pub const WARMUP: usize = 240;
pub const SAMPLES: usize = 120;

#[derive(Resource, Default)]
pub struct Probe {
    samples: Vec<Sample>,
    visits: u32,
    in_game: bool,
    scene_start: usize,
    stationary_frames: usize,
    out_of_cache: usize,
    hero_visits: u32,
    origin: Option<Vec2>,
    tiles: Vec<usize>,
}
struct Sample {
    step: u8,
    visit: u32,
    real_us: u64,
    dt_us: u64,
    pending: usize,
    uploaded: usize,
    missed: usize,
    tiles: usize,
    camera: Vec2,
    phase: &'static str,
}

impl Probe {
    pub fn first_body_visible(&self) -> bool {
        self.hero_visits == 1 && self.stationary_frames >= 30
    }

    pub fn ready(&self) -> bool {
        self.hero_visits > 0 && self.stationary_frames >= WARMUP + SAMPLES
    }

    pub fn finish(&self, state: &Scenario) {
        assert!(self.ready() && self.tiles.len() >= 3, "地图采样不完整");
        let mut data =
            "step\tvisit\treal_us\tdt_us\tpending\tuploaded\tmissed\ttile_uploads\tcamera_x\tcamera_y\tphase\n".to_owned();
        for f in &self.samples {
            writeln!(
                data,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                f.step,
                f.visit,
                f.real_us,
                f.dt_us,
                f.pending,
                f.uploaded,
                f.missed,
                f.tiles,
                f.camera.x,
                f.camera.y,
                f.phase
            )
            .unwrap();
        }
        std::fs::write(state.out.join("frames.tsv"), data).unwrap();
        let mut times: Vec<_> = self
            .samples
            .iter()
            .filter(|s| s.phase == "sample")
            .map(|s| s.dt_us)
            .collect();
        assert_eq!(times.len(), SAMPLES);
        times.sort_unstable();
        let percentile = |q: usize| times[(q * times.len()).div_ceil(100) - 1] as f64 / 1000.;
        let peak = self.samples.iter().map(|s| s.pending).max().unwrap();
        let last = self.samples.last().unwrap();
        let report = format!(
            "比奇静止 {} 帧，帧间隔 P50 {:.2} ms，P95 {:.2} ms，P99 {:.2} ms\n\
             三次进图地形上传帧数 {:?}，静止后缓存外贴图 {} 张\n\
             累计上传 {} 帧，未能解码 {} 帧，异步队列峰值 {}\n\
            主角身体与名称同时可见的进图次数 {}，采样及预热期间相机坐标保持不变\n",
            times.len(),
            percentile(50),
            percentile(95),
            percentile(99),
            self.tiles,
            self.out_of_cache,
            last.uploaded,
            last.missed,
            peak,
            self.hero_visits,
        );
        std::fs::write(state.out.join("render.txt"), &report).unwrap();
        println!("{report}");
        assert_eq!(self.hero_visits, self.visits, "有进图期间未显示主角或名称");
        assert!(peak <= 96);
        assert_eq!(last.missed, 0, "联调中存在未能解码的图片");
        assert!(self.tiles[0] > 0, "首次进入场景没有地形上传记录");
        assert_eq!(self.out_of_cache, 0, "静态精灵正在显示的图像被提前淘汰");
    }
}

pub fn record(
    time: Res<Time<Real>>,
    scenario: Res<Scenario>,
    scene: Res<State<SceneState>>,
    cache: Res<PictureCache>,
    mut probe: ResMut<Probe>,
    sprites: Query<(&Handle<Image>, &InheritedVisibility), With<Sprite>>,
    labels: Query<(&Text, &Parent, &InheritedVisibility), Without<Node>>,
    children: Query<&Children>,
    camera: Query<&Transform, With<Camera2d>>,
) {
    let in_game = *scene.get() == SceneState::Game;
    if in_game && !probe.in_game {
        probe.visits += 1;
        probe.scene_start = cache.tile_uploads;
    } else if !in_game && probe.in_game {
        let uploads = cache.tile_uploads - probe.scene_start;
        probe.tiles.push(uploads);
    }
    probe.in_game = in_game;
    if !in_game {
        return;
    }
    let visit = probe.visits;
    // Last 在 Bevy 传播可见性之后执行。新进图和换装时，名字不能先于主体绘制。
    for (text, parent, shown) in &labels {
        if !shown.get() || !text.sections.first().is_some_and(|s| s.value == "玛法旅人") {
            continue;
        }
        let visible = children
            .get(parent.get())
            .ok()
            .and_then(|c| c.first())
            .and_then(|&e| sprites.get(e).ok())
            .is_some_and(|(texture, shown)| texture.is_strong() && shown.get());
        assert!(visible, "主角名称可见时没有对应的身体图层");
        if probe.hero_visits < visit {
            assert_eq!(probe.hero_visits + 1, visit, "上次进入地图时未绘制主角");
            probe.hero_visits = visit;
        }
    }
    let camera = camera.single().translation.truncate();
    let stationary = visit == 1 && scenario.step == 17 && probe.hero_visits > 0 && !probe.ready();
    let phase = if probe.hero_visits < visit {
        "loading"
    } else if stationary && probe.stationary_frames < WARMUP {
        "warmup"
    } else if stationary {
        "sample"
    } else if scenario.step == 18 {
        "walk"
    } else {
        "play"
    };
    probe.samples.push(Sample {
        phase,
        camera,
        step: scenario.step,
        visit,
        real_us: time.elapsed().as_micros() as u64,
        dt_us: time.delta().as_micros() as u64,
        pending: cache.pending(),
        uploaded: cache.uploaded,
        missed: cache.missed,
        tiles: cache.tile_uploads,
    });
    if stationary {
        let origin = *probe.origin.get_or_insert(camera);
        assert_eq!(origin, camera, "比奇静止采样阶段主角在移动");
        probe.stationary_frames += 1;
        if probe.stationary_frames == WARMUP + SAMPLES {
            let resident: HashSet<_> = cache.resident_images().collect();
            probe.out_of_cache = sprites
                .iter()
                .map(|(h, _)| h)
                .filter(|h| h.is_strong() && !resident.contains(&h.id()))
                .map(|h| h.id())
                .collect::<HashSet<_>>()
                .len();
        }
    }
}

/// 在帧率采样后才发出一次真实方向输入。随机刷出的怪物占格时改试其他方向。
#[derive(Default)]
pub struct Walk {
    origin: Option<Vec2>,
    direction: usize,
    attempt: Option<(KeyCode, Vec2, u64)>,
    destination: Option<Vec2>,
    shadows: usize,
}

impl Walk {
    pub fn advance(&mut self, keys: &mut ButtonInput<KeyCode>, camera: Vec2, now: u64) -> bool {
        let from = *self.origin.get_or_insert(camera);
        if let Some((key, to, start)) = self.attempt {
            keys.release(key);
            if camera == to {
                assert_eq!(self.shadows, 2, "未采到两张行走中的投影");
                self.destination = Some(to);
                return true;
            }
            if now.saturating_sub(start) < 1100 {
                return false;
            }
            assert_eq!(camera, from, "单步行走后没有停在相邻格");
        }
        let choices = [
            (KeyCode::KeyA, Vec2::new(-48., 0.)),
            (KeyCode::KeyS, Vec2::new(0., -32.)),
            (KeyCode::KeyD, Vec2::new(48., 0.)),
            (KeyCode::KeyW, Vec2::new(0., 32.)),
        ];
        let (key, delta) = *choices
            .get(self.direction)
            .expect("出生点四个方向均无法行走");
        self.direction += 1;
        self.attempt = Some((key, from + delta, now));
        keys.press(key);
        false
    }

    pub fn capture_at(&mut self, camera: Vec2) -> Option<&'static str> {
        let (_, to, _) = self.attempt?;
        let from = self.origin?;
        let distance = camera.distance(from) / from.distance(to);
        let frame = match self.shadows {
            0 if distance >= 0.2 => "walk-early",
            1 if distance >= 0.65 => "walk-late",
            _ => return None,
        };
        self.shadows += 1;
        Some(frame)
    }

    pub fn verify(&self, camera: Vec2) {
        assert_eq!(self.destination, Some(camera), "单步移动后坐标在重登时改变");
    }
}

/// 主角显示在 (512,318)。比奇地砖上相邻两行明暗反相的 2×2 方块，旧图约有五百个。
pub fn shadow_dots(pixel: impl Fn(u32, u32) -> [u8; 3]) -> usize {
    let level = |x, y| {
        let rgb = pixel(x, y);
        if rgb.iter().all(|&c| c <= 35) {
            1
        } else if rgb[0] >= 80 {
            2
        } else {
            0
        }
    };
    let mut count = 0;
    for y in 288..335 {
        for x in 505..565 {
            let a = level(x, y);
            let b = level(x + 1, y);
            if a != 0 && b != 0 && a != b && a == level(x + 1, y + 1) && b == level(x, y + 1) {
                count += 1;
            }
        }
    }
    count
}
