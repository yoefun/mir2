//! 经典战斗。命令、命中、磨损、死亡与经验按职责拆分。
pub mod commands;
mod control;
mod death;
mod experience;
pub(crate) mod impact;
pub(crate) mod monsters;
pub mod utils;
mod wear;

// 旧版伤害链包含元素、反击和扩展职业效果，保留源文件供对照，1.76 不注册。
// pub mod damage;
// pub mod buffs;
// pub mod effects;
// pub mod elemental;
pub use utils::can_attack;

use super::{BuffType, SessionId, World, WorldProvider};

pub fn player_has_buff<P: WorldProvider>(world: &World<P>, sid: SessionId, kind: BuffType) -> bool {
    world
        .players
        .get(&sid)
        .is_some_and(|p| p.active_buffs.iter().any(|b| b.buff_type == kind))
}
