//! 两端共用的只读地图。按 C# Map.cs 的列优先顺序和 MapCode.cs 的图层编号读取。
//! 打开时验证整张图的布局，寻路只访问碰撞位，客户端只解析视口内的图块。

use std::io::{self, ErrorKind};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CellAttribute {
    Walk,
    HighWall,
    LowWall,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MapFormat {
    V0,
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    V7,
    V100,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Tile {
    pub library: u16,
    /// .Lib 内零基图号。
    pub image: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    pub back: Option<Tile>,
    pub middle: Option<Tile>,
    pub front: Option<Tile>,
    pub door: u8,
    pub door_offset: u8,
    pub front_frames: u8,
    pub front_tick: u8,
    pub middle_frames: u8,
    pub middle_tick: u8,
    pub light: u8,
}

#[derive(Debug)]
pub struct Terrain<B> {
    bytes: B,
    format: MapFormat,
    width: u16,
    height: u16,
    header: usize,
    stride: usize,
    xor: u16,
}

#[inline]
fn word(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
#[inline]
fn dword(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn detect(b: &[u8]) -> MapFormat {
    use MapFormat::*;
    if &b[2..4] == b"C#" {
        V100
    } else if b[0] == 0 {
        V5
    } else if b[0] == 0x0f && b[5] == b'S' && b[14] == b'3' {
        V6
    } else if b[0] == 0x15 && b[4] == b'2' && b[6] == b'A' && b[19] == b'1' {
        V4
    } else if b[0] == 0x10 && b[2] == b'a' && b[7] == b'1' && b[14] == b'1' {
        V1
    } else if b[4] == 0x0f || (b[4] == 3 && &b[18..20] == b"\r\n") {
        let v2_size = 52 + u64::from(word(b, 0)) * u64::from(word(b, 2)) * 14;
        if b.len() as u64 > v2_size {
            V3
        } else {
            V2
        }
    } else if b[0] == 0x0d && b[1] == b'L' && b[7] == b' ' && b[11] == b'm' {
        V7
    } else {
        V0
    }
}

fn tile(lib: u16, number: u32) -> Option<Tile> {
    if lib >= 400 || number == 0 {
        None
    } else {
        Some(Tile {
            library: lib,
            image: number - 1,
        })
    }
}
fn third_lib(v: u8, base: u16) -> u16 {
    if v == 255 {
        u16::MAX
    } else {
        u16::from(v) + base
    }
}

impl<B: AsRef<[u8]>> Terrain<B> {
    pub fn parse(bytes: B) -> io::Result<Self> {
        use MapFormat::*;
        let b = bytes.as_ref();
        if b.len() < 20 {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "map header"));
        }
        let format = detect(b);
        let (mut header, stride, dim, gap, use_xor): (usize, usize, usize, usize, bool) =
            match format {
                V0 => (52, 12, 0, 2, false),
                V1 => (54, 15, 21, 4, true),
                V2 => (52, 14, 0, 2, false),
                V3 => (52, 36, 0, 2, false),
                V4 => (64, 12, 31, 4, true),
                V5 => (28, 14, 22, 2, false),
                V6 => (40, 20, 16, 2, false),
                V7 => (54, 15, 21, 4, false),
                V100 => (8, 26, 4, 2, false),
            };
        if b.len() < header {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "map dimensions"));
        }
        let xor = if use_xor { word(b, dim + 2) } else { 0 };
        let width = word(b, dim) ^ xor;
        let height = word(b, dim + gap) ^ xor;
        if (width as i16) <= 0 || (height as i16) <= 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid map dimensions",
            ));
        }
        if format == V5 {
            header += 3 * usize::from(width).div_ceil(2) * (usize::from(height) / 2);
        }
        let count = usize::from(width) * usize::from(height);
        if header > b.len() || count > (b.len() - header) / stride {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "incomplete map cells",
            ));
        }
        Ok(Self {
            bytes,
            format,
            width,
            height,
            header,
            stride,
            xor,
        })
    }

    pub fn format(&self) -> MapFormat {
        self.format
    }
    pub fn width(&self) -> u16 {
        self.width
    }
    pub fn height(&self) -> u16 {
        self.height
    }

    #[inline]
    fn cell(&self, x: u16, y: u16) -> Option<&[u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = self.header
            + (usize::from(x) * usize::from(self.height) + usize::from(y)) * self.stride;
        Some(&self.bytes.as_ref()[i..i + self.stride])
    }

    #[inline]
    fn flags(&self, b: &[u8]) -> CellAttribute {
        use CellAttribute::*;
        use MapFormat::*;
        let (high, low) = match self.format {
            V0 | V2 | V3 => {
                if word(b, 4) & 0x8000 != 0 {
                    return HighWall;
                }
                (word(b, 0) & 0x8000 != 0, word(b, 2) & 0x8000 != 0)
            }
            V1 => (
                (dword(b, 0) ^ 0xaa38aa38) & 0x20000000 != 0,
                (word(b, 6) ^ self.xor) & 0x8000 != 0,
            ),
            // C# 的 V4 碰撞判断读取未异或的高位。
            V4 => (word(b, 0) & 0x8000 != 0, word(b, 2) & 0x8000 != 0),
            V5 | V6 => {
                return if b[0] & 1 == 0 {
                    HighWall
                } else if b[0] & 2 == 0 {
                    LowWall
                } else {
                    Walk
                }
            }
            V7 => (word(b, 0) & 0x8000 != 0, word(b, 6) & 0x8000 != 0),
            V100 => (dword(b, 2) & 0x20000000 != 0, word(b, 12) & 0x8000 != 0),
        };
        if low {
            LowWall
        } else if high {
            HighWall
        } else {
            Walk
        }
    }

    pub fn attributes(&self) -> impl ExactSizeIterator<Item = CellAttribute> + '_ {
        let end = self.header + self.width as usize * self.height as usize * self.stride;
        self.bytes.as_ref()[self.header..end]
            .chunks_exact(self.stride)
            .map(|cell| self.flags(cell))
    }

    pub fn attribute(&self, x: u16, y: u16) -> Option<CellAttribute> {
        self.cell(x, y).map(|cell| self.flags(cell))
    }

    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && x < i32::from(self.width)
            && y < i32::from(self.height)
            && self.attribute(x as u16, y as u16) == Some(CellAttribute::Walk)
    }

    pub fn layers(&self, x: u16, y: u16) -> Option<Layers> {
        use MapFormat::*;
        let b = self.cell(x, y)?;
        let mut layers = Layers::default();
        let d = match self.format {
            V0 | V2 | V3 | V4 => {
                let (lb, lm, lf) = if matches!(self.format, V2 | V3) {
                    (
                        100 + u16::from(b[12]),
                        110 + u16::from(b[13]),
                        120 + u16::from(b[10]),
                    )
                } else {
                    (0, 1, 2 + u16::from(b[10]))
                };
                layers.back = tile(lb, u32::from((word(b, 0) ^ self.xor) & 0x7fff));
                layers.middle = tile(lm, u32::from((word(b, 2) ^ self.xor) & 0x7fff));
                layers.front = tile(lf, u32::from((word(b, 4) ^ self.xor) & 0x7fff));
                6
            }
            V1 | V7 => {
                let number = if self.format == V1 {
                    (dword(b, 0) ^ 0xaa38aa38) & 0x1fffffff
                } else {
                    dword(b, 0) & 0x7fff
                };
                layers.back = tile(0, number);
                layers.middle = tile(1, u32::from((word(b, 4) ^ self.xor) & 0x7fff));
                layers.front = tile(
                    2 + u16::from(b[12]),
                    u32::from((word(b, 6) ^ self.xor) & 0x7fff),
                );
                8
            }
            V5 | V6 => {
                if self.format == V5 {
                    let i = 28
                        + 3 * (usize::from(x / 2) * usize::from(self.height / 2)
                            + usize::from(y / 2));
                    if y / 2 < self.height / 2 && x / 2 < self.width / 2 {
                        let back = self.bytes.as_ref();
                        layers.back =
                            tile(third_lib(back[i], 200), u32::from(word(back, i + 1)) + 1);
                    }
                    layers.middle =
                        tile(third_lib(b[4], 200), u32::from(word(b, 5).wrapping_add(1)));
                    if b[3] != 0 || word(b, 7) != 0 {
                        layers.front =
                            tile(third_lib(b[3], 200), u32::from(word(b, 7).wrapping_add(1)));
                    }
                    layers.middle_frames = b[1];
                    layers.front_frames = b[2];
                } else {
                    layers.back = tile(third_lib(b[1], 300), u32::from(word(b, 4).wrapping_add(1)));
                    layers.middle =
                        tile(third_lib(b[2], 300), u32::from(word(b, 6).wrapping_add(1)));
                    layers.front =
                        tile(third_lib(b[3], 300), u32::from(word(b, 8).wrapping_add(1)));
                    layers.middle_frames = b[10];
                    layers.front_frames = b[11];
                }
                if layers.front_frames == 255 {
                    layers.front_frames = 0;
                }
                layers.light = b[12] & 0xf;
                return Some(layers);
            }
            V100 => {
                layers.back = tile(word(b, 0), dword(b, 2) & 0x1fffffff);
                layers.middle = tile(word(b, 6), u32::from(word(b, 8) & 0x7fff));
                layers.front = tile(word(b, 10), u32::from(word(b, 12) & 0x7fff));
                layers.middle_frames = b[18];
                layers.middle_tick = b[19];
                14
            }
        };
        layers.door = b[d] & 0x7f;
        layers.door_offset = b[d + 1];
        layers.front_frames = b[d + 2];
        layers.front_tick = b[d + 3];
        layers.light = if self.format == V100 { b[25] } else { b[d + 5] };
        Some(layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csharp_cells_are_column_major_and_flags_are_not_image_numbers() {
        let mut b = vec![0u8; 8 + 26 * 6];
        b[..8].copy_from_slice(&[1, 0, b'C', b'#', 2, 0, 3, 0]);
        let at = 8 + (3 + 1) * 26;
        b[at..at + 18].copy_from_slice(&[
            0, 0, 8, 0, 0, 0x20, 1, 0, 6, 0, 3, 0, 13, 0x80, 134, 2, 8, 4,
        ]);
        let terrain = Terrain::parse(&b).unwrap();
        assert_eq!(terrain.attribute(1, 1), Some(CellAttribute::LowWall));
        assert_eq!(terrain.attributes().nth(4), terrain.attribute(1, 1));
        assert!(terrain.is_walkable(0, 1));
        assert!(!terrain.is_walkable(-1, 0));
        assert!(!terrain.is_walkable(65536, 0));
        assert!(terrain.layers(2, 1).is_none());
        let layers = terrain.layers(1, 1).unwrap();
        assert_eq!(
            layers.back,
            Some(Tile {
                library: 0,
                image: 7
            })
        );
        assert_eq!(
            layers.middle,
            Some(Tile {
                library: 1,
                image: 5
            })
        );
        assert_eq!(
            layers.front,
            Some(Tile {
                library: 3,
                image: 12
            })
        );
        assert_eq!(
            (layers.door, layers.front_frames, layers.front_tick),
            (6, 8, 4)
        );
        for n in 0..b.len() {
            assert!(Terrain::parse(&b[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn legacy_fallback_exact_last_cell_and_impossible_sizes() {
        let mut b = vec![0; 52 + 12];
        b[0] = 1;
        b[2] = 1;
        b[53] = 128;
        b[55] = 128;
        b[57] = 128;
        let t = Terrain::parse(&b).unwrap();
        assert_eq!(t.format(), MapFormat::V0);
        assert_eq!(t.attribute(0, 0), Some(CellAttribute::HighWall));
        b[0] = 255;
        b[1] = 255;
        assert_eq!(
            Terrain::parse(&b).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn wemade_2010_xor_and_index_origin() {
        let mut b = vec![0u8; 54 + 15];
        b[..17].copy_from_slice(b"\x10Map 2010 Ver 1.0");
        let key = 0x415au16;
        b[21..23].copy_from_slice(&(key ^ 1).to_le_bytes());
        b[23..25].copy_from_slice(&key.to_le_bytes());
        b[25..27].copy_from_slice(&(key ^ 1).to_le_bytes());
        b[54..58].copy_from_slice(&(0xaa38aa38u32 ^ 2).to_le_bytes());
        b[58..60].copy_from_slice(&(key ^ 5).to_le_bytes());
        b[60..62].copy_from_slice(&(key ^ 10).to_le_bytes());
        let t = Terrain::parse(&b).unwrap();
        assert_eq!(t.format(), MapFormat::V1);
        assert!(t.is_walkable(0, 0));
        assert_eq!(
            t.layers(0, 0).unwrap().middle,
            Some(Tile {
                library: 1,
                image: 4
            })
        );
    }
}
