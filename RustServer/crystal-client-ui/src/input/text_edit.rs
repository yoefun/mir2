//! 文本编辑组件
//!
//! 提供文本输入、过滤、光标、选择等功能。

use bevy::prelude::*;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::window::Ime;
use crate::input::focus::{Focusable, FocusState};

/// 文本输入框组件
#[derive(Component)]
pub struct TextInput {
    /// 当前文本内容
    pub text: String,
    /// 光标位置（字符索引）
    pub cursor_position: usize,
    /// 选择起始位置（如果存在选择）
    pub selection_start: Option<usize>,
    /// 最大长度限制
    pub max_length: Option<usize>,
    /// 是否只读
    pub read_only: bool,
    /// 是否显示光标
    pub show_caret: bool,
    /// 光标闪烁计时器
    pub caret_timer: Timer,
}

impl Default for TextInput {
    fn default() -> Self {
        Self {
            text: String::new(),
            cursor_position: 0,
            selection_start: None,
            max_length: None,
            read_only: false,
            show_caret: true,
            caret_timer: Timer::from_seconds(0.5, TimerMode::Repeating),
        }
    }
}

impl TextInput {
    pub fn handle_key(&mut self,event:&KeyboardInput) {
        match event.key_code {
            KeyCode::Backspace if self.cursor_position > 0 => {
                self.cursor_position -= 1;
                self.delete();
            }
            KeyCode::Delete => self.delete(),
            KeyCode::ArrowLeft => self.cursor_position = self.cursor_position.saturating_sub(1),
            KeyCode::ArrowRight => self.cursor_position =
                (self.cursor_position + 1).min(self.text.chars().count()),
            KeyCode::Home => self.cursor_position = 0,
            KeyCode::End => self.cursor_position = self.text.chars().count(),
            KeyCode::Space => self.insert(" "),
            _ => if let Key::Character(value) = &event.logical_key { self.insert(value) },
        }
    }

    pub fn display(&self,mask:bool,caret:bool)->String {
        let mut value=if mask {"*".repeat(self.text.chars().count())}else{self.text.clone()};
        if caret {
            let at=if mask {self.cursor_position.min(value.len())} else {self.byte_position()};
            value.insert(at,'|');
        }
        value
    }

    pub fn replace(&mut self,value:&str) {
        self.text.clear();
        self.cursor_position=0;
        self.insert(value);
    }

    pub fn insert(&mut self, value: &str) {
        let len = self.text.chars().count();
        let available = self.max_length.unwrap_or(usize::MAX).saturating_sub(len);
        let chunk: String = value.chars().filter(|c| !c.is_control()).take(available).collect();
        self.cursor_position = self.cursor_position.min(len);
        let at = self.byte_position();
        self.text.insert_str(at, &chunk);
        self.cursor_position += chunk.chars().count();
    }

    fn byte_position(&self) -> usize {
        self.text.char_indices().nth(self.cursor_position).map_or(self.text.len(), |(i, _)| i)
    }

    fn delete(&mut self) {
        let at = self.byte_position();
        if at < self.text.len() {
            self.text.remove(at);
        }
    }
}

/// Bevy 0.14 使用逻辑键和输入法提交事件。光标按字符移动，编辑按 UTF-8 字节定位。
pub fn update_text_input(
    mut inputs: Query<(&mut TextInput, &Children), With<Focusable>>,
    mut labels: Query<&mut Text>,
    focus: Res<FocusState>,
    mut keys: EventReader<KeyboardInput>,
    mut ime: EventReader<Ime>,
    time: Res<Time>,
) {
    let Some((mut input, children)) = focus.focused.and_then(|id| inputs.get_mut(id).ok()) else {
        keys.clear();
        ime.clear();
        return;
    };
    if input.read_only {
        keys.clear();
        ime.clear();
        return;
    }
    input.caret_timer.tick(time.delta());
    let mut dirty = input.caret_timer.just_finished() || focus.is_changed();
    if input.caret_timer.just_finished() {
        input.show_caret = !input.show_caret;
    }
    for event in keys.read().filter(|key| key.state.is_pressed()) {
        input.handle_key(event);
        dirty = true;
    }
    for event in ime.read() {
        if let Ime::Commit { value, .. } = event {
            input.insert(value);
            dirty = true;
        }
    }
    if dirty {
        for child in children.iter() {
            if let Ok(mut text) = labels.get_mut(*child) {
                text.sections[0].value = input.display(false,input.show_caret);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_commit_respects_length_and_character_boundaries() {
        let mut input = TextInput { max_length: Some(4), ..default() };
        input.insert("沙城");
        input.cursor_position = 1;
        input.insert("巴克\n城");
        assert_eq!(input.text, "沙巴克城");
        input.delete();
        assert_eq!(input.text, "沙巴克");
    }
}

/// 创建文本输入框实体
pub fn spawn_text_input(
    commands: &mut Commands,
    position: (f32, f32),
    width: f32,
    max_length: Option<usize>,
) -> Entity {
    commands
        .spawn((
            TextInput {
                max_length,
                ..default()
            },
            Focusable,
            NodeBundle {
                style: Style {
                    position_type: PositionType::Absolute,
                    left: Val::Px(position.0),
                    top: Val::Px(position.1),
                    width: Val::Px(width),
                    height: Val::Px(24.0),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                background_color: BackgroundColor(crate::theme::colors::UiColors::TEXTBOX_BG),
                border_color: BorderColor(crate::theme::colors::UiColors::TEXTBOX_BORDER),
                ..default()
            },
        ))
        .with_children(|parent| {
            parent.spawn(TextBundle::from_section(
                "",
                TextStyle {
                    font_size: crate::theme::metrics::UiMetrics::DEFAULT_FONT_SIZE,
                    color: crate::theme::colors::UiColors::TEXTBOX_TEXT,
                    ..default()
                },
            ));
        })
        .id()
}
