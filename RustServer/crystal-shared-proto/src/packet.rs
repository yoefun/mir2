//! 带长度前缀的 TCP 帧与增量解码。
// C# layout: [length: u16 LE][id: i16 LE][payload...]

#[derive(Clone, Debug)]
pub struct RawPacket {
    pub id: i16,
    pub payload: Vec<u8>,
}

impl RawPacket {
    pub fn encode(&self) -> Vec<u8> {
        let payload_len = self.payload.len();
        let total_len: u16 = (4 + payload_len)
            .try_into()
            .expect("packet too large to encode");

        let mut buf = Vec::with_capacity(4 + payload_len);
        buf.extend_from_slice(&total_len.to_le_bytes());
        buf.extend_from_slice(&self.id.to_le_bytes());
        buf.extend_from_slice(&self.payload);
        buf
    }

    pub fn decode(raw: &[u8]) -> Option<(Self, &[u8])> {
        if raw.len() < 4 {
            return None;
        }

        let length = u16::from_le_bytes([raw[0], raw[1]]) as usize;
        if length < 4 || length > raw.len() {
            return None;
        }

        let id = i16::from_le_bytes([raw[2], raw[3]]);
        let payload_len = length - 4;
        let payload = raw[4..4 + payload_len].to_vec();

        let extra = &raw[length..];
        Some((RawPacket { id, payload }, extra))
    }
}

/// 每次 socket 读取后调用 push，再读取 next_packet 至 None。
/// 连续的多帧共用一块缓冲区，半帧只在下次追加时移动一次。
#[derive(Default, Debug)]
pub struct PacketBuffer {
    bytes: Vec<u8>,
    cursor: usize,
}

impl PacketBuffer {
    pub fn push(&mut self, bytes: &[u8]) {
        if self.cursor != 0 {
            self.bytes.copy_within(self.cursor.., 0);
            self.bytes.truncate(self.bytes.len() - self.cursor);
            self.cursor = 0;
        }
        self.bytes.extend_from_slice(bytes);
    }

    pub fn next_packet(&mut self) -> std::io::Result<Option<RawPacket>> {
        let unread = &self.bytes[self.cursor..];
        if unread.len() >= 2 && u16::from_le_bytes([unread[0], unread[1]]) < 4 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid packet length",
            ));
        }
        Ok(RawPacket::decode(unread).map(|(frame, remaining)| {
            self.cursor = self.bytes.len() - remaining.len();
            frame
        }))
    }
}

#[cfg(test)]
mod framing {
    use super::*;

    #[test]
    fn split_and_join_at_every_boundary() {
        let frames = [
            RawPacket {
                id: 0,
                payload: vec![],
            },
            RawPacket {
                id: 7,
                payload: "比奇城".as_bytes().to_vec(),
            },
            RawPacket {
                id: -1,
                payload: vec![4; 7],
            },
        ];
        let bytes: Vec<_> = frames.iter().flat_map(RawPacket::encode).collect();
        for at in 0..=bytes.len() {
            let mut buf = PacketBuffer::default();
            let mut got = vec![];
            for chunk in [&bytes[..at], &bytes[at..]] {
                buf.push(chunk);
                while let Some(pkt) = buf.next_packet().unwrap() {
                    got.extend(pkt.encode())
                }
            }
            assert_eq!(got, bytes);
        }
    }

    #[test]
    fn malformed_length_is_not_an_incomplete_frame() {
        for length in 0..4 {
            let mut buf = PacketBuffer::default();
            buf.push(&[length]);
            assert!(buf.next_packet().unwrap().is_none());
            buf.push(&[0]);
            assert_eq!(
                buf.next_packet().unwrap_err().kind(),
                std::io::ErrorKind::InvalidData
            );
        }
        let mut buf = PacketBuffer::default();
        let packet = RawPacket {
            id: 123,
            payload: vec![0; 65531],
        };
        for part in packet.encode().chunks(37) {
            buf.push(part);
        }
        assert_eq!(buf.next_packet().unwrap().unwrap().payload.len(), 65531);
    }
}
