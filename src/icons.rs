//! Dial images the user picks.
//!
//! Nothing is bundled. A stored name from an older config, such as
//! `discord`, `spotify`, or `red_portrait`, is treated as no image.
//! PNG and JPEG files use the `file:` prefix.

use image::imageops::FilterType;
use image::GenericImageView;

pub const NONE: &str = "none";
pub const FILE_PREFIX: &str = "file:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Turn a stored icon string into something we can draw.
/// A user file returns the load error instead of hiding it.
/// An old built-in name is no image, not an error.
pub fn load_sprite(icon: &str) -> Result<Option<Sprite>, String> {
    let icon = icon.trim();
    if icon.is_empty() || icon.eq_ignore_ascii_case(NONE) {
        return Ok(None);
    }
    if let Some(path) = icon.strip_prefix(FILE_PREFIX) {
        let path = clean_user_path(path);
        if path.is_empty() {
            return Ok(None);
        }
        return load_image_file(std::path::Path::new(&path)).map(Some);
    }
    Ok(None)
}

pub fn sprite_for(icon: &str) -> Option<Sprite> {
    load_sprite(icon).ok().flatten()
}

/// Strip a pasted `file:` prefix and the quotes Explorer adds around a path.
pub fn clean_user_path(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if let Some(rest) = text.strip_prefix(FILE_PREFIX) {
        text = rest.trim().to_string();
    }
    if text.len() >= 2 {
        let quote = text.as_bytes()[0];
        if (quote == b'"' || quote == b'\'') && text.as_bytes()[text.len() - 1] == quote {
            text = text[1..text.len() - 1].trim().to_string();
        }
    }
    text
}

/// Read an image and store a PNG copy under the config `icons` folder.
/// Files that are already 32×32 or smaller are kept pixel-for-pixel. Larger
/// pictures are kept big enough to fill the dial square, and only shrunk
/// when they are huge. The dial keeps working if the original file is moved.
pub fn import_user_icon(raw: &str) -> Result<std::path::PathBuf, String> {
    let path = clean_user_path(raw);
    if path.is_empty() {
        return Err("Choose an image, or paste a path without extra quotes.".into());
    }
    let source = std::path::PathBuf::from(&path);
    if !source.is_file() {
        return Err(format!("Can't find that file: {path}"));
    }
    let bytes = std::fs::read(&source).map_err(|err| format!("Can't read {path}: {err}"))?;
    let sprite = decode_image_bytes(&bytes)?;
    let dir = crate::config::config_dir().join("icons");
    std::fs::create_dir_all(&dir).map_err(|err| format!("Can't create the icons folder: {err}"))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    bytes.hash(&mut hasher);
    let dest = dir.join(format!("{:016x}.png", hasher.finish()));
    if !dest.exists() {
        save_sprite_png(&sprite, &dest)?;
    }
    Ok(dest)
}

/// Copy a picture for the hardware screen, cropped to `width` by `height`.
/// Unlike dial icons, this is not squashed to 32×32.
pub fn import_cover(
    raw: &str,
    width: u32,
    height: u32,
    folder: &str,
) -> Result<std::path::PathBuf, String> {
    let path = clean_user_path(raw);
    if path.is_empty() {
        return Err("Choose an image, or paste a path without extra quotes.".into());
    }
    let source = std::path::PathBuf::from(&path);
    if !source.is_file() {
        return Err(format!("Can't find that file: {path}"));
    }
    let bytes = std::fs::read(&source).map_err(|err| format!("Can't read {path}: {err}"))?;
    let image = image::load_from_memory(&bytes)
        .map_err(|err| format!("That file isn't a PNG or JPEG this app can read ({err})."))?;
    let covered = crate::display::cover_crop(&image, width, height);
    let dir = crate::config::config_dir().join(folder);
    std::fs::create_dir_all(&dir).map_err(|err| format!("Can't create the image folder: {err}"))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    bytes.hash(&mut hasher);
    let dest = dir.join(format!("{:016x}.jpg", hasher.finish()));
    if !dest.exists() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
            .encode(
                covered.as_raw(),
                covered.width(),
                covered.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|err| format!("Could not save the screen image: {err}"))?;
        std::fs::write(&dest, jpeg)
            .map_err(|err| format!("Could not save the screen image: {err}"))?;
    }
    Ok(dest)
}

/// Keep `none` and a user file. Any other name, including old built-ins, is no image.
pub fn normalize_icon_name(icon: &str) -> String {
    let icon = icon.trim();
    if icon.is_empty() || icon.eq_ignore_ascii_case(NONE) {
        return NONE.to_string();
    }
    if let Some(path) = icon.strip_prefix(FILE_PREFIX) {
        let path = clean_user_path(path);
        if path.len() > 260 {
            return NONE.to_string();
        }
        return format!("{FILE_PREFIX}{path}");
    }
    NONE.to_string()
}

fn load_image_file(path: &std::path::Path) -> Result<Sprite, String> {
    let bytes =
        std::fs::read(path).map_err(|err| format!("Can't open {}: {err}", path.display()))?;
    decode_image_bytes(&bytes).map_err(|err| format!("{err} ({})", path.display()))
}

fn decode_image_bytes(bytes: &[u8]) -> Result<Sprite, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|err| format!("That file isn't a PNG or JPEG this app can read ({err})."))?;
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err("That image is empty.".into());
    }
    if width > 8192 || height > 8192 {
        return Err("That image is larger than 8192 pixels. Pick a smaller file.".into());
    }
    let image = if width.max(height) > 512 {
        image.resize(512, 512, FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Ok(Sprite {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn save_sprite_png(sprite: &Sprite, dest: &std::path::Path) -> Result<(), String> {
    let image = image::RgbaImage::from_raw(sprite.width, sprite.height, sprite.rgba.clone())
        .ok_or_else(|| "Could not store the icon.".to_string())?;
    image
        .save(dest)
        .map_err(|err| format!("Could not save the icon copy: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_builtin_names_are_no_icon() {
        for name in [
            "",
            "none",
            "discord",
            "Discord",
            "spotify",
            "SPOTIFY",
            "red_portrait",
            "Red Portrait",
            "nope",
        ] {
            assert!(sprite_for(name).is_none(), "{name}");
            assert_eq!(normalize_icon_name(name), NONE, "{name}");
        }
        assert!(load_sprite("discord").unwrap().is_none());
        assert_eq!(normalize_icon_name("file:"), "file:");
        assert_eq!(
            normalize_icon_name("file:C:/icons/game.png"),
            "file:C:/icons/game.png"
        );
        assert_eq!(
            clean_user_path(r#""C:\Users\a\icon.png""#),
            r"C:\Users\a\icon.png"
        );
        assert_eq!(
            clean_user_path(r#"  file:"C:\Users\a\icon.png"  "#),
            r"C:\Users\a\icon.png"
        );
    }

    #[test]
    fn custom_png_keeps_small_pixels_and_large_photos() {
        let dir = std::env::temp_dir().join(format!("beacn-icon-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("blob.png");
        let mut big = image::RgbaImage::new(64, 64);
        for pixel in big.pixels_mut() {
            *pixel = image::Rgba([10, 20, 30, 255]);
        }
        for y in 0..8 {
            for x in 0..8 {
                big.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        big.save(&path).unwrap();
        let sprite = load_sprite(&format!("file:{}", path.display()))
            .unwrap()
            .unwrap();
        assert_eq!((sprite.width, sprite.height), (64, 64));
        let tiny_path = dir.join("tiny.png");
        let tiny = image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]));
        tiny.save(&tiny_path).unwrap();
        let tiny_sprite = load_sprite(&format!("file:{}", tiny_path.display()))
            .unwrap()
            .unwrap();
        assert_eq!((tiny_sprite.width, tiny_sprite.height), (16, 16));
        let missing = load_sprite(r#"file:"C:\no\such\icon.png""#).unwrap_err();
        assert!(
            missing.contains("Can't find") || missing.contains("Can't open"),
            "{missing}"
        );
        assert!(
            sprite.rgba.chunks(4).any(|pixel| pixel == [255, 0, 0, 255]),
            "the solid red corner should stay"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
