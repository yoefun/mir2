//! 双端共用的游戏规则。这里不依赖 Bevy、网络协议或数据库。

pub mod classic;
pub mod stats;
pub mod terrain;
pub mod movement;
pub mod inventory;
pub mod locale;
pub mod price;

/// 逻辑坐标（格子为单位）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

/// 一次动作的格子坐标与技能等级。动画和资源映射由客户端负责。
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Cast{
    pub at:u64,
    pub owner:u32,
    pub spell:u8,
    pub level:u8,
    pub direction:u8,
    pub from:Position,
    pub target_id:u32,
    pub to:Position,
}

/// 战斗表现由网络层、资源层和场景共享。图集与帧号仅归资源层所有。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MonsterEffect {
    Ranged(u16),
    RedMoon,
    Hide(u16),
}

/// 简单朝向表示（与客户端现有协议含义保持一致）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Direction2D {
    pub dir: u8,
}

/// 基础属性集合，仅作示例，后续可根据实际需要扩展/调整。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BasicAttributes {
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub attack_min: i32,
    pub attack_max: i32,
    pub defence: i32,
    pub magic_defence: i32,
}
