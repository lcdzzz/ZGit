use anyhow::Result;
use std::path::{Path, PathBuf};
use tokio::net::{UnixListener, UnixStream};

pub(crate) struct Listener {
    listener: UnixListener,
    socket: PathBuf,
    _dir: tempfile::TempDir,
}
impl crate::platform::Endpoint for Listener {
    type Connection = UnixStream;
    fn bind() -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("zg-").tempdir()?;
        let socket = dir.path().join("s");
        Ok(Self {
            listener: UnixListener::bind(&socket)?,
            socket,
            _dir: dir,
        })
    }
    fn address(&self) -> &Path {
        &self.socket
    }
    async fn accept(&mut self) -> Result<UnixStream> {
        Ok(self.listener.accept().await?.0)
    }
}
pub(crate) async fn connect(socket: &Path) -> Result<UnixStream> {
    Ok(UnixStream::connect(socket).await?)
}
