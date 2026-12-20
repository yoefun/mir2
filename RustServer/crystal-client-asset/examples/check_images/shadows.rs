//! 对照导入前后的一像素明暗交替。行走时镜头每移动一像素，水平和垂直
//! 暗、空、暗三联点就会发生强烈的亮度跳变。这里不依赖运行时的连通区域算法。
use crystal_client_asset::classic::{sprite_rgba, Library, Picture};
use crystal_lib::LibImage;
use std::fmt::Write;

fn alternating(data: &[u8], width: usize) -> usize {
    let pixels = data.as_chunks::<4>().0;
    let dark = |p: [u8; 4]| p[3] == 255 && p[..3].iter().all(|&c| c <= 32);
    let mut count = 0;
    for (i, &p) in pixels.iter().enumerate() {
        for d in [1, width] {
            if i < d
                || i + d >= pixels.len()
                || (d == 1 && (i % width == 0 || i % width == width - 1))
            {
                continue;
            }
            let left = pixels[i - d];
            let right = pixels[i + d];
            if (p[3] == 0 && dark(left) && left == right)
                || (dark(p) && left[3] == 0 && right[3] == 0)
            {
                count += 1;
            }
        }
    }
    count
}

#[derive(Default)]
pub struct Audit {
    pub rows: String,
    pub checked: usize,
    pub before: usize,
    pub after: usize,
}

impl Audit {
    pub fn check(&mut self, file: &str, lib: Library, index: usize, img: LibImage) -> bool {
        let width = usize::from(img.width);
        let before = alternating(&img.pixels_bgra, width);
        let robe = lib == Library::Armour(4)
            && index == 918
            && (img.width, img.height, img.x, img.y) == (60, 76, 3, -48)
            && img
                .pixels_bgra
                .chunks_exact(4)
                .filter(|p| *p == [8, 8, 16, 255])
                .count()
                == 581;
        let coverage = |data: &[u8]| data.chunks_exact(4).map(|p| u64::from(p[3])).sum::<u64>();
        let original = coverage(&img.pixels_bgra);
        let rgba = sprite_rgba(Picture(lib, index), img);
        let after = alternating(&rgba, width);
        let soft = rgba.chunks_exact(4).filter(|p| p[3] == 128).count();
        self.checked += 1;
        self.before += before;
        self.after += after;
        writeln!(self.rows, "{file}\t{index}\t{before}\t{after}\t{soft}").unwrap();
        if robe {
            return soft >= 581;
        }
        // 已带连续透明度或无投影的自定义图不强求出现网格。禁止靠删掉投影过关。
        before < 80
            || (after * 10 <= before
                && soft > 0
                && original.abs_diff(coverage(&rgba)) * 20 <= original)
    }
}
