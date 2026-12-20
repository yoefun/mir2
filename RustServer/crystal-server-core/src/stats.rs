//! 属性和规则由客户端与服务端共用。编码保留在服务端协议边界。
pub use crystal_game_model::stats::{Stat, Stats};

pub(crate) fn encode_stats(stats: &Stats, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&(stats.values.len() as i32).to_le_bytes());
    for (&stat, value) in &stats.values {
        buf.push(stat as u8);
        buf.extend_from_slice(&value.to_le_bytes());
    }
}
