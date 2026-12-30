//! Assignment window. The process also owns the USB thread; hiding the
//! window does not stop the mixer.

use crate::audio::LiveSession;
use crate::config::{self, SlotTarget};
use crate::display::{self, DialView};
use crate::engine::Engine;
use crate::protocol::{ButtonId, ButtonState, DeviceModel, DialId, InputEvent};
use crate::usb::{self, ConnectedDevice, UsbEvent, UsbHandle};
use eframe::egui::{
    self, Align, Color32, ColorImage, ComboBox, FontId, Frame, Layout, Margin, RichText, Rounding,
    ScrollArea, Sense, Slider, Stroke, TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mixer,
    Settings,
}

pub struct BeacnApp {
    engine: Engine,
    usb: UsbHandle,
    demo: bool,
    last_sync: Instant,
    last_frame: Instant,
    dirty: bool,
    quit: bool,
    tab: Tab,
    editing: Option<usize>,
    paste_path: bool,
    icon_drafts: HashMap<usize, String>,
    textures: HashMap<String, TextureHandle>,
    measured_sim: f32,
    measured_header: f32,
    content_w: f32,
    content_h: f32,
    compact: bool,
    chip_overflow: Option<usize>,
    now_line: String,
    last_now_playing: Instant,
    marquee_anchor: Instant,
    marquee_offset: u32,
    #[cfg(windows)]
    tray: Option<WindowsTray>,
}

#[cfg(windows)]
struct WindowsTray {
    _icon: tray_icon::TrayIcon,
    show_id: tray_icon::menu::MenuId,
    quit_id: tray_icon::menu::MenuId,
}

pub fn run(app: BeacnApp) -> eframe::Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1120.0, 780.0])
        .with_min_inner_size([420.0, 300.0])
        .with_title("Beacn Lite")
        .with_icon(app_icon());
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Beacn Lite",
        options,
        Box::new(|cc| {
            apply_style(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}

impl BeacnApp {
    pub fn new(engine: Engine, usb: UsbHandle, demo: bool) -> Self {
        Self {
            engine,
            usb,
            demo,
            last_sync: Instant::now() - Duration::from_secs(10),
            last_frame: Instant::now() - Duration::from_secs(10),
            dirty: true,
            quit: false,
            tab: Tab::Mixer,
            editing: None,
            paste_path: false,
            icon_drafts: HashMap::new(),
            textures: HashMap::new(),
            measured_sim: 118.0,
            measured_header: 84.0,
            content_w: 1088.0,
            content_h: 680.0,
            compact: false,
            chip_overflow: None,
            now_line: String::new(),
            last_now_playing: Instant::now() - Duration::from_secs(10),
            marquee_anchor: Instant::now(),
            marquee_offset: 0,
            #[cfg(windows)]
            tray: None,
        }
    }
}

impl eframe::App for BeacnApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Windows reports a light system theme even while this window stays dark.
        // Re-apply every frame so egui cannot swap in its light text colors.
        apply_style(ctx);
        self.pump_usb();
        if self.last_sync.elapsed() >= Duration::from_secs(1) {
            self.engine.sync_sessions();
            self.last_sync = Instant::now();
        }
        self.refresh_now_playing();
        self.tick_marquee();
        self.publish_device();
        #[cfg(windows)]
        self.pump_tray(ctx);

        if ctx.input(|input| input.viewport().close_requested()) {
            if self.tray_hides_instead_of_quitting() && !self.quit {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        let screen = ctx.screen_rect();
        let margin = if self.compact { SPACE_8 } else { SPACE_16 };
        self.content_w = (screen.width() - margin * 2.0).max(1.0);
        self.content_h = (screen.height() - self.measured_header - margin * 2.0).max(1.0);
        self.compact = wants_compact(self.content_w, self.content_h);
        let margin = if self.compact { SPACE_8 } else { SPACE_16 };

        let header = egui::TopBottomPanel::top("header")
            .frame(
                Frame::none()
                    .fill(HEADER)
                    .inner_margin(Margin::symmetric(margin, if self.compact { SPACE_8 } else { SPACE_12 })),
            )
            .show(ctx, |ui| {
                self.header(ui);
            });
        self.measured_header = header.response.rect.height();

        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG).inner_margin(Margin::same(margin)))
            .show(ctx, |ui| {
                self.content_w = ui.available_width();
                self.content_h = ui.available_height();
                self.compact = wants_compact(self.content_w, self.content_h);
                if !self.compact {
                    self.notices(ui);
                }
                match self.tab {
                    Tab::Mixer => {
                        let viewport_h = ui.available_height();
                        if self.compact {
                            self.mixer(ui, viewport_h);
                        } else {
                            let demo_reserve = if self.demo {
                                self.measured_sim + 12.0
                            } else {
                                0.0
                            };
                            ScrollArea::vertical().show(ui, |ui| {
                                self.mixer(ui, (viewport_h - demo_reserve).max(160.0));
                                if self.demo {
                                    ui.add_space(12.0);
                                    let sim = self.simulator(ui);
                                    if sim > 1.0 {
                                        self.measured_sim = sim;
                                    }
                                }
                            });
                        }
                    }
                    Tab::Settings => {
                        ScrollArea::vertical().show(ui, |ui| {
                            self.settings(ui);
                        });
                    }
                }
            });

        self.edit_window(ctx);
        self.chip_overflow_window(ctx);

        let interval = if self.engine.device.is_some() {
            40
        } else {
            200
        };
        ctx.request_repaint_after(Duration::from_millis(interval));
        if self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.usb.shutdown();
    }
}

impl BeacnApp {
    fn tray_hides_instead_of_quitting(&self) -> bool {
        #[cfg(windows)]
        {
            self.tray.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn pump_usb(&mut self) {
        while let Ok(event) = self.usb.events.try_recv() {
            match event {
                UsbEvent::Connected(device) => {
                    log::info!(
                        "connected {} serial {} firmware {}",
                        device.model,
                        device.serial,
                        device.firmware
                    );
                    self.engine.link_note = None;
                    self.engine.attach_device(device);
                    self.dirty = true;
                    self.last_sync = Instant::now() - Duration::from_secs(10);
                }
                UsbEvent::Disconnected { reason } => {
                    log::info!("disconnected: {reason}");
                    self.engine.detach_device();
                    self.engine.link_note = Some(reason);
                    self.dirty = true;
                }
                UsbEvent::Inputs(events) => {
                    self.engine.handle_inputs(&events);
                    self.dirty = true;
                }
            }
        }
    }

    fn refresh_now_playing(&mut self) {
        if self.engine.config.settings.screen_layout != config::ScreenLayout::NowPlaying {
            return;
        }
        if self.last_now_playing.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_now_playing = Instant::now();
        match crate::now_playing::playing_line() {
            Ok(line) => {
                if line != self.now_line {
                    self.now_line = line;
                    self.marquee_anchor = Instant::now();
                    self.marquee_offset = 0;
                    self.dirty = true;
                }
            }
            Err(err) => log::debug!("media session: {err}"),
        }
    }

    fn tick_marquee(&mut self) {
        if self.engine.config.settings.screen_layout != config::ScreenLayout::NowPlaying {
            return;
        }
        let offset = display::marquee_offset(
            self.marquee_anchor.elapsed().as_millis() as u64,
            &self.now_line,
        );
        if offset != self.marquee_offset {
            self.marquee_offset = offset;
            self.dirty = true;
        }
    }

    fn publish_device(&mut self) {
        if self.demo || self.engine.device.is_none() || !self.dirty {
            return;
        }
        if self.last_frame.elapsed() < Duration::from_millis(120) {
            return;
        }
        let leds = self.engine.led_colors();
        let settings = self.engine.config.settings.clone();
        let page = self.engine.page;
        let pages = self.engine.page_count();
        let model = self.engine.model;
        let views = dial_views(&self.engine, settings.screen_layout);
        let background = load_background(&settings.big_picture_path);
        let now_playing = if settings.screen_layout == config::ScreenLayout::NowPlaying {
            let trimmed = self.now_line.trim();
            if trimmed.is_empty() {
                "Nothing playing".to_string()
            } else {
                trimmed.to_string()
            }
        } else {
            String::new()
        };
        let frame = display::render_scene(
            model,
            &display::Scene {
                layout: settings.screen_layout,
                page,
                pages,
                dials: &views,
                background: background.as_ref(),
                now_playing: &now_playing,
                scroll_px: self.marquee_offset,
            },
        )
        .ok();
        let mut desired = usb::lock_desired(&self.usb.desired);
        desired.leds = leds;
        desired.display_brightness = settings.display_brightness;
        desired.dim_after_secs = settings.dim_after_secs;
        desired.screen_off_after_secs = settings.screen_off_after_secs;
        if frame.is_some() {
            desired.frame = frame;
        }
        desired.generation = desired.generation.wrapping_add(1);
        drop(desired);
        self.last_frame = Instant::now();
        self.dirty = false;
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let group_w = if self.compact {
            width
        } else {
            mixer_layout(width, 400.0, 300.0).group_w
        };
        let inset = ((width - group_w) * 0.5).max(0.0);
        ui.horizontal(|ui| {
            ui.add_space(inset);
            ui.label(
                RichText::new("Beacn Lite")
                    .size(if self.compact { 16.0 } else { 22.0 })
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(8.0);
            tab_button(ui, &mut self.tab, Tab::Mixer, "Mixer");
            tab_button(ui, &mut self.tab, Tab::Settings, "Settings");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Right-to-left places the first widget on the outer edge.
                ui.add_space(inset);
                if ui
                    .add(
                        egui::Button::new(RichText::new("Quit").color(Color32::WHITE))
                            .fill(Color32::from_rgb(36, 40, 50)),
                    )
                    .clicked()
                {
                    self.quit = true;
                }
                ui.add_space(SPACE_8);
                self.status_pill(ui);
            });
        });
        if self.compact {
            if self.tab == Tab::Mixer && self.engine.page_count() > 1 {
                ui.horizontal(|ui| {
                    let page = self.engine.page;
                    let pages = self.engine.page_count();
                    if ui
                        .add_enabled(page > 0, egui::Button::new("‹"))
                        .clicked()
                    {
                        self.engine.set_page(page.saturating_sub(1));
                        self.editing = None;
                        self.dirty = true;
                    }
                    ui.label(
                        RichText::new(format!("Page {} of {}", page + 1, pages))
                            .size(12.0)
                            .color(text_secondary()),
                    );
                    if ui
                        .add_enabled(page + 1 < pages, egui::Button::new("›"))
                        .clicked()
                    {
                        self.engine.set_page(page + 1);
                        self.editing = None;
                        self.dirty = true;
                    }
                });
            }
            return;
        }
        if self.tab == Tab::Settings {
            return;
        }
        ui.add_space(SPACE_8);
        ui.horizontal(|ui| {
            ui.add_space(inset);
            let pages = self.engine.page_count();
            let page = self.engine.page;
            if pages > 1 {
                if ui
                    .add_enabled(page > 0, egui::Button::new("‹"))
                    .on_hover_text("Previous group of four dials")
                    .clicked()
                {
                    self.engine.set_page(page.saturating_sub(1));
                    self.editing = None;
                    self.dirty = true;
                }
                ui.label(
                    RichText::new(format!("Page {} of {}", page + 1, pages))
                        .size(13.0)
                        .color(text_secondary()),
                );
                if ui
                    .add_enabled(page + 1 < pages, egui::Button::new("›"))
                    .on_hover_text("Next group of four dials")
                    .clicked()
                {
                    self.engine.set_page(page + 1);
                    self.editing = None;
                    self.dirty = true;
                }
                ui.add_space(12.0);
            }
            if self.engine.device.is_none() && !self.demo {
                let mut model = self.engine.model;
                ComboBox::from_id_salt("model")
                    .selected_text(model.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut model, DeviceModel::Mix, "Beacn Mix");
                        ui.selectable_value(&mut model, DeviceModel::MixCreate, "Beacn Mix Create");
                    })
                    .response
                    .on_hover_text("Choose which saved profile to edit while the mixer is unplugged.");
                if model != self.engine.model {
                    self.engine.set_model(model);
                    self.dirty = true;
                }
            } else {
                ui.label(
                    RichText::new(self.engine.model.label())
                        .size(13.0)
                        .color(ACCENT),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(inset);
                ui.label(
                    RichText::new("Dial press mutes every app on that dial")
                        .size(12.0)
                        .color(text_muted()),
                )
                .on_hover_text(
                    "Turning a muted dial up unmutes every app on it and sets them all to the same level.",
                );
            });
        });
    }

    fn status_pill(&mut self, ui: &mut egui::Ui) {
        let (fill, dot, label, hint) = if self.demo {
            (
                Color32::from_rgb(56, 42, 24),
                ACCENT,
                "Demo mixer".to_string(),
                "Sliders and the simulator use fake apps, not the PC volume.".to_string(),
            )
        } else if let Some(device) = &self.engine.device {
            (
                Color32::from_rgb(24, 48, 36),
                Color32::from_rgb(80, 190, 120),
                format!("{} connected", device.model.label()),
                device_line(device),
            )
        } else {
            (
                Color32::from_rgb(56, 32, 30),
                Color32::from_rgb(214, 104, 88),
                "No Mix plugged in".to_string(),
                "Assignments stay saved and apply when it reconnects.".to_string(),
            )
        };
        Frame::none()
            .fill(fill)
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::symmetric(10.0, 5.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, dot);
                    ui.label(RichText::new(label).size(13.0).color(Color32::WHITE));
                });
            })
            .response
            .on_hover_text(hint);
    }

    fn notices(&mut self, ui: &mut egui::Ui) {
        if let Some(note) = self.engine.config_note.clone() {
            banner(ui, Color32::from_rgb(72, 56, 28), &note);
        }
        if let Some(err) = self.engine.audio_error.clone() {
            banner(ui, Color32::from_rgb(72, 36, 34), &err);
        }
        if self.engine.device.is_none() {
            if self.demo {
                banner(
                    ui,
                    Color32::from_rgb(48, 38, 24),
                    "Demo mixer. Fake apps only. This is not the PC volume.",
                );
            } else {
                let extra =
                    self.engine.link_note.clone().unwrap_or_else(|| {
                        "Plug the Mix in to send levels to the hardware.".into()
                    });
                banner(
                    ui,
                    Color32::from_rgb(64, 36, 34),
                    &format!(
                        "No Mix plugged in. Assignments stay saved and apply when it reconnects. {extra}"
                    ),
                );
            }
        }
    }

    fn mixer(&mut self, ui: &mut egui::Ui, viewport_h: f32) {
        let width = ui.available_width();
        if self.compact {
            self.compact_mixer(ui, width, viewport_h);
            return;
        }
        let footer_h = if self.row_has_duplicate() {
            FOOTER_H
        } else {
            0.0
        };
        let chrome = strip_chrome(footer_h);
        let layout = mixer_layout(width, viewport_h, chrome);
        let page = self.engine.page;
        let slots: Vec<_> = self.engine.slots().to_vec();
        let sessions = self.engine.sessions.clone();
        let start = page * 4;
        let visible: Vec<_> = (0..4)
            .filter(|offset| start + offset < slots.len())
            .collect();

        ui.horizontal(|ui| {
            ui.add_space(((width - layout.group_w) * 0.5).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(layout.group_w);
                ui.set_min_width(layout.group_w);
                ui.set_max_width(layout.group_w);
                egui::Grid::new("dials")
                    .num_columns(layout.columns)
                    .spacing([STRIP_GAP, STRIP_GAP])
                    .min_col_width(layout.card_w)
                    .max_col_width(layout.card_w)
                    .show(ui, |ui| {
                        for (n, offset) in visible.into_iter().enumerate() {
                            let index = start + offset;
                            ui.vertical(|ui| {
                                ui.set_width(layout.card_w);
                                ui.set_min_width(layout.card_w);
                                ui.set_max_width(layout.card_w);
                                self.channel_strip(
                                    ui,
                                    index,
                                    offset,
                                    &slots[index],
                                    &sessions,
                                    layout.card_w,
                                    layout.fader_h,
                                    footer_h,
                                );
                            });
                            if (n + 1) % layout.columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
        });
    }

    fn compact_mixer(&mut self, ui: &mut egui::Ui, width: f32, height: f32) {
        let gap = 6.0;
        let columns = 4usize;
        let card_w = ((width - gap * (columns as f32 - 1.0)) / columns as f32).max(64.0);
        let chrome = compact_chrome();
        let fader_h = (height - chrome).clamp(36.0, 720.0);
        let page = self.engine.page;
        let slots: Vec<_> = self.engine.slots().to_vec();
        let start = page * 4;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for offset in 0..4 {
                let index = start + offset;
                let Some(slot) = slots.get(index) else {
                    ui.allocate_exact_size(Vec2::new(card_w, height), Sense::hover());
                    continue;
                };
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    ui.set_min_width(card_w);
                    ui.set_max_width(card_w);
                    self.compact_strip(ui, index, offset, slot, card_w, fader_h);
                });
            }
        });
    }

    fn compact_strip(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        offset: usize,
        slot: &crate::config::Slot,
        card_w: f32,
        fader_h: f32,
    ) {
        let accent = slot_color(slot);
        let inner_w = (card_w - COMPACT_PAD * 2.0).max(48.0);
        Frame::none()
            .fill(STRIP)
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin::same(COMPACT_PAD))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 46, 58)))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let (bar, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, COMPACT_BAR_H), Sense::hover());
                ui.painter().rect_filled(bar, Rounding::same(2.0), accent);
                ui.add_space(COMPACT_GAP);

                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, COMPACT_ICON_H),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(COMPACT_ICON_H);
                        ui.set_max_height(COMPACT_ICON_H);
                        self.draw_dial_icon(ui, slot, COMPACT_ICON_H, accent);
                    },
                );
                ui.add_space(COMPACT_GAP);

                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, COMPACT_NAME_H),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(COMPACT_NAME_H);
                        ui.set_max_height(COMPACT_NAME_H);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&slot.label)
                                    .size(12.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .truncate(),
                        );
                    },
                );
                ui.add_space(COMPACT_GAP);

                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, fader_h),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(fader_h);
                        ui.set_max_height(fader_h);
                        let mut volume = slot.volume;
                        if vertical_fader(ui, &mut volume, accent, slot.muted, fader_h) {
                            self.engine.set_volume(index, volume);
                            self.dirty = true;
                        }
                    },
                );
                ui.add_space(COMPACT_GAP);

                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, COMPACT_PERCENT_H),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(COMPACT_PERCENT_H);
                        ui.set_max_height(COMPACT_PERCENT_H);
                        let readout = if slot.muted {
                            RichText::new("MUTE")
                                .size(13.0)
                                .strong()
                                .color(Color32::from_rgb(255, 196, 186))
                        } else {
                            RichText::new(format!("{}%", slot.volume))
                                .size(14.0)
                                .strong()
                                .color(Color32::WHITE)
                        };
                        ui.add(egui::Label::new(readout).wrap_mode(egui::TextWrapMode::Extend));
                    },
                );
                ui.add_space(COMPACT_GAP);

                let mute_fill = if slot.muted {
                    Color32::from_rgb(122, 48, 44)
                } else {
                    Color32::from_rgb(36, 42, 54)
                };
                let mute_label = if slot.muted { "Unmute" } else { "Mute" };
                if ui
                    .add_sized(
                        [inner_w, COMPACT_MUTE_H],
                        egui::Button::new(
                            RichText::new(mute_label).size(12.0).color(Color32::WHITE),
                        )
                        .fill(mute_fill),
                    )
                    .on_hover_text("Mute every app on this dial. A knob press does the same.")
                    .clicked()
                {
                    self.engine.set_muted(index, !slot.muted);
                    self.dirty = true;
                }
                ui.add_space(COMPACT_GAP);

                let count = slot.targets.len();
                let chip_label = match count {
                    0 => "No apps".to_string(),
                    1 => "1 app".to_string(),
                    n => format!("{n} apps"),
                };
                if ui
                    .add_sized(
                        [inner_w, COMPACT_CHIP_H],
                        egui::Button::new(
                            RichText::new(chip_label).size(11.0).color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(32, 38, 50)),
                    )
                    .on_hover_text(format!(
                        "Dial {}. Assigned apps and Add stay in Edit.",
                        offset + 1
                    ))
                    .clicked()
                {
                    self.editing = Some(index);
                    self.paste_path = false;
                }
            });
    }

    fn channel_strip(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        offset: usize,
        slot: &crate::config::Slot,
        sessions: &[LiveSession],
        card_w: f32,
        fader_h: f32,
        footer_h: f32,
    ) {
        let accent = slot_color(slot);
        let percent_size = 22.0;
        let name_size = 16.0;
        let inner_w = (card_w - SPACE_12 * 2.0).max(80.0);
        Frame::none()
            .fill(STRIP)
            .rounding(Rounding::same(14.0))
            .inner_margin(Margin::same(SPACE_12))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 46, 58)))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let (bar, _) = ui.allocate_exact_size(Vec2::new(inner_w, BAR_H), Sense::hover());
                ui.painter().rect_filled(bar, Rounding::same(3.0), accent);

                ui.add_space(SLOT_GAP);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, HEADER_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_height(HEADER_H);
                        ui.set_max_height(HEADER_H);
                        let caption = if self.engine.page_count() > 1 {
                            format!("DIAL {}  ·  SLOT {}", offset + 1, index + 1)
                        } else {
                            format!("DIAL {}", offset + 1)
                        };
                        ui.label(RichText::new(caption).size(11.0).color(text_muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("Edit")
                                .on_hover_text("Name, color, and screen image")
                                .clicked()
                            {
                                self.editing = Some(index);
                                self.paste_path = false;
                            }
                        });
                    },
                );

                ui.add_space(SLOT_GAP);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, ICON_H),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(ICON_H);
                        ui.set_max_height(ICON_H);
                        self.draw_dial_icon(ui, slot, ICON_H, accent);
                    },
                );

                ui.add_space(SLOT_GAP);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, NAME_H),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_min_height(NAME_H);
                        ui.set_max_height(NAME_H);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&slot.label)
                                    .size(name_size)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .truncate(),
                        );
                    },
                );

                ui.add_space(SLOT_GAP);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, fader_h),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_height(fader_h);
                        ui.set_max_height(fader_h);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let side = ((inner_w - 118.0) / 2.0).max(0.0);
                        ui.add_space(side);
                        let mut volume = slot.volume;
                        if vertical_fader(ui, &mut volume, accent, slot.muted, fader_h) {
                            self.engine.set_volume(index, volume);
                            self.dirty = true;
                        }
                        ui.add_space(10.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(72.0, fader_h),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_min_height(fader_h);
                                let readout = if slot.muted {
                                    RichText::new("MUTE")
                                        .size(percent_size * 0.82)
                                        .strong()
                                        .color(Color32::from_rgb(255, 196, 186))
                                } else {
                                    RichText::new(format!("{}%", slot.volume))
                                        .size(percent_size)
                                        .strong()
                                        .color(Color32::WHITE)
                                };
                                ui.add(
                                    egui::Label::new(readout).wrap_mode(egui::TextWrapMode::Extend),
                                );
                            },
                        );
                    },
                );

                ui.add_space(SLOT_GAP);
                let mute_fill = if slot.muted {
                    Color32::from_rgb(122, 48, 44)
                } else {
                    Color32::from_rgb(36, 42, 54)
                };
                let mute_label = if slot.muted { "Unmute" } else { "Mute" };
                if ui
                    .add_sized(
                        [inner_w, MUTE_H],
                        egui::Button::new(RichText::new(mute_label).color(Color32::WHITE))
                            .fill(mute_fill),
                    )
                    .on_hover_text("Mute every app on this dial. A knob press does the same.")
                    .clicked()
                {
                    self.engine.set_muted(index, !slot.muted);
                    self.dirty = true;
                }

                ui.add_space(SLOT_GAP);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, ASSIGNED_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_height(ASSIGNED_H);
                        ui.set_max_height(ASSIGNED_H);
                        ui.label(RichText::new("Assigned").size(11.0).color(text_muted()));
                    },
                );

                ui.add_space(SLOT_GAP);
                let targets = slot.targets.clone();
                let (chip_rect, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, CHIP_AREA_H), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(chip_rect)
                        .layout(Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(chip_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, CHIP_GAP);
                        if targets.is_empty() {
                            ui.label(
                                RichText::new("Nothing assigned yet")
                                    .size(12.0)
                                    .color(text_secondary()),
                            );
                        } else {
                            self.chip_rows(ui, index, &targets, sessions, inner_w, 2);
                        }
                    },
                );
                // Child layout reports only the chips it drew. Keep the reserved
                // two-row slot so the Add menu stays on the same line in every strip.
                let chip_used = ui.cursor().top();
                if chip_used < chip_rect.bottom() {
                    ui.add_space(chip_rect.bottom() - chip_used);
                }

                ui.add_space(SLOT_GAP);
                let options = addable_targets(sessions, &targets);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, ADD_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_height(ADD_H);
                        ui.set_max_height(ADD_H);
                        ComboBox::from_id_salt(("add-target", index))
                            .width(inner_w)
                            .selected_text("Add app or device")
                            .show_ui(ui, |ui| {
                                if options.is_empty() {
                                    ui.label(
                                        RichText::new("Play audio in an app to list it here.")
                                            .size(12.0)
                                            .color(text_secondary()),
                                    );
                                }
                                for option in &options {
                                    ui.horizontal(|ui| {
                                        self.draw_target_icon(ui, option, 16.0);
                                        if ui.selectable_label(false, chip_label(option)).clicked() {
                                            self.engine.add_target(index, option.clone());
                                            self.dirty = true;
                                        }
                                    });
                                }
                            })
                            .response
                            .on_hover_text(
                                "One level for every app on this dial. Apps you add later jump to it.",
                            );
                    },
                );

                if footer_h > 0.0 {
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, footer_h),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_height(footer_h);
                            ui.set_max_height(footer_h);
                            if self.engine.duplicate_target(index) {
                                ui.label(
                                    RichText::new("Also assigned on another dial")
                                        .size(11.0)
                                        .color(Color32::from_rgb(208, 160, 90)),
                                )
                                .on_hover_text("Another dial uses one of these apps.");
                            }
                        },
                    );
                }
            });
    }

    fn chip_overflow_window(&mut self, ctx: &egui::Context) {
        let Some(index) = self.chip_overflow else {
            return;
        };
        let Some(slot) = self.engine.slots().get(index).cloned() else {
            self.chip_overflow = None;
            return;
        };
        let sessions = self.engine.sessions.clone();
        let mut open = true;
        egui::Window::new(format!("{} apps", slot.label))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .default_width(280.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(SPACE_8, SPACE_8);
                for target in &slot.targets {
                    if self.target_chip(ui, index, target, &sessions, 248.0) {
                        self.dirty = true;
                    }
                }
            });
        if !open {
            self.chip_overflow = None;
        }
    }

    fn row_has_duplicate(&self) -> bool {
        let start = self.engine.page * 4;
        (0..4).any(|offset| self.engine.duplicate_target(start + offset))
    }

    fn chip_rows(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        targets: &[SlotTarget],
        sessions: &[LiveSession],
        max_w: f32,
        max_rows: usize,
    ) {
        let (shown, hidden) = visible_chips(ui, targets, max_w, max_rows);
        let mut row: Vec<SlotTarget> = Vec::new();
        let mut used = 0.0;
        let gap = 6.0;
        let more_w = 78.0;
        for target in &shown {
            let width = chip_width(ui, target, max_w);
            if !row.is_empty() && used + gap + width > max_w {
                if self.draw_chip_row(ui, index, &row, sessions, max_w) {
                    self.dirty = true;
                }
                row.clear();
                used = 0.0;
            }
            if !row.is_empty() {
                used += gap;
            }
            used += width;
            row.push(target.clone());
        }
        if hidden > 0 {
            if !row.is_empty() && used + gap + more_w > max_w {
                if self.draw_chip_row(ui, index, &row, sessions, max_w) {
                    self.dirty = true;
                }
                row.clear();
            }
            let mut dirty = false;
            ui.horizontal(|ui| {
                ui.set_max_width(max_w);
                ui.set_min_height(CHIP_ROW_H);
                ui.set_max_height(CHIP_ROW_H);
                ui.spacing_mut().item_spacing.x = gap;
                for target in &row {
                    if self.target_chip(ui, index, target, sessions, max_w) {
                        dirty = true;
                    }
                }
                if ui
                    .add_sized(
                        [more_w, CHIP_ROW_H],
                        egui::Button::new(
                            RichText::new(format!("+{hidden} more"))
                                .size(12.0)
                                .color(Color32::WHITE),
                        ),
                    )
                    .on_hover_text("Show every app on this dial")
                    .clicked()
                {
                    self.chip_overflow = Some(index);
                }
            });
            if dirty {
                self.dirty = true;
            }
        } else if self.draw_chip_row(ui, index, &row, sessions, max_w) {
            self.dirty = true;
        }
    }

    fn draw_chip_row(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        row: &[SlotTarget],
        sessions: &[LiveSession],
        max_w: f32,
    ) -> bool {
        if row.is_empty() {
            return false;
        }
        let mut dirty = false;
        ui.horizontal(|ui| {
            ui.set_max_width(max_w);
            ui.set_min_height(CHIP_ROW_H);
            ui.set_max_height(CHIP_ROW_H);
            ui.spacing_mut().item_spacing.x = 6.0;
            for target in row {
                if self.target_chip(ui, index, target, sessions, max_w) {
                    dirty = true;
                }
            }
        });
        dirty
    }

    fn target_chip(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        target: &SlotTarget,
        sessions: &[LiveSession],
        max_w: f32,
    ) -> bool {
        let live = match target {
            SlotTarget::Application { .. } => sessions
                .iter()
                .any(|session| crate::audio::targets_match(&session.target, target)),
            _ => true,
        };
        let mut removed = false;
        let fill = if live {
            Color32::from_rgb(32, 38, 50)
        } else {
            Color32::from_rgb(28, 30, 38)
        };
        Frame::none()
            .fill(fill)
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin::symmetric(6.0, 4.0))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 54, 68)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.draw_target_icon(ui, target, 16.0);
                    let name = ellipsize(ui, &chip_label(target), (max_w - 52.0).max(36.0));
                    let text = if live {
                        RichText::new(name).size(12.0).color(Color32::WHITE)
                    } else {
                        RichText::new(name)
                            .size(12.0)
                            .color(Color32::from_rgb(214, 220, 230))
                    };
                    ui.label(text);
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove from this dial")
                        .clicked()
                    {
                        self.engine.remove_target(index, &target.key());
                        removed = true;
                    }
                });
            })
            .response
            .on_hover_text(chip_hint(target, live));
        removed
    }

    fn edit_window(&mut self, ctx: &egui::Context) {
        let Some(index) = self.editing else {
            return;
        };
        let Some(slot) = self.engine.slots().get(index).cloned() else {
            self.editing = None;
            return;
        };
        let mut open = true;
        let screen = ctx.screen_rect();
        let edit_w = 340.0_f32.min((screen.width() - 16.0).max(240.0));
        let edit_pos = egui::pos2(
            (screen.center().x - edit_w * 0.5).clamp(screen.left() + 8.0, screen.right() - edit_w - 8.0),
            (screen.top() + 40.0).min(screen.bottom() - 80.0),
        );
        egui::Window::new(format!("Edit {}", slot.label))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .default_width(edit_w)
            .max_height((screen.height() - 24.0).max(180.0))
            .vscroll(true)
            .default_pos(edit_pos)
            .show(ctx, |ui| {
                ui.label(RichText::new("Name").size(12.0).color(text_muted()));
                let mut label = slot.label.clone();
                if ui.text_edit_singleline(&mut label).changed() {
                    self.engine.set_label(index, label);
                    self.dirty = true;
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Color").size(12.0).color(text_muted()));
                ui.horizontal(|ui| {
                    let mut rgb = config::parse_color(&slot.color);
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.engine.set_color(
                            index,
                            format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]),
                        );
                        self.dirty = true;
                    }
                    ui.label(
                        RichText::new("Used on this strip and on the Mix screen.")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                });

                ui.add_space(10.0);
                ui.label(RichText::new("Screen icon").size(12.0).color(text_muted()));
                ui.horizontal(|ui| {
                    self.draw_dial_icon(ui, &slot, 72.0, slot_color(&slot));
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("152×152, or 32×32 pixel art")
                                .size(12.0)
                                .color(text_secondary()),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("Choose image…").clicked() {
                                self.pick_dial_icon(index);
                            }
                            if slot.icon.starts_with(crate::icons::FILE_PREFIX)
                                && ui.button("Clear").clicked()
                            {
                                self.engine.set_icon(index, crate::icons::NONE.to_string());
                                self.icon_drafts.remove(&index);
                                self.textures.remove(&slot.icon);
                                self.dirty = true;
                            }
                        });
                    });
                });

                ui.checkbox(&mut self.paste_path, "Paste a path instead")
                    .on_hover_text("Quotes around the path are fine.");
                if self.paste_path {
                    let stored = slot
                        .icon
                        .strip_prefix(crate::icons::FILE_PREFIX)
                        .unwrap_or("")
                        .to_string();
                    let mut path = self.icon_drafts.get(&index).cloned().unwrap_or(stored);
                    let edited = ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .desired_width(f32::INFINITY)
                            .hint_text("Paste a PNG or JPG path"),
                    );
                    if edited.changed() {
                        self.icon_drafts.insert(index, path.clone());
                    }
                    let use_path = ui.button("Use this path").clicked()
                        || (edited.lost_focus() && self.icon_drafts.contains_key(&index));
                    if use_path {
                        self.engine.import_icon(index, &path);
                        self.icon_drafts.remove(&index);
                        self.dirty = true;
                    }
                } else if !slot.icon.starts_with(crate::icons::FILE_PREFIX) {
                    ui.label(
                        RichText::new("No image yet. Pick a PNG or JPG.")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                } else {
                    ui.label(
                        RichText::new("Custom image copied into the Beacn Lite icons folder.")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                }

                if self.engine.config.settings.screen_layout == config::ScreenLayout::Banner {
                    ui.add_space(10.0);
                    ui.label(RichText::new("Banner").size(12.0).color(text_muted()));
                    ui.horizontal(|ui| {
                        if ui.button("Choose banner…").clicked() {
                            self.pick_banner(index);
                        }
                        ui.label(
                            RichText::new(config::ScreenLayout::Banner.recommended_size())
                                .size(12.0)
                                .color(text_secondary()),
                        );
                    });
                    if slot.banner.is_empty() {
                        let note = if slot.icon.starts_with(crate::icons::FILE_PREFIX) {
                            "No banner yet. This dial’s image is used instead."
                        } else {
                            "No banner yet. The column stays plain until you pick one."
                        };
                        ui.label(RichText::new(note).size(12.0).color(text_secondary()));
                    } else {
                        ui.label(
                            RichText::new("Banner image saved.")
                                .size(12.0)
                                .color(text_secondary()),
                        );
                    }
                }

                if let Some((is_error, text)) = self.engine.icon_notes.get(&index) {
                    let color = if *is_error {
                        Color32::from_rgb(212, 120, 104)
                    } else {
                        Color32::from_rgb(140, 180, 140)
                    };
                    ui.label(RichText::new(text).size(12.0).color(color));
                }

                ui.add_space(12.0);
                ui.label(RichText::new("Assigned").size(12.0).color(text_muted()));
                let sessions = self.engine.sessions.clone();
                let targets = slot.targets.clone();
                if targets.is_empty() {
                    ui.label(
                        RichText::new("Nothing assigned yet")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                } else {
                    self.chip_rows(ui, index, &targets, &sessions, 300.0, 8);
                }
                let options = addable_targets(&sessions, &targets);
                ComboBox::from_id_salt(("edit-add-target", index))
                    .width(300.0)
                    .selected_text("Add app or device")
                    .show_ui(ui, |ui| {
                        if options.is_empty() {
                            ui.label(
                                RichText::new("Play audio in an app to list it here.")
                                    .size(12.0)
                                    .color(text_secondary()),
                            );
                        }
                        for option in &options {
                            ui.horizontal(|ui| {
                                self.draw_target_icon(ui, option, 16.0);
                                if ui.selectable_label(false, chip_label(option)).clicked() {
                                    self.engine.add_target(index, option.clone());
                                    self.dirty = true;
                                }
                            });
                        }
                    });
            });
        if !open {
            self.editing = None;
            self.paste_path = false;
        }
    }

    fn pick_dial_icon(&mut self, index: usize) {
        let start = icon_picker_start(&self.engine.config.settings.last_icon_dir);
        if let Some(path) = pick_image_file(&start, "Choose a dial icon") {
            if let Some(folder) = path.parent() {
                if folder != config::config_dir().join("icons") {
                    self.engine.set_last_icon_dir(folder);
                }
            }
            self.engine.import_icon(index, &path.display().to_string());
            self.icon_drafts.remove(&index);
            self.dirty = true;
        }
    }

    fn pick_banner(&mut self, index: usize) {
        let start = icon_picker_start(&self.engine.config.settings.last_icon_dir);
        if let Some(path) = pick_image_file(&start, "Choose a banner image") {
            if let Some(folder) = path.parent() {
                if folder != config::config_dir().join("icons") {
                    self.engine.set_last_icon_dir(folder);
                }
            }
            match crate::icons::import_cover(
                &path.display().to_string(),
                display::BANNER_WIDTH,
                display::BANNER_HEIGHT,
                "banners",
            ) {
                Ok(stored) => {
                    self.engine.set_banner(index, stored.display().to_string());
                    self.engine.icon_notes.remove(&index);
                    self.dirty = true;
                }
                Err(err) => {
                    self.engine.icon_notes.insert(index, (true, err));
                }
            }
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let group_w = if self.compact {
            width
        } else {
            mixer_layout(width, 400.0, 300.0).group_w
        };
        let inset = ((width - group_w) * 0.5).max(0.0);
        ui.horizontal(|ui| {
            ui.add_space(inset);
            ui.vertical(|ui| {
                ui.set_width(group_w);
                ui.set_min_width(group_w);
                ui.set_max_width(group_w);
                self.settings_body(ui);
            });
        });
    }

    fn settings_body(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Settings").size(20.0).strong().color(Color32::WHITE));
        ui.label(
            RichText::new("Device, screen, and startup. Mixer levels stay on the Mixer tab.")
                .size(13.0)
                .color(text_secondary()),
        );
        ui.add_space(12.0);

        settings_card(ui, "Device", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Add slot")
                    .on_hover_text("Adds another dial assignment. Extra slots live on later pages.")
                    .clicked()
                {
                    self.engine.add_slot();
                    self.dirty = true;
                }
                if ui
                    .button("Remove last slot")
                    .on_hover_text(
                        "Removes the last slot on this profile. At least one slot stays.",
                    )
                    .clicked()
                {
                    self.engine.remove_last_slot();
                    self.dirty = true;
                }
                if ui
                    .button("Refresh audio")
                    .on_hover_text("Reload the list of apps and playback devices.")
                    .clicked()
                {
                    self.last_sync = Instant::now() - Duration::from_secs(10);
                    self.engine.sync_sessions();
                }
                if ui
                    .button("Open config folder")
                    .on_hover_text(self.engine.config_path().display().to_string())
                    .clicked()
                {
                    open_folder(self.engine.config_path());
                }
            });
            ui.add_space(8.0);
            let mut step = self.engine.config.settings.volume_step_percent;
            ui.horizontal(|ui| {
                settings_label(ui, "Volume step");
                let slider = ui
                    .add_sized(
                        [SLIDER_W, 22.0],
                        Slider::new(&mut step, 1..=10).show_value(false),
                    )
                    .on_hover_text("How far one knob click moves the volume.");
                ui.label(
                    RichText::new(format!("{step} percent per detent"))
                        .size(13.0)
                        .color(Color32::WHITE),
                );
                if slider.changed() {
                    self.engine.set_step(step);
                    self.dirty = true;
                }
            });
        });

        ui.add_space(12.0);
        settings_card(ui, "Screen", |ui| {
            let layout = self.engine.config.settings.screen_layout;
            let mut picked = layout;
            ui.horizontal(|ui| {
                settings_label(ui, "Layout");
                ComboBox::from_id_salt("screen-layout")
                    .width(SLIDER_W)
                    .selected_text(layout.label())
                    .show_ui(ui, |ui| {
                        for choice in [
                            config::ScreenLayout::NowPlaying,
                            config::ScreenLayout::BigPicture,
                            config::ScreenLayout::Banner,
                        ] {
                            ui.selectable_value(&mut picked, choice, choice.label());
                        }
                    })
                    .response
                    .on_hover_text(layout_hint(picked));
            });
            ui.label(
                RichText::new(picked.recommended_size())
                    .size(12.0)
                    .color(text_secondary()),
            );
            if picked != layout {
                self.engine.set_screen_layout(picked);
                self.last_now_playing = Instant::now() - Duration::from_secs(10);
                self.marquee_anchor = Instant::now();
                self.marquee_offset = 0;
                self.dirty = true;
            }
            ui.label(
                RichText::new(layout_hint(picked))
                    .size(12.0)
                    .color(text_secondary()),
            );
            if picked == config::ScreenLayout::BigPicture {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose background…").clicked() {
                        let start = icon_picker_start(&self.engine.config.settings.last_icon_dir);
                        if let Some(path) = pick_image_file(&start, "Choose a background") {
                            if let Some(folder) = path.parent() {
                                self.engine.set_last_icon_dir(folder);
                            }
                            match crate::icons::import_cover(
                                &path.display().to_string(),
                                800,
                                480,
                                "backgrounds",
                            ) {
                                Ok(stored) => {
                                    self.engine
                                        .set_big_picture_path(stored.display().to_string());
                                    self.dirty = true;
                                }
                                Err(err) => {
                                    self.engine.config_note = Some(err);
                                }
                            }
                        }
                    }
                    ui.label(
                        RichText::new("Recommended 800×480")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                });
                if self.engine.config.settings.big_picture_path.is_empty() {
                    ui.label(
                        RichText::new("No background yet. The dials still show on a dark screen.")
                            .size(12.0)
                            .color(text_secondary()),
                    );
                }
            }
            let mut display = self.engine.config.settings.display_brightness;
            ui.horizontal(|ui| {
                settings_label(ui, "Screen brightness");
                let slider = ui.add_sized(
                    [SLIDER_W, 22.0],
                    Slider::new(&mut display, 1..=100).show_value(false),
                );
                ui.label(
                    RichText::new(format!("{display}"))
                        .size(13.0)
                        .color(Color32::WHITE),
                );
                if slider.changed() {
                    self.engine.set_display_brightness(display);
                    self.dirty = true;
                }
            });
            ui.horizontal(|ui| {
                settings_label(ui, "Dim screen after");
                if let Some(secs) = timeout_choice(
                    ui,
                    "dim-after",
                    self.engine.config.settings.dim_after_secs,
                    DIM_CHOICES,
                ) {
                    self.engine.set_dim_after(secs);
                    self.dirty = true;
                }
            })
            .response
            .on_hover_text(
                "Lowers the backlight after you stop using the knobs. Never skips dimming.",
            );
            ui.horizontal(|ui| {
                settings_label(ui, "Turn screen off after");
                if let Some(secs) = timeout_choice(
                    ui,
                    "screen-off",
                    self.engine.config.settings.screen_off_after_secs,
                    OFF_CHOICES,
                ) {
                    self.engine.set_screen_off_after(secs);
                    self.dirty = true;
                }
            })
            .response
            .on_hover_text("Blanks the screen later. Touch a knob to bring the brightness back.");
        });

        ui.add_space(12.0);
        settings_card(ui, "Behavior", |ui| {
            let mut login = self.engine.config.settings.start_on_login;
            if ui
                .checkbox(&mut login, "Start on login")
                .on_hover_text(
                    "Put the exe somewhere permanent first, because Windows remembers that path.",
                )
                .changed()
            {
                match crate::autostart::set_enabled(login) {
                    Ok(()) => self.engine.set_start_on_login(login),
                    Err(err) => {
                        self.engine.config_note = Some(format!("Start on login: {err}"));
                    }
                }
            }
            ui.label(
                RichText::new("Mix Create page buttons move between groups of four slots.")
                    .size(12.0)
                    .color(text_secondary()),
            );
        });
    }

    fn simulator(&mut self, ui: &mut egui::Ui) -> f32 {
        let top = ui.min_rect().bottom();
        Frame::none()
            .fill(Color32::from_rgb(28, 26, 22))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Hardware simulator").strong());
                ui.label(
                    RichText::new("Stand-in knobs for this demo window.")
                        .size(12.0)
                        .color(text_secondary()),
                )
                .on_hover_text("Quit and run without --demo on the machine that has the mixer.");
                ui.horizontal_wrapped(|ui| {
                    for dial in DialId::ALL {
                        ui.group(|ui| {
                            ui.label(dial.to_string());
                            ui.horizontal(|ui| {
                                if ui.button("−").clicked() {
                                    self.engine
                                        .handle_inputs(&[InputEvent::Dial { dial, delta: -1 }]);
                                    self.dirty = true;
                                }
                                if ui.button("+").clicked() {
                                    self.engine
                                        .handle_inputs(&[InputEvent::Dial { dial, delta: 1 }]);
                                    self.dirty = true;
                                }
                                if ui.button("Press").clicked() {
                                    let button = match dial {
                                        DialId::Dial1 => ButtonId::Dial1,
                                        DialId::Dial2 => ButtonId::Dial2,
                                        DialId::Dial3 => ButtonId::Dial3,
                                        DialId::Dial4 => ButtonId::Dial4,
                                    };
                                    self.engine.handle_inputs(&[
                                        InputEvent::Button {
                                            button,
                                            state: ButtonState::Pressed,
                                        },
                                        InputEvent::Button {
                                            button,
                                            state: ButtonState::Released,
                                        },
                                    ]);
                                    self.dirty = true;
                                }
                            });
                        });
                    }
                    if ui.button("Page").clicked() {
                        self.engine.handle_inputs(&[InputEvent::Button {
                            button: ButtonId::PageRight,
                            state: ButtonState::Pressed,
                        }]);
                        self.dirty = true;
                    }
                });
            });
        (ui.min_rect().bottom() - top).max(0.0)
    }

    fn draw_dial_icon(
        &mut self,
        ui: &mut egui::Ui,
        slot: &crate::config::Slot,
        size: f32,
        accent: Color32,
    ) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        ui.painter()
            .rect_filled(rect, Rounding::same(12.0), Color32::from_rgb(12, 14, 18));
        if let Some(texture) = self.dial_texture(ui.ctx(), &slot.icon) {
            ui.painter().image(
                texture.id(),
                rect.shrink(4.0),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                slot.label.chars().next().unwrap_or('D').to_string(),
                FontId::proportional(size * 0.38),
                accent,
            );
        }
        ui.painter().rect_stroke(
            rect,
            Rounding::same(12.0),
            Stroke::new(1.0_f32, accent.linear_multiply(0.7)),
        );
    }

    fn draw_target_icon(&mut self, ui: &mut egui::Ui, target: &SlotTarget, size: f32) {
        let sprite = crate::app_icons::sprite_for(target);
        let key = format!("app:{}", target.key());
        let texture = self.texture_from_rgba(
            ui.ctx(),
            &key,
            &sprite.rgba,
            sprite.width,
            sprite.height,
            true,
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        ui.painter().image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    fn dial_texture(&mut self, ctx: &egui::Context, icon: &str) -> Option<TextureHandle> {
        let sprite = crate::icons::sprite_for(icon)?;
        let nearest = sprite.width <= 32 && sprite.height <= 32;
        Some(self.texture_from_rgba(
            ctx,
            icon,
            &sprite.rgba,
            sprite.width,
            sprite.height,
            nearest,
        ))
    }

    fn texture_from_rgba(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        rgba: &[u8],
        width: u32,
        height: u32,
        nearest: bool,
    ) -> TextureHandle {
        if let Some(existing) = self.textures.get(key) {
            return existing.clone();
        }
        let image = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba);
        let options = if nearest {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let handle = ctx.load_texture(key, image, options);
        self.textures.insert(key.to_string(), handle.clone());
        handle
    }

    #[cfg(windows)]
    fn pump_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() {
            self.tray = WindowsTray::install();
        }
        let Some(tray) = &self.tray else {
            return;
        };
        use tray_icon::menu::MenuEvent;
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == tray.show_id {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if event.id == tray.quit_id {
                self.quit = true;
            }
        }
        while let Ok(event) = tray_icon::TrayIconEvent::receiver().try_recv() {
            if let tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = event
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
    }
}

#[cfg(windows)]
impl WindowsTray {
    fn install() -> Option<Self> {
        use tray_icon::menu::{Menu, MenuItem};
        use tray_icon::{Icon, TrayIconBuilder};
        let show = MenuItem::with_id("show", "Open Beacn Lite", true, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        let menu = Menu::new();
        menu.append(&show).ok()?;
        menu.append(&quit).ok()?;
        let icon = Icon::from_rgba(tray_pixels(), 32, 32).ok()?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Beacn Lite")
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Self {
            show_id: show.id().clone(),
            quit_id: quit.id().clone(),
            _icon: icon,
        })
    }
}

fn tab_button(ui: &mut egui::Ui, current: &mut Tab, tab: Tab, label: &str) {
    let selected = *current == tab;
    let fill = if selected {
        Color32::from_rgb(48, 56, 72)
    } else {
        Color32::from_rgb(24, 28, 36)
    };
    if ui
        .add(
            egui::Button::new(RichText::new(label).color(Color32::WHITE))
                .fill(fill)
                .min_size(Vec2::new(78.0, 28.0)),
        )
        .clicked()
    {
        *current = tab;
    }
}

fn vertical_fader(
    ui: &mut egui::Ui,
    volume: &mut u8,
    accent: Color32,
    muted: bool,
    height: f32,
) -> bool {
    let size = Vec2::new(36.0, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let mut changed = false;
    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let track_top = rect.top() + HANDLE_H * 0.5;
            let track_h = (rect.height() - HANDLE_H).max(1.0);
            let t = 1.0 - ((pos.y - track_top) / track_h).clamp(0.0, 1.0);
            let next = (t * 100.0).round() as u8;
            if next != *volume {
                *volume = next;
                changed = true;
            }
        }
    }
    if response.hovered() {
        let scroll = ui.input(|input| input.raw_scroll_delta.y);
        if scroll.abs() > 0.0 {
            let delta = if scroll > 0.0 { 1i16 } else { -1 };
            let next = (*volume as i16 + delta).clamp(0, 100) as u8;
            if next != *volume {
                *volume = next;
                changed = true;
            }
        }
    }

    // Keep the handle inside the allocated slot so 0% and 100% never move the track.
    let track = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 10.0, rect.top() + HANDLE_H * 0.5),
        egui::pos2(rect.right() - 10.0, rect.bottom() - HANDLE_H * 0.5),
    );
    ui.painter()
        .rect_filled(track, Rounding::same(6.0), Color32::from_rgb(10, 12, 16));
    let fill_h = track.height() * (*volume as f32 / 100.0);
    let fill = egui::Rect::from_min_max(
        egui::pos2(track.left(), track.bottom() - fill_h),
        track.right_bottom(),
    );
    let fill_color = if muted {
        Color32::from_rgb(120, 64, 60)
    } else {
        accent
    };
    ui.painter()
        .rect_filled(fill, Rounding::same(6.0), fill_color);

    let handle_y = track.bottom() - fill_h;
    let handle = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, handle_y),
        Vec2::new(26.0, HANDLE_H),
    );
    ui.painter().rect_filled(
        handle,
        Rounding::same(3.0),
        Color32::from_rgb(236, 238, 242),
    );
    ui.painter().rect_stroke(
        handle,
        Rounding::same(3.0),
        Stroke::new(1.0_f32, Color32::from_rgb(20, 22, 28)),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    changed
}

fn settings_card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width();
    Frame::none()
        .fill(STRIP)
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::same(SPACE_16))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 46, 58)))
        .show(ui, |ui| {
            ui.set_min_width((width - SPACE_16 * 2.0).max(240.0));
            ui.set_max_width((width - SPACE_16 * 2.0).max(240.0));
            ui.label(RichText::new(title).size(16.0).strong().color(Color32::WHITE));
            ui.add_space(SPACE_8);
            add(ui);
        });
}

fn settings_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        Vec2::new(LABEL_W, 22.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(LABEL_W);
            ui.set_max_width(LABEL_W);
            ui.add(
                egui::Label::new(RichText::new(text).color(Color32::WHITE))
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        },
    );
}

fn app_icon() -> egui::viewport::IconData {
    let (width, height, rgba) = rasterize_app_icon(256);
    egui::viewport::IconData {
        rgba,
        width,
        height,
    }
}

/// Square RGBA icon from `assets/beacn-lite-icon.png`.
fn rasterize_app_icon(size: u32) -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory(include_bytes!("../assets/beacn-lite-icon.png"))
        .expect("assets/beacn-lite-icon.png is a PNG");
    let resized = image.resize_exact(size, size, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    (rgba.width(), rgba.height(), rgba.into_raw())
}

#[cfg(windows)]
fn tray_pixels() -> Vec<u8> {
    let (_width, _height, rgba) = rasterize_app_icon(32);
    rgba
}

fn device_line(device: &ConnectedDevice) -> String {
    let mode = if device.notify_mode { "notify" } else { "poll" };
    format!(
        "{}  ·  {}  ·  firmware {}  ·  {}  ·  {}",
        device.model, device.serial, device.firmware, device.location, mode
    )
}

fn dial_views(engine: &Engine, layout: config::ScreenLayout) -> Vec<DialView> {
    let start = engine.page * 4;
    (0..4)
        .filter_map(|offset| {
            let slot = engine.slots().get(start + offset)?;
            let [r, g, b] = config::parse_color(&slot.color);
            let banner = if layout == config::ScreenLayout::Banner && !slot.banner.is_empty() {
                image::open(&slot.banner).ok().map(|image| {
                    let rgb =
                        display::cover_crop(&image, display::BANNER_WIDTH, display::BANNER_HEIGHT);
                    sprite_from_rgb(&rgb)
                })
            } else {
                None
            };
            Some(DialView {
                label: slot.label.clone(),
                volume: slot.volume,
                muted: slot.muted,
                color: [r, g, b],
                assigned: slot.assigned(),
                icon: crate::icons::sprite_for(&slot.icon),
                banner,
            })
        })
        .collect()
}

fn sprite_from_rgb(image: &image::RgbImage) -> crate::icons::Sprite {
    let mut rgba = Vec::with_capacity((image.width() * image.height() * 4) as usize);
    for pixel in image.pixels() {
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
    }
    crate::icons::Sprite {
        width: image.width(),
        height: image.height(),
        rgba,
    }
}

fn load_background(path: &str) -> Option<image::RgbImage> {
    if path.is_empty() {
        return None;
    }
    image::open(path)
        .ok()
        .map(|image| display::cover_crop(&image, 800, 480))
}

fn layout_hint(layout: config::ScreenLayout) -> &'static str {
    match layout {
        config::ScreenLayout::NowPlaying => {
            "Color bar, icon, name, and level, plus a song bar. It shows whatever is playing, or “Nothing playing”."
        }
        config::ScreenLayout::BigPicture => {
            "One picture fills the screen. Names and volumes sit on top of it."
        }
        config::ScreenLayout::Banner => {
            "Each dial uses a tall picture you choose. Without one, its image is used. With neither, the column stays plain."
        }
    }
}

const DIM_CHOICES: &[(u16, &str)] = &[
    (0, "Never"),
    (30, "30 seconds"),
    (60, "1 minute"),
    (180, "3 minutes"),
    (300, "5 minutes"),
    (600, "10 minutes"),
    (1800, "30 minutes"),
];

const OFF_CHOICES: &[(u16, &str)] = &[
    (0, "Never"),
    (300, "5 minutes"),
    (600, "10 minutes"),
    (1800, "30 minutes"),
    (3600, "1 hour"),
];

fn timeout_choice(
    ui: &mut egui::Ui,
    id: &str,
    current: u16,
    choices: &[(u16, &str)],
) -> Option<u16> {
    let label = choices
        .iter()
        .find(|(secs, _)| *secs == current)
        .map(|(_, name)| *name)
        .unwrap_or("Custom");
    let mut picked = current;
    ComboBox::from_id_salt(id)
        .width(SLIDER_W)
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (secs, name) in choices {
                ui.selectable_value(&mut picked, *secs, *name);
            }
        });
    if picked != current {
        Some(picked)
    } else {
        None
    }
}

fn icon_picker_start(last: &str) -> std::path::PathBuf {
    let icons = config::config_dir().join("icons");
    if !last.is_empty() {
        let folder = std::path::PathBuf::from(last);
        if folder.is_dir() && folder != icons && !folder.starts_with(&icons) {
            return folder;
        }
    }
    pictures_dir()
}

fn pictures_dir() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let pictures = std::path::PathBuf::from(home).join("Pictures");
        if pictures.is_dir() {
            return pictures;
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let pictures = std::path::PathBuf::from(home).join("Pictures");
        if pictures.is_dir() {
            return pictures;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
}

fn pick_image_file(start: &std::path::Path, title: &str) -> Option<std::path::PathBuf> {
    // One filter lists PNG and JPEG together. A PNG-only filter hides .jpg
    // files in the Windows dialog, which is what made them look missing.
    rfd::FileDialog::new()
        .set_title(title)
        .set_directory(start)
        .add_filter(
            "PNG and JPEG",
            &["png", "jpg", "jpeg", "PNG", "JPG", "JPEG"],
        )
        .add_filter("All files", &["*"])
        .pick_file()
}

fn addable_targets(sessions: &[LiveSession], existing: &[SlotTarget]) -> Vec<SlotTarget> {
    let mut options = Vec::new();
    if !existing
        .iter()
        .any(|target| matches!(target, SlotTarget::Master))
    {
        options.push(SlotTarget::Master);
    }
    for session in sessions {
        match &session.target {
            SlotTarget::Device { .. } | SlotTarget::Application { .. } => {
                if options
                    .iter()
                    .chain(existing.iter())
                    .any(|option| option.key() == session.target.key())
                {
                    continue;
                }
                options.push(session.target.clone());
            }
            SlotTarget::Unassigned | SlotTarget::Master => {}
        }
    }
    options
}

fn chip_label(target: &SlotTarget) -> String {
    match target {
        SlotTarget::Unassigned => "Unassigned".into(),
        SlotTarget::Master => "System master".into(),
        SlotTarget::Device { name, id } => {
            if name.is_empty() {
                format!("Device {id}")
            } else {
                name.clone()
            }
        }
        SlotTarget::Application { name, exe } => {
            if name.is_empty() || name.eq_ignore_ascii_case(exe) {
                exe.trim_end_matches(".exe")
                    .trim_end_matches(".EXE")
                    .to_string()
            } else {
                name.clone()
            }
        }
    }
}

fn chip_hint(target: &SlotTarget, live: bool) -> String {
    match target {
        SlotTarget::Application { exe, .. } if !live => {
            format!("{exe}. Applies when this app plays audio.")
        }
        SlotTarget::Application { exe, name } => {
            if name.is_empty() {
                exe.clone()
            } else {
                format!("{name} ({exe})")
            }
        }
        other => other.menu_label(),
    }
}

fn slot_color(slot: &crate::config::Slot) -> Color32 {
    let [r, g, b] = config::parse_color(&slot.color);
    Color32::from_rgb(r, g, b)
}

fn banner(ui: &mut egui::Ui, fill: Color32, text: &str) {
    Frame::none()
        .fill(fill)
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::same(10.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(13.0));
        });
    ui.add_space(8.0);
}

fn open_folder(file: &std::path::Path) {
    let dir = file.parent().unwrap_or(file);
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("xdg-open");
    let _ = command.arg(dir).spawn();
}

const SPACE_8: f32 = 8.0;
const SPACE_12: f32 = 12.0;
const SPACE_16: f32 = 16.0;
const STRIP_GAP: f32 = SPACE_12;
const MIN_STRIP: f32 = 228.0;
const MAX_STRIP: f32 = 320.0;
const BAR_H: f32 = 5.0;
const HEADER_H: f32 = 22.0;
const ICON_H: f32 = 64.0;
const NAME_H: f32 = 22.0;
const MUTE_H: f32 = 28.0;
const ASSIGNED_H: f32 = 16.0;
const CHIP_ROW_H: f32 = 28.0;
const CHIP_GAP: f32 = 6.0;
const CHIP_AREA_H: f32 = CHIP_ROW_H * 2.0 + CHIP_GAP;
const ADD_H: f32 = 28.0;
const FOOTER_H: f32 = 18.0;
const SLOT_GAP: f32 = SPACE_8;
const HANDLE_H: f32 = 12.0;
const LABEL_W: f32 = 168.0;
const SLIDER_W: f32 = 220.0;
const COMPACT_W: f32 = 700.0;
const COMPACT_H: f32 = 600.0;
const COMPACT_PAD: f32 = 8.0;
const COMPACT_BAR_H: f32 = 4.0;
const COMPACT_ICON_H: f32 = 28.0;
const COMPACT_NAME_H: f32 = 16.0;
const COMPACT_PERCENT_H: f32 = 18.0;
const COMPACT_MUTE_H: f32 = 22.0;
const COMPACT_CHIP_H: f32 = 20.0;
const COMPACT_GAP: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
struct MixerLayout {
    columns: usize,
    card_w: f32,
    group_w: f32,
    fader_h: f32,
}

/// Column count comes only from the available width and a fixed minimum strip
/// width. Strip width is then split evenly. Chip text never feeds this.
fn mixer_layout(width: f32, height: f32, chrome: f32) -> MixerLayout {
    let width = width.max(1.0);
        let columns = if width + 0.5 >= MIN_STRIP * 4.0 + STRIP_GAP * 3.0 {
        4
    } else if width + 0.5 >= MIN_STRIP * 2.0 + STRIP_GAP {
        2
    } else {
        1
    };
    let raw = (width - STRIP_GAP * (columns as f32 - 1.0)) / columns as f32;
    let card_w = raw.min(MAX_STRIP).max(MIN_STRIP.min(width));
    let group_w = card_w * columns as f32 + STRIP_GAP * (columns as f32 - 1.0);
    let rows = 4usize.div_ceil(columns).max(1);
    let reserved = chrome.max(180.0);
    let row_h = ((height - STRIP_GAP * (rows as f32 - 1.0)) / rows as f32).max(80.0);
    // Fader gets whatever height is left after the measured rest of the strip.
    let fader_h = (row_h - reserved).clamp(72.0, 720.0);
    MixerLayout {
        columns,
        card_w,
        group_w,
        fader_h,
    }
}

fn wants_compact(width: f32, height: f32) -> bool {
    width < COMPACT_W || height < COMPACT_H
}

fn compact_chrome() -> f32 {
    COMPACT_PAD * 2.0
        + COMPACT_BAR_H
        + COMPACT_GAP
        + COMPACT_ICON_H
        + COMPACT_GAP
        + COMPACT_NAME_H
        + COMPACT_GAP
        + COMPACT_GAP
        + COMPACT_PERCENT_H
        + COMPACT_GAP
        + COMPACT_MUTE_H
        + COMPACT_GAP
        + COMPACT_CHIP_H
}

/// Height of everything in a strip except the fader. Chip area is always two rows.
fn strip_chrome(footer_h: f32) -> f32 {
    SPACE_12 * 2.0
        + BAR_H
        + SLOT_GAP
        + HEADER_H
        + SLOT_GAP
        + ICON_H
        + SLOT_GAP
        + NAME_H
        + SLOT_GAP
        + SLOT_GAP
        + MUTE_H
        + SLOT_GAP
        + ASSIGNED_H
        + SLOT_GAP
        + CHIP_AREA_H
        + SLOT_GAP
        + ADD_H
        + footer_h
}

fn visible_chips(
    ui: &egui::Ui,
    targets: &[SlotTarget],
    max_w: f32,
    max_rows: usize,
) -> (Vec<SlotTarget>, usize) {
    if chip_row_count(ui, targets, max_w) <= max_rows {
        return (targets.to_vec(), 0);
    }
    let more_w = 72.0;
    let mut shown = Vec::new();
    let mut rows = 1usize;
    let mut used = 0.0;
    let gap = 6.0;
    for (i, target) in targets.iter().enumerate() {
        let width = chip_width(ui, target, max_w);
        let needs_more = i + 1 < targets.len();
        let limit = if rows == max_rows && needs_more {
            max_w - more_w - gap
        } else {
            max_w
        };
        if used > 0.0 && used + gap + width > limit {
            if rows == max_rows {
                return (shown, targets.len() - i);
            }
            rows += 1;
            used = 0.0;
        }
        if used > 0.0 {
            used += gap;
        }
        used += width;
        shown.push(target.clone());
    }
    (shown, 0)
}

fn chip_row_count(ui: &egui::Ui, targets: &[SlotTarget], max_w: f32) -> usize {
    if targets.is_empty() {
        return 1;
    }
    let mut rows = 1usize;
    let mut used = 0.0;
    let gap = 6.0;
    for target in targets {
        let width = chip_width(ui, target, max_w);
        if used > 0.0 && used + gap + width > max_w {
            rows += 1;
            used = width;
        } else {
            if used > 0.0 {
                used += gap;
            }
            used += width;
        }
    }
    rows
}

fn chip_width(ui: &egui::Ui, target: &SlotTarget, max_w: f32) -> f32 {
    let label = ellipsize(ui, &chip_label(target), (max_w - 52.0).max(36.0));
    let font = egui::FontId::proportional(12.0);
    let text_w = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label, font, Color32::WHITE)
            .size()
            .x
    });
    (16.0 + 8.0 + text_w + 22.0 + 16.0).min(max_w)
}

fn ellipsize(ui: &egui::Ui, text: &str, max_w: f32) -> String {
    let font = egui::FontId::proportional(12.0);
    let full = ui.fonts(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE));
    if full.size().x <= max_w {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.len() > 1 {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        let galley =
            ui.fonts(|fonts| fonts.layout_no_wrap(candidate.clone(), font.clone(), Color32::WHITE));
        if galley.size().x <= max_w {
            return candidate;
        }
    }
    "…".into()
}

const BG: Color32 = Color32::from_rgb(11, 13, 17);
const HEADER: Color32 = Color32::from_rgb(16, 18, 24);
const STRIP: Color32 = Color32::from_rgb(22, 26, 34);
const ACCENT: Color32 = Color32::from_rgb(208, 138, 58);

fn text_secondary() -> Color32 {
    Color32::from_rgb(176, 184, 198)
}

fn text_muted() -> Color32 {
    Color32::from_rgb(132, 140, 154)
}

#[cfg(test)]
mod tests {
    use super::{
        apply_style, mixer_layout, rasterize_app_icon, wants_compact, MIN_STRIP, STRIP_GAP,
    };
    use eframe::egui;

    #[test]
    fn bundled_icon_is_square_rgba() {
        let (width, height, rgba) = rasterize_app_icon(32);
        assert_eq!((width, height), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.iter().any(|byte| *byte != 0));
    }

    #[test]
    fn dark_theme_keeps_white_text_even_if_system_asks_for_light() {
        let ctx = egui::Context::default();
        apply_style(&ctx);
        ctx.set_theme(egui::ThemePreference::Light);
        apply_style(&ctx);
        let style = ctx.style();
        assert!(style.visuals.dark_mode);
        assert_eq!(style.visuals.text_color(), egui::Color32::WHITE);
        assert_eq!(
            style.visuals.widgets.inactive.fg_stroke.color,
            egui::Color32::WHITE
        );
        assert_eq!(ctx.theme(), egui::Theme::Dark);
    }

    #[test]
    fn strip_layout_never_overflows_tested_window_widths() {
        // Content widths after the 16 px panel margins on each side.
        for window_w in [720.0, 930.0, 1280.0, 1920.0, 2560.0] {
            let width = window_w - 32.0;
            let layout = mixer_layout(width, 800.0, 320.0);
            assert!(
                layout.group_w <= width + 0.5,
                "window {window_w}: group {} wider than {width}",
                layout.group_w
            );
            assert!(layout.card_w + 0.5 >= MIN_STRIP.min(width));
            let expected = if width >= MIN_STRIP * 4.0 + STRIP_GAP * 3.0 {
                4
            } else if width >= MIN_STRIP * 2.0 + STRIP_GAP {
                2
            } else {
                1
            };
            assert_eq!(layout.columns, expected, "window {window_w}");
            let even = layout.card_w * layout.columns as f32
                + STRIP_GAP * (layout.columns as f32 - 1.0);
            assert!((even - layout.group_w).abs() < 0.5);
        }
        // 930 px cannot hold four 228 px strips, so it wraps to 2x2.
        assert_eq!(mixer_layout(930.0 - 32.0, 700.0, 320.0).columns, 2);
        assert_eq!(mixer_layout(720.0 - 32.0, 700.0, 320.0).columns, 2);
        assert_eq!(mixer_layout(1280.0 - 32.0, 700.0, 320.0).columns, 4);
    }

    #[test]
    fn taller_viewports_get_taller_faders() {
        let short = mixer_layout(1200.0, 640.0, 320.0);
        let tall = mixer_layout(1200.0, 1100.0, 320.0);
        assert!(tall.fader_h > short.fader_h);
        let wrapped = mixer_layout(1200.0, 780.0, 380.0);
        let plain = mixer_layout(1200.0, 780.0, 320.0);
        assert!(wrapped.fader_h < plain.fader_h);
        assert!(wrapped.fader_h + 380.0 <= 780.0 + 0.5);
    }

    #[test]
    fn compact_layout_triggers_on_short_or_narrow_content() {
        // Snapped quarter of 2560x1440 is about 510x350 of window content.
        assert!(wants_compact(510.0 - 16.0, 350.0 - 48.0));
        assert!(wants_compact(640.0 - 16.0, 480.0 - 48.0));
        // Half of a 2560x1440 screen stays in the full strip layout.
        assert!(!wants_compact(1280.0 - 32.0, 1400.0 - 120.0));
        assert!(!wants_compact(930.0 - 32.0, 780.0 - 120.0));
        assert!(wants_compact(699.0, 800.0));
        assert!(wants_compact(900.0, 599.0));
    }
}

fn apply_style(ctx: &egui::Context) {
    // egui 0.29 defaults to ThemePreference::System. On Windows light mode that
    // swaps in dark text, while this window keeps painting dark panels.
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.visuals = egui::Visuals::dark();
    style.visuals.dark_mode = true;
    style.visuals.window_fill = BG;
    style.visuals.panel_fill = BG;
    style.visuals.faint_bg_color = STRIP;
    style.visuals.extreme_bg_color = Color32::from_rgb(10, 12, 16);
    style.visuals.code_bg_color = Color32::from_rgb(10, 12, 16);
    style.visuals.override_text_color = Some(Color32::WHITE);
    let text = Stroke::new(1.0_f32, Color32::WHITE);
    style.visuals.widgets.noninteractive.fg_stroke = text;
    style.visuals.widgets.noninteractive.bg_fill = STRIP;
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.inactive.fg_stroke = text;
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 56, 72);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(48, 56, 72);
    style.visuals.widgets.hovered.fg_stroke = text;
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(58, 68, 88);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(58, 68, 88);
    style.visuals.widgets.active.fg_stroke = text;
    style.visuals.widgets.open.bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.open.weak_bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.open.fg_stroke = text;
    style.visuals.selection.bg_fill = Color32::from_rgb(56, 84, 122);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(120, 164, 214));
    style.visuals.slider_trailing_fill = true;
    style.visuals.window_rounding = Rounding::same(10.0);
    style.spacing.slider_width = 220.0;
    let style = std::sync::Arc::new(style);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}
