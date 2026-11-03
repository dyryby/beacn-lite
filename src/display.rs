//! Tiny status image for the Mix / Mix Create panel.
//!
//! The device accepts a JPEG placed at an arbitrary origin. We draw one
//! 800×480 frame: four columns, a label, a percent, and a bar. There is no
//! bundled font; glyphs are a 5×7 bitmap so the binary stays small.

use crate::protocol::{DeviceModel, DISPLAY_HEIGHT, DISPLAY_WIDTH};
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, Rgb, RgbImage};

#[derive(Debug, Clone)]
pub struct DialView {
    pub label: String,
    pub volume: u8,
    pub muted: bool,
    pub color: [u8; 3],
    pub assigned: bool,
}

pub fn render_jpeg(
    model: DeviceModel,
    page: usize,
    pages: usize,
    dials: &[DialView],
) -> Result<Vec<u8>, String> {
    let mut image = RgbImage::from_pixel(DISPLAY_WIDTH, DISPLAY_HEIGHT, Rgb([18, 19, 22]));
    fill_rect(&mut image, 0, 0, DISPLAY_WIDTH, 46, [28, 30, 34]);
    let header = format!(
        "{}   {}/{}",
        model.label().to_ascii_uppercase(),
        page + 1,
        pages.max(1)
    );
    draw_text(&mut image, 24, 16, &header, 2, [232, 226, 216]);

    let columns = 4u32;
    let col_w = DISPLAY_WIDTH / columns;
    for index in 0..4 {
        let x = index * col_w;
        let view = dials.get(index as usize);
        let stripe = view.map(|d| d.color).unwrap_or([40, 42, 46]);
        fill_rect(&mut image, x + 16, 70, col_w - 32, 8, stripe);

        let (label, volume, muted, assigned) = match view {
            Some(view) => (
                view.label.to_ascii_uppercase(),
                view.volume,
                view.muted,
                view.assigned,
            ),
            None => ("EMPTY".into(), 0, false, false),
        };
        let label = clip_chars(&label, 10);
        draw_text(&mut image, x + 24, 100, &label, 3, [232, 226, 216]);

        let number = if muted {
            "MUTE".to_string()
        } else if !assigned {
            "--".to_string()
        } else {
            format!("{volume:>3}")
        };
        let num_color = if muted {
            [212, 112, 96]
        } else if assigned {
            [244, 236, 220]
        } else {
            [120, 124, 130]
        };
        draw_text(&mut image, x + 28, 180, &number, 8, num_color);

        let bar_x = x + 24;
        let bar_w = col_w - 48;
        let bar_y = 360u32;
        fill_rect(&mut image, bar_x, bar_y, bar_w, 18, [42, 44, 48]);
        if assigned && !muted {
            let filled = (u32::from(volume) * bar_w) / 100;
            fill_rect(&mut image, bar_x, bar_y, filled, 18, stripe);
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
            },
            DialView {
                label: "Chat".into(),
                volume: 0,
                muted: true,
                color: [110, 168, 160],
                assigned: true,
            },
            DialView {
                label: "Empty".into(),
                volume: 40,
                muted: false,
                color: [60, 64, 70],
                assigned: false,
            },
        ];
        let jpeg = render_jpeg(DeviceModel::MixCreate, 0, 2, &dials).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]), "missing jpeg SOI");
        assert!(jpeg.len() > 1000);
        assert!(glyph(' ').iter().all(|row| *row == 0));
        assert!(glyph('8').iter().any(|row| *row != 0));
    }
}
