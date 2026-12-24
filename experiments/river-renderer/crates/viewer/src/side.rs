//! `rr side <links.png> <rechts.png> --out bild.jpg [--width 1600]`: zwei Bilder
//! nebeneinander, jedes auf `--width` verkleinert.

use std::path::{Path, PathBuf};

use anyhow::Context;
use image::RgbImage;

use crate::Args;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let width: u32 = args.num("width", 1600)?;
    let [a, b] = args.positional.as_slice() else { anyhow::bail!("zwei Bilder erwartet") };
    let load = |p: &String| -> anyhow::Result<RgbImage> {
        let img = image::open(p).with_context(|| p.clone())?.to_rgb8();
        let height = (img.height() as u64 * width as u64 / img.width() as u64) as u32;
        Ok(image::imageops::resize(&img, width, height, image::imageops::FilterType::CatmullRom))
    };
    let (a, b) = (load(a)?, load(b)?);
    let mut sheet = RgbImage::new(2 * width, a.height().max(b.height()));
    image::imageops::replace(&mut sheet, &a, 0, 0);
    image::imageops::replace(&mut sheet, &b, width as i64, 0);
    save_jpg(&sheet, &out)
}

fn save_jpg(img: &RgbImage, path: &Path) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(file, 90).encode_image(img)?;
    println!("{}", path.display());
    Ok(())
}
