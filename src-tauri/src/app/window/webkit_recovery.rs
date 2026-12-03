use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tauri::Webview;
use webkit2gtk::{glib::prelude::ObjectExt, WebViewExt};

pub(in crate::app) fn install(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|platform| {
        let view = platform.inner();
        let last_reload = Rc::new(Cell::new(None::<Instant>));
        let reload_pending = Rc::new(Cell::new(false));
        view.connect_web_process_terminated(move |view, reason| {
            log::warn!(target: "agentero::window", "main WebKit process terminated: {reason:?}");
            if reload_pending.get() {
                return;
            }
            let delay = last_reload.get().map_or(Duration::ZERO, |time| {
                Duration::from_secs(10).saturating_sub(time.elapsed())
            });
            if delay.is_zero() {
                last_reload.set(Some(Instant::now()));
                view.reload();
            } else {
                reload_pending.set(true);
                let view = view.downgrade();
                let last_reload = Rc::clone(&last_reload);
                let reload_pending = Rc::clone(&reload_pending);
                webkit2gtk::glib::timeout_add_local_once(delay, move || {
                    reload_pending.set(false);
                    if let Some(view) = view.upgrade() {
                        last_reload.set(Some(Instant::now()));
                        view.reload();
                    }
                });
            }
        });
    })
}
