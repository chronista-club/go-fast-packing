//! 案件内の共有ファイルを、検査したパスから開き直さずに扱う。
//! root は起動側が確定したディレクトリ。Unix は各要素を fd 相対 + NOFOLLOW で辿る。
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path};

fn components(relative: &Path) -> io::Result<Vec<&std::ffi::OsStr>> {
    let parts = relative
        .components()
        .map(|c| match c {
            Component::Normal(name) => Ok(name),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "案件内の通常の相対パスが必要です",
            )),
        })
        .collect::<io::Result<Vec<_>>>()?;
    if parts.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "空の相対パスは使えません",
        ));
    }
    Ok(parts)
}

#[cfg(unix)]
fn directory(root: &Path, parts: &[&std::ffi::OsStr], create: bool) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, mkdirat, open, openat};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut fd = open(root, flags, Mode::empty())?;
    for part in parts {
        if create {
            match mkdirat(&fd, *part, Mode::from_bits_truncate(0o777)) {
                Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
        }
        fd = openat(&fd, *part, flags, Mode::empty())?;
    }
    Ok(File::from(fd))
}

pub fn create_dirs(root: &Path, relative: &Path) -> io::Result<()> {
    let parts = components(relative)?;
    #[cfg(unix)]
    {
        directory(root, &parts, true).map(|_| ())
    }
    #[cfg(not(unix))]
    {
        checked_path(root, &parts, true, true).map(|_| ())
    }
}

pub fn open_read(root: &Path, relative: &Path) -> io::Result<File> {
    let parts = components(relative)?;
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, openat};
        let parent = directory(root, &parts[..parts.len() - 1], false)?;
        File::from(openat(
            &parent,
            parts[parts.len() - 1],
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )?)
    };
    #[cfg(not(unix))]
    let file = File::open(checked_path(root, &parts, false, false)?)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "通常ファイル以外は読めません",
        ));
    }
    Ok(file)
}

pub fn read_string(root: Option<&Path>, path: &Path) -> io::Result<String> {
    let Some(root) = root else {
        return std::fs::read_to_string(path);
    };
    let mut raw = String::new();
    open_read(root, relative(root, path)?)?.read_to_string(&mut raw)?;
    Ok(raw)
}

pub fn relative<'a>(root: &Path, path: &'a Path) -> io::Result<&'a Path> {
    path.strip_prefix(root).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "案件の保存先から外れています",
        )
    })
}

pub fn open_append(root: &Path, relative: &Path) -> io::Result<File> {
    let parts = components(relative)?;
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, openat};
        let parent = directory(root, &parts[..parts.len() - 1], false)?;
        File::from(openat(
            &parent,
            parts[parts.len() - 1],
            OFlags::WRONLY
                | OFlags::APPEND
                | OFlags::CREATE
                | OFlags::CLOEXEC
                | OFlags::NOFOLLOW
                | OFlags::NONBLOCK,
            Mode::from_bits_truncate(0o666),
        )?)
    };
    #[cfg(not(unix))]
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(checked_path(root, &parts, false, false)?)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "通常ファイル以外へは書けません",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "複数箇所にリンクされた台帳へは書けません",
            ));
        }
    }
    Ok(file)
}

pub fn create_new(root: &Path, relative: &Path) -> io::Result<File> {
    let parts = components(relative)?;
    #[cfg(unix)]
    {
        use rustix::fs::{Mode, OFlags, openat};
        let parent = directory(root, &parts[..parts.len() - 1], true)?;
        Ok(File::from(openat(
            &parent,
            parts[parts.len() - 1],
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::from_bits_truncate(0o666),
        )?))
    }
    #[cfg(not(unix))]
    {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(checked_path(root, &parts, true, false)?)
    }
}

pub fn atomic_write(root: &Path, relative: &Path, bytes: &[u8]) -> io::Result<()> {
    let parts = components(relative)?;
    let temporary = format!(".gfp-{}.tmp", uuid::Uuid::now_v7());
    #[cfg(unix)]
    {
        use rustix::fs::{AtFlags, Mode, OFlags, openat, renameat, unlinkat};
        let parent = directory(root, &parts[..parts.len() - 1], true)?;
        let mut file = File::from(openat(
            &parent,
            temporary.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::from_bits_truncate(0o666),
        )?);
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            renameat(&parent, temporary.as_str(), &parent, parts[parts.len() - 1])?;
            parent.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = unlinkat(&parent, temporary.as_str(), AtFlags::empty());
        }
        result
    }
    #[cfg(not(unix))]
    {
        let path = checked_path(root, &parts, true, false)?;
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        file.persist(path).map(|_| ()).map_err(|error| error.error)
    }
}

pub fn remove_file(root: &Path, relative: &Path) -> io::Result<()> {
    let parts = components(relative)?;
    #[cfg(unix)]
    {
        let parent = directory(root, &parts[..parts.len() - 1], false)?;
        rustix::fs::unlinkat(
            &parent,
            parts[parts.len() - 1],
            rustix::fs::AtFlags::empty(),
        )?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::remove_file(checked_path(root, &parts, false, false)?)
    }
}

pub fn rename_file(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let from = components(from)?;
    let to = components(to)?;
    #[cfg(unix)]
    {
        let from_dir = directory(root, &from[..from.len() - 1], false)?;
        let to_dir = directory(root, &to[..to.len() - 1], false)?;
        rustix::fs::renameat(&from_dir, from[from.len() - 1], &to_dir, to[to.len() - 1])?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::rename(
            checked_path(root, &from, false, false)?,
            checked_path(root, &to, false, false)?,
        )
    }
}

/// 移行中の競合を上書きせず止める。既存ファイル・ディレクトリは置換しない。
pub fn rename_new(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let from = components(from)?;
    let to = components(to)?;
    #[cfg(unix)]
    {
        let from_dir = directory(root, &from[..from.len() - 1], false)?;
        let to_dir = directory(root, &to[..to.len() - 1], false)?;
        rustix::fs::renameat_with(
            &from_dir,
            from[from.len() - 1],
            &to_dir,
            to[to.len() - 1],
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        from_dir.sync_all()?;
        to_dir.sync_all()?;
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
        fn wide(path: &Path) -> io::Result<Vec<u16>> {
            let mut text: Vec<_> = path.as_os_str().encode_wide().collect();
            if text.contains(&0) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "パスにNULがあります",
                ));
            }
            text.push(0);
            Ok(text)
        }
        let from = wide(&checked_path(root, &from, false, false)?)?;
        let to = wide(&checked_path(root, &to, false, false)?)?;
        // REPLACE_EXISTINGを付けない。std::fs::renameは既存宛先を置換し得る。
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "排他的renameが未対応のOSです",
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Missing,
    File,
    Directory,
}

/// symlinkや特殊ファイルを通常の案件データとして扱わない。
pub fn entry_kind(root: &Path, relative: &Path) -> io::Result<EntryKind> {
    let parts = components(relative)?;
    let inspect = || -> io::Result<EntryKind> {
        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, FileType, statat};
            let parent = directory(root, &parts[..parts.len() - 1], false)?;
            let stat = statat(&parent, parts[parts.len() - 1], AtFlags::SYMLINK_NOFOLLOW)?;
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::RegularFile => Ok(EntryKind::File),
                FileType::Directory => Ok(EntryKind::Directory),
                _ => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "通常の案件ファイルではありません",
                )),
            }
        }
        #[cfg(not(unix))]
        {
            let path = checked_path(root, &parts, false, false)?;
            let meta = std::fs::symlink_metadata(path)?;
            if meta.is_file() {
                Ok(EntryKind::File)
            } else if meta.is_dir() {
                Ok(EntryKind::Directory)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "通常の案件ファイルではありません",
                ))
            }
        }
    };
    match inspect() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(EntryKind::Missing),
        result => result,
    }
}

// Windows の reparse point 競合を OS が止める境界は別途検証する。ここは既存互換と静的検査。
#[cfg(not(unix))]
fn checked_path(
    root: &Path,
    parts: &[&std::ffi::OsStr],
    create: bool,
    directory_only: bool,
) -> io::Result<std::path::PathBuf> {
    let mut path = root.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        path.push(part);
        let directory = directory_only || index + 1 < parts.len();
        if create && directory && !path.exists() {
            std::fs::create_dir(&path)?;
        }
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() || (directory && !meta.is_dir()) => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "リンクを保存先に使えません",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && !directory => {}
            Err(error) => return Err(error),
        }
    }
    Ok(path)
}
