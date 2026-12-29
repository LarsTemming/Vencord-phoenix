/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The settings window.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2,
};
use serde_json::{Value, json};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow};

use crate::{
    ICON, autostart,
    discord::{has_vencord, is_phoenix, windows},
    pause,
    settings::{Kind, Plugin, Setting, Values, read_plugins},
    shared::wide,
};

const TITLE: &str = "Vencord settings";
const BACKGROUND: Color32 = Color32::from_rgb(0x1e, 0x1f, 0x22);
const CARD: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
const FIELD: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x1e);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf3, 0xf5);
const WEAK: Color32 = Color32::from_rgb(0xb5, 0xba, 0xc1);
const BLUE: Color32 = Color32::from_rgb(0x58, 0x65, 0xf2);
const GREEN: Color32 = Color32::from_rgb(0x23, 0xa5, 0x5a);
const YELLOW: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x32);
const RED: Color32 = Color32::from_rgb(0xf2, 0x3f, 0x43);
const GRAY: Color32 = Color32::from_rgb(0x80, 0x84, 0x8e);

const STATUS_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Status {
    Closed,
    WithoutVencord,
    Running,
}

impl Status {
    fn find() -> Self {
        let phoenix = windows()
            .into_iter()
            .map(|window| window.process)
            .find(|&process| is_phoenix(process, &["Discord", "DiscordPTB", "DiscordCanary"]));
        match phoenix {
            None => Self::Closed,
            Some(process) if has_vencord(process) => Self::Running,
            Some(_) => Self::WithoutVencord,
        }
    }
}

struct App {
    plugins: Vec<Plugin>,
    values: Values,
    search: String,
    is_autostart_on: bool,
    status: Status,
    /// Why Vencord doesn't load, if it is paused
    paused: Option<String>,
    checked_at: Instant,
    error: Option<String>,
}

fn toggle(ui: &mut Ui, is_on: &mut bool, name: &str) {
    let (area, mut response) = ui.allocate_exact_size(vec2(40.0, 24.0), Sense::click());
    if response.clicked() {
        *is_on = !*is_on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *is_on, name));

    let position = ui.ctx().animate_bool_responsive(response.id, *is_on);
    let color = GRAY.lerp_to_gamma(GREEN, position);
    let painter = ui.painter();
    painter.rect_filled(area, 12.0, color);
    if response.has_focus() {
        painter.rect_stroke(area.expand(2.0), 14.0, Stroke::new(2.0, BLUE), StrokeKind::Outside);
    }
    let x = egui::lerp(area.left() + 12.0..=area.right() - 12.0, position);
    painter.circle_filled(egui::pos2(x, area.center().y), 9.0, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().fill(CARD).corner_radius(8).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(8.0);
}

/// A title and description, with a switch on the right.
fn switch_row(ui: &mut Ui, title: RichText, description: &str, is_on: &mut bool) {
    let name = title.text().to_owned();
    ui.horizontal_top(|ui| {
        let width = ui.available_width() - 56.0;
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.label(title.color(TEXT));
            ui.label(RichText::new(description).color(WEAK));
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| toggle(ui, is_on, &name));
    });
}

fn setting_row(ui: &mut Ui, setting: &Setting, values: &mut Values) {
    let current = values.get(&setting.key).unwrap_or(&setting.default).clone();
    let title = RichText::new(&setting.title);
    if let Kind::Switch = setting.kind {
        let mut is_on = current.as_bool().unwrap_or(false);
        let before = is_on;
        switch_row(ui, title, &setting.description, &mut is_on);
        if is_on != before {
            values.set(&setting.key, is_on.into());
        }
        return;
    }

    ui.label(title.color(TEXT));
    ui.label(RichText::new(&setting.description).color(WEAK));
    ui.add_space(2.0);
    let changed: Option<Value> = match &setting.kind {
        Kind::Switch => None,
        Kind::Text { is_multiline } => {
            let mut text = current.as_str().unwrap_or_default().to_owned();
            let field = if *is_multiline {
                egui::TextEdit::multiline(&mut text).desired_rows(4)
            } else {
                egui::TextEdit::singleline(&mut text)
            };
            ui.add(field.desired_width(f32::INFINITY)).changed().then(|| text.into())
        }
        Kind::Number { min, max } => {
            let mut number = current.as_f64().unwrap_or(0.0);
            let range = min.unwrap_or(f64::MIN)..=max.unwrap_or(f64::MAX);
            ui.add(egui::DragValue::new(&mut number).range(range)).changed().then(|| as_number(number))
        }
        Kind::Slider { min, max } => {
            let mut number = current.as_f64().unwrap_or(*min);
            ui.add(egui::Slider::new(&mut number, *min..=*max)).changed().then(|| as_number(number))
        }
        Kind::Select(options) => {
            let mut choice = current.as_str().unwrap_or_default().to_owned();
            let label = options.iter().find(|(value, _)| *value == choice).map_or("", |(_, label)| label);
            egui::ComboBox::from_id_salt(&setting.key).width(260.0).selected_text(label).show_ui(ui, |ui| {
                for (value, label) in options {
                    ui.selectable_value(&mut choice, value.clone(), label);
                }
            });
            (current != choice.as_str()).then(|| choice.into())
        }
    };
    if let Some(value) = changed {
        values.set(&setting.key, value);
    }
}

/// Whole numbers without a decimal point, like Vencord writes them.
fn as_number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 1e15 { json!(number as i64) } else { json!(number) }
}

fn plugin_card(ui: &mut Ui, plugin: &Plugin, values: &mut Values) {
    card(ui, |ui| {
        let title = RichText::new(&plugin.name).size(16.0).strong();
        let mut is_on = plugin.is_required || values.is_on(&plugin.name, plugin.is_on_by_default);
        if plugin.is_required {
            ui.label(title.color(TEXT));
            ui.label(RichText::new("Always on").color(WEAK));
        } else {
            let before = is_on;
            switch_row(ui, title, &plugin.description, &mut is_on);
            if is_on != before {
                values.set(&plugin.name, is_on.into());
            }
        }
        ui.add_space(4.0);
        if !plugin.help.is_empty() {
            egui::CollapsingHeader::new("What does this do?").id_salt((&plugin.name, "help")).show(ui, |ui| {
                ui.label(RichText::new(&plugin.help).color(TEXT));
            });
        }
        if is_on && !plugin.settings.is_empty() {
            egui::CollapsingHeader::new("Options").id_salt(&plugin.name).show(ui, |ui| {
                for setting in &plugin.settings {
                    ui.add_space(6.0);
                    setting_row(ui, setting, values);
                }
            });
        }
    });
}

impl App {
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Vencord").size(24.0).strong().color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, color) = match self.status {
                    Status::Running => ("Running in Discord", GREEN),
                    Status::WithoutVencord => ("Discord is open without Vencord", YELLOW),
                    Status::Closed => ("Discord Phoenix is closed", GRAY),
                };
                ui.label(RichText::new(text).color(WEAK));
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.0, color);
            });
        });
        ui.label(RichText::new("Unofficial version for Discord Phoenix. Changes apply right away.").color(WEAK));
        ui.add_space(12.0);

        for error in [&self.error, &self.values.error].into_iter().flatten() {
            ui.label(RichText::new(error).color(RED));
            ui.add_space(8.0);
        }

        if let Some(reason) = &self.paused {
            let mut is_ended = false;
            card(ui, |ui| {
                ui.label(RichText::new("Vencord is paused").size(16.0).strong().color(YELLOW));
                let text = "Discord now starts without it. If this happens again, try turning off some plugins first.";
                ui.label(RichText::new(format!("{reason} {text}")).color(WEAK));
                ui.add_space(4.0);
                is_ended = ui.button("Load Vencord again").clicked();
            });
            if is_ended {
                self.error = pause::end().err().map(|error| format!("Could not end the pause: {error}"));
                self.paused = pause::reason();
            }
        }

        card(ui, |ui| {
            let mut is_on = self.is_autostart_on;
            switch_row(
                ui,
                RichText::new("Load Vencord when Discord starts").size(16.0).strong(),
                "Starts with Windows and waits in the background, with an icon next to the clock.",
                &mut is_on,
            );
            if is_on != self.is_autostart_on {
                self.error = autostart::set(is_on).err().map(|error| format!("Could not change this: {error}"));
                self.is_autostart_on = autostart::is_on();
            }
        });

        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search plugins")
                .margin(Margin::symmetric(12, 8))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(12.0);
    }
}

impl eframe::App for App {
    fn logic(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        if self.checked_at.elapsed() >= STATUS_INTERVAL {
            self.checked_at = Instant::now();
            self.status = Status::find();
            self.paused = pause::reason();
            self.is_autostart_on = autostart::is_on();
            self.values.reload();
        }
        context.request_repaint_after(self.values.save_later().unwrap_or(STATUS_INTERVAL));
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        Frame::new().fill(BACKGROUND).inner_margin(Margin { left: 24, right: 12, top: 20, bottom: 0 }).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                Frame::new().inner_margin(Margin { right: 12, bottom: 16, ..Margin::ZERO }).show(ui, |ui| {
                    self.header(ui);
                    let search = self.search.trim().to_lowercase();
                    let mut found = false;
                    for plugin in &self.plugins {
                        let text = format!("{} {}", plugin.name, plugin.description).to_lowercase();
                        if text.contains(&search) {
                            found = true;
                            plugin_card(ui, plugin, &mut self.values);
                        }
                    }
                    if !found && !self.plugins.is_empty() {
                        ui.label(RichText::new("No plugins found").color(WEAK));
                    }
                });
            });
        });
        if let Some(wait) = self.values.save_later() {
            ui.ctx().request_repaint_after(wait);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.values.save();
    }
}

fn set_style(context: &egui::Context) {
    // The same font as the rest of Windows
    let mut fonts = FontDefinitions::default();
    if let Ok(font) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("Segoe UI".into(), FontData::from_owned(font).into());
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "Segoe UI".into());
    }
    context.set_fonts(fonts);
    context.set_theme(egui::Theme::Dark);
    context.all_styles_mut(|style| {
        for font in style.text_styles.values_mut() {
            font.size = 14.0;
        }
        style.spacing.item_spacing = vec2(8.0, 4.0);
        style.spacing.button_padding = vec2(10.0, 6.0);
        style.spacing.interact_size.y = 28.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = CARD;
        visuals.extreme_bg_color = FIELD;
        visuals.text_edit_bg_color = Some(FIELD);
        visuals.selection.bg_fill = BLUE;
        visuals.hyperlink_color = BLUE;
        let widgets = &mut visuals.widgets;
        for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            widget.corner_radius = CornerRadius::same(6);
            widget.weak_bg_fill = FIELD;
            widget.fg_stroke.color = TEXT;
        }
    });
}

fn program_folder() -> Result<PathBuf, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(program.with_file_name(""))
}

pub fn show() -> Result<(), String> {
    let window = unsafe { FindWindowW(std::ptr::null(), wide(TITLE).as_ptr()) };
    if !window.is_null() {
        unsafe {
            ShowWindow(window, SW_RESTORE);
            SetForegroundWindow(window);
        }
        return Ok(());
    }

    let mut viewport =
        egui::ViewportBuilder::default().with_inner_size([640.0, 720.0]).with_min_inner_size([420.0, 320.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let create = |context: &eframe::CreationContext| {
        set_style(&context.egui_ctx);
        let (plugins, error) = match program_folder().and_then(|folder| read_plugins(&folder)) {
            Ok(plugins) => (plugins, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let app = App {
            plugins,
            values: Values::read(),
            search: String::new(),
            is_autostart_on: autostart::is_on(),
            status: Status::find(),
            paused: pause::reason(),
            checked_at: Instant::now(),
            error,
        };
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    eframe::run_native(TITLE, options, Box::new(create)).map_err(|error| error.to_string())
}
