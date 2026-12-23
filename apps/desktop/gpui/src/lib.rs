#![deny(unsafe_code)]

pub mod cad_viewport;
pub mod chat_model;
pub mod midi;
pub mod runtime;
pub mod shell;

use creo_ui_gpui::{CreoAppThemeExt, logical_px};
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, size};
use gpui_platform::application;

const DEFAULT_WIDTH: f32 = 1360.0;
const DEFAULT_HEIGHT: f32 = 860.0;
const MIN_WIDTH: f32 = 960.0;
const MIN_HEIGHT: f32 = 640.0;

pub fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let (handle, event_rx) = runtime::spawn_runtime()?;

    application().run(move |cx| {
        cx.init_creo_ui();
        cx.set_creo_theme_id(chat_model::GfpTheme::OldSchool.creo_theme_id());

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            size(logical_px(DEFAULT_WIDTH), logical_px(DEFAULT_HEIGHT)),
            cx,
        ));
        let options = WindowOptions {
            window_bounds: Some(bounds),
            window_min_size: Some(size(logical_px(MIN_WIDTH), logical_px(MIN_HEIGHT))),
            focus: true,
            show: true,
            ..Default::default()
        };

        let open_task = cx.open_window(options, move |window, cx| {
            cx.new(|cx| shell::GfpShell::new(handle, event_rx, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(err) = open_task.await {
                tracing::error!(%err, "failed to open GFP GPUI window");
                cx.update(|cx| cx.quit());
            } else {
                tracing::info!("[gfp-gpui] ready");
            }
        })
        .detach();
        cx.activate(true);
    });

    Ok(())
}
