//! Port of `src/ui_progress.py`: status and progress updates that are safe to
//! call from any thread.
//!
//! Python holds Tk widgets (`status` is a `StringVar`, `progress` a
//! `ttk.Progressbar`, `ui` the root window). Here those three are the traits
//! [`StatusVar`], [`ProgressBar`] and [`Ui`], so the UI layer (or a test) brings
//! its own implementation.
//!
//! Differences from Python:
//! - `threading.main_thread()` has no Rust equivalent. [`UIProgress`] asks a
//!   `is_main_thread` function; the default treats the thread named `main` as
//!   the main thread. [`UIProgress::with_main_thread_check`] replaces it.
//! - `hasattr(widget, "winfo_exists")` is always true for a trait object, so
//!   those checks are dropped.
//! - `ui.after(0, callback)` raising `RuntimeError` becomes
//!   [`Ui::after`] returning `Err(UiClosed)`; the error is ignored, as in
//!   Python.
//! - `initial_progress` is shared (`Arc<Mutex<f64>>`) because the queued
//!   callback runs later on another thread and adds to it.

use std::sync::{Arc, Mutex};
use std::thread;

/// Python `StringVar`: where the status message goes.
pub trait StatusVar: Send + Sync {
    fn set(&self, message: &str);
}

/// Python `ttk.Progressbar`: `progress["value"] = ...`.
pub trait ProgressBar: Send + Sync {
    /// Python `winfo_exists()`.
    fn winfo_exists(&self) -> bool;
    fn set_value(&self, value: f64);
}

/// `ui.after(0, ...)` failed (Python `RuntimeError`, for example when the
/// event loop is not running).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the UI event loop is not available")]
pub struct UiClosed;

/// A job that [`Ui::after`] runs on the UI thread.
pub type UiJob = Box<dyn FnOnce() + Send>;

/// Python's root window (`ui`).
pub trait Ui: Send + Sync {
    /// Python `winfo_exists()`.
    fn winfo_exists(&self) -> bool;
    /// Python `update_idletasks()`.
    fn update_idletasks(&self);
    /// Python `after(0, callback)`: runs `job` on the UI thread.
    fn after(&self, job: UiJob) -> Result<(), UiClosed>;
}

fn default_is_main_thread() -> bool {
    thread::current().name() == Some("main")
}

/// Python `UIProgress`.
#[derive(Clone)]
pub struct UIProgress {
    pub progress: Option<Arc<dyn ProgressBar>>,
    pub status: Option<Arc<dyn StatusVar>>,
    pub ui: Option<Arc<dyn Ui>>,
    initial_progress: Arc<Mutex<f64>>,
    is_main_thread: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl std::fmt::Debug for UIProgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UIProgress")
            .field("has_progress", &self.progress.is_some())
            .field("has_status", &self.status.is_some())
            .field("has_ui", &self.ui.is_some())
            .field("initial_progress", &self.initial_progress())
            .finish()
    }
}

impl Default for UIProgress {
    fn default() -> Self {
        Self::new(None, None, None, 0.0)
    }
}

impl UIProgress {
    /// Python `UIProgress(progress, status, ui, initial_progress)`.
    pub fn new(
        progress: Option<Arc<dyn ProgressBar>>,
        status: Option<Arc<dyn StatusVar>>,
        ui: Option<Arc<dyn Ui>>,
        initial_progress: f64,
    ) -> Self {
        Self {
            progress,
            status,
            ui,
            initial_progress: Arc::new(Mutex::new(initial_progress)),
            is_main_thread: Arc::new(default_is_main_thread),
        }
    }

    /// Replaces the "is this the main thread" test.
    pub fn with_main_thread_check(
        mut self,
        check: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        self.is_main_thread = Arc::new(check);
        self
    }

    /// Python `initial_progress`: the running total of incremental updates.
    pub fn initial_progress(&self) -> f64 {
        *self
            .initial_progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Python `_update_ui`: lets the UI redraw if its window still exists.
    pub fn update_ui(&self) {
        if let Some(ui) = &self.ui
            && ui.winfo_exists()
        {
            ui.update_idletasks();
        }
    }

    /// Python `_update_status`: sets the status message, on the UI thread.
    pub fn update_status(&self, message: &str) {
        let Some(status) = &self.status else {
            return;
        };
        if (self.is_main_thread)() {
            status.set(message);
            self.update_ui();
        } else if let Some(ui) = &self.ui {
            let status = Arc::clone(status);
            let ui_for_job = Arc::clone(ui);
            let message = message.to_owned();
            let job: UiJob = Box::new(move || {
                if ui_for_job.winfo_exists() {
                    status.set(&message);
                }
            });
            // A closed event loop is ignored, as in Python.
            let _ = ui.after(job);
        }
    }

    /// Python `_update_progress`: adds `value` to the bar (`increment`) or
    /// sets it, on the UI thread.
    pub fn update_progress(&self, value: f64, increment: bool) {
        let Some(progress) = &self.progress else {
            return;
        };
        let apply = {
            let progress = Arc::clone(progress);
            let ui = self.ui.clone();
            let total = Arc::clone(&self.initial_progress);
            move || {
                if !progress.winfo_exists() {
                    return;
                }
                if increment {
                    let mut total = total.lock().unwrap_or_else(|e| e.into_inner());
                    *total += value;
                    progress.set_value(*total);
                } else {
                    progress.set_value(value);
                }
                if let Some(ui) = &ui
                    && ui.winfo_exists()
                {
                    ui.update_idletasks();
                }
            }
        };
        if (self.is_main_thread)() {
            apply();
        } else if let Some(ui) = &self.ui {
            let _ = ui.after(Box::new(apply));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakeStatus(Mutex<Vec<String>>);
    impl StatusVar for FakeStatus {
        fn set(&self, message: &str) {
            self.0.lock().unwrap().push(message.to_owned());
        }
    }

    struct FakeBar {
        exists: bool,
        values: Mutex<Vec<f64>>,
    }
    impl FakeBar {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                exists: true,
                values: Mutex::new(Vec::new()),
            })
        }
    }
    impl ProgressBar for FakeBar {
        fn winfo_exists(&self) -> bool {
            self.exists
        }
        fn set_value(&self, value: f64) {
            self.values.lock().unwrap().push(value);
        }
    }

    #[derive(Default)]
    struct FakeUi {
        idle_calls: AtomicUsize,
        closed: bool,
        queued: Mutex<Vec<UiJob>>,
    }
    impl Ui for FakeUi {
        fn winfo_exists(&self) -> bool {
            true
        }
        fn update_idletasks(&self) {
            self.idle_calls.fetch_add(1, Ordering::SeqCst);
        }
        fn after(&self, job: UiJob) -> Result<(), UiClosed> {
            if self.closed {
                return Err(UiClosed);
            }
            self.queued.lock().unwrap().push(job);
            Ok(())
        }
    }

    fn main_thread(p: UIProgress) -> UIProgress {
        p.with_main_thread_check(|| true)
    }

    fn background_thread(p: UIProgress) -> UIProgress {
        p.with_main_thread_check(|| false)
    }

    /// tests/test_ui_progress.py::test_ui_progress_init
    #[test]
    fn test_ui_progress_init() {
        let progress = UIProgress::new(Some(FakeBar::new()), None, None, 0.0);
        assert_eq!(progress.initial_progress(), 0.0);
        assert_eq!(UIProgress::default().initial_progress(), 0.0);
    }

    /// tests/test_ui_progress.py::test_update_status_main_thread
    #[test]
    fn test_update_status_main_thread() {
        let status = Arc::new(FakeStatus::default());
        let ui = Arc::new(FakeUi::default());
        let progress = main_thread(UIProgress::new(
            None,
            Some(status.clone()),
            Some(ui.clone()),
            0.0,
        ));
        progress.update_status("Loading...");
        assert_eq!(*status.0.lock().unwrap(), ["Loading..."]);
        assert_eq!(ui.idle_calls.load(Ordering::SeqCst), 1);
    }

    /// tests/test_ui_progress.py::test_update_status_background_thread
    #[test]
    fn test_update_status_background_thread() {
        let status = Arc::new(FakeStatus::default());
        let ui = Arc::new(FakeUi::default());
        let progress = background_thread(UIProgress::new(
            None,
            Some(status.clone()),
            Some(ui.clone()),
            0.0,
        ));
        progress.update_status("Loading...");
        // Nothing happens until the UI thread runs the queued job.
        assert!(status.0.lock().unwrap().is_empty());
        let job = ui.queued.lock().unwrap().pop().expect("job queued");
        job();
        assert_eq!(*status.0.lock().unwrap(), ["Loading..."]);
    }

    #[test]
    fn update_status_without_status_does_nothing() {
        let ui = Arc::new(FakeUi::default());
        let progress = main_thread(UIProgress::new(None, None, Some(ui.clone()), 0.0));
        progress.update_status("ignored");
        assert_eq!(ui.idle_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn background_status_without_ui_is_dropped() {
        let status = Arc::new(FakeStatus::default());
        let progress = background_thread(UIProgress::new(None, Some(status.clone()), None, 0.0));
        progress.update_status("dropped");
        assert!(status.0.lock().unwrap().is_empty());
    }

    #[test]
    fn closed_event_loop_is_ignored() {
        let status = Arc::new(FakeStatus::default());
        let ui = Arc::new(FakeUi {
            closed: true,
            ..FakeUi::default()
        });
        let progress = background_thread(UIProgress::new(
            Some(FakeBar::new()),
            Some(status),
            Some(ui),
            0.0,
        ));
        progress.update_status("x");
        progress.update_progress(5.0, true);
        assert_eq!(progress.initial_progress(), 0.0);
    }

    /// tests/test_ui_progress.py::test_update_progress_main_thread
    #[test]
    fn test_update_progress_main_thread() {
        let bar = FakeBar::new();
        let ui = Arc::new(FakeUi::default());
        let progress = main_thread(UIProgress::new(
            Some(bar.clone()),
            None,
            Some(ui.clone()),
            0.0,
        ));
        progress.update_progress(10.0, true);
        assert_eq!(progress.initial_progress(), 10.0);
        progress.update_progress(50.0, false);
        assert_eq!(*bar.values.lock().unwrap(), [10.0, 50.0]);
        // An absolute value leaves the running total alone.
        assert_eq!(progress.initial_progress(), 10.0);
        assert_eq!(ui.idle_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn update_progress_background_thread_applies_in_the_job() {
        let bar = FakeBar::new();
        let ui = Arc::new(FakeUi::default());
        let progress = background_thread(UIProgress::new(
            Some(bar.clone()),
            None,
            Some(ui.clone()),
            2.0,
        ));
        progress.update_progress(3.0, true);
        assert!(bar.values.lock().unwrap().is_empty());
        let job = ui.queued.lock().unwrap().pop().unwrap();
        job();
        assert_eq!(*bar.values.lock().unwrap(), [5.0]);
        assert_eq!(progress.initial_progress(), 5.0);
    }

    #[test]
    fn missing_bar_window_skips_the_update() {
        let bar = Arc::new(FakeBar {
            exists: false,
            values: Mutex::new(Vec::new()),
        });
        let progress = main_thread(UIProgress::new(Some(bar.clone()), None, None, 0.0));
        progress.update_progress(10.0, true);
        assert!(bar.values.lock().unwrap().is_empty());
        assert_eq!(progress.initial_progress(), 0.0);
    }

    #[test]
    fn default_main_thread_check_uses_the_thread_name() {
        let progress = UIProgress::default();
        let named = thread::Builder::new()
            .name("main".into())
            .spawn(move || (progress.is_main_thread)())
            .unwrap()
            .join()
            .unwrap();
        assert!(named);
        let other = UIProgress::default();
        let unnamed = thread::spawn(move || (other.is_main_thread)())
            .join()
            .unwrap();
        assert!(!unnamed);
    }
}
