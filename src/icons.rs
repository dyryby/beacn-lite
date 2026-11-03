//! Original pixel-art dial icons.
//!
//! The Discord and Spotify pictures are small approximations drawn for this
//! app. They are not the companies' logo files. Custom icons are PNG files
//! scaled with nearest-neighbor so the pixels stay sharp.

use crate::config::SlotTarget;
use image::imageops::FilterType;
use image::GenericImageView;

pub const NONE: &str = "none";
pub const DISCORD: &str = "discord";
pub const SPOTIFY: &str = "spotify";
pub const FILE_PREFIX: &str = "file:";

pub const BUILTINS: [&str; 2] = [DISCORD, SPOTIFY];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Turn a stored icon string into something we can draw. Missing files and
/// unknown names become `None` so the screen still renders.
pub fn sprite_for(icon: &str) -> Option<Sprite> {
    let icon = icon.trim();
    if let Some(path) = icon.strip_prefix(FILE_PREFIX) {
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        return load_png(path).ok();
    }
    match icon {
        DISCORD => Some(bitmap(DISCORD_ROWS, [110, 126, 232, 255])),
        SPOTIFY => Some(bitmap(SPOTIFY_ROWS, [61, 186, 110, 255])),
        _ => None,
    }
}

pub fn normalize_icon_name(icon: &str) -> String {
    let icon = icon.trim();
    if icon.is_empty() || icon.eq_ignore_ascii_case(NONE) {
        return NONE.to_string();
    }
    if icon.eq_ignore_ascii_case(DISCORD) {
        return DISCORD.to_string();
    }
    if icon.eq_ignore_ascii_case(SPOTIFY) {
        return SPOTIFY.to_string();
    }
    if let Some(path) = icon.strip_prefix(FILE_PREFIX) {
        let path = path.trim();
        if path.len() > 260 {
            return NONE.to_string();
        }
        // An empty path is the "Custom PNG" choice before a file is typed in.
        return format!("{FILE_PREFIX}{path}");
    }
    NONE.to_string()
}

/// Used only when an older config has no icon field. A saved `none` stays none.
pub fn infer_icon(label: &str, targets: &[SlotTarget]) -> Option<&'static str> {
    let mut haystack = label.to_ascii_lowercase();
    for target in targets {
        if let SlotTarget::Application { exe, name } = target {
            haystack.push(' ');
            haystack.push_str(&exe.to_ascii_lowercase());
            haystack.push(' ');
            haystack.push_str(&name.to_ascii_lowercase());
        }
    }
    if haystack.contains("discord") {
        Some(DISCORD)
    } else if haystack.contains("spotify") {
        Some(SPOTIFY)
    } else {
        None
    }
}

fn bitmap(rows: [&str; 16], color: [u8; 4]) -> Sprite {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for row in rows {
        let chars: Vec<char> = row.chars().collect();
        for col in 0..16 {
            let on = chars.get(col).copied().unwrap_or('.') == '#';
            if on {
                rgba.extend_from_slice(&color);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    Sprite {
        width: 16,
        height: 16,
        rgba,
    }
}

fn load_png(path: &str) -> Result<Sprite, String> {
    let image = image::open(path).map_err(|err| err.to_string())?;
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || width > 512 || height > 512 {
        return Err("icon image is empty or larger than 512px".into());
    }
    let image = if width > 32 || height > 32 {
        image.resize(32, 32, FilterType::Nearest)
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

/// Chat-blob approximation. Not the Discord logo.
const DISCORD_ROWS: [&str; 16] = [
    "................",
    "....########....",
    "...##########...",
    "..############..",
    "..###..##..###..",
    "..###..##..###..",
    "..############..",
    "..############..",
    "..###......###..",
    "...###....###...",
    "....########....",
    ".....######.....",
    ".......##.......",
    "................",
    "................",
    "................",
];

/// Green disc with three short marks. Not the Spotify logo.
const SPOTIFY_ROWS: [&str; 16] = [
    "................",
    "....########....",
    "..############..",
    ".#####..##.###..",
    ".####..####.##..",
    ".###..######.#..",
    ".###.########.#.",
    ".###.########.#.",
    ".###..######.#..",
    ".####..####.##..",
    ".#####..##.###..",
    "..############..",
    "....########....",
    "................",
    "................",
    "................",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_distinct_and_crisp_bitmaps() {
        let discord = sprite_for(DISCORD).unwrap();
        let spotify = sprite_for(SPOTIFY).unwrap();
        assert_eq!(discord.width, 16);
        assert_eq!(spotify.height, 16);
        assert_ne!(discord.rgba, spotify.rgba);
        assert!(discord.rgba.iter().any(|b| *b != 0));
        assert!(sprite_for(NONE).is_none());
        assert!(sprite_for("nope").is_none());
    }

    #[test]
    fn names_match_apps_only_when_the_field_was_missing() {
        assert_eq!(
            infer_icon(
                "Discord",
                &[SlotTarget::Application {
                    exe: "discord.exe".into(),
                    name: "Discord".into(),
                }]
            ),
            Some(DISCORD)
        );
        assert_eq!(infer_icon("Music", &[]), None);
        assert_eq!(infer_icon("Spotify", &[]), Some(SPOTIFY));
        assert_eq!(normalize_icon_name("  Discord "), DISCORD);
        assert_eq!(normalize_icon_name("file:"), "file:");
        assert_eq!(
            normalize_icon_name("file:C:/icons/game.png"),
            "file:C:/icons/game.png"
        );
    }

    #[test]
    fn custom_png_scales_down_with_nearest_neighbor() {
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
        let sprite = sprite_for(&format!("file:{}", path.display())).unwrap();
        assert!(sprite.width <= 32 && sprite.height <= 32);
        assert!(
            sprite.rgba.chunks(4).any(|pixel| pixel == [255, 0, 0, 255]),
            "nearest-neighbor scale should keep the solid red corner"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
