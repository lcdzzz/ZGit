use super::{check, wide};
use crate::{diff::load, platform::Identity};
use anyhow::{Context, Result, bail, ensure};
use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::null,
};
use windows_sys::Win32::Storage::FileSystem::*;

pub(crate) fn canonical(p: &Path) -> Result<PathBuf> {
    let full = dunce::canonicalize(p)?;
    ensure!(full.to_str().is_some(), msg!(invalid_windows_path));
    Ok(full)
}
pub(crate) fn decode(bytes: &[u8]) -> Result<PathBuf> {
    let name = std::str::from_utf8(bytes).context(msg!(invalid_windows_path))?;
    ensure!(!name.contains('\0'), msg!(invalid_path));
    Ok(name.into())
}
pub(crate) fn validate(p: &Path) -> Result<()> {
    let raw = p.to_str().context(msg!(invalid_windows_path))?;
    ensure!(crate::platform::windows_relative(raw), msg!(invalid_windows_path));
    Ok(())
}
pub(crate) fn git_bytes(p: &Path) -> Result<Cow<'_, [u8]>> {
    let name = p.to_str().context(msg!(invalid_windows_path))?;
    if name.contains('\\') {
        Ok(Cow::Owned(name.replace('\\', "/").into_bytes()))
    } else {
        Ok(Cow::Borrowed(name.as_bytes()))
    }
}
pub(crate) fn editor_path(exe: &Path) -> Result<String> {
    let raw = exe.to_str().context(msg!(invalid_app_path))?;
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return Ok(format!("//{}", rest.replace('\\', "/")));
    }
    Ok(raw.strip_prefix(r"\\?\").unwrap_or(raw).replace('\\', "/"))
}

pub(crate) fn check_parent(root: &Path, relative: &Path) -> Result<()> {
    let mut parent = root.to_owned();
    if let Some(dirs) = relative.parent() {
        for part in dirs.components() {
            parent.push(part);
            ensure!(
                parent.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                msg!(a_parent_is_a_symbolic_link)
            );
        }
    }
    Ok(())
}
pub(crate) fn open(p: &Path) -> Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        msg!(select_a_regular_file)
    );
    Ok(file)
}
pub(crate) fn create_lock(p: &Path) -> std::io::Result<File> {
    OpenOptions::new().write(true).create_new(true).share_mode(0).open(p)
}
pub(crate) fn identity(p: &Path) -> Result<Identity> {
    let file = open(p)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file owns the handle until the synchronous query completes.
    unsafe {
        check(GetFileInformationByHandle(file.as_raw_handle(), &mut info))?;
    }
    Ok(Identity {
        volume: info.dwVolumeSerialNumber as u64,
        id: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        mode: info.dwFileAttributes,
    })
}
pub(crate) fn git_mode(_: Identity, entry: &[u8]) -> &'static str {
    if entry.starts_with(b"100755 ") { "100755" } else { "100644" }
}
pub(crate) fn replace(tmp: tempfile::NamedTempFile, full: &Path, original: &[u8]) -> Result<()> {
    let (file, copy) = tmp.keep()?;
    drop(file);
    let backup = copy.with_extension(format!("{}.bak", crate::ipc::nonce()?));
    let name = |p: &Path| -> Result<_> { Ok(wide(p.to_str().context(msg!(invalid_windows_path))?)) };
    let (target, source, old) = (name(full)?, name(&copy)?, name(&backup)?);
    // All names stay alive. ReplaceFile preserves the displaced data at a separate sibling path.
    let save = || -> Result<()> {
        let before = open(full)?;
        ensure!(
            !before.metadata()?.permissions().readonly() && load(full)? == original,
            msg!(the_conflict_or_file_changed_review)
        );
        drop(before);
        unsafe {
            check(ReplaceFileW(target.as_ptr(), source.as_ptr(), old.as_ptr(), 0, null(), null()))?;
        }
        Ok(())
    };
    if let Err(err) = save() {
        bail!(
            "{}",
            format_args!(msg!(save_conflict_backup), copy.display(), backup.display(), err)
        )
    }
    if load(&backup).ok().as_deref() != Some(original) {
        bail!("{}", format_args!(msg!(conflict_save_race), backup.display()))
    }
    fs::remove_file(&backup).with_context(|| format!(msg!(conflict_save_race), backup.display()))?;
    Ok(())
}
