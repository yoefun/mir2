//! 用本机中文字体生成 UI 贴图，无需分发字体或原始库。
//! 参数依次为字体路径、输出 PNG、可选的原始 Title.Lib（仅用于核对编号和锚点）。
use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use crystal_lib::{
    localization::{layout, Region, WIDTH},
    LibFile,
};
use std::{env, fs, path::PathBuf};

struct Canvas<'a> {
    font: &'a FontArc,
    r: Region,
    pixels: &'a mut [u8],
}

impl Canvas<'_> {
    fn put(&mut self, x: i32, y: i32, c: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.r.width || y as usize >= self.r.height {
            return;
        }
        let i = 4 * ((self.r.top + y as usize) * WIDTH + self.r.left + x as usize);
        let p = &mut self.pixels[i..i + 4];
        let back = (p[3] as f32 / 255.) * (1. - alpha);
        let opacity = alpha + back;
        if opacity <= 0. {
            return;
        }
        for i in 0..3 {
            p[i] = ((c[i] as f32 * alpha + p[i] as f32 * back) / opacity).round() as u8;
        }
        p[3] = (255. * opacity).round() as u8;
    }

    fn plaque(&mut self, x0: i32, y0: i32, w: i32, h: i32, state: usize, frame: bool) {
        let hot = state == 1;
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x.min(w - x - 1), y.min(h - y - 1));
                let edge = dx.min(dy);
                let cut = if frame { 1 } else { 3 };
                let corner = dx + dy - cut;
                if corner < 0 {
                    continue;
                }
                let edge = edge.min(corner);
                let gloss = (1. - (y as f32 / h as f32)).powi(2);
                let grain = ((x * 37 + y * 11 + x * y * 13) % 13 - 6) as f32;
                let shade = (gloss * 36. + grain) * if state == 2 { 0.5 } else { 1. };
                let base = if frame {
                    if hot {
                        [65, 37, 17]
                    } else {
                        [30, 24, 21]
                    }
                } else if hot {
                    [121, 46, 13]
                } else if state == 2 {
                    [57, 25, 12]
                } else {
                    [74, 38, 17]
                };
                let c = match edge {
                    0 => [19, 10, 6],
                    1 if hot => [250, 193, 85],
                    1 if y < h / 2 => [199, 155, 89],
                    1 => [138, 98, 48],
                    2 => [53, 29, 12],
                    3 if dy <= dx && y < h / 2 && state != 2 => [150, 100, 50],
                    _ => [
                        base[0] + shade as i32,
                        base[1] + (shade * 0.73) as i32,
                        base[2] + (shade * 0.42) as i32,
                    ]
                    .map(|x| x.clamp(0, 255) as u8),
                };
                self.put(x0 + x, y0 + y, c, 1.);
                if !frame && w >= 60 && dx > 3 && (dx - 7).abs() + (y - h / 2).abs() <= 2 {
                    self.put(x0 + x, y0 + y, [231, 176, 83], 0.9);
                }
            }
        }
    }

    fn text(&mut self, s: &str, cx: i32, cy: i32, width: i32, height: i32, bright: bool) {
        let n = s.chars().count() as f32;
        if n == 0. {
            return;
        }
        let logical = (height as f32).min(width as f32 / n).max(7.);
        let scale = PxScale::from(
            logical * self.font.height_unscaled() / self.font.units_per_em().unwrap(),
        );
        let scaled = self.font.as_scaled(scale);
        let spacing = ((width as f32 - logical * n) / n).clamp(0., 1.6);
        let total = s
            .chars()
            .map(|c| scaled.h_advance(self.font.glyph_id(c)))
            .sum::<f32>()
            + spacing * (n - 1.);
        let mut px = (cx as f32 - total / 2.).round();
        let mut glyphs = Vec::new();
        let (mut top, mut bottom) = (f32::MAX, f32::MIN);
        for c in s.chars() {
            let id = self.font.glyph_id(c);
            assert_ne!(id.0, 0, "字体不含 {c}");
            let shape = self
                .font
                .outline_glyph(id.with_scale_and_position(scale, point(px, 0.)))
                .unwrap();
            let bounds = shape.px_bounds();
            top = top.min(bounds.min.y);
            bottom = bottom.max(bounds.max.y);
            glyphs.push(shape);
            px += scaled.h_advance(id) + spacing;
        }
        let base = (cy as f32 - (top + bottom) / 2.).round() as i32;
        for (dx, dy) in [(0, 1), (1, 1), (0, 0)] {
            for shape in &glyphs {
                let bounds = shape.px_bounds();
                shape.draw(|x, y, a| {
                    let t = (y as f32 + bounds.min.y - top) / (bottom - top).max(1.);
                    let c = if dy != 0 {
                        [15, 6, 0]
                    } else if bright {
                        [255, 249, (214. - 52. * t) as u8]
                    } else {
                        [
                            (255. - 17. * t) as u8,
                            (241. - 51. * t) as u8,
                            (199. - 79. * t) as u8,
                        ]
                    };
                    self.put(
                        x as i32 + bounds.min.x as i32 + dx,
                        y as i32 + bounds.min.y as i32 + base + dy,
                        c,
                        a,
                    )
                });
            }
        }
    }

    fn draw(&mut self) {
        let r = self.r;
        let (w, h) = (r.width as i32, r.height as i32);
        match r.style {
            "button" => {
                self.plaque(0, 0, w, h, r.state, false);
                self.text(
                    r.label,
                    w / 2,
                    h / 2 + (r.state == 2) as i32,
                    w - if w >= 60 { 19 } else { 7 },
                    (h - 8).clamp(10, 16),
                    r.state == 1,
                );
            }
            "text" => self.text(r.label, w / 2, h / 2, w - 1, (h - 2).min(22), false),
            "slot" => {
                self.plaque(0, 0, w, h, usize::from(r.id >= 665), true);
                self.plaque(5, 5, 49, 46, 0, false);
                self.text(r.label, 29, 28, 42, 17, true);
                self.text("姓名", 82, 17, 35, 13, false);
                self.text("等级", 82, 38, 35, 13, false);
                self.text("职业", 165, 38, 35, 13, false);
            }
            "panel" => {
                self.plaque(0, 0, w, h, 0, true);
                for (i, s) in r.label.split('|').enumerate() {
                    let i = i as i32;
                    match r.id {
                        504 => {
                            self.plaque(8 + i * 62, 69, 62, 23, 0, false);
                            self.text(s, 39 + i * 62, 80, 44, 14, false);
                        }
                        411 if i == 0 => self.text(s, w / 2, 17, w - 6, 17, true),
                        411 => self.text(s, 65, 42 + i * 27, 108, 14, false),
                        _ => {
                            self.text(s, 60, 27 + i * 18, 103, 13, false);
                            self.plaque(123, 20 + i * 18, 105, 15, 2, true);
                        }
                    }
                }
            }
            _ => panic!("未知风格"),
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let font = FontArc::try_from_vec(fs::read(args.next().ok_or("字体路径")?)?)?;
    let target = PathBuf::from(args.next().ok_or("输出 PNG")?);
    let reference = args.next().map(LibFile::load).transpose()?;
    let (regions, height) = layout();
    let mut pixels = vec![0u8; WIDTH * height * 4];
    for &r in &regions {
        if let Some(lib) = &reference {
            let m = lib
                .metadata(r.id)
                .map_err(|e| format!("Title {}: {e}", r.id))?;
            assert_eq!(
                (r.width, r.height, r.x, r.y),
                (m.width as usize, m.height as usize, m.x, m.y),
                "图号 {}",
                r.id
            );
        }
        Canvas {
            font: &font,
            r,
            pixels: &mut pixels,
        }
        .draw();
    }
    let mut writer = png::Encoder::new(fs::File::create(&target)?, WIDTH as u32, height as u32);
    writer.set_color(png::ColorType::Rgba);
    writer.set_depth(png::BitDepth::Eight);
    writer.write_header()?.write_image_data(&pixels)?;
    println!(
        "{} 帧，{} × {}，{}",
        regions.len(),
        WIDTH,
        height,
        target.display()
    );
    Ok(())
}
