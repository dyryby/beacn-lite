//! Tiny status image for the Mix / Mix Create panel.
//!
//! The device accepts a JPEG placed at an arbitrary origin. We draw one
//! 800×480 frame: four columns, a label, a percent, and a bar. There is no
//! bundled font; glyphs are a 5×7 bitmap so the binary stays small.

use crate::icons::Sprite;
use crate::protocol::{DeviceModel, DISPLAY_HEIGHT, DISPLAY_WIDTH};
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, GenericImageView, Rgb, RgbImage};

#[derive(Debug, Clone)]
pub struct DialView {
    pub label: String,
    pub volume: u8,
    pub muted: bool,
    pub color: [u8; 3],
    pub assigned: bool,
    pub icon: Option<Sprite>,
    /// Tall column art for Banner mode. Empty means scale the icon instead.
    pub banner: Option<Sprite>,
}

pub struct Scene<'a> {
    pub layout: crate::config::ScreenLayout,
    pub page: usize,
    pub pages: usize,
    pub dials: &'a [DialView],
    pub background: Option<&'a RgbImage>,
    /// Empty hides the now-playing strip.
    pub now_playing: &'a str,
}

pub fn render_jpeg(
    model: DeviceModel,
    page: usize,
    pages: usize,
    dials: &[DialView],
) -> Result<Vec<u8>, String> {
    render_scene(
        model,
        &Scene {
            layout: crate::config::ScreenLayout::NowPlaying,
            page,
            pages,
            dials,
            background: None,
            now_playing: "",
        },
    )
}

pub fn render_scene(model: DeviceModel, scene: &Scene<'_>) -> Result<Vec<u8>, String> {
    let _ = model;
    let mut image = RgbImage::from_pixel(DISPLAY_WIDTH, DISPLAY_HEIGHT, Rgb([18, 19, 22]));
    if scene.layout == crate::config::ScreenLayout::BigPicture {
        if let Some(background) = scene.background {
            blit_rgb(&mut image, 0, 0, background);
        }
    }
    let page = scene.page;
    let pages = scene.pages.max(1);
    let dials = scene.dials;
    // The old full-width title bar is gone so the four columns can use the
    // whole panel. A page number is drawn only when there is somewhere to go.
    if pages > 1 {
        let mark = format!("{}/{}", page + 1, pages);
        draw_text(&mut image, DISPLAY_WIDTH - 52, 8, &mark, 2, [210, 214, 220]);
    }

    let columns = 4u32;
    let col_w = DISPLAY_WIDTH / columns;
    let banner = scene.layout == crate::config::ScreenLayout::Banner;
    let big = scene.layout == crate::config::ScreenLayout::BigPicture;
    for index in 0..4 {
        let x = index * col_w;
        let view = dials.get(index as usize);
        let stripe = view.map(|d| d.color).unwrap_or([40, 42, 46]);
        let (label, volume, muted, assigned, icon, art) = match view {
            Some(view) => (
                view.label.to_ascii_uppercase(),
                view.volume,
                view.muted,
                view.assigned,
                view.icon.clone(),
                view.banner.clone(),
            ),
            None => ("EMPTY".into(), 0, false, false, None, None),
        };
        let label = clip_chars(&label, 10);
        let number = if muted {
            "MUTE".to_string()
        } else if !assigned {
            "--".to_string()
        } else {
            format!("{volume:>3}")
        };
        let num_color = if muted {
            [232, 140, 128]
        } else if assigned {
            [244, 244, 244]
        } else {
            [170, 176, 186]
        };

        if big {
            // Name and volume sit in a short block directly under the color bar
            // so the rest of the background stays clear.
            fill_rect(&mut image, x + 16, 12, col_w - 32, 8, stripe);
            shade(&mut image, x + 8, 20, col_w - 16, 100);
            draw_text_shadow(&mut image, x, col_w, 26, &label, 3);
            draw_text_shadow(&mut image, x, col_w, 54, &number, 7);
        } else if banner {
            let art_top = 28u32;
            let art_h = 250u32;
            if let Some(art) = art.as_ref() {
                blit_fitted(&mut image, x + 8, art_top, col_w - 16, art_h, art, false);
            } else if let Some(icon) = icon.as_ref() {
                blit_fitted(&mut image, x + 8, art_top, col_w - 16, art_h, icon, true);
            }
            fill_rect(&mut image, x + 16, 12, col_w - 32, 8, stripe);
            shade(&mut image, x + 8, 210, col_w - 16, 90);
            draw_text_shadow(&mut image, x, col_w, 220, &label, 3);
            draw_text_shadow(&mut image, x, col_w, 252, &number, 6);
        } else {
            // Now Playing: color bar, icon, centered name, level.
            // With no song, this is the whole screen.
            fill_rect(&mut image, x + 24, 16, col_w - 48, 10, stripe);
            let icon_top = 36u32;
            if let Some(icon) = icon.as_ref() {
                let scale = icon_scale(icon);
                let drawn_w = icon.width * scale;
                let drawn_h = icon.height * scale;
                let icon_x = x + col_w.saturating_sub(drawn_w) / 2;
                let icon_y = icon_top + 72u32.saturating_sub(drawn_h) / 2;
                blit_sprite(&mut image, icon_x, icon_y, icon, scale);
            }
            draw_text_centered(&mut image, x, col_w, 118, &label, 3, [236, 236, 236]);
            draw_text_centered(&mut image, x, col_w, 168, &number, 8, num_color);

            let bar_x = x + 24;
            let bar_w = col_w - 48;
            let bar_y = 400u32;
            fill_rect(&mut image, bar_x, bar_y, bar_w, 28, [42, 44, 48]);
            if assigned && !muted {
                let filled = (u32::from(volume) * bar_w) / 100;
                fill_rect(&mut image, bar_x, bar_y, filled, 28, stripe);
            }
        }
    }

    if scene.layout == crate::config::ScreenLayout::NowPlaying {
        if let Some(line) = crate::now_playing::media_line(scene.now_playing) {
            shade(&mut image, 16, 250, DISPLAY_WIDTH - 32, 70);
            let line = fit_text(line, 42);
            draw_text_shadow(&mut image, 0, DISPLAY_WIDTH, 270, &line, 3);
        }
    }

    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 55)
        .encode(
            image.as_raw(),
            DISPLAY_WIDTH,
            DISPLAY_HEIGHT,
            ExtendedColorType::Rgb8,
        )
        .map_err(|err| err.to_string())?;
    Ok(jpeg)
}

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn text_width(text: &str, scale: u32) -> u32 {
    text.chars().count() as u32 * 6 * scale.max(1)
}

/// Shorten a line so it fits the panel. Long Spotify titles are cut, not
/// scrolled, so the screen is not redrawn just to animate text.
pub fn fit_text(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_string();
    }
    if max_chars <= 2 {
        return chars.into_iter().take(max_chars).collect();
    }
    let mut shortened: String = chars.into_iter().take(max_chars - 2).collect();
    shortened.push_str("..");
    shortened
}

/// Scale so the image covers `tw` by `th`, then keep the center.
pub fn cover_crop(image: &image::DynamicImage, tw: u32, th: u32) -> RgbImage {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || tw == 0 || th == 0 {
        return RgbImage::from_pixel(tw.max(1), th.max(1), Rgb([0, 0, 0]));
    }
    let scale = (tw as f32 / width as f32).max(th as f32 / height as f32);
    let scaled_w = ((width as f32) * scale).ceil().max(tw as f32) as u32;
    let scaled_h = ((height as f32) * scale).ceil().max(th as f32) as u32;
    let scaled = image.resize(scaled_w, scaled_h, image::imageops::FilterType::Triangle);
    let x = scaled.width().saturating_sub(tw) / 2;
    let y = scaled.height().saturating_sub(th) / 2;
    scaled.crop_imm(x, y, tw, th).to_rgb8()
}

fn draw_text_shadow(
    image: &mut RgbImage,
    column_x: u32,
    column_w: u32,
    y: u32,
    text: &str,
    scale: u32,
) {
    draw_text_centered(image, column_x, column_w, y + 2, text, scale, [0, 0, 0]);
    draw_text_centered(image, column_x, column_w, y, text, scale, [244, 244, 244]);
}

fn shade(image: &mut RgbImage, x: u32, y: u32, w: u32, h: u32) {
    let (width, height) = image.dimensions();
    for row in y..y.saturating_add(h).min(height) {
        for col in x..x.saturating_add(w).min(width) {
            let pixel = image.get_pixel(col, row);
            image.put_pixel(col, row, Rgb([pixel[0] / 4, pixel[1] / 4, pixel[2] / 4]));
        }
    }
}

fn blit_rgb(image: &mut RgbImage, x: u32, y: u32, source: &RgbImage) {
    let (width, height) = image.dimensions();
    for row in 0..source.height() {
        for col in 0..source.width() {
            let dest_x = x + col;
            let dest_y = y + row;
            if dest_x >= width || dest_y >= height {
                continue;
            }
            image.put_pixel(dest_x, dest_y, *source.get_pixel(col, row));
        }
    }
}

/// Draw `sprite` inside a box. `nearest` keeps icon pixels blocky.
fn blit_fitted(
    image: &mut RgbImage,
    x: u32,
    y: u32,
    box_w: u32,
    box_h: u32,
    sprite: &Sprite,
    nearest: bool,
) {
    if sprite.width == 0 || sprite.height == 0 || box_w == 0 || box_h == 0 {
        return;
    }
    if nearest {
        let scale = (box_w / sprite.width).min(box_h / sprite.height).max(1);
        let drawn_w = sprite.width * scale;
        let drawn_h = sprite.height * scale;
        let dest_x = x + box_w.saturating_sub(drawn_w) / 2;
        let dest_y = y + box_h.saturating_sub(drawn_h) / 2;
        blit_sprite(image, dest_x, dest_y, sprite, scale);
        return;
    }
    let scale = (box_w as f32 / sprite.width as f32).min(box_h as f32 / sprite.height as f32);
    let drawn_w = ((sprite.width as f32) * scale).round().max(1.0) as u32;
    let drawn_h = ((sprite.height as f32) * scale).round().max(1.0) as u32;
    let dest_x = x + box_w.saturating_sub(drawn_w) / 2;
    let dest_y = y + box_h.saturating_sub(drawn_h) / 2;
    for row in 0..drawn_h {
        for col in 0..drawn_w {
            let src_x = (col as f32 / scale) as u32;
            let src_y = (row as f32 / scale) as u32;
            let src_x = src_x.min(sprite.width - 1);
            let src_y = src_y.min(sprite.height - 1);
            let i = ((src_y * sprite.width + src_x) * 4) as usize;
            let alpha = sprite.rgba.get(i + 3).copied().unwrap_or(0);
            if alpha < 128 {
                continue;
            }
            let dest_px = dest_x + col;
            let dest_py = dest_y + row;
            if dest_px >= image.width() || dest_py >= image.height() {
                continue;
            }
            image.put_pixel(
                dest_px,
                dest_py,
                Rgb([
                    sprite.rgba[i],
                    sprite.rgba.get(i + 1).copied().unwrap_or(0),
                    sprite.rgba.get(i + 2).copied().unwrap_or(0),
                ]),
            );
        }
    }
}

fn draw_text_centered(
    image: &mut RgbImage,
    column_x: u32,
    column_w: u32,
    y: u32,
    text: &str,
    scale: u32,
    color: [u8; 3],
) {
    let width = text_width(text, scale);
    let x = column_x + column_w.saturating_sub(width) / 2;
    draw_text(image, x, y, text, scale, color);
}

fn icon_scale(icon: &Sprite) -> u32 {
    let longest = icon.width.max(icon.height).max(1);
    (72 / longest).max(1)
}

/// Integer scale, one source pixel to a solid block. That is nearest-neighbor.
fn blit_sprite(image: &mut RgbImage, x: u32, y: u32, sprite: &Sprite, scale: u32) {
    let scale = scale.max(1);
    for row in 0..sprite.height {
        for col in 0..sprite.width {
            let i = ((row * sprite.width + col) * 4) as usize;
            let alpha = sprite.rgba.get(i + 3).copied().unwrap_or(0);
            if alpha < 128 {
                continue;
            }
            let color = [
                sprite.rgba[i],
                sprite.rgba.get(i + 1).copied().unwrap_or(0),
                sprite.rgba.get(i + 2).copied().unwrap_or(0),
            ];
            fill_rect(image, x + col * scale, y + row * scale, scale, scale, color);
        }
    }
}

fn fill_rect(image: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
    let (width, height) = image.dimensions();
    for row in y..y.saturating_add(h).min(height) {
        for col in x..x.saturating_add(w).min(width) {
            image.put_pixel(col, row, Rgb(color));
        }
    }
}

fn draw_text(image: &mut RgbImage, x: u32, y: u32, text: &str, scale: u32, color: [u8; 3]) {
    let mut cursor = x;
    let scale = scale.max(1);
    for ch in text.chars() {
        let glyph = glyph(ch);
        for row in 0..7u32 {
            let bits = glyph[row as usize];
            for col in 0..5u32 {
                if bits & (1 << (4 - col)) != 0 {
                    fill_rect(
                        image,
                        cursor + col * scale,
                        y + row * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
        cursor += 6 * scale;
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '%' => [
            0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        _ => [
            0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_is_a_real_baseline_image() {
        let dials = vec![
            DialView {
                label: "System".into(),
                volume: 80,
                muted: false,
                color: [208, 138, 58],
                assigned: true,
                icon: None,
                banner: None,
            },
            DialView {
                label: "Chat".into(),
                volume: 0,
                muted: true,
                color: [110, 168, 160],
                assigned: true,
                icon: None,
                banner: None,
            },
            DialView {
                label: "Discord".into(),
                volume: 40,
                muted: false,
                color: [123, 132, 255],
                assigned: true,
                icon: crate::icons::sprite_for(crate::icons::DISCORD),
                banner: None,
            },
        ];
        let jpeg = render_jpeg(DeviceModel::Mix, 0, 1, &dials).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]), "missing jpeg SOI");
        assert!(jpeg.len() > 1000);
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let top = decoded.get_pixel(8, 8);
        assert!(
            top[0] < 24 && top[1] < 28,
            "the title bar should be gone, pixel was {top:?}"
        );
        assert!(
            decoded
                .pixels()
                .any(|pixel| pixel[2] > 180 && pixel[2] > pixel[0]),
            "discord icon pixels should survive jpeg"
        );
        assert!(glyph(' ').iter().all(|row| *row == 0));
        assert!(glyph('8').iter().any(|row| *row != 0));
        let idle = render_scene(
            DeviceModel::Mix,
            &Scene {
                layout: crate::config::ScreenLayout::NowPlaying,
                page: 0,
                pages: 1,
                dials: &dials,
                background: None,
                now_playing: "Nothing playing",
            },
        )
        .unwrap();
        let playing = render_scene(
            DeviceModel::Mix,
            &Scene {
                layout: crate::config::ScreenLayout::NowPlaying,
                page: 0,
                pages: 1,
                dials: &dials,
                background: None,
                now_playing: "Adele — Hello",
            },
        )
        .unwrap();
        let idle_px = image::load_from_memory(&idle).unwrap().to_rgb8();
        let playing_px = image::load_from_memory(&playing).unwrap().to_rgb8();
        let idle_band = idle_px.get_pixel(24, 258);
        let playing_band = playing_px.get_pixel(24, 258);
        let idle_sum = u16::from(idle_band[0]) + u16::from(idle_band[1]) + u16::from(idle_band[2]);
        let playing_sum =
            u16::from(playing_band[0]) + u16::from(playing_band[1]) + u16::from(playing_band[2]);
        assert!(
            playing_sum < idle_sum,
            "a real track should darken the song strip ({playing_band:?} vs idle {idle_band:?})"
        );
        assert_eq!(fit_text("short", 10), "short");
        assert_eq!(fit_text("abcdefghij", 6), "abcd..");
        let wide = image::DynamicImage::ImageRgb8(RgbImage::from_fn(40, 10, |px, _| {
            if px < 20 {
                Rgb([255, 0, 0])
            } else {
                Rgb([0, 0, 255])
            }
        }));
        let covered = cover_crop(&wide, 10, 10);
        assert_eq!(covered.dimensions(), (10, 10));
        assert!(covered.get_pixel(1, 5)[0] > 200);
        assert!(covered.get_pixel(8, 5)[2] > 200);
    }
}
