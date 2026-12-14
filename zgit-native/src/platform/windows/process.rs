use super::{Handle, check};
use anyhow::{Context, Result, bail};
use std::{
    env,
    path::{Path, PathBuf},
    ptr::null,
};
use tokio::process::{Child, Command};
use windows_sys::Win32::System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*};

pub(crate) fn valid_git(p: &Path) -> bool {
    p.is_absolute()
        && p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("git.exe"))
        && p.is_file()
}
pub(crate) fn default_git() -> PathBuf {
    if let Some(custom) = env::var_os("ZGIT_EXECUTABLE") {
        return custom.into();
    }
    let mut dirs = Vec::new();
    for (name, folder) in [
        ("ProgramW6432", "Git"),
        ("ProgramFiles", "Git"),
        ("LOCALAPPDATA", "Programs/Git"),
        ("ProgramFiles(x86)", "Git"),
    ] {
        if let Some(base) = env::var_os(name) {
            let root = PathBuf::from(base).join(folder);
            dirs.extend([root.join("cmd"), root.join("bin")]);
        }
    }
    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    dirs.into_iter()
        .map(|d| d.join("git.exe"))
        .find(|p| valid_git(p))
        .unwrap_or_default()
}
pub(crate) fn configure(cmd: &mut Command) {
    cmd.args(["-c", "core.longpaths=true"]);
    if let Some(dir) = Path::new(cmd.as_std().get_program()).parent() {
        let paths = env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = env::join_paths(std::iter::once(dir.to_owned()).chain(env::split_paths(&paths).filter(|p| p.is_absolute()))) {
            cmd.env("PATH", path);
        }
    }
}

pub(crate) struct Tree(Handle);
impl crate::platform::ProcessTree for Tree {
    fn spawn(cmd: &mut Command) -> Result<(Child, Self)> {
        // The child cannot create descendants until the job owns it. Tokio kills it on any setup error.
        unsafe {
            let job = Handle::new(CreateJobObjectW(null(), null()))?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            check(SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
            let child = cmd.spawn()?;
            let pid = child.id().context(msg!(missing_git_process))?;
            check(AssignProcessToJobObject(
                job.0,
                child.raw_handle().context(msg!(missing_git_process))?,
            ))?;
            // Command closes the initial thread handle. Identify it while the process is still suspended.
            let snapshot = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0))?;
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            check(Thread32First(snapshot.0, &mut entry))?;
            loop {
                if entry.th32OwnerProcessID == pid {
                    let thread = Handle::new(OpenThread(
                        THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                        0,
                        entry.th32ThreadID,
                    ))?;
                    if GetProcessIdOfThread(thread.0) == pid && ResumeThread(thread.0) == 1 {
                        return Ok((child, Tree(job)));
                    }
                    bail!(msg!(cannot_start_git))
                }
                if Thread32Next(snapshot.0, &mut entry) == 0 {
                    bail!(msg!(missing_git_process))
                }
            }
        }
    }
    async fn terminate(&self) {
        // The owned job also terminates its members if the runtime drops this future.
        unsafe {
            TerminateJobObject(self.0.0, 1);
        }
    }
}
