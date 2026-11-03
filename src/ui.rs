//! Assignment window. The process also owns the USB thread; hiding the
//! window does not stop the mixer.

use crate::audio::LiveSession;
use crate::config::{self, SlotTarget};
use crate::display::{self, DialView};
use crate::engine::Engine;
use crate::protocol::{ButtonId, ButtonState, DeviceModel, DialId, InputEvent};
use crate::usb::{self, ConnectedDevice, UsbEvent, UsbHandle};
use eframe::egui::{
    self, Align, Color32, ComboBox, Frame, Layout, Margin, RichText, Rounding, ScrollArea, Slider,
    Stroke, Vec2,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub struct BeacnApp {
    engine: Engine,
    usb: UsbHandle,
    demo: bool,
    last_sync: Instant,
    last_frame: Instant,
    dirty: bool,
    quit: bool,
    icon_drafts: HashMap<usize, String>,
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
        .with_inner_size([1080.0, 760.0])
        .with_min_inner_size([680.0, 560.0])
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
            icon_drafts: HashMap::new(),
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

        egui::CentralPanel::default().show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                self.draw(ui);
            });
        });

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

    fn draw(&mut self, ui: &mut egui::Ui) {
        self.header(ui);
        ui.add_space(8.0);
        if let Some(note) = self.engine.config_note.clone() {
            banner(ui, Color32::from_rgb(92, 72, 40), &note);
        }
        if let Some(err) = self.engine.audio_error.clone() {
            banner(ui, Color32::from_rgb(92, 48, 42), &err);
        }
        if self.engine.device.is_none() {
            if let Some(note) = self.engine.link_note.clone() {
                banner(ui, Color32::from_rgb(72, 48, 42), &note);
            }
        }
        self.dial_grid(ui);
        ui.add_space(12.0);
        self.settings(ui);
        if self.demo {
            ui.add_space(8.0);
            self.simulator(ui);
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("Config  {}", self.engine.config_path().display()))
                .size(12.0)
                .color(text_secondary()),
        );
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Beacn Lite").size(26.0).strong());
            ui.label(
                RichText::new("per-app volume")
                    .size(14.0)
                    .color(text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Quit").clicked() {
                    self.quit = true;
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (dot, label) = if self.demo {
                (
                    Color32::from_rgb(208, 138, 58),
                    "Demo mixer. Sliders and the simulator use fake apps, not the PC volume."
                        .to_string(),
                )
            } else if let Some(device) = &self.engine.device {
                (Color32::from_rgb(110, 168, 120), device_line(device))
            } else {
                (
                    Color32::from_rgb(180, 96, 78),
                    "No Mix plugged in. Assignments stay saved and apply when it reconnects."
                        .to_string(),
                )
            };
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.0, dot);
            ui.label(label);
        });

        ui.horizontal(|ui| {
            let pages = self.engine.page_count();
            let page = self.engine.page;
            if ui
                .add_enabled(page > 0, egui::Button::new("Page left"))
                .clicked()
            {
                self.engine.set_page(page.saturating_sub(1));
                self.dirty = true;
            }
            ui.label(format!("Page {} of {}", page + 1, pages));
            if ui
                .add_enabled(page + 1 < pages, egui::Button::new("Page right"))
                .clicked()
            {
                self.engine.set_page(page + 1);
                self.dirty = true;
            }
            ui.add_space(12.0);
            if self.engine.device.is_none() && !self.demo {
                let mut model = self.engine.model;
                ComboBox::from_id_salt("model")
                    .selected_text(model.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut model, DeviceModel::Mix, "Beacn Mix");
                        ui.selectable_value(&mut model, DeviceModel::MixCreate, "Beacn Mix Create");
                    });
                if model != self.engine.model {
                    self.engine.set_model(model);
                    self.dirty = true;
                }
            } else {
                ui.label(
                    RichText::new(self.engine.model.label()).color(Color32::from_rgb(208, 138, 58)),
                );
            }
        });
    }

    fn dial_grid(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let columns: usize = if width < 560.0 {
            1
        } else if width < 1180.0 {
            2
        } else {
            4
        };
        let card_w = ((width - 12.0 * (columns as f32 - 1.0)) / columns as f32).max(180.0);
        let page = self.engine.page;
        let slots: Vec<_> = self.engine.slots().to_vec();
        let sessions = self.engine.sessions.clone();
        let start = page * 4;
        let visible: Vec<_> = (0..4)
            .filter(|offset| start + offset < slots.len())
            .collect();

        egui::Grid::new("dials")
            .num_columns(columns)
            .spacing([12.0, 12.0])
            .min_col_width(card_w)
            .max_col_width(card_w)
            .show(ui, |ui| {
                for (n, offset) in visible.into_iter().enumerate() {
                    let index = start + offset;
                    ui.vertical(|ui| {
                        ui.set_width(card_w);
                        self.dial_card(ui, index, offset, &slots[index], &sessions);
                    });
                    if (n + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn dial_card(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        offset: usize,
        slot: &crate::config::Slot,
        sessions: &[LiveSession],
    ) {
        let accent = {
            let [r, g, b] = config::parse_color(&slot.color);
            Color32::from_rgb(r, g, b)
        };
        Frame::none()
            .fill(CARD)
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(16.0))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(46, 52, 64)))
            .show(ui, |ui| {
                let bar = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(bar, 4.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, Rounding::same(2.0), accent);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Dial {}", offset + 1))
                            .size(13.0)
                            .color(text_secondary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if slot.muted {
                            ui.label(
                                RichText::new("MUTED")
                                    .size(12.0)
                                    .color(Color32::from_rgb(255, 176, 160)),
                            );
                        }
                        let mute_label = if slot.muted { "Unmute" } else { "Mute" };
                        if ui.button(mute_label).clicked() {
                            self.engine.set_muted(index, !slot.muted);
                            self.dirty = true;
                        }
                    });
                });
                ui.label(
                    RichText::new(format!("{}%", slot.volume))
                        .size(40.0)
                        .strong()
                        .color(text_primary()),
                );
                let mut volume = slot.volume as f32;
                let slider = Slider::new(&mut volume, 0.0..=100.0)
                    .show_value(false)
                    .trailing_fill(true);
                if ui.add(slider).changed() {
                    self.engine.set_volume(index, volume.round() as u8);
                    self.dirty = true;
                }
                ui.label(RichText::new("Name").size(12.0).color(text_secondary()));
                let mut label = slot.label.clone();
                if ui.text_edit_singleline(&mut label).changed() {
                    self.engine.set_label(index, label);
                    self.dirty = true;
                }
                ui.label(RichText::new("Apps").size(12.0).color(text_secondary()));
                if slot.targets.is_empty() {
                    ui.label(
                        RichText::new("No apps on this dial yet.")
                            .size(11.0)
                            .color(text_secondary()),
                    );
                }
                let targets = slot.targets.clone();
                for target in &targets {
                    ui.horizontal(|ui| {
                        ui.label(target.menu_label());
                        if ui.button("Remove").clicked() {
                            self.engine.remove_target(index, &target.key());
                            self.dirty = true;
                        }
                    });
                    if let SlotTarget::Application { .. } = target {
                        let live = sessions
                            .iter()
                            .any(|session| crate::audio::targets_match(&session.target, target));
                        if !live {
                            ui.label(
                                RichText::new("Applies when this app plays audio.")
                                    .size(11.0)
                                    .color(text_secondary()),
                            );
                        }
                    }
                }
                let options = addable_targets(sessions, &targets);
                ComboBox::from_id_salt(("add-target", index))
                    .width(ui.available_width())
                    .selected_text("Add app or device")
                    .show_ui(ui, |ui| {
                        for option in &options {
                            if ui.selectable_label(false, option.menu_label()).clicked() {
                                self.engine.add_target(index, option.clone());
                                self.dirty = true;
                            }
                        }
                    });
                ui.label(
                    RichText::new(
                        "One level for every app on this dial. Apps you add later jump to it.",
                    )
                    .size(12.0)
                    .color(text_secondary()),
                );
                if self.engine.duplicate_target(index) {
                    ui.label(
                        RichText::new("Another dial uses one of these apps.")
                            .size(11.0)
                            .color(Color32::from_rgb(208, 160, 90)),
                    );
                }
                ui.label(RichText::new("Screen icon").size(11.0));
                let current = icon_label(&slot.icon);
                let mut picked = current.to_string();
                ComboBox::from_id_salt(("icon", index))
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for choice in ["None", "Discord", "Spotify", "Red Portrait", "Custom image"]
                        {
                            ui.selectable_value(&mut picked, choice.to_string(), choice);
                        }
                    });
                if picked != current {
                    let stored = match picked.as_str() {
                        "Discord" => crate::icons::DISCORD.to_string(),
                        "Spotify" => crate::icons::SPOTIFY.to_string(),
                        "Red Portrait" => crate::icons::RED_PORTRAIT.to_string(),
                        "Custom image" => slot
                            .icon
                            .strip_prefix(crate::icons::FILE_PREFIX)
                            .map(|path| format!("{}{path}", crate::icons::FILE_PREFIX))
                            .filter(|value| value.len() > crate::icons::FILE_PREFIX.len())
                            .unwrap_or_else(|| crate::icons::FILE_PREFIX.to_string()),
                        _ => crate::icons::NONE.to_string(),
                    };
                    self.engine.set_icon(index, stored);
                    self.icon_drafts.remove(&index);
                    self.dirty = true;
                }
                if current == "Custom image" || slot.icon.starts_with(crate::icons::FILE_PREFIX) {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Choose image...").clicked() {
                            let start =
                                icon_picker_start(&self.engine.config.settings.last_icon_dir);
                            if let Some(path) = pick_image_file(&start) {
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
                        ui.label(size_caption(
                            &config::ScreenLayout::NowPlaying.recommended_size(),
                        ));
                    });
                    let stored_path = slot
                        .icon
                        .strip_prefix(crate::icons::FILE_PREFIX)
                        .unwrap_or("")
                        .to_string();
                    let mut path = self.icon_drafts.get(&index).cloned().unwrap_or(stored_path);
                    ui.label(
                        RichText::new("Or paste a path. Quotes around it are fine.")
                            .size(11.0)
                            .color(text_secondary()),
                    );
                    let edited = ui.text_edit_singleline(&mut path);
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
                }
                if self.engine.config.settings.screen_layout == config::ScreenLayout::Banner {
                    ui.label(RichText::new("Banner").size(12.0).color(text_secondary()));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Choose image...").clicked() {
                            let start =
                                icon_picker_start(&self.engine.config.settings.last_icon_dir);
                            if let Some(path) = pick_image_file(&start) {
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
                        ui.label(size_caption(
                            &config::ScreenLayout::Banner.recommended_size(),
                        ));
                    });
                    if slot.banner.is_empty() {
                        ui.label(
                            RichText::new("No banner yet. This dial’s icon is used instead.")
                                .size(13.0)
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
                let mut rgb = config::parse_color(&slot.color);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.engine.set_color(
                        index,
                        format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]),
                    );
                    self.dirty = true;
                }
            });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        Frame::none()
            .fill(CARD)
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Mixer").strong());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Add slot").clicked() {
                        self.engine.add_slot();
                        self.dirty = true;
                    }
                    if ui.button("Remove last slot").clicked() {
                        self.engine.remove_last_slot();
                        self.dirty = true;
                    }
                    if ui.button("Refresh audio").clicked() {
                        self.last_sync = Instant::now() - Duration::from_secs(10);
                        self.engine.sync_sessions();
                    }
                    if ui.button("Open config folder").clicked() {
                        open_folder(self.engine.config_path());
                    }
                });
                ui.add_space(8.0);
                let mut step = self.engine.config.settings.volume_step_percent;
                if ui
                    .add(Slider::new(&mut step, 1..=10).text("percent per detent"))
                    .changed()
                {
                    self.engine.set_step(step);
                    self.dirty = true;
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Screen")
                        .size(16.0)
                        .strong()
                        .color(text_primary()),
                );
                let layout = self.engine.config.settings.screen_layout;
                let mut picked = layout;
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("screen-layout")
                        .selected_text(layout.label())
                        .show_ui(ui, |ui| {
                            for choice in [
                                config::ScreenLayout::NowPlaying,
                                config::ScreenLayout::BigPicture,
                                config::ScreenLayout::Banner,
                            ] {
                                ui.selectable_value(&mut picked, choice, choice.label());
                            }
                        });
                    ui.label(size_caption(&picked.recommended_size()));
                });
                if picked != layout {
                    self.engine.set_screen_layout(picked);
                    self.last_now_playing = Instant::now() - Duration::from_secs(10);
                    self.marquee_anchor = Instant::now();
                    self.marquee_offset = 0;
                    self.dirty = true;
                }
                ui.label(
                    RichText::new(layout_hint(picked))
                        .size(13.0)
                        .color(text_secondary()),
                );
                if picked == config::ScreenLayout::BigPicture {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Choose image...").clicked() {
                            let start =
                                icon_picker_start(&self.engine.config.settings.last_icon_dir);
                            if let Some(path) = pick_image_file(&start) {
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
                        ui.label(size_caption("Recommended 800×480"));
                    });
                    if self.engine.config.settings.big_picture_path.is_empty() {
                        ui.label(
                            RichText::new("No background yet. The dials still show on a dark screen.")
                                .size(13.0)
                                .color(text_secondary()),
                        );
                    }
                }
                let mut display = self.engine.config.settings.display_brightness;
                if ui
                    .add(Slider::new(&mut display, 1..=100).text("screen brightness"))
                    .changed()
                {
                    self.engine.set_display_brightness(display);
                    self.dirty = true;
                }
                ui.label(
                    RichText::new("Dim screen after")
                        .size(14.0)
                        .color(text_primary()),
                );
                if let Some(secs) = timeout_choice(
                    ui,
                    "dim-after",
                    self.engine.config.settings.dim_after_secs,
                    DIM_CHOICES,
                ) {
                    self.engine.set_dim_after(secs);
                    self.dirty = true;
                }
                ui.label(
                    RichText::new("Turn screen off after")
                        .size(14.0)
                        .color(text_primary()),
                );
                if let Some(secs) = timeout_choice(
                    ui,
                    "screen-off",
                    self.engine.config.settings.screen_off_after_secs,
                    OFF_CHOICES,
                ) {
                    self.engine.set_screen_off_after(secs);
                    self.dirty = true;
                }
                ui.label(
                    RichText::new(
                        "Dim lowers the backlight after you stop using the knobs. Off blanks the screen later. Never skips that step. Touch a knob to bring the brightness back.",
                    )
                    .size(13.0)
                    .color(text_secondary()),
                );
                let mut login = self.engine.config.settings.start_on_login;
                if ui.checkbox(&mut login, "Start on login").changed() {
                    match crate::autostart::set_enabled(login) {
                        Ok(()) => self.engine.set_start_on_login(login),
                        Err(err) => {
                            self.engine.config_note = Some(format!("Start on login: {err}"));
                        }
                    }
                }
                ui.label(
                    RichText::new(
                        "A dial press mutes every app on that dial. Turning it up unmutes them and sets them all to the same level. Mix Create page buttons move between groups of four slots.",
                    )
                    .size(12.0)
                    .color(text_secondary()),
                );
            });
    }

    fn simulator(&mut self, ui: &mut egui::Ui) {
        Frame::none()
            .fill(Color32::from_rgb(36, 32, 28))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Hardware simulator").strong());
                ui.label(
                    RichText::new(
                        "These buttons stand in for the real dials. Quit and run without --demo on the machine that has the mixer.",
                    )
                    .size(12.0)
                    .color(text_secondary()),
                );
                ui.horizontal_wrapped(|ui| {
                    for dial in DialId::ALL {
                        ui.group(|ui| {
                            ui.label(dial.to_string());
                            ui.horizontal(|ui| {
                                if ui.button("−").clicked() {
                                    self.engine.handle_inputs(&[InputEvent::Dial {
                                        dial,
                                        delta: -1,
                                    }]);
                                    self.dirty = true;
                                }
                                if ui.button("+").clicked() {
                                    self.engine.handle_inputs(&[InputEvent::Dial { dial, delta: 1 }]);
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

fn app_icon() -> egui::viewport::IconData {
    let (width, height, rgba) = rasterize_app_icon(256);
    egui::viewport::IconData { rgba, width, height }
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

fn size_caption(size: &str) -> RichText {
    RichText::new(size).size(13.0).color(text_secondary())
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
            "Each dial uses a tall picture. Without one, its icon is scaled up sharp."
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

fn pick_image_file(start: &std::path::Path) -> Option<std::path::PathBuf> {
    // One filter lists PNG and JPEG together. A PNG-only filter hides .jpg
    // files in the Windows dialog, which is what made them look missing.
    rfd::FileDialog::new()
        .set_title("Choose a dial icon")
        .set_directory(start)
        .add_filter(
            "PNG and JPEG",
            &["png", "jpg", "jpeg", "PNG", "JPG", "JPEG"],
        )
        .add_filter("All files", &["*"])
        .pick_file()
}

fn icon_label(icon: &str) -> &'static str {
    if icon == crate::icons::DISCORD {
        "Discord"
    } else if icon == crate::icons::SPOTIFY {
        "Spotify"
    } else if icon == crate::icons::RED_PORTRAIT {
        "Red Portrait"
    } else if icon.starts_with(crate::icons::FILE_PREFIX) {
        "Custom image"
    } else {
        "None"
    }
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

const CARD: Color32 = Color32::from_rgb(28, 32, 40);

fn text_primary() -> Color32 {
    Color32::from_rgb(244, 246, 250)
}

fn text_secondary() -> Color32 {
    Color32::from_rgb(198, 206, 218)
}

#[cfg(test)]
mod tests {
    use super::rasterize_app_icon;

    #[test]
    fn bundled_icon_is_square_rgba() {
        let (width, height, rgba) = rasterize_app_icon(32);
        assert_eq!((width, height), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.iter().any(|byte| *byte != 0));
    }
}

fn apply_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.visuals.dark_mode = true;
    style.visuals.window_fill = Color32::from_rgb(14, 16, 20);
    style.visuals.panel_fill = Color32::from_rgb(14, 16, 20);
    style.visuals.faint_bg_color = CARD;
    style.visuals.extreme_bg_color = Color32::from_rgb(12, 14, 18);
    style.visuals.code_bg_color = Color32::from_rgb(12, 14, 18);
    style.visuals.override_text_color = Some(text_primary());
    let text = Stroke::new(1.0_f32, text_primary());
    style.visuals.widgets.noninteractive.fg_stroke = text;
    style.visuals.widgets.noninteractive.bg_fill = CARD;
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.inactive.fg_stroke = text;
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 56, 72);
    style.visuals.widgets.hovered.fg_stroke = text;
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(58, 68, 88);
    style.visuals.widgets.active.fg_stroke = text;
    style.visuals.widgets.open.bg_fill = Color32::from_rgb(36, 42, 54);
    style.visuals.widgets.open.fg_stroke = text;
    style.visuals.selection.bg_fill = Color32::from_rgb(56, 84, 122);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(120, 164, 214));
    ctx.set_style(style);
}
