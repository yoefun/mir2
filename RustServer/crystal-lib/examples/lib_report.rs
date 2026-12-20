//! 导出原始帧以核对图号、尺寸、偏移及中文覆盖范围。输出目录与源库分离。
use crystal_lib::LibFile;
use std::{env, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or("data directory")?);
    let out = PathBuf::from(args.next().ok_or("output directory")?);
    fs::create_dir_all(&out)?;
    for spec in args {
        let spec = spec.to_string_lossy();
        let (name, ids) = spec.split_once(':').ok_or("expected LIB:ID,ID")?;
        let lib = LibFile::load(root.join(format!("{name}.Lib")))?;
        println!(
            "{name}: {}, v{}, standing {:?}",
            lib.count,
            lib.version,
            lib.frame(0)
        );
        for id in ids.split(',') {
            let index = id.parse()?;
            let img = match lib.get_image(index) {
                Ok(img) => img,
                Err(err) => {
                    println!("{index} {err}");
                    continue;
                }
            };
            println!("{index} {}x{} ({},{})", img.width, img.height, img.x, img.y);
            let file =
                fs::File::create(out.join(format!("{}-{id}.png", name.replace(['\\', '/'], "_"))))?;
            let mut enc = png::Encoder::new(file, img.width as u32, img.height as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.write_header()?.write_image_data(&img.into_rgba())?;
        }
    }
    Ok(())
}
