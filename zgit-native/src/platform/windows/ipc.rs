use super::{Handle, check, wide};
use anyhow::{Result, ensure};
use std::{
    path::{Path, PathBuf},
    ptr::null_mut,
    time::Duration,
};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, LocalFree},
    Security::{Authorization::*, *},
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub(crate) struct Listener {
    address: PathBuf,
    next: NamedPipeServer,
    acl: Vec<u16>,
}
fn user_acl() -> Result<Vec<u16>> {
    // TOKEN_USER and its SID share this aligned buffer. ConvertSid allocates the terminated text.
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token))?;
        let token = Handle::new(token)?;
        let mut storage = [0usize; 128];
        let mut used = 0;
        check(GetTokenInformation(
            token.0,
            TokenUser,
            storage.as_mut_ptr().cast(),
            size_of_val(&storage) as u32,
            &mut used,
        ))?;
        let user = &*storage.as_ptr().cast::<TOKEN_USER>();
        let mut sid = null_mut();
        check(ConvertSidToStringSidW(user.User.Sid, &mut sid))?;
        let mut len = 0;
        while *sid.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        Ok(wide(&format!("D:P(A;;GA;;;{})", text?)))
    }
}
fn create(path: &Path, acl: &[u16], first: bool) -> Result<NamedPipeServer> {
    // CreateNamedPipe copies the descriptor. The handle cannot pass to Git.
    unsafe {
        let mut descriptor = null_mut();
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let pipe = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(path, (&raw mut attrs).cast());
        LocalFree(descriptor);
        Ok(pipe?)
    }
}
impl crate::platform::Endpoint for Listener {
    type Connection = NamedPipeServer;
    fn bind() -> Result<Self> {
        let address = PathBuf::from(format!(r"\\.\pipe\ZGit-{}", crate::ipc::nonce()?));
        let acl = user_acl()?;
        Ok(Self {
            next: create(&address, &acl, true)?,
            address,
            acl,
        })
    }
    fn address(&self) -> &Path {
        &self.address
    }
    async fn accept(&mut self) -> Result<NamedPipeServer> {
        self.next.connect().await?;
        let fresh = create(&self.address, &self.acl, false)?;
        Ok(std::mem::replace(&mut self.next, fresh))
    }
}
pub(crate) async fn connect(path: &Path) -> Result<NamedPipeClient> {
    ensure!(
        path.to_str()
            .and_then(|s| s.strip_prefix(r"\\.\pipe\ZGit-"))
            .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())),
        msg!(invalid_editor_session)
    );
    loop {
        match ClientOptions::new().security_qos_flags(SECURITY_IDENTIFICATION).open(path) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => tokio::time::sleep(Duration::from_millis(20)).await,
            other => return Ok(other?),
        }
    }
}
