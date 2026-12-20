//! 与 Test-Classic176.ps1 配套。使用实际图形后端和临时本地服务端，驱动正式交互系统。
#[path = "classic_smoke/peer.rs"]
mod peer;
#[path = "classic_smoke/profile.rs"]
mod profile;

use bevy::{
    app::AppExit,
    audio::GlobalVolume,
    input::{
        keyboard::{Key, KeyboardInput},
        ButtonState, InputSystem,
    },
    prelude::*,
    render::view::screenshot::ScreenshotManager,
    ui::UiSystem,
    window::{Ime, PrimaryWindow},
    winit::{UpdateMode, WinitSettings},
};
use crystal_client_app::{build_classic_app, ClientOptions};
use crystal_client_scene::SceneState;
use std::{env, path::PathBuf, time::Instant};

#[derive(Resource)]
struct Scenario {
    port: u16,
    step: u8,
    age: u32,
    started: Instant,
    out: PathBuf,
    walk: profile::Walk,
}

fn main() {
    let port = env::var("MIR2_TEST_PORT")
        .expect("请由本地联调脚本启动")
        .parse::<u16>()
        .unwrap();
    let out = PathBuf::from(env::var_os("MIR2_TEST_OUT").expect("缺少测试目录"));
    let mut options = ClientOptions {
        server_addr: format!("127.0.0.1:{port}"),
        ..default()
    };
    if let Some(root) = env::var_os("MIR2_TEST_CLIENT").map(PathBuf::from) {
        options.data_dir = root.join("Data");
        options.map_dir = Some(root.join("Map"));
    }
    let mut app = build_classic_app(options);
    let world = app.world_mut();
    assert_eq!(*world.resource::<Msaa>(), Msaa::Off, "经典版应使用单采样");
    let mut window = world
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(world);
    window.visible = false;
    window.resolution.set_scale_factor_override(Some(1.));
    app.insert_resource(GlobalVolume::new(0.))
        .insert_resource(WinitSettings {
            focused_mode: UpdateMode::Continuous,
            unfocused_mode: UpdateMode::Continuous,
        })
        .insert_resource(Scenario {
            port,
            step: 0,
            age: 0,
            started: Instant::now(),
            walk: default(),
            out,
        })
        .init_resource::<profile::Probe>()
        .add_systems(Last, profile::record)
        .add_systems(PreUpdate, drive.after(UiSystem::Focus).after(InputSystem));
    let exit = app.run();
    assert_eq!(exit, AppExit::Success);
}

fn drive(
    mut state: ResMut<Scenario>,
    mut commands: Commands,
    mut cover: Local<Option<(Entity, u32)>>,
    cameras: Query<&Transform, With<Camera2d>>,
    mut peer: Local<Option<peer::Peer>>,
    probe: Res<profile::Probe>,
    scene: Res<State<SceneState>>,
    windows: Query<Entity, With<PrimaryWindow>>,
    labels: Query<&Text>,
    mut buttons: Query<(&Style, &mut Interaction), With<Button>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut input: EventWriter<KeyboardInput>,
    mut ime: EventWriter<Ime>,
    mut screenshots: ResMut<ScreenshotManager>,
    mut exit: EventWriter<AppExit>,
) {
    let Ok(window) = windows.get_single() else {
        return;
    };
    state.age += 1;
    let step = state.step;
    let now = state.started.elapsed().as_millis() as u64;
    if let Some(peer) = peer.as_mut() {
        peer.update(now);
    }
    if state.started.elapsed().as_secs() > 90 {
        let labels: Vec<_> = labels
            .iter()
            .flat_map(|t| t.sections.iter().map(|s| &s.value))
            .collect();
        panic!(
            "联调超时，步骤 {step}，场景 {:?}，界面文字 {labels:?}",
            scene.get()
        );
    }
    if state.age < 4 {
        return;
    }
    let has = |s: &str| {
        labels.iter().any(|text| {
            text.sections
                .iter()
                .any(|section| section.value.contains(s))
        })
    };
    let mut click = |x: f32, y: f32| {
        let mut count = 0;
        for (style, mut interaction) in &mut buttons {
            let (Val::Px(left), Val::Px(top), Val::Px(w), Val::Px(h)) =
                (style.left, style.top, style.width, style.height)
            else {
                continue;
            };
            if x >= left && y >= top && x < left + w && y < top + h {
                *interaction = Interaction::Pressed;
                count += 1;
            }
        }
        assert_eq!(count, 1, "步骤 {step} 未命中唯一的按钮 ({x}, {y})");
    };
    let mut walk_frame = None;
    if step == 18 && state.out.join("game.png").is_file() {
        let camera = cameras.single().translation.truncate();
        if state.walk.advance(&mut keys, camera, now) {
            if !state.out.join("walk-early.png").is_file()
                || !state.out.join("walk-late.png").is_file()
            {
                return;
            }
        } else {
            walk_frame = state.walk.capture_at(camera);
            if walk_frame.is_none() {
                return;
            }
        }
    }
    let mut enter = |code: KeyCode| {
        keys.press(code);
        keys.release(code);
    };
    let mut type_in = |s: &str| {
        for c in s.chars() {
            // 与操作系统一样成对发送，避免按键状态在登录后被当作移动输入。
            for state in [ButtonState::Pressed, ButtonState::Released] {
                input.send(KeyboardInput {
                    key_code: KeyCode::KeyA,
                    logical_key: Key::Character(c.to_string().into()),
                    state,
                    window,
                });
            }
        }
    };
    let mut capture = |name: &'static str| {
        let out = state.out.clone();
        screenshots
            .take_screenshot(window, move |image| {
                let rgb = image.try_into_dynamic().unwrap().to_rgb8();
                let temp = out.join(format!("{name}.tmp.png"));
                rgb.save(&temp).unwrap();
                let mut error = None;
                if rgb.dimensions() != (1024, 768) {
                    error = Some("窗口尺寸错误");
                }
                if name == "cover" {
                    // 两侧应被挡住，中央仍有角色的半透明像素。跳过头顶姓名和脚下阴影。
                    let intensity = |x, y| *rgb.get_pixel(x, y).0.iter().max().unwrap();
                    let border = (270..315)
                        .flat_map(|y| [470, 475, 549, 554].map(|x| intensity(x, y)))
                        .filter(|&v| v < 15)
                        .count();
                    let body = (266..315)
                        .flat_map(|y| (494..530).map(move |x| intensity(x, y)))
                        .filter(|v| (45..190).contains(v))
                        .count();
                    if border < 130 || body < 80 {
                        error = Some("建筑遮挡下主角身体或头发不可见");
                    }
                }
                if matches!(name, "game" | "walk-early" | "walk-late") {
                    // 用实际屏幕亮暗对比检查脚下投影，独立于图库的颜色和透明度判断。
                    let points = profile::shadow_dots(|x, y| rgb.get_pixel(x, y).0);
                    println!("{name} 脚下高对比网点 {points}");
                    if points > 40 {
                        error = Some("主角脚下仍有成片高对比网点");
                    }
                }
                if name == "game" {
                    // 比奇出生区在整个视口都有地砖，背景清屏色不能成片出现在画面边缘。
                    let missing = (90..590)
                        .filter(|&y| {
                            let pixel = rgb.get_pixel(12, y).0;
                            pixel.iter().all(|&v| v < 21)
                        })
                        .count();
                    if missing > 90 {
                        error = Some("出生区地砖被错误裁剪");
                    }
                }
                if name == "login" {
                    let visible = (210..550)
                        .filter(|&y| rgb.get_pixel(170, y).0[0] > 70)
                        .count();
                    if visible < 20 {
                        error = Some("未读取角色预览或背景图");
                    }
                }
                if name == "bag" {
                    let visible = (6..46)
                        .filter(|i| {
                            let (x, y) = (579 + 51 * (i % 8), 135 + 50 * (i / 8));
                            (0..32)
                                .flat_map(|dy| (0..32).map(move |dx| (x + dx, y + dy)))
                                .filter(|&(x, y)| rgb.get_pixel(x, y).0.iter().any(|&v| v > 90))
                                .count()
                                > 10
                        })
                        .count();
                    if visible < 3 {
                        error = Some("初始背包没有显示完整的物品图标");
                    }
                }
                if name == "equipment" {
                    for x in [577, 782] {
                        let visible = (208..240)
                            .flat_map(|y| (x..x + 32).map(move |u| (u, y)))
                            .filter(|&(u, y)| rgb.get_pixel(u, y).0.iter().any(|&v| v > 90))
                            .count();
                        if visible < 10 {
                            error = Some("装备栏缺少木剑或布衣图标");
                        }
                    }
                }
                if let Some(reason) = error {
                    std::fs::write(out.join("failure.txt"), reason).unwrap();
                }
                std::fs::rename(temp, out.join(format!("{name}.png"))).unwrap();
            })
            .unwrap();
    };
    if let Some(name) = walk_frame {
        capture(name);
        return;
    }
    let wait = |name: &str| !state.out.join(format!("{name}.png")).is_file();
    // 首次进图的预热期，在地形与主角补绘层之间放入黑色遮挡物。仅在联调程序创建。
    if step == 17 && probe.first_body_visible() {
        if wait("cover") {
            let (_, start) = *cover.get_or_insert_with(|| {
                let camera = cameras.single().translation;
                let entity = commands
                    .spawn(SpriteBundle {
                        sprite: Sprite {
                            color: Color::BLACK,
                            custom_size: Some(Vec2::new(96., 120.)),
                            ..default()
                        },
                        transform: Transform::from_xyz(camera.x, camera.y + 90., 90.),
                        ..default()
                    })
                    .id();
                (entity, state.age)
            });
            if state.age == start + 6 {
                capture("cover");
            }
            return;
        }
        if let Some((e, _)) = cover.take() {
            commands.entity(e).despawn();
            return;
        }
    }
    match step {
        0 if state.age >= 35 => capture("login"),
        1 if !wait("login") => click(488., 440.),
        2 if has("注册账号") => type_in("ClassicTest"),
        3 => click(510., 359.),
        4 => type_in("bevy176test"),
        5 => click(510., 401.),
        6 => type_in("bevy176test"),
        7 => click(421., 484.),
        8 if has("注册成功") => click(380., 442.),
        9 if *scene.get() == SceneState::Select && has("请先创建角色") => click(700., 218.),
        10 if has("请输入角色名") => {
            ime.send(Ime::Commit {
                window,
                value: "玛法旅人".into(),
            });
        }
        11 if has("玛法旅人") => click(780., 390.),
        12 => click(822., 451.),
        13 if state.age >= 24 => capture("create"),
        14 if !wait("create") => click(712., 532.),
        15 if has("角色创建成功") && state.age >= 25 => capture("select"),
        16 if !wait("select") => click(695., 622.),
        17 if *scene.get() == SceneState::Game && has("玛法旅人") && probe.ready() => {
            assert!(!has("地图读取失败"));
            assert!(has("法师"));
            capture("game");
        }
        18 if !wait("game") => enter(KeyCode::KeyB),
        19 if state.age >= 24 && has("背包   4 / 46") => click(895., 152.),
        20 if has("穿戴") && has("木剑") && has("需要等级 1   当前 1") => capture("bag"),
        21 if !wait("bag") && has("穿戴") && has("木剑") => click(620., 540.),
        22 if has("背包   3 / 46") => click(950., 152.),
        23 if has("穿戴") && has("布衣") => click(620., 540.),
        24 if has("背包   2 / 46") => enter(KeyCode::Escape),
        25 if !has("背包   ") => enter(KeyCode::KeyC),
        26 if state.age >= 24 && has("人物属性") && has("腕力") && has("布衣") && has("木剑") =>
        {
            assert!(!has("正在读取属性"));
            capture("equipment");
        }
        27 if !wait("equipment") => enter(KeyCode::Escape),
        28 if !has("人物装备") => enter(KeyCode::Enter),
        29 => {
            ime.send(Ime::Commit {
                window,
                value: "比奇联调通过".into(),
            });
        }
        30 => enter(KeyCode::Enter),
        31 if has("比奇联调通过") && has("按回车聊天") => enter(KeyCode::KeyO),
        32 if has("返回选角") => click(370., 524.),
        33 if *scene.get() == SceneState::Select && has("玛法旅人") => click(695., 622.),
        34 if *scene.get() == SceneState::Game && has("玛法旅人") && state.age >= 25 => {
            state.walk.verify(cameras.single().translation.truncate());
            enter(KeyCode::KeyC)
        }
        35 if has("人物属性") && has("背包负重") && has("布衣") && has("木剑") => {
            enter(KeyCode::Escape)
        }
        36 if !has("人物属性") => enter(KeyCode::KeyQ),
        37 if has("任务日志") && has("助手的请求") && has("食人花叶") => {
            click(455., 534.)
        }
        38 if has("进行中 1") && has("找工艺师 朱德交付") && state.age >= 24 => {
            assert!(has("294，619") && !has("CraftsLady"));
            capture("quests");
        }
        39 if !wait("quests") => enter(KeyCode::Escape),
        40 if !has("任务日志") => enter(KeyCode::KeyO),
        41 if has("返回选角") => click(370., 524.),
        42 if *scene.get() == SceneState::Select && has("玛法旅人") => click(695., 622.),
        43 if *scene.get() == SceneState::Game && has("玛法旅人") && state.age >= 25 => {
            state.walk.verify(cameras.single().translation.truncate());
            enter(KeyCode::KeyQ)
        }
        44 if has("任务日志") && has("进行中 1") && has("找工艺师 朱德交付") => {
            click(455., 534.)
        }
        45 if has("已完成 1") && has("工艺师的请求") => enter(KeyCode::Escape),
        46 if !has("任务日志") => *peer = Some(peer::Peer::connect(state.port)),
        47 if peer.as_ref().is_some_and(peer::Peer::ready) => enter(KeyCode::KeyT),
        48 if has("队伍与好友") && has("0 / 15") => click(325., 111.),
        49 => {
            ime.send(Ime::Commit {
                window,
                value: peer::FRIEND.into(),
            });
        }
        50 if has(peer::FRIEND) => click(510., 110.),
        51 if has("2 / 15")
            && has("队长")
            && has("比奇省   (")
            && state.age >= 24
            && peer.as_ref().unwrap().together(false) =>
        {
            capture("party")
        }
        52 if !wait("party") => click(567., 223.),
        53 if has("0 / 15") && peer.as_ref().unwrap().alone() => peer.as_mut().unwrap().invite(now),
        54 if has("紫霞道友 邀请你组队") => click(425., 352.),
        55 if has("2 / 15") && has("离队") && peer.as_ref().unwrap().together(true) => {
            click(568., 224.)
        }
        56 if has("0 / 15") && has("拒绝组队") && peer.as_ref().unwrap().alone() => {
            *peer = None;
            enter(KeyCode::Escape)
        }
        57 if !has("队伍与好友") => enter(KeyCode::KeyO),
        58 if has("返回选角") => click(370., 524.),
        59 if *scene.get() == SceneState::Select && has("玛法旅人") => {
            if let Ok(reason) = std::fs::read_to_string(state.out.join("failure.txt")) {
                panic!("{reason}");
            }
            probe.finish(&state);
            std::fs::write(
                state.out.join("passed.txt"),
                "登录、注册、建角、遮挡、静止采样、单步行走、移动投影、坐标恢复、背包、穿戴、人物属性、聊天、接取任务、重登交付、后续任务、两端互邀组队、移出和离队均通过",
            )
            .unwrap();
            exit.send(AppExit::Success);
        }
        _ => return,
    }
    println!("联调步骤 {step} 已完成");
    state.step += 1;
    state.age = 0;
}
