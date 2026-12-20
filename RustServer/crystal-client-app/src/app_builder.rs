use super::{shutdown_systems, startup_systems, ClientPlugins, RuntimeConfig};
use bevy::prelude::*;
use crystal_client_scene::{ClientOptions, ScenePlugin};

fn base() -> App {
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb_u8(13, 12, 10)))
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "热血传奇 · 1.76 重装上阵".into(),
                        resolution: (1024., 768.).into(),
                        resizable: false,
                        ..default()
                    }),
                    ..default()
                })
                .set(ImagePlugin::default_nearest()),
        )
        .add_plugins(ClientPlugins)
        .add_systems(Startup, startup_systems);
    app
}

/// 调试控制台独立启动，避免同时创建正式客户端的 UI 和连接。
pub fn build_app() -> App {
    let mut app = base();
    app.add_systems(Update, shutdown_systems);
    app
}

pub fn build_classic_app(options: ClientOptions) -> App {
    let mut app = base();
    // 经典场景按整数像素对齐，透明投影已经在纹理中。单采样可省去整屏
    // MSAA 目标和 resolve，也避免 DX12 首帧读取未初始化的中间纹理。
    app.insert_resource(Msaa::Off)
        .insert_resource(options)
        .add_plugins(ScenePlugin);
    app
}

pub fn build_app_with_config(cfg: RuntimeConfig) -> App {
    let mut app = build_classic_app(ClientOptions {
        data_dir: ClientOptions::default_data(),
        server_addr: cfg.server_addr.clone(),
        account: cfg.account.clone(),
        password: cfg.password.clone(),
        start: cfg.start,
        map_dir: None,
        font_path: None,
    });
    app.insert_resource(cfg);
    app
}
