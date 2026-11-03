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
    /// Track line for Now Playing. Empty or "Nothing playing" keeps the bar
    /// and shows the idle caption. Ignored by the other layouts.
    pub now_playing: &'a str,
    /// Horizontal marquee shift for a title that does not fit. Zero holds still.
    pub scroll_px: u32,
}

/// Banner art is one column wide and runs from under the color bar to the
/// name strip. Existing pictures are cover-cropped to this exact size.
pub const BANNER_WIDTH: u32 = DISPLAY_WIDTH / 4;
pub const BANNER_HEIGHT: u32 = 384;

/// Now Playing art is a square the same width as that dial's color bar.
/// The bar is inset 24px from each side of the 200px column, so this is 152.
pub const NP_SQUARE: u32 = (DISPLAY_WIDTH / 4) - 48;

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
            scroll_px: 0,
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
            // The picture fills the column under a thin color bar. Name and
            // volume sit in a strip along the bottom edge.
            if let Some(art) = art.as_ref() {
                blit_cover(&mut image, x, BANNER_BAR_H, col_w, BANNER_HEIGHT, art);
            } else if let Some(icon) = icon.as_ref() {
                blit_fitted(
                    &mut image,
                    x,
                    BANNER_BAR_H,
                    col_w,
                    BANNER_HEIGHT,
                    icon,
                    true,
                );
            }
            fill_rect(&mut image, x, 0, col_w, BANNER_BAR_H, stripe);
            fill_rect(
                &mut image,
                x,
                BANNER_STRIP_Y,
                col_w,
                BANNER_STRIP_H,
                [22, 24, 30],
            );
            draw_text_centered(
                &mut image,
                x,
                col_w,
                BANNER_STRIP_Y + 10,
                &label,
                3,
                [236, 236, 236],
            );
            draw_text_centered(
                &mut image,
                x,
                col_w,
                BANNER_STRIP_Y + 36,
                &number,
                6,
                num_color,
            );
        } else {
            // Now Playing, top to bottom: color bar, large icon, name,
            // volume, then the song bar and the level meters.
            let art_x = x + NP_BAR_INSET;
            fill_rect(&mut image, art_x, NP_COLOR_Y, NP_SQUARE, NP_COLOR_H, stripe);
            if let Some(icon) = icon.as_ref() {
                draw_dial_square(&mut image, art_x, NP_ICON_TOP, icon);
            } else {
                draw_icon_placeholder(&mut image, art_x, NP_ICON_TOP, NP_SQUARE);
            }
            draw_text_centered(
                &mut image,
                x,
                col_w,
                NP_NAME_Y,
                &label,
                NP_NAME_SCALE,
                [236, 236, 236],
            );
            draw_text_centered(
                &mut image,
                x,
                col_w,
                NP_VOL_Y,
                &number,
                NP_VOL_SCALE,
                num_color,
            );

            let bar_x = x + NP_BAR_INSET;
            let bar_w = NP_SQUARE;
            fill_rect(
                &mut image,
                bar_x,
                NP_METER_Y,
                bar_w,
                NP_METER_H,
                [42, 44, 48],
            );
            if assigned && !muted {
                let filled = (u32::from(volume) * bar_w) / 100;
                fill_rect(&mut image, bar_x, NP_METER_Y, filled, NP_METER_H, stripe);
            }
        }
    }

    if scene.layout == crate::config::ScreenLayout::NowPlaying {
        draw_now_playing_bar(&mut image, scene.now_playing, scene.scroll_px);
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

const BANNER_BAR_H: u32 = 8;
const BANNER_STRIP_Y: u32 = BANNER_BAR_H + BANNER_HEIGHT;
const BANNER_STRIP_H: u32 = DISPLAY_HEIGHT - BANNER_STRIP_Y;

/// Now Playing column. The square matches the color bar. Volume digits and
/// the meters give up a little height so the square can stay full size.
const NP_BAR_INSET: u32 = 24;
const NP_COLOR_Y: u32 = 6;
const NP_COLOR_H: u32 = 8;
const NP_ICON_TOP: u32 = NP_COLOR_Y + NP_COLOR_H + 8;
const NP_NAME_Y: u32 = NP_ICON_TOP + NP_SQUARE + 8;
const NP_NAME_SCALE: u32 = 3;
const NP_VOL_SCALE: u32 = 6;
const NP_VOL_Y: u32 = NP_NAME_Y + 7 * NP_NAME_SCALE + 6;
const NP_METER_H: u32 = 22;
const NP_METER_Y: u32 = DISPLAY_HEIGHT - 4 - NP_METER_H;

/// Song strip. Same rectangle when idle and when a track is playing.
/// It runs from just under the volume numbers to just above the meters.
const NOW_BAR_Y: u32 = NP_VOL_Y + 7 * NP_VOL_SCALE + 6;
const NOW_BAR_H: u32 = NP_METER_Y - 8 - NOW_BAR_Y;
const NOW_BAR_FILL: [u8; 3] = [46, 54, 70];
const NP_TEXT_X: u32 = 64;
const NP_TEXT_SCALE: u32 = 4;
const NP_TEXT_RIGHT: u32 = 12;

/// Pause, then crawl. A full JPEG cannot be sent at a film frame rate, so the
/// title steps 6px at a time, which is 24px per second at four frames a second.
pub const MARQUEE_PAUSE_START_MS: u64 = 2_000;
pub const MARQUEE_PAUSE_END_MS: u64 = 800;
pub const MARQUEE_SPEED_PX_PER_SEC: u32 = 24;
pub const MARQUEE_STEP_PX: u32 = 6;
pub const MARQUEE_GAP_PX: u32 = 48;

fn now_playing_view_px() -> u32 {
    DISPLAY_WIDTH.saturating_sub(NP_TEXT_X + NP_TEXT_RIGHT)
}

fn marquee_text_px(text: &str) -> u32 {
    text.chars().count() as u32 * 6 * NP_TEXT_SCALE
}

/// Shift for the song line. Text that fits the bar returns 0 for any time.
pub fn marquee_offset(elapsed_ms: u64, line: &str) -> u32 {
    let idle = crate::now_playing::media_line(line).is_none();
    let text = if idle {
        "Nothing playing".to_string()
    } else {
        panel_text(line)
    };
    let text_px = marquee_text_px(&text);
    let view = now_playing_view_px();
    if text_px <= view || MARQUEE_SPEED_PX_PER_SEC == 0 {
        return 0;
    }
    let travel = text_px - view;
    let wrap = text_px + MARQUEE_GAP_PX;
    let speed = u64::from(MARQUEE_SPEED_PX_PER_SEC);
    let ms_to_end = (u64::from(travel) * 1000).div_ceil(speed);
    let ms_rest = (u64::from(wrap.saturating_sub(travel)) * 1000).div_ceil(speed.max(1));
    let cycle = MARQUEE_PAUSE_START_MS + ms_to_end + MARQUEE_PAUSE_END_MS + ms_rest;
    let t = elapsed_ms % cycle.max(1);
    let raw = if t < MARQUEE_PAUSE_START_MS {
        0
    } else {
        let t = t - MARQUEE_PAUSE_START_MS;
        if t < ms_to_end {
            ((t * speed) / 1000) as u32
        } else {
            let t = t - ms_to_end;
            if t < MARQUEE_PAUSE_END_MS {
                travel
            } else {
                let t = t - MARQUEE_PAUSE_END_MS;
                travel.saturating_add(((t * speed) / 1000) as u32)
            }
        }
    };
    if raw == 0 || raw == travel {
        raw
    } else {
        (raw / MARQUEE_STEP_PX) * MARQUEE_STEP_PX
    }
}

fn draw_now_playing_bar(image: &mut RgbImage, line: &str, scroll_px: u32) {
    fill_rect(image, 0, NOW_BAR_Y, DISPLAY_WIDTH, NOW_BAR_H, NOW_BAR_FILL);
    fill_rect(image, 0, NOW_BAR_Y, DISPLAY_WIDTH, 3, [168, 176, 190]);
    let idle = crate::now_playing::media_line(line).is_none();
    let text_color = if idle {
        [132, 140, 154]
    } else {
        [244, 244, 244]
    };
    let note_color = if idle {
        [110, 118, 132]
    } else {
        [214, 220, 230]
    };
    let note_scale = 2u32;
    let note_h = NOTE_H * note_scale;
    let text = if idle {
        "Nothing playing".to_string()
    } else {
        panel_text(line)
    };
    let text_h = 7 * NP_TEXT_SCALE;
    let text_y = NOW_BAR_Y + NOW_BAR_H.saturating_sub(text_h) / 2;
    let note_y = NOW_BAR_Y + NOW_BAR_H.saturating_sub(note_h) / 2;
    let note_x = 28u32;
    draw_text_clipped(
        image,
        NP_TEXT_X as i32 - scroll_px as i32,
        text_y as i32,
        &text,
        NP_TEXT_SCALE,
        text_color,
        NP_TEXT_X as i32,
        DISPLAY_WIDTH as i32,
        NOW_BAR_Y as i32,
        (NOW_BAR_Y + NOW_BAR_H) as i32,
    );
    let text_px = marquee_text_px(&text);
    if text_px > now_playing_view_px() {
        let repeat_x = NP_TEXT_X as i32 - scroll_px as i32 + text_px as i32 + MARQUEE_GAP_PX as i32;
        draw_text_clipped(
            image,
            repeat_x,
            text_y as i32,
            &text,
            NP_TEXT_SCALE,
            text_color,
            NP_TEXT_X as i32,
            DISPLAY_WIDTH as i32,
            NOW_BAR_Y as i32,
            (NOW_BAR_Y + NOW_BAR_H) as i32,
        );
    }
    draw_note(image, note_x, note_y, note_scale, note_color);
}

const NOTE_H: u32 = 13;

/// Eighth note, 9 wide. Each row is nine 0/1 pixels, left to right.
fn draw_note(image: &mut RgbImage, x: u32, y: u32, scale: u32, color: [u8; 3]) {
    const ROWS: [[u8; 9]; 13] = [
        [0, 0, 0, 1, 1, 1, 1, 0, 0],
        [0, 0, 0, 1, 1, 1, 1, 1, 0],
        [0, 0, 0, 1, 1, 0, 1, 1, 0],
        [0, 0, 0, 1, 1, 0, 0, 0, 0],
        [0, 0, 0, 1, 1, 0, 0, 0, 0],
        [0, 0, 0, 1, 1, 0, 0, 0, 0],
        [0, 0, 0, 1, 1, 0, 0, 0, 0],
        [0, 0, 1, 1, 1, 0, 0, 0, 0],
        [0, 1, 1, 0, 1, 1, 0, 0, 0],
        [1, 1, 0, 0, 0, 1, 1, 0, 0],
        [1, 1, 0, 0, 0, 1, 1, 0, 0],
        [0, 1, 1, 0, 1, 1, 0, 0, 0],
        [0, 0, 1, 1, 1, 0, 0, 0, 0],
    ];
    let scale = scale.max(1);
    for (row, bits) in ROWS.iter().enumerate() {
        for (col, bit) in bits.iter().enumerate() {
            if *bit == 0 {
                continue;
            }
            fill_rect(
                image,
                x + col as u32 * scale,
                y + row as u32 * scale,
                scale,
                scale,
                color,
            );
        }
    }
}

fn blit_cover(image: &mut RgbImage, x: u32, y: u32, box_w: u32, box_h: u32, sprite: &Sprite) {
    if sprite.width == 0 || sprite.height == 0 || box_w == 0 || box_h == 0 {
        return;
    }
    let scale = (box_w as f32 / sprite.width as f32).max(box_h as f32 / sprite.height as f32);
    let drawn_w = (sprite.width as f32 * scale).ceil().max(box_w as f32);
    let drawn_h = (sprite.height as f32 * scale).ceil().max(box_h as f32);
    let x0 = (drawn_w - box_w as f32) / 2.0;
    let y0 = (drawn_h - box_h as f32) / 2.0;
    let (width, height) = image.dimensions();
    for row in 0..box_h {
        for col in 0..box_w {
            let src_x = ((col as f32 + x0) / scale) as u32;
            let src_y = ((row as f32 + y0) / scale) as u32;
            let src_x = src_x.min(sprite.width - 1);
            let src_y = src_y.min(sprite.height - 1);
            let i = ((src_y * sprite.width + src_x) * 4) as usize;
            let alpha = sprite.rgba.get(i + 3).copied().unwrap_or(0);
            if alpha < 128 {
                continue;
            }
            let dest_px = x + col;
            let dest_py = y + row;
            if dest_px >= width || dest_py >= height {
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

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn text_width(text: &str, scale: u32) -> u32 {
    let text = panel_text(text);
    text.chars().count() as u32 * 6 * scale.max(1)
}

/// Turn titles into text this panel can draw. Fancy dashes, quotes, and the
/// ellipsis become ASCII. Trademark marks, emoji, and anything else without
/// a glyph are dropped instead of drawn as a box. Scrolling would repaint the
/// whole panel every frame, so a long line is cut with `...`.
pub fn panel_text(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '\u{feff}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{00ad}'
            )
        {
            continue;
        }
        for piece in fold_char(ch).chars() {
            if glyph(piece).is_some() {
                out.push(piece);
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Shorten a line so it fits the panel. Long titles are cut, not scrolled,
/// so the screen is not redrawn just to animate text.
pub fn fit_text(text: &str, max_chars: usize) -> String {
    let text = panel_text(text);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text;
    }
    if max_chars <= 3 {
        return chars.into_iter().take(max_chars).collect();
    }
    let mut shortened: String = chars.into_iter().take(max_chars - 3).collect();
    shortened.push_str("...");
    shortened
}

fn fold_char(ch: char) -> String {
    match ch {
        '–' | '—' | '―' | '−' | '‐' | '‑' | '•' | '·' | '∙' | '‧' | '⋅' => {
            "-".to_string()
        }
        '‘' | '’' | '‚' | '‛' | '′' => "'".to_string(),
        '“' | '”' | '„' | '‟' | '″' => "\"".to_string(),
        '…' => "...".to_string(),
        '\u{00a0}' | '\u{202f}' | '\u{2007}' | '\u{2009}' | '\u{200a}' => " ".to_string(),
        '™' | '®' | '©' | '℠' => String::new(),
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' => "A".to_string(),
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a".to_string(),
        'Ç' | 'Ć' | 'Č' => "C".to_string(),
        'ç' | 'ć' | 'č' => "c".to_string(),
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' => "E".to_string(),
        'è' | 'é' | 'ê' | 'ë' | 'ē' => "e".to_string(),
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' => "I".to_string(),
        'ì' | 'í' | 'î' | 'ï' | 'ī' => "i".to_string(),
        'Ñ' | 'Ń' => "N".to_string(),
        'ñ' | 'ń' => "n".to_string(),
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' => "O".to_string(),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => "o".to_string(),
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' => "U".to_string(),
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => "u".to_string(),
        'Ý' | 'Ÿ' => "Y".to_string(),
        'ý' | 'ÿ' => "y".to_string(),
        'Æ' => "AE".to_string(),
        'æ' => "ae".to_string(),
        'Œ' => "OE".to_string(),
        'œ' => "oe".to_string(),
        'ß' => "ss".to_string(),
        other => other.to_string(),
    }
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

/// Flat square with a small dot, used until the user picks an image.
fn draw_icon_placeholder(image: &mut RgbImage, x: u32, y: u32, size: u32) {
    let fill = [32, 34, 40];
    let edge = [58, 62, 72];
    fill_rect(image, x, y, size, size, fill);
    fill_rect(image, x, y, size, 2, edge);
    fill_rect(image, x, y + size.saturating_sub(2), size, 2, edge);
    fill_rect(image, x, y, 2, size, edge);
    fill_rect(image, x + size.saturating_sub(2), y, 2, size, edge);
    let cx = x + size / 2;
    let cy = y + size / 2;
    let radius = (size / 10).max(4);
    let (width, height) = image.dimensions();
    let r2 = (radius as i32) * (radius as i32);
    for row in cy.saturating_sub(radius)..cy.saturating_add(radius).min(height) {
        for col in cx.saturating_sub(radius)..cx.saturating_add(radius).min(width) {
            let dx = col as i32 - cx as i32;
            let dy = row as i32 - cy as i32;
            if dx * dx + dy * dy <= r2 {
                image.put_pixel(col, row, Rgb([90, 96, 108]));
            }
        }
    }
}

/// Pixel art (32×32 and smaller) stays blocky and is centered in the square.
/// A larger picture is cropped to fill the square with smooth scaling.
fn draw_dial_square(image: &mut RgbImage, x: u32, y: u32, sprite: &Sprite) {
    let longest = sprite.width.max(sprite.height);
    if longest <= 32 {
        let scale = (NP_SQUARE / sprite.width.max(1))
            .min(NP_SQUARE / sprite.height.max(1))
            .max(1);
        let drawn_w = sprite.width * scale;
        let drawn_h = sprite.height * scale;
        let dest_x = x + NP_SQUARE.saturating_sub(drawn_w) / 2;
        let dest_y = y + NP_SQUARE.saturating_sub(drawn_h) / 2;
        blit_sprite(image, dest_x, dest_y, sprite, scale);
        return;
    }
    let rgba = image::RgbaImage::from_raw(sprite.width, sprite.height, sprite.rgba.clone());
    let Some(rgba) = rgba else {
        return;
    };
    let covered = cover_crop(&image::DynamicImage::ImageRgba8(rgba), NP_SQUARE, NP_SQUARE);
    blit_rgb(image, x, y, &covered);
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

fn draw_text_clipped(
    image: &mut RgbImage,
    x: i32,
    y: i32,
    text: &str,
    scale: u32,
    color: [u8; 3],
    clip_x0: i32,
    clip_x1: i32,
    clip_y0: i32,
    clip_y1: i32,
) {
    let text = panel_text(text);
    let scale_i = scale.max(1) as i32;
    let (width, height) = image.dimensions();
    let mut cursor = x;
    for ch in text.chars() {
        let Some(glyph) = glyph(ch) else {
            continue;
        };
        for row in 0..7 {
            let bits = glyph[row as usize];
            for col in 0..5 {
                if bits & (1 << (4 - col)) == 0 {
                    continue;
                }
                let origin_x = cursor + col as i32 * scale_i;
                let origin_y = y + row as i32 * scale_i;
                for dy in 0..scale_i {
                    for dx in 0..scale_i {
                        let px = origin_x + dx;
                        let py = origin_y + dy;
                        if px < clip_x0 || px >= clip_x1 || py < clip_y0 || py >= clip_y1 {
                            continue;
                        }
                        if px < 0 || py < 0 || px as u32 >= width || py as u32 >= height {
                            continue;
                        }
                        image.put_pixel(px as u32, py as u32, Rgb(color));
                    }
                }
            }
        }
        cursor += 6 * scale_i;
    }
}

fn draw_text(image: &mut RgbImage, x: u32, y: u32, text: &str, scale: u32, color: [u8; 3]) {
    let mut cursor = x;
    let scale = scale.max(1);
    let text = panel_text(text);
    for ch in text.chars() {
        let Some(glyph) = glyph(ch) else {
            continue;
        };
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

fn glyph(ch: char) -> Option<[u8; 7]> {
    let rows = match ch.to_ascii_uppercase() {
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
        '.' => [0, 0, 0, 0, 0, 0, 0b00110],
        '\'' => [0b00100, 0b00100, 0b00100, 0, 0, 0, 0],
        '"' => [0b01010, 0b01010, 0b01010, 0, 0, 0, 0],
        ',' => [0, 0, 0, 0, 0, 0b00100, 0b01000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        '?' => [0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0, 0b00100],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        ':' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0],
        '+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        _ => return None,
    };
    Some(rows)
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
                icon: Some(Sprite {
                    width: 2,
                    height: 2,
                    rgba: vec![20, 220, 40, 255, 20, 220, 40, 255, 20, 220, 40, 255, 20, 220, 40, 255],
                }),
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
            decoded.pixels().any(|pixel| {
                pixel[1] > 180 && pixel[1] > pixel[0] + 40 && pixel[1] > pixel[2] + 40
            }),
            "a picked image's pixels should survive jpeg"
        );
        let plain = render_jpeg(
            DeviceModel::Mix,
            0,
            1,
            &[DialView {
                label: "Empty".into(),
                volume: 10,
                muted: false,
                color: [208, 138, 58],
                assigned: true,
                icon: None,
                banner: None,
            }],
        )
        .unwrap();
        let plain_px = image::load_from_memory(&plain).unwrap().to_rgb8();
        let mark = plain_px.get_pixel(24 + NP_SQUARE / 2, NP_ICON_TOP + NP_SQUARE / 2);
        assert!(
            mark[0] > 70 && (mark[0] as i16 - mark[2] as i16).abs() < 30,
            "an empty dial draws a neutral placeholder, pixel was {mark:?}"
        );
        assert!(glyph(' ').unwrap().iter().all(|row| *row == 0));
        assert!(glyph('8').unwrap().iter().any(|row| *row != 0));
        assert!(glyph('\u{2122}').is_none());
        assert_eq!(panel_text("A\u{2014}B\u{2122} \n"), "A-B");
        let vol_bottom = NP_VOL_Y + 7 * NP_VOL_SCALE;
        assert!(
            NOW_BAR_Y >= vol_bottom && NOW_BAR_Y - vol_bottom <= 12,
            "song bar should sit just under the volume numbers"
        );
        assert!(
            NP_METER_Y >= NOW_BAR_Y + NOW_BAR_H && NP_METER_Y - (NOW_BAR_Y + NOW_BAR_H) <= 16,
            "level meters sit under the song bar without covering it"
        );
        assert_eq!(NP_SQUARE, 152, "square matches the 152px color bar");
        assert_eq!(NP_ICON_TOP - (NP_COLOR_Y + NP_COLOR_H), 8);
        assert_eq!(NP_NAME_Y - (NP_ICON_TOP + NP_SQUARE), 8);
        assert!(NOW_BAR_Y + NOW_BAR_H <= NP_METER_Y);
        assert!(NP_METER_Y + NP_METER_H <= DISPLAY_HEIGHT);
        let idle = render_scene(
            DeviceModel::Mix,
            &Scene {
                layout: crate::config::ScreenLayout::NowPlaying,
                page: 0,
                pages: 1,
                dials: &dials,
                background: None,
                now_playing: "Nothing playing",
                scroll_px: 0,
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
                scroll_px: 0,
            },
        )
        .unwrap();
        let idle_px = image::load_from_memory(&idle).unwrap().to_rgb8();
        let playing_px = image::load_from_memory(&playing).unwrap().to_rgb8();
        let idle_bar = idle_px.get_pixel(6, NOW_BAR_Y + 10);
        let playing_bar = playing_px.get_pixel(6, NOW_BAR_Y + 10);
        let idle_sum = u16::from(idle_bar[0]) + u16::from(idle_bar[1]) + u16::from(idle_bar[2]);
        let playing_sum =
            u16::from(playing_bar[0]) + u16::from(playing_bar[1]) + u16::from(playing_bar[2]);
        assert!(
            idle_sum > 90 && playing_sum > 90,
            "the song bar stays up when nothing is playing ({idle_bar:?}) and while a track plays ({playing_bar:?})"
        );
        assert!(
            idle_sum.abs_diff(playing_sum) < 40,
            "idle and playing use the same bar ({idle_bar:?} vs {playing_bar:?})"
        );
        let idle_meter = idle_px.get_pixel(40, NP_METER_Y + 4);
        let playing_meter = playing_px.get_pixel(40, NP_METER_Y + 4);
        assert!(
            idle_meter[0] > 140 && playing_meter[0] > 140,
            "level meters stay put under the song bar ({idle_meter:?}, {playing_meter:?})"
        );
        let changed = idle_px
            .pixels()
            .zip(playing_px.pixels())
            .skip((NOW_BAR_Y as usize) * DISPLAY_WIDTH as usize)
            .take((NOW_BAR_H as usize) * DISPLAY_WIDTH as usize)
            .filter(|(idle_pixel, playing_pixel)| idle_pixel != playing_pixel)
            .count();
        assert!(
            changed > 30,
            "the caption should change inside the same bar, changed pixels {changed}"
        );
        assert_eq!(marquee_offset(0, "Adele - Hello"), 0);
        assert_eq!(marquee_offset(9_000, "Adele - Hello"), 0);
        let long = "THE GOOD HUSBANDS - COLLIDED WITH A VERY LONG SUBTITLE";
        assert_eq!(marquee_offset(0, long), 0);
        assert_eq!(marquee_offset(MARQUEE_PAUSE_START_MS - 1, long), 0);
        let moving = marquee_offset(MARQUEE_PAUSE_START_MS + 400, long);
        assert!(
            moving >= MARQUEE_STEP_PX,
            "scroll should start after the pause, got {moving}"
        );
        assert_eq!(fit_text("short", 10), "short");
        assert_eq!(fit_text("abcdefghij", 6), "abc...");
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

    #[test]
    fn banner_art_fills_the_column_above_the_bottom_strip() {
        let mut rgba = Vec::new();
        for _ in 0..(8 * 4) {
            rgba.extend_from_slice(&[20, 220, 40, 255]);
        }
        let art = Sprite {
            width: 8,
            height: 4,
            rgba,
        };
        let dials = vec![DialView {
            label: "Game".into(),
            volume: 70,
            muted: false,
            color: [208, 138, 58],
            assigned: true,
            icon: None,
            banner: Some(art),
        }];
        let jpeg = render_scene(
            DeviceModel::Mix,
            &Scene {
                layout: crate::config::ScreenLayout::Banner,
                page: 0,
                pages: 1,
                dials: &dials,
                background: None,
                now_playing: "",
                scroll_px: 0,
            },
        )
        .unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(BANNER_WIDTH, 200);
        assert_eq!(BANNER_HEIGHT, 384);
        assert_eq!(BANNER_STRIP_Y, 392);
        let high = decoded.get_pixel(100, 40);
        let low = decoded.get_pixel(100, 360);
        assert!(
            high[1] > 150 && low[1] > 150,
            "banner art should fill from under the color bar to the bottom strip ({high:?}, {low:?})"
        );
        let strip = decoded.get_pixel(20, 450);
        assert!(
            strip[1] < 80,
            "name strip covers the bottom, pixel was {strip:?}"
        );
        let bar = decoded.get_pixel(100, 3);
        assert!(
            bar[0] > bar[1] && bar[0] > 120,
            "color bar stays on top of the picture ({bar:?})"
        );
    }
}
