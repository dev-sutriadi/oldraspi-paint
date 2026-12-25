//! Reading and writing picture files.

use crate::doc::{Bitmap, MAX_SIDE};
use image::{ImageDecoder, ImageFormat, ImageReader, RgbImage};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Decodes by content rather than extension. Transparent pixels become white.
pub fn load(path: &Path) -> Result<Bitmap, String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    // Opening a FIFO or device would block or never end.
    if !fs::metadata(path).map_err(|e| text(&e))?.is_file() {
        return Err("Not a regular file".into());
    }
    let decoder = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| text(&e))?
        .into_decoder()
        .map_err(|e| text(&e))?;
    let (w, h) = decoder.dimensions();
    if w as usize > MAX_SIDE || h as usize > MAX_SIDE {
        return Err(format!("{w} x {h} > {MAX_SIDE} x {MAX_SIDE}"));
    }
    let image = image::DynamicImage::from_decoder(decoder).map_err(|e| text(&e))?.into_rgba8();
    let px = image
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0.map(u32::from);
            let over = |c: u32| (c * a + 255 * (255 - a) + 127) / 255;
            over(r) << 16 | over(g) << 8 | over(b)
        })
        .collect();
    Ok(Bitmap { w: w as i32, h: h as i32, px })
}

/// The format a name asks for; a name without extension becomes PNG.
/// GIF is read only: its 256 colours would change the picture silently.
pub fn target(path: &Path) -> Option<(PathBuf, ImageFormat)> {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Some((path.with_extension("png"), ImageFormat::Png));
    };
    let format = match ext.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "bmp" => ImageFormat::Bmp,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        _ => return None,
    };
    Some((path.to_path_buf(), format))
}

/// Writes beside the target and renames, so that a full SD card cannot destroy the old file.
pub fn save(image: &Bitmap, path: &Path, format: ImageFormat) -> Result<(), String> {
    let bytes: Vec<u8> = image.px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
    let rgb = RgbImage::from_raw(image.w as u32, image.h as u32, bytes).ok_or("size")?;
    let mut name = path.file_name().ok_or("no file name")?.to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let result = rgb
        .save_with_format(&temp, format)
        .map_err(|e| e.to_string())
        .and_then(|()| fs::rename(&temp, path).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// `~/Gambar` if there is one (on Ruztpi OS it leads to the Data partition), else `~/Pictures`
/// if it exists or can be made, else the home folder.
pub fn pictures_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    pictures_in(home)
}

fn pictures_in(home: PathBuf) -> PathBuf {
    let gambar = home.join("Gambar");
    if gambar.is_dir() {
        return gambar;
    }
    let pictures = home.join("Pictures");
    if fs::create_dir_all(&pictures).is_ok() {
        pictures
    } else {
        home
    }
}

/// Local time as `YYYYmmdd-HHMMSS`, which names a screenshot.
pub fn timestamp() -> String {
    // SAFETY: `time` accepts a null pointer, and `localtime_r` only writes to the struct given.
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec
    )
}

/// `screenshot-<stamp>.png`, or with `-2`, `-3`... for further shots within the same second.
pub fn screenshot_path(dir: &Path, stamp: &str) -> PathBuf {
    let first = dir.join(format!("screenshot-{stamp}.png"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("screenshot-{stamp}-{n}.png")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_the_same_pixels() {
        let dir = std::env::temp_dir().join(format!("rpaint-files-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let image = Bitmap { w: 2, h: 2, px: vec![0xff0000, 0x00ff00, 0x0000ff, 0x123456] };
        for name in ["a.png", "a.bmp"] {
            let (path, format) = target(&dir.join(name)).unwrap();
            save(&image, &path, format).unwrap();
            assert_eq!(load(&path).unwrap(), image);
        }
        assert_eq!(target(Path::new("x")).unwrap().0, Path::new("x.png"));
        assert!(target(Path::new("x.gif")).is_none());
        let stamp = "20261225-140915";
        assert_eq!(screenshot_path(&dir, stamp), dir.join("screenshot-20261225-140915.png"));
        fs::write(dir.join("screenshot-20261225-140915.png"), b"").unwrap();
        assert_eq!(screenshot_path(&dir, stamp), dir.join("screenshot-20261225-140915-2.png"));
        let now = timestamp();
        assert!(now.len() == 15 && now.as_bytes()[8] == b'-', "{now}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3, "no temporary files left");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gambar_comes_before_pictures() {
        let home = std::env::temp_dir().join(format!("rpaint-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        assert_eq!(pictures_in(home.clone()), home.join("Pictures"));
        fs::create_dir(home.join("Gambar")).unwrap();
        assert_eq!(pictures_in(home.clone()), home.join("Gambar"));
        fs::remove_dir_all(home).unwrap();
    }
}
