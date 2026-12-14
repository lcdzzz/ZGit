use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use tokio::process::{Child, Command};

pub(crate) fn default_git() -> PathBuf {
    "/usr/bin/git".into()
}
pub(crate) fn valid_git(p: &Path) -> bool {
    p.is_absolute() && p.is_file()
}
pub(crate) fn configure(c: &mut Command) {
    c.env(
        "PATH",
        format!(
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:{}",
            std::env::var("PATH").unwrap_or_default()
        ),
    );
}
pub(crate) struct Tree(i32);
impl crate::platform::ProcessTree for Tree {
    fn spawn(cmd: &mut Command) -> Result<(Child, Self)> {
        let child = cmd.process_group(0).spawn()?;
        let pid = child.id().context(msg!(missing_git_process))?;
        Ok((child, Self(pid as i32)))
    }
    async fn terminate(&self) {
        // Only the child and its descendants belong to this process group.
        unsafe {
            libc::kill(-self.0, libc::SIGTERM);
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}
