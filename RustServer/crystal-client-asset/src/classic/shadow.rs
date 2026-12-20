//! 老图库用深色实点和透明空点交错表示半透明投影。最近邻采样时，
//! 摄像机平移一个像素就会交换明暗。仅在上传前还原连续的棋盘格。

type Pixel = [u8; 4];

const SHADOW: Pixel = [0, 0, 0, 128];

/// CArmour/04 女法袍左下跑动的首帧把投影画成了实色。只处理该帧特有的
/// 581 个同色像素，且它们必须全部位于脚边（原点 y=-48，第 44 至 73 行）。
pub(super) fn restore_robe(rgba: &mut [u8]) -> bool {
    const INK: Pixel = [16, 8, 8, 255];
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    let mut count = 0;
    for (i, &p) in pixels.iter().enumerate() {
        if p == INK {
            if !(44..=73).contains(&(i / 60)) {
                return false;
            }
            count += 1;
        }
    }
    if count != 581 {
        return false;
    }
    for p in pixels {
        if *p == INK {
            *p = SHADOW;
        }
    }
    true
}

fn dark([r, g, b, a]: Pixel) -> bool {
    a == 255 && r.max(g).max(b) <= 32
}

/// 重叠的两行两列 2×2 棋盘组成 3×3 区域才可视为投影。过滤只有
/// 一行或一列的细轮廓，再沿同色棋盘延伸到边缘。
pub(super) fn resolve(rgba: &mut [u8], width: usize) {
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    if width < 3 || pixels.len() / width < 3 {
        return;
    }
    let mut blocks = Vec::new();
    let height = pixels.len() / width;
    for y in 0..height - 1 {
        for x in 0..width - 1 {
            let i = y * width + x;
            let a = pixels[i];
            let b = pixels[i + 1];
            if ((a[3] == 0 && dark(b)) || (b[3] == 0 && dark(a)))
                && pixels[i + width] == b
                && pixels[i + width + 1] == a
            {
                if blocks.is_empty() {
                    blocks.resize(pixels.len(), false);
                }
                blocks[i] = true;
            }
        }
    }
    let mut pending = Vec::new();
    for i in 0..blocks.len() {
        if !blocks[i] || !blocks[i + 1] || !blocks[i + width] || !blocks[i + width + 1] {
            continue;
        }
        blocks[i] = false;
        pending.push(i);
        while let Some(j) = pending.pop() {
            pixels[j..j + 2].fill(SHADOW);
            pixels[j + width..j + width + 2].fill(SHADOW);
            // 最后一行、最后一列永远不是块的起点，行首不会绕到前一行。
            for next in [j.wrapping_sub(1), j + 1, j.wrapping_sub(width), j + width] {
                if let Some(true) = blocks.get(next) {
                    blocks[next] = false;
                    pending.push(next);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classic::{sprite_rgba, Library, Picture};
    use crystal_lib::LibImage;

    const INK: Pixel = [0, 4, 0, 255];
    const CLEAR: Pixel = [0; 4];

    fn frame(width: usize, height: usize, parity: usize) -> Vec<Pixel> {
        (0..width * height)
            .map(|n| {
                if (n % width + n / width + parity) % 2 == 0 {
                    INK
                } else {
                    CLEAR
                }
            })
            .collect()
    }

    #[test]
    fn both_shadow_phases_converge_at_cropped_edges_and_keep_half_coverage() {
        for (w, h) in [(3, 3), (6, 4), (11, 16), (32, 9)] {
            for phase in 0..=1 {
                let mut data = frame(w, h, phase);
                resolve(data.as_flattened_mut(), w);
                assert_eq!(data, vec![SHADOW; w * h]);
                resolve(data.as_flattened_mut(), w);
                assert_eq!(data, vec![SHADOW; w * h]);
            }
        }
    }

    #[test]
    fn shadows_leave_costumes_fine_lines_and_translucent_pixels_intact() {
        let mut sprites = [
            INK,
            INK,
            INK,
            CLEAR,
            CLEAR,
            CLEAR,
            INK,
            INK,
            INK,
            CLEAR,
            INK,
            CLEAR,
            CLEAR,
            CLEAR,
            CLEAR,
            CLEAR,
            CLEAR,
            INK,
            INK,
            CLEAR,
            [255, 0, 0, 255],
            CLEAR,
            INK,
            CLEAR,
            CLEAR,
            INK,
            CLEAR,
            [0, 0, 0, 200],
            CLEAR,
            CLEAR,
        ];
        let original = sprites;
        resolve(sprites.as_flattened_mut(), 6);
        assert_eq!(sprites, original);
        let mut strip = [INK, CLEAR, INK, CLEAR, INK, CLEAR];
        resolve(strip.as_flattened_mut(), 1);
        assert_eq!(strip[2], INK);
    }

    #[test]
    fn scene_images_only_and_solid_robe_require_the_original_shape_and_palette() {
        let mut img = LibImage {
            width: 3,
            height: 3,
            x: 0,
            y: 0,
            shadow_x: 0,
            shadow_y: 0,
            shadow: 0,
            has_mask: false,
            pixels_bgra: frame(3, 3, 0).into_flattened(),
            mask: None,
            mask_bgra: None,
        };
        for lib in [
            Library::Armour(1),
            Library::Npc(1),
            Library::Monster(3),
            Library::Tile(2),
            Library::Tile(120),
        ] {
            assert_eq!(
                sprite_rgba(Picture(lib, 0), img.clone()),
                [SHADOW; 9].as_flattened()
            );
        }
        for lib in [
            Library::Hair(1),
            Library::Weapon(1),
            Library::Interface,
            Library::Item,
            Library::Tile(0),
        ] {
            assert_eq!(sprite_rgba(Picture(lib, 0), img.clone()), img.pixels_rgba());
        }
        img.width = 60;
        img.height = 76;
        img.x = 3;
        img.y = -48;
        let mut pixels = vec![CLEAR; 60 * 76];
        pixels[44 * 60..44 * 60 + 581].fill([8, 8, 16, 255]);
        img.pixels_bgra = pixels.into_flattened();
        let robe = Library::Armour(4);
        let key = Picture(robe, 918);
        let expected = img.pixels_rgba();
        assert_eq!(sprite_rgba(Picture(robe, 917), img.clone()), expected);
        assert_eq!(
            sprite_rgba(key, img.clone())
                .chunks_exact(4)
                .filter(|p| *p == SHADOW)
                .count(),
            581
        );
        img.x = 4;
        assert_eq!(sprite_rgba(key, img.clone()), expected);
        img.x = 3;
        img.pixels_bgra[0..4].copy_from_slice(&[8, 8, 16, 255]);
        assert_eq!(sprite_rgba(key, img.clone()), img.pixels_rgba());
    }
}
