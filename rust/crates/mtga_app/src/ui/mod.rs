//! The egui app: window layout and UI state. Data work lives in `session` and
//! `draft`; this module only draws and forwards clicks.
//!
//! Layout follows the Python dashboard: top bar, current-pack table with the
//! seen-cards tracker below it, a collapsible sidebar, and bottom tabs.

mod deck_panel;
mod overlay;
mod pack_table;
mod sidebar;
mod tabs;
mod top_bar;
mod widgets;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, Frame, Margin, Panel};

use crate::catalog::{self, DatasetFile};
use crate::draft::{DemoDraft, DraftSnapshot, DraftSource, WaitingSource};
use crate::images::ImageCache;
use crate::live::{self, LiveDraft};
use crate::session::{Analysis, Session};
use crate::theme;

use pack_table::Sort;
use tabs::Tab;

/// How to run the demo draft.
#[derive(Debug, Clone, Copy)]
pub struct DemoOptions {
    pub pool: usize,
    pub seed: u64,
}

/// Everything the app needs from `main`.
pub struct Config {
    pub files: Vec<DatasetFile>,
    /// Dataset to load at start.
    pub initial: Option<PathBuf>,
    /// `Some` runs the demo draft; `None` waits for a real source.
    pub demo: Option<DemoOptions>,
    pub live: Option<live::Config>,
    pub overlay: bool,
    pub image_dir: PathBuf,
}

/// Interface state that is not data.
pub(crate) struct UiState {
    sort: Sort,
    selected: Option<String>,
    tab: Tab,
    tabs_visible: bool,
    sidebar_visible: bool,
}

struct Loading {
    path: PathBuf,
    done: Receiver<Result<Session, String>>,
}

pub struct MtgaApp {
    files: Vec<DatasetFile>,
    current: Option<PathBuf>,
    session: Option<Session>,
    loading: Option<Loading>,
    error: Option<String>,
    live_note: Option<String>,
    live: Option<LiveDraft>,
    overlay: bool,
    players: i64,
    cards_per_pick: i64,
    deck_panel: deck_panel::DeckPanel,
    source: Box<dyn DraftSource>,
    demo: Option<DemoOptions>,
    snapshot: DraftSnapshot,
    analysis: Analysis,
    images: ImageCache,
    ui: UiState,
}

impl MtgaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config) -> Self {
        theme::apply(&cc.egui_ctx);
        let live = config.live.map(|options| {
            let ctx = cc.egui_ctx.clone();
            LiveDraft::spawn(options, move || ctx.request_repaint())
        });
        let mut app = Self {
            files: config.files,
            current: None,
            session: None,
            loading: None,
            error: None,
            live_note: None,
            live,
            overlay: config.overlay,
            players: 8,
            cards_per_pick: 1,
            deck_panel: deck_panel::DeckPanel::default(),
            source: Box::new(WaitingSource::default()),
            demo: config.demo,
            snapshot: DraftSnapshot::default(),
            analysis: Analysis::default(),
            images: ImageCache::new(&cc.egui_ctx, config.image_dir),
            ui: UiState {
                sort: Sort::default(),
                selected: None,
                tab: Tab::default(),
                tabs_visible: true,
                sidebar_visible: true,
            },
        };
        if let Some(path) = config.initial {
            app.load_dataset(&cc.egui_ctx, &path);
        }
        app
    }

    /// Load a dataset on a worker thread; the window keeps running meanwhile.
    pub(crate) fn load_dataset(&mut self, ctx: &egui::Context, path: &Path) {
        if self.current.as_deref() == Some(path) && self.loading.is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.deck_panel.invalidate_dataset();
        let (worker_path, ctx) = (path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Session::load(&worker_path));
            ctx.request_repaint();
        });
        self.current = Some(path.to_path_buf());
        self.error = None;
        self.loading = Some(Loading {
            path: path.to_path_buf(),
            done: rx,
        });
    }

    fn poll_loading(&mut self) {
        let Some(loading) = &self.loading else { return };
        let Ok(result) = loading.done.try_recv() else {
            return;
        };
        let path = loading.path.clone();
        self.loading = None;
        if self.current.as_deref() != Some(path.as_path()) {
            return;
        }
        match result {
            Ok(session) => {
                if let Some(options) = self.demo {
                    let event = self
                        .current_file()
                        .map(|f| f.event.clone())
                        .unwrap_or_default();
                    self.source = Box::new(DemoDraft::new(
                        session.draftable_ids(),
                        &event,
                        options.pool,
                        options.seed,
                    ));
                }
                self.session = Some(session);
                // The demo source has a new snapshot; a log source keeps its own.
                self.reanalyze();
            }
            Err(err) => {
                log::error!("loading {}: {err}", path.display());
                self.error = Some(err);
            }
        }
    }

    pub(crate) fn current_file(&self) -> Option<&DatasetFile> {
        let current = self.current.as_deref()?;
        self.files.iter().find(|f| f.path == current)
    }

    /// Switch to the dataset file for a selector choice.
    pub(crate) fn choose_dataset(
        &mut self,
        ctx: &egui::Context,
        set: &str,
        event: &str,
        users: &str,
    ) {
        let path = catalog::choose(&self.files, set, event, users).map(|f| f.path.clone());
        if let Some(path) = path {
            self.load_dataset(ctx, &path);
        }
    }

    fn poll_source(&mut self, ctx: &egui::Context) {
        if let Some(live) = &self.live {
            if let Some(update) = live.poll() {
                self.snapshot = update.snapshot;
                self.players = update.players;
                self.cards_per_pick = update.cards_per_pick;
                self.live_note = update.note;
                if self.current != update.dataset {
                    // Never score a different event against stale statistics.
                    self.current = None;
                    self.session = None;
                    self.deck_panel.invalidate_dataset();
                    self.loading = None;
                    self.error = None;
                    if let Some(path) = update.dataset {
                        self.load_dataset(ctx, &path);
                    }
                }
                self.reanalyze();
            }
            return;
        }
        if let Some(snapshot) = self.source.poll() {
            self.snapshot = snapshot;
            self.reanalyze();
        }
    }

    fn reanalyze(&mut self) {
        self.ui.selected = None;
        self.analysis = match &mut self.session {
            Some(session) => session.analyze(&self.snapshot, self.cards_per_pick, self.players),
            None => Analysis::default(),
        };
    }

    /// Take a card in the demo draft.
    pub(crate) fn pick(&mut self, id: &str) {
        self.source.pick(id);
    }

    /// The selected row's id, defaulting to the advisor's top pick.
    pub(crate) fn selected_id(&self) -> Option<String> {
        let rows = &self.analysis.rows;
        self.ui
            .selected
            .as_ref()
            .filter(|id| rows.iter().any(|r| &r.id == *id))
            .cloned()
            .or_else(|| rows.first().map(|r| r.id.clone()))
    }
}

impl eframe::App for MtgaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_source(ui.ctx());
        self.poll_loading();
        if self.overlay {
            egui::CentralPanel::default().show(ui, |ui| self.overlay(ui));
            return;
        }
        let chrome = Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(Margin::symmetric(10, 6));

        Panel::top("top_bar")
            .frame(chrome)
            .show(ui, |ui| self.top_bar(ui));
        if self.ui.tabs_visible {
            Panel::bottom("tabs")
                .resizable(true)
                .default_size(230.0)
                .min_size(120.0)
                .frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(6)))
                .show(ui, |ui| self.tabs(ui));
        } else {
            Panel::bottom("tabs_collapsed")
                .frame(chrome)
                .show(ui, |ui| self.tab_strip_collapsed(ui));
        }
        if self.ui.sidebar_visible {
            Panel::right("sidebar")
                .resizable(true)
                .default_size(300.0)
                .min_size(220.0)
                .frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(8)))
                .show(ui, |ui| self.sidebar(ui));
        }
        Panel::bottom("seen_cards")
            .resizable(true)
            .default_size(90.0)
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(8)))
            .show(ui, |ui| self.seen_cards(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(8)))
            .show(ui, |ui| {
                widgets::section_title(ui, "LIVE PACK: TACTICAL EVALUATION");
                ui.add_space(4.0);
                self.pack_table(ui);
            });
    }
}

impl MtgaApp {
    fn seen_cards(&mut self, ui: &mut egui::Ui) {
        widgets::section_title(ui, "SEEN CARDS (WHEEL TRACKER)");
        widgets::placeholder(
            ui,
            "Needs the log scanner: cards from earlier picks that may wheel will list here.",
        );
    }
}
