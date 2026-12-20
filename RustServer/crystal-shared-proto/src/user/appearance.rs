//! Shared/ServerPackets.cs PlayerUpdate，ObjectID 后依次为光照、武器、武器特效、衣服和翅膀。
use crate::{
    io::{read_i16_le, read_u32_le, write_i16_le, write_u32_le},
    login::ServerPacketId,
    packet::RawPacket,
};
use std::io::{self, Read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SPlayerUpdate {
    pub object_id: u32,
    pub light: u8,
    pub weapon: i16,
    pub weapon_effect: i16,
    pub armour: i16,
    pub wing_effect: u8,
}

impl SPlayerUpdate {
    pub fn encode(&self) -> io::Result<RawPacket> {
        let mut payload = Vec::with_capacity(12);
        write_u32_le(&mut payload, self.object_id)?;
        payload.push(self.light);
        write_i16_le(&mut payload, self.weapon)?;
        write_i16_le(&mut payload, self.weapon_effect)?;
        write_i16_le(&mut payload, self.armour)?;
        payload.push(self.wing_effect);
        Ok(RawPacket {
            id: ServerPacketId::PlayerUpdate as i16,
            payload,
        })
    }

    pub fn decode(mut b: &[u8]) -> io::Result<Self> {
        if b.len() != 12 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "角色外观包长度无效",
            ));
        }
        let object_id = read_u32_le(&mut b)?;
        let mut light = [0];
        b.read_exact(&mut light)?;
        Ok(Self {
            object_id,
            light: light[0],
            weapon: read_i16_le(&mut b)?,
            weapon_effect: read_i16_le(&mut b)?,
            armour: read_i16_le(&mut b)?,
            wing_effect: b[0],
        })
    }
}

#[test]
fn player_update_preserves_csharp_packet_id_negative_weapon_and_effect_widths() {
    let p = SPlayerUpdate {
        object_id: 0x06070809,
        light: 5,
        weapon: -1,
        weapon_effect: 0x0304,
        armour: 0x0102,
        wing_effect: 0,
    };
    let raw = p.encode().unwrap();
    assert_eq!(raw.id, 54);
    assert_eq!(raw.payload, [9, 8, 7, 6, 5, 255, 255, 4, 3, 2, 1, 0]);
    assert_eq!(SPlayerUpdate::decode(&raw.payload).unwrap(), p);
    for n in 0..12 {
        assert!(SPlayerUpdate::decode(&raw.payload[..n]).is_err());
    }
    assert!(SPlayerUpdate::decode(&[0; 13]).is_err());
}
