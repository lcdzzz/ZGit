use crate::{diff::load, platform::Identity};
use anyhow::{Result, bail, ensure};
use std::{
    borrow::Cow,
    ffi::{CString, OsString},
    fs::{self, File, OpenOptions},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

pub(crate) fn canonical(p: &Path) -> Result<PathBuf> {
    Ok(p.canonicalize()?)
}
pub(crate) fn decode(bytes: &[u8]) -> Result<PathBuf> {
    Ok(OsString::from_vec(bytes.to_vec()).into())
}
pub(crate) fn validate(p: &Path) -> Result<()> {
    ensure!(!p.as_os_str().as_bytes().contains(&0), msg!(invalid_path));
    Ok(())
}
pub(crate) fn git_bytes(p: &Path) -> Result<Cow<'_, [u8]>> {
    validate(p)?;
    Ok(Cow::Borrowed(p.as_os_str().as_bytes()))
}
pub(crate) fn check_parent(root: &Path, relative: &Path) -> Result<()> {
    let parent = root.join(relative.parent().ok_or_else(|| anyhow::anyhow!(msg!(missing_parent)))?);
    ensure!(canonical(&parent)? == parent, msg!(a_parent_is_a_symbolic_link));
    Ok(())
}
pub(crate) fn open(p: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)?)
}
pub(crate) fn create_lock(p: &Path) -> std::io::Result<File> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(p)
}
pub(crate) fn identity(p: &Path) -> Result<Identity> {
    let m = open(p)?.metadata()?;
    ensure!(m.is_file(), msg!(select_a_regular_file));
    Ok(Identity {
        volume: m.dev() as u64,
        id: m.ino(),
        mode: m.mode(),
    })
}
pub(crate) fn git_mode(identity: Identity, _entry: &[u8]) -> &'static str {
    if identity.mode & 0o111 == 0 { "100644" } else { "100755" }
}
pub(crate) fn replace(tmp: tempfile::NamedTempFile, full: &Path, original: &[u8]) -> Result<()> {
    tmp.as_file().set_permissions(fs::symlink_metadata(full)?.permissions())?;
    let a = CString::new(tmp.path().as_os_str().as_bytes())?;
    let b = CString::new(full.as_os_str().as_bytes())?;
    // Both paths are in the same directory. The swap preserves the displaced file.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        let reason = std::io::Error::last_os_error();
        let (_, copy) = tmp.keep()?;
        bail!("{}", format_args!(msg!(cannot_save_the_result_review), reason, copy.display()))
    }
    if load(tmp.path()).ok().as_deref() != Some(original) {
        let (_, copy) = tmp.keep()?;
        bail!("{}", format_args!(msg!(conflict_save_race), copy.display()))
    }
    Ok(())
}
pub(crate) fn editor_path(exe: &Path) -> Result<String> {
    Ok(exe.to_str().ok_or_else(|| anyhow::anyhow!(msg!(invalid_app_path)))?.into())
}
