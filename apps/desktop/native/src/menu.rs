//! muda メニューバー — macOS の NSApp menu（Edit の copy/paste を成立させる器）。
//!
//! **なぜ必要か**: macOS の WKWebView は Cmd+C/V/X/A を responder chain 経由で受け取り、
//! その終端に「アプリの Edit メニュー項目」があることを前提にしている。メニューを持たない
//! tao アプリでは WebView 内の input に paste が一切届かない（2026-08-26 実案件で発覚:
//! プロジェクト名も Composer も paste 不能）。
//!
//! [`muda::PredefinedMenuItem`] は macOS 標準セレクタ（`paste:` 等）に直結するため、
//! **アプリ側の MenuEvent 処理は不要** — 構築して `init_for_nsapp()` するだけで機能する。
//!
//! VP (`vp-app/src/menu.rs`) の同型実装から App/Edit/Window のみを移植（DevTools 等の
//! 自前 event 処理を要する項目は含めない）。

use muda::{Menu, PredefinedMenuItem, Submenu};

/// 標準メニューバーを構築する（App + Edit + Window）。
///
/// 返す [`Menu`] は呼び出し側で保持すること（drop するとメニューが消える）。
pub fn build_menu_bar() -> Menu {
    let menu = Menu::new();

    // App メニュー（macOS 左端）。
    let app_menu = Submenu::with_items(
        "GFP",
        true,
        &[
            &PredefinedMenuItem::about(Some("About GFP"), None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Hide GFP")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(Some("Quit GFP")),
        ],
    )
    .expect("App メニューの構築に失敗");

    // Edit メニュー — 本 module の主目的。OS 標準セレクタに直結する。
    let edit_menu = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::select_all(None),
        ],
    )
    .expect("Edit メニューの構築に失敗");

    // Window メニュー（最小化・閉じる。macOS の作法として持たせる）。
    let window_menu = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::close_window(Some("Close Window")),
        ],
    )
    .expect("Window メニューの構築に失敗");

    menu.append(&app_menu)
        .expect("App メニューの append に失敗");
    menu.append(&edit_menu)
        .expect("Edit メニューの append に失敗");
    menu.append(&window_menu)
        .expect("Window メニューの append に失敗");

    menu
}
