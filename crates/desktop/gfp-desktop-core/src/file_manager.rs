use std::ffi::OsString;
use std::path::Path;

/// OS 標準のファイルマネージャー名。
pub fn name_for(os: &str) -> &'static str {
    match os {
        "macos" => "Finder",
        "windows" => "エクスプローラー",
        _ => "ファイルマネージャー",
    }
}

pub fn name() -> &'static str {
    name_for(std::env::consts::OS)
}

/// フォルダやファイルを標準ファイルマネージャーで開くボタン表記。
pub fn open_label_for(os: &str) -> &'static str {
    match os {
        "macos" => "Finder で開く",
        "windows" => "エクスプローラーで開く",
        _ => "フォルダを開く",
    }
}

pub fn open_label() -> &'static str {
    open_label_for(std::env::consts::OS)
}

/// ファイルやフォルダの格納場所を表示するボタン表記。
pub fn reveal_label_for(os: &str) -> &'static str {
    match os {
        "macos" => "Finder で表示",
        "windows" => "エクスプローラーで表示",
        _ => "場所を表示",
    }
}

pub fn reveal_label() -> &'static str {
    reveal_label_for(std::env::consts::OS)
}

/// Windows の `explorer.exe` が `/` をコマンドラインスイッチと誤認したり
/// `\\?\` verbatim 接頭辞で失敗したりしないよう、区切りと接頭辞を正規化する。
fn normalize_windows_path(path: &Path) -> OsString {
    if let Some(utf8) = path.to_str() {
        let mut s = utf8.replace('/', "\\");
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            s = format!(r"\\{rest}");
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            s = rest.to_string();
        }
        return OsString::from(s);
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let mut units: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .map(|ch| {
                if ch == u16::from(b'/') {
                    u16::from(b'\\')
                } else {
                    ch
                }
            })
            .collect();
        const VERBATIM_UNC: [u16; 8] = [
            b'\\' as u16,
            b'\\' as u16,
            b'?' as u16,
            b'\\' as u16,
            b'U' as u16,
            b'N' as u16,
            b'C' as u16,
            b'\\' as u16,
        ];
        const VERBATIM: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
        if units.starts_with(&VERBATIM_UNC) {
            let mut unc = vec![b'\\' as u16, b'\\' as u16];
            unc.extend_from_slice(&units[VERBATIM_UNC.len()..]);
            units = unc;
        } else if units.starts_with(&VERBATIM) {
            units.drain(..VERBATIM.len());
        }
        OsString::from_wide(&units)
    }
    #[cfg(not(windows))]
    {
        path.as_os_str().to_owned()
    }
}

pub fn open_folder_command(dir: &Path, os: &str) -> (&'static str, Vec<OsString>) {
    match os {
        "windows" => ("explorer.exe", vec![normalize_windows_path(dir)]),
        "macos" => ("open", vec![dir.as_os_str().to_owned()]),
        _ => ("xdg-open", vec![dir.as_os_str().to_owned()]),
    }
}

pub fn reveal_command(target: &Path, is_file: bool, os: &str) -> (&'static str, Vec<OsString>) {
    if !is_file {
        return open_folder_command(target, os);
    }
    match os {
        "windows" => (
            "explorer.exe",
            vec![OsString::from("/select,"), normalize_windows_path(target)],
        ),
        "macos" => (
            "open",
            vec![OsString::from("-R"), target.as_os_str().to_owned()],
        ),
        _ => (
            "xdg-open",
            vec![target.parent().unwrap_or(target).as_os_str().to_owned()],
        ),
    }
}

pub fn open_folder(dir: &Path) -> std::io::Result<()> {
    let (program, args) = open_folder_command(dir, std::env::consts::OS);
    crate::proc::command(program).args(args).spawn().map(|_| ())
}

pub fn reveal(target: &Path) -> std::io::Result<()> {
    let (program, args) = reveal_command(target, target.is_file(), std::env::consts::OS);
    crate::proc::command(program).args(args).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_platform_vocabulary() {
        assert_eq!(name_for("macos"), "Finder");
        assert_eq!(open_label_for("macos"), "Finder で開く");
        assert_eq!(reveal_label_for("macos"), "Finder で表示");

        assert_eq!(name_for("windows"), "エクスプローラー");
        assert_eq!(open_label_for("windows"), "エクスプローラーで開く");
        assert_eq!(reveal_label_for("windows"), "エクスプローラーで表示");

        assert_eq!(name_for("linux"), "ファイルマネージャー");
        assert_eq!(open_label_for("linux"), "フォルダを開く");
        assert_eq!(reveal_label_for("linux"), "場所を表示");
    }

    #[test]
    fn windows_commands_normalize_slashes_and_strip_verbatim_prefix() {
        // default_root 等が作る `Box/案件` の `/` は explorer.exe でスイッチ誤認されるため `\` に揃える
        let dir = Path::new(r"C:\Users\mito\Box/案件");
        let (prog, args) = open_folder_command(dir, "windows");
        assert_eq!(prog, "explorer.exe");
        assert_eq!(args, vec![OsString::from(r"C:\Users\mito\Box\案件")]);

        // canonicalize 済みの `\\?\` 接頭辞および `\\?\UNC\` も剥がして渡す
        let verbatim_file = Path::new(r"\\?\C:\Users\mito\Box/案件\01_意匠図/A-01 配置図.pdf");
        let (prog, args) = reveal_command(verbatim_file, true, "windows");
        assert_eq!(prog, "explorer.exe");
        assert_eq!(
            args,
            vec![
                OsString::from("/select,"),
                OsString::from(r"C:\Users\mito\Box\案件\01_意匠図\A-01 配置図.pdf"),
            ]
        );

        let verbatim_unc = Path::new(r"\\?\UNC\fileserver\share/案件A");
        let (prog, args) = reveal_command(verbatim_unc, false, "windows");
        assert_eq!(prog, "explorer.exe");
        assert_eq!(args, vec![OsString::from(r"\\fileserver\share\案件A")]);
    }

    #[test]
    fn macos_and_linux_commands_distinguish_file_reveal_from_folder_open() {
        let file = Path::new("/Users/demo/Box/案件A/GFP/見積_20261226.csv");
        let dir = Path::new("/Users/demo/Box/案件A");

        assert_eq!(
            reveal_command(file, true, "macos"),
            ("open", vec![OsString::from("-R"), OsString::from(file)])
        );
        assert_eq!(
            reveal_command(dir, false, "macos"),
            ("open", vec![OsString::from(dir)])
        );
        assert_eq!(
            reveal_command(file, true, "linux"),
            (
                "xdg-open",
                vec![OsString::from("/Users/demo/Box/案件A/GFP")]
            )
        );
        assert_eq!(
            reveal_command(dir, false, "linux"),
            ("xdg-open", vec![OsString::from(dir)])
        );
    }
}
