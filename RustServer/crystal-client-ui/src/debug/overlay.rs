//! 调试覆盖层
//!
//! 显示 FPS、调试信息等。

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;

/// 调试覆盖层组件
#[derive(Component)]
pub struct DebugOverlay;

/// 创建调试覆盖层
pub fn spawn_debug_overlay(commands: &mut Commands) -> Entity {
    commands
        .spawn((NodeBundle {
            style: Style {
                position_type: PositionType::Absolute,
                left: Val::Px(10.0),
                top: Val::Px(10.0),
                padding: UiRect::all(Val::Px(8.0)),
                ..default()
            },
            background_color: BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
            ..default()
        },))
        .with_children(|parent| {
            // FPS 显示
            parent.spawn((
                DebugOverlay,
                TextBundle::from_section(
                    "FPS: --",
                    TextStyle {
                        font_size: 14.0,
                        color: Color::WHITE,
                        ..default()
                    },
                ),
            ));
        })
        .id()
}

/// 更新调试覆盖层系统
pub fn update_debug_overlay(
    diagnostics: Res<DiagnosticsStore>,
    mut query: Query<&mut Text, With<DebugOverlay>>,
) {
    for mut text in query.iter_mut() {
        if let Some(fps) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS) {
            if let Some(value) = fps.smoothed() {
                let label = format!("FPS: {:.0}", value);
                if text.sections[0].value != label {
                    text.sections[0].value = label;
                }
            }
        }
    }
}
