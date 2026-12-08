/// WebView2 Runtime の入手先（Microsoft の公式配布ページ）。
pub const WEBVIEW2_DOWNLOAD_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// WebView2 Runtime が見つからない（`detail` は問い合わせのエラー）。
    WebView2Missing { detail: String },
}

/// WebView2 Runtime の版の問い合わせ結果から、起動を止めるべきかを決める。
pub fn webview2_blocker(version: Result<String, String>) -> Option<Blocker> {
    match version {
        Ok(v) if !v.trim().is_empty() => None,
        Ok(_) => Some(Blocker::WebView2Missing {
            detail: "WebView2 の版が空でした".into(),
        }),
        Err(detail) => Some(Blocker::WebView2Missing { detail }),
    }
}

pub fn blocker_text(blocker: &Blocker) -> (&'static str, String, &'static str) {
    match blocker {
        Blocker::WebView2Missing { detail } => (
            "GFP — WebView2 Runtime が必要です",
            format!(
                "GFP の画面表示には Microsoft Edge WebView2 Runtime が必要ですが、この PC に見つかりませんでした。\n\n\
                 OK を押すと入手ページを開きます。「Evergreen Bootstrapper」をダウンロードして実行し、\
                 インストールが終わったら GFP をもう一度起動してください。\n\n詳細: {detail}"
            ),
            WEBVIEW2_DOWNLOAD_URL,
        ),
    }
}

/// URL をシステムの既定ブラウザで開くためのコマンド（プログラム名と引数）。
pub fn open_url_command(url: &str) -> (&'static str, Vec<String>) {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    (program, vec![url.to_string()])
}

pub fn open_url(url: &str) -> std::io::Result<()> {
    let (program, args) = open_url_command(url);
    crate::proc::command(program).args(args).spawn().map(|_| ())
}

fn reveal_command(path: &std::path::Path, os: &str) -> (&'static str, Vec<std::ffi::OsString>) {
    match os {
        "windows" => (
            "explorer.exe",
            vec!["/select,".into(), path.as_os_str().to_owned()],
        ),
        "macos" => ("open", vec!["-R".into(), path.as_os_str().to_owned()]),
        _ => (
            "xdg-open",
            vec![path.parent().unwrap_or(path).as_os_str().to_owned()],
        ),
    }
}

pub fn reveal(path: &std::path::Path) -> std::io::Result<()> {
    let (program, args) = reveal_command(path, std::env::consts::OS);
    crate::proc::command(program).args(args).spawn().map(|_| ())
}

/// WebView2 Runtime を確かめる（Windows のみ）。欠けていれば案内を出して `true`（= 起動をやめる）。
pub fn stop_if_webview2_missing() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(blocker) = webview2_blocker(wry::webview_version().map_err(|e| e.to_string())) else {
        return false;
    };
    tracing::error!(target: "startup", "起動中止: {blocker:?}");
    let (title, body, url) = blocker_text(&blocker);
    let open = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(body)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show();
    if open == rfd::MessageDialogResult::Ok
        && let Err(e) = open_url(url)
    {
        tracing::warn!(target: "startup", "入手ページを開けません: {e}");
    }
    true
}

/// 起動に失敗したことをダイアログで見せる（GUI アプリはコンソールが無く、黙って終わってしまうため）。
pub fn report_fatal(err: &anyhow::Error) {
    tracing::error!(target: "startup", "起動に失敗: {err:#}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("GFP を起動できませんでした")
        .set_description(format!("{err:#}"))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview2_present_does_not_block() {
        assert_eq!(webview2_blocker(Ok("141.0.3537.71".into())), None);
    }

    #[test]
    fn webview2_missing_blocks_with_detail() {
        assert_eq!(
            webview2_blocker(Err("Couldn't find Edge installation".into())),
            Some(Blocker::WebView2Missing {
                detail: "Couldn't find Edge installation".into()
            })
        );
        assert!(matches!(
            webview2_blocker(Ok("  ".into())),
            Some(Blocker::WebView2Missing { .. })
        ));
    }

    #[test]
    fn webview2_text_tells_what_and_where() {
        let (title, body, url) = blocker_text(&Blocker::WebView2Missing {
            detail: "boom".into(),
        });
        assert!(title.contains("WebView2"));
        assert!(body.contains("WebView2 Runtime"));
        assert!(body.contains("boom"), "問い合わせのエラーも添える");
        assert_eq!(url, WEBVIEW2_DOWNLOAD_URL);
    }

    #[test]
    fn reveal_uses_file_manager_and_preserves_the_path_as_one_argument() {
        let path = std::path::Path::new("/Box/案件 A/図面.pdf");
        let (program, args) = reveal_command(path, "windows");
        assert_eq!(program, "explorer.exe");
        assert_eq!(
            args,
            vec![
                std::ffi::OsString::from("/select,"),
                path.as_os_str().to_owned()
            ]
        );
        let (program, args) = reveal_command(path, "macos");
        assert_eq!(program, "open");
        assert_eq!(
            args,
            vec![std::ffi::OsString::from("-R"), path.as_os_str().to_owned()]
        );
    }

    #[test]
    fn open_url_uses_the_platform_opener() {
        let (program, args) = open_url_command("https://gfp.works/");
        if cfg!(windows) {
            assert_eq!(program, "explorer.exe");
        } else if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
        } else {
            assert_eq!(program, "xdg-open");
        }
        assert_eq!(args, vec!["https://gfp.works/".to_string()]);
    }
}
