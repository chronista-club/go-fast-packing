use muda::{Menu, PredefinedMenuItem, Submenu};

pub fn build_menu_bar() -> Menu {
    let menu = Menu::new();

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

    // macOS の WKWebView は responder chain 終端の標準 Edit メニュー項目がないと Cmd+C/V/X/A が届かない。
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
