//! 客户端 Bevy 适配层。协议、动作校验、寻路和快照独立于渲染与输入。
mod audio;
mod dialogs;
mod front;
mod game;
mod layout;
mod link;
mod login;
mod options;
mod plugin;
mod select;
mod state;
#[cfg(test)]
mod tests;

pub use options::ClientOptions;
pub use plugin::ScenePlugin;
pub use state::SceneState;
