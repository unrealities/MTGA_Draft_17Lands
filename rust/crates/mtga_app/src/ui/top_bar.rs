//! Top bar: draft status, dataset selectors, demo controls.

use eframe::egui::{self, ComboBox, RichText, Ui};

use super::MtgaApp;
use super::widgets::dot;
use crate::draft::DraftStatus;
use crate::theme;

fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in values {
        if !out.iter().any(|o| o == v) {
            out.push(v.to_string());
        }
    }
    out
}

impl MtgaApp {
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            self.status(ui);
            ui.separator();
            if self.live.is_none() {
                self.selectors(ui);
            }
            ui.separator();
            self.demo_controls(ui);
        });
    }

    fn status(&self, ui: &mut Ui) {
        let (color, text) = match self.snapshot.status {
            DraftStatus::Drafting if self.snapshot.pack_number == 0 => {
                (theme::SUCCESS, self.snapshot.event.clone())
            }
            DraftStatus::Drafting => (
                theme::SUCCESS,
                format!(
                    "Pack {} Pick {}",
                    self.snapshot.pack_number, self.snapshot.pick_number
                ),
            ),
            DraftStatus::Complete => (theme::ACCENT_BRIGHT, "Draft complete".to_string()),
            DraftStatus::Waiting => (theme::TEXT_MUTED, "Waiting for draft...".to_string()),
        };
        dot(ui, color);
        ui.label(RichText::new(text).strong().color(color));
        let source = self.live.as_ref().map_or_else(
            || self.source.describe(),
            |live| format!("Arena log: {}", live.log.display()),
        );
        ui.label(RichText::new(source).color(theme::TEXT_MUTED));
        if let Some(file) = self.current_file() {
            ui.label(RichText::new(file.label()).color(theme::TEXT_MUTED));
        }
        if self.loading.is_some() {
            ui.spinner();
        }
        if let Some(err) = &self.error {
            ui.label(RichText::new(format!("⚠ {err}")).color(theme::ERROR));
        }
        if let Some(note) = &self.live_note {
            ui.label(RichText::new(note).color(theme::WARNING));
        }
    }

    fn selectors(&mut self, ui: &mut Ui) {
        if self.files.is_empty() {
            ui.label(RichText::new("No dataset files found").color(theme::WARNING));
            return;
        }
        let ctx = ui.ctx().clone();
        let (cur_set, cur_event, cur_users) = match self.current_file() {
            Some(f) => (f.set.clone(), f.event.clone(), f.users.clone()),
            None => (String::new(), String::new(), String::new()),
        };
        let sets = distinct(self.files.iter().map(|f| f.set.as_str()));
        let events = distinct(
            self.files
                .iter()
                .filter(|f| f.set == cur_set)
                .map(|f| f.event.as_str()),
        );
        let users = distinct(
            self.files
                .iter()
                .filter(|f| f.set == cur_set && f.event == cur_event)
                .map(|f| f.users.as_str()),
        );

        let mut choice: Option<(String, String, String)> = None;
        ui.label("Set");
        ComboBox::from_id_salt("set")
            .selected_text(&cur_set)
            .width(120.0)
            .show_ui(ui, |ui| {
                for s in &sets {
                    if ui.selectable_label(*s == cur_set, s).clicked() {
                        choice = Some((s.clone(), cur_event.clone(), cur_users.clone()));
                    }
                }
            });
        ui.label("Event");
        ComboBox::from_id_salt("event")
            .selected_text(&cur_event)
            .width(130.0)
            .show_ui(ui, |ui| {
                for e in &events {
                    if ui.selectable_label(*e == cur_event, e).clicked() {
                        choice = Some((cur_set.clone(), e.clone(), cur_users.clone()));
                    }
                }
            });
        ui.label("Users");
        ComboBox::from_id_salt("users")
            .selected_text(&cur_users)
            .width(90.0)
            .show_ui(ui, |ui| {
                for u in &users {
                    if ui.selectable_label(*u == cur_users, u).clicked() {
                        choice = Some((cur_set.clone(), cur_event.clone(), u.clone()));
                    }
                }
            });
        if let Some((set, event, users)) = choice {
            self.choose_dataset(&ctx, &set, &event, &users);
        }
    }

    fn demo_controls(&mut self, ui: &mut Ui) {
        if !self.source.interactive() {
            return;
        }
        let top = self.selected_id();
        let can_pick = self.snapshot.status == DraftStatus::Drafting && top.is_some();
        if ui
            .add_enabled(can_pick, egui::Button::new("Take selected"))
            .on_hover_text("Double-clicking a row does the same")
            .clicked()
            && let Some(id) = top
        {
            self.pick(&id);
        }
        if ui.button("New draft").clicked() {
            self.source.restart();
        }
    }
}
