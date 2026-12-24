#![deny(unsafe_code)]

pub mod cad_viewport;
pub mod chat_model;
pub mod docs_model;
pub mod editor_link;
pub mod estimate_model;
pub mod rack_host;
pub mod runtime;
pub mod shell;

use creo_ui_gpui::{CreoAppThemeExt, logical_px};
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, size};
use gpui_platform::application;

const DEFAULT_WIDTH: f32 = 1360.0;
const DEFAULT_HEIGHT: f32 = 860.0;
const MIN_WIDTH: f32 = 960.0;
const MIN_HEIGHT: f32 = 640.0;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn install_macos_app_icon() {
    use objc2::AnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{MainThreadMarker, NSData};

    const ICON_ICNS: &[u8] = include_bytes!("../../native/assets/icon.icns");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON_ICNS);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: `MainThreadMarker` でメインスレッド実行を保証しており、`image` は有効な `NSImage` インスタンス。
    unsafe {
        app.setApplicationIconImage(Some(&image));
    }
}

#[cfg(not(target_os = "macos"))]
fn install_macos_app_icon() {}

pub fn run() -> anyhow::Result<()> {
    // QUIC (`lnx-client`) 接続のため aws-lc-rs CryptoProvider を起動時に 1 回登録する
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let (handle, event_rx) = runtime::spawn_runtime()?;
    let gear_shutdown_slot = rack_host::new_gear_shutdown_slot();
    let quit_slot = gear_shutdown_slot.clone();

    application().run(move |cx| {
        install_macos_app_icon();
        cx.init_creo_ui();
        cx.set_creo_theme_id(chat_model::GfpTheme::OldSchool.creo_theme_id());

        cx.on_app_quit(move |_cx| {
            let slot = quit_slot.clone();
            async move {
                rack_host::shutdown_gear_slot_blocking(&slot);
            }
        })
        .detach();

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

        let slot_for_window = gear_shutdown_slot.clone();
        let open_task = cx.open_window(options, move |window, cx| {
            cx.new(|cx| shell::GfpShell::new(handle, event_rx, slot_for_window, window, cx))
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
