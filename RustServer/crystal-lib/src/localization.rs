//! 独立中文图集。每个图号记录尺寸及原锚点。按行排版，帧间留两像素安全边。
use std::io;

pub const CATALOG: &str = include_str!("../../assets/zh-CN/Title.csv");
pub const WIDTH: usize = 1024;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub id: usize,
    pub state: usize,
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    pub x: i16,
    pub y: i16,
    pub style: &'static str,
    pub label: &'static str,
}

pub fn layout() -> (Vec<Region>, usize) {
    let mut regions = Vec::new();
    let (mut left, mut top, mut row) = (1, 1, 0);
    for line in CATALOG.lines().skip(1).filter(|l| !l.is_empty()) {
        let cols: Vec<_> = line.split(';').collect();
        let number = |i: usize| cols[i].parse::<usize>().expect("invalid Title.csv number");
        let (id, count, width, height) = (number(0), number(1), number(2), number(3));
        for state in 0..count {
            if left + width + 1 > WIDTH {
                left = 1;
                top += row + 2;
                row = 0;
            }
            let rect = Region {
                id: id + state,
                state,
                left,
                top,
                width,
                height,
                x: cols[4].parse().unwrap(),
                y: cols[5].parse().unwrap(),
                style: cols[6],
                label: cols[7],
            };
            regions.push(rect);
            row = row.max(height);
            left += width + 2;
        }
    }
    (regions, top + row + 1)
}

pub fn read_atlas(source: &[u8]) -> io::Result<(Vec<Region>, usize, Vec<u8>)> {
    let (regions, height) = layout();
    let mut decoder = png::Decoder::new(std::io::Cursor::new(source))
        .read_info()
        .map_err(io::Error::other)?;
    let info = decoder.info();
    if info.width as usize != WIDTH
        || info.height as usize != height
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "中文图集尺寸或颜色格式与清单不符",
        ));
    }
    let mut rgba = vec![0u8; WIDTH * height * 4];
    decoder.next_frame(&mut rgba).map_err(io::Error::other)?;
    Ok((regions, height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = include_bytes!("../../assets/zh-CN/Title.png");

    #[test]
    fn chinese_regions_are_distinct_visible_and_bound_to_original_ids() {
        let (regions, height, pixels) = read_atlas(PNG).unwrap();
        assert_eq!(regions.len(), 195);
        let mut ids = std::collections::BTreeSet::new();
        let mut used = vec![false; WIDTH * height];
        for r in regions {
            assert!(ids.insert(r.id), "图号重复 {}", r.id);
            assert!(
                r.label
                    .split('|')
                    .all(|s| s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}'))),
                "{}",
                r.label
            );
            assert!(
                r.width > 0
                    && r.height > 0
                    && r.left + r.width < WIDTH
                    && r.top + r.height < height
            );
            let mut painted = 0;
            for y in r.top..r.top + r.height {
                for x in r.left..r.left + r.width {
                    let i = y * WIDTH + x;
                    assert!(!std::mem::replace(&mut used[i], true), "图块重叠 {}", r.id);
                    let pixel = &pixels[4 * i..4 * i + 4];
                    if pixel[3] > 100 && pixel[0] > 120 {
                        painted += 1;
                    }
                }
            }
            assert!(painted > 4, "图块缺少可见文字 {} {}", r.id, r.label);
        }
    }

    #[test]
    fn reject_incomplete_or_wrong_format_replacement() {
        assert!(read_atlas(&[]).is_err());
        assert!(read_atlas(&PNG[..PNG.len() / 2]).is_err());
        let mut bytes = vec![];
        let mut writer = png::Encoder::new(&mut bytes, 2, 2).write_header().unwrap();
        writer.write_image_data(&[0; 4]).unwrap();
        writer.finish().unwrap();
        assert!(read_atlas(&bytes).is_err());
    }
}
