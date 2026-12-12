use gtk::prelude::*;
use tauri::{LogicalPosition, LogicalSize, Webview};

pub(in crate::app) fn configure_main_webview(webview: &Webview) -> tauri::Result<()> {
    webview.with_webview(|platform| {
        let view = platform.inner();
        if let Some(container) = view.parent().and_downcast::<gtk::Box>() {
            let overlay = gtk::Overlay::new();
            container.remove(&view);
            overlay.add(&view);
            container.pack_start(&overlay, true, true, 0);
            overlay.show();
        }
    })
}

pub(super) async fn position_chat_sidebar(
    webview: &Webview,
    position: LogicalPosition<f64>,
    size: LogicalSize<f64>,
) -> Result<(), String> {
    let (send, receive) = tokio::sync::oneshot::channel();
    webview
        .with_webview(move |platform| {
            let view = platform.inner();
            let result = place_chat_view(&view).map(|()| {
                view.set_halign(gtk::Align::Start);
                view.set_valign(gtk::Align::Start);
                view.set_margin_start(position.x.round() as i32);
                view.set_margin_top(position.y.round() as i32);
                view.set_size_request(size.width.round() as i32, size.height.round() as i32);
            });
            let _ = send.send(result);
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|error| error.to_string())?
        .map_err(str::to_owned)
}

fn place_chat_view(view: &webkit2gtk::WebView) -> Result<(), &'static str> {
    let parent = view.parent().ok_or("chat_webview_parent_missing")?;
    if parent.is::<gtk::Overlay>() {
        return Ok(());
    }

    let container = parent
        .downcast::<gtk::Box>()
        .map_err(|_| "chat_webview_parent_invalid")?;
    let overlay = container
        .children()
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::Overlay>().ok())
        .ok_or("chat_webview_overlay_missing")?;
    container.remove(view);
    overlay.add_overlay(view);
    Ok(())
}
