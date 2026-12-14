use crate::platform::{Endpoint, filesystem, ipc};
use crate::{
    actions::Position,
    diff::{load, text},
    git::{GitOutput, IO, Repo, execute_capture},
    panel,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{env, io::Write, path::Path, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

pub(crate) struct Prompt {
    pub role: u8,
    pub contents: String,
    pub reply: tokio::sync::oneshot::Sender<Option<String>>,
}
impl Prompt {
    pub(crate) fn present(self) {
        self.present_with(&crate::rebase::Editor::Start)
    }
    pub(crate) fn present_with(self, editor: &crate::rebase::Editor) {
        let answer = match self.role {
            1 => editor.edit(&self.contents),
            2 => panel::input(
                msg!(commit_message),
                msg!(edit_the_message_for_this_commit),
                &self.contents,
                false,
                msg!(continue),
            ),
            _ => panel::show(json!({"kind":"secret","title":msg!(git_authentication),"detail":self.contents,"ok":msg!(submit)})),
        };
        let _ = self.reply.send(answer);
    }
}
const HANDSHAKE: Duration = Duration::from_secs(10);
const SESSION: Duration = Duration::from_secs(3600);

async fn request(stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin), id: &[u8; 9], content: &str) -> Result<String> {
    ensure!(content.len() <= 1 << 20, msg!(request_exceeds_1_mib));
    stream.write_all(id).await?;
    stream.write_u32(content.len() as u32).await?;
    stream.write_all(content.as_bytes()).await?;
    let mut tag = [0; 9];
    stream.read_exact(&mut tag).await?;
    ensure!(&tag == id, msg!(session_expired));
    let len = stream.read_u32().await? as usize;
    ensure!(len <= 1 << 20, msg!(reply_exceeds_1_mib));
    let mut buf = vec![0; len];
    stream.read_exact(&mut buf).await?;
    stream.write_all(id).await?;
    Ok(String::from_utf8(buf)?)
}

pub(crate) fn helper() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async { timeout(SESSION, exchange()).await? })
}

async fn exchange() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let arg = args.next().context(msg!(missing_request))?;
    let role = match arg.to_str() {
        Some("--sequence") => 1,
        Some("--message") => 2,
        _ => 3,
    };
    let addr = env::var_os("ZGIT_SOCKET").context(msg!(missing_socket))?;
    let token = env::var("ZGIT_SESSION")?;
    ensure!(token.len() == 64, msg!(invalid_editor_session));
    let (mut socket, reply) = timeout(HANDSHAKE, async {
        let mut socket = ipc::connect(Path::new(&addr)).await?;
        socket.write_all(token.as_bytes()).await?;
        socket.write_u8(role).await?;
        let mut reply = [0; 9];
        socket.read_exact(&mut reply).await?;
        ensure!(reply[0] == role, msg!(invalid_editor_session));
        Ok::<_, anyhow::Error>((socket, reply))
    })
    .await??;
    if role == 3 {
        let value = request(&mut socket, &reply, arg.to_str().context(msg!(invalid_editor_session))?).await?;
        ensure!(!value.contains(['\n', '\r', '\0']), msg!(invalid_editor_session));
        writeln!(std::io::stdout().lock(), "{value}")?;
        return Ok(());
    }
    let file = args.next().context(msg!(missing_file))?;
    let dir = filesystem::canonical(Path::new(&env::var_os("ZGIT_DIR").context(msg!(missing_git_directory))?))?;
    let target = filesystem::canonical(Path::new(&file))?;
    let relative = target.strip_prefix(&dir)?;
    ensure!(
        if role == 1 {
            relative == Path::new("rebase-merge/git-rebase-todo")
        } else {
            ["COMMIT_EDITMSG", "MERGE_MSG", "rebase-merge/message", "rebase-merge/message-squash"]
                .iter()
                .any(|s| relative == Path::new(s))
        },
        msg!(invalid_editor_target)
    );
    let id = filesystem::identity(&target)?;
    let original = load(&target)?;
    let result = request(&mut socket, &reply, text(&original)?).await?;
    let mut tmp = tempfile::NamedTempFile::new_in(target.parent().context(msg!(invalid_path))?)?;
    tmp.write_all(result.as_bytes())?;
    tmp.as_file().sync_all()?;
    ensure!(
        filesystem::identity(&target)? == id && load(&target)? == original,
        msg!(the_editor_file_changed)
    );
    filesystem::replace(tmp, &target, &original)
}

pub(crate) fn nonce() -> Result<String> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!(msg!(invalid_editor_session)))?;
    Ok(random.map(|v| format!("{v:02x}")).concat())
}
impl Repo {
    pub(crate) fn interactive(&self, cmd: Command, remote: bool, prompts: async_channel::Sender<Prompt>, exe: &Path) -> Result<()> {
        self.interactive_output(cmd, remote, prompts, exe)?.status
    }

    pub(crate) fn interactive_output(
        &self,
        mut cmd: Command,
        remote: bool,
        prompts: async_channel::Sender<Prompt>,
        exe: &Path,
    ) -> Result<GitOutput> {
        let token = nonce()?;
        let mut listener = {
            let _guard = IO.enter();
            ipc::Listener::bind()?
        };
        let executable = filesystem::editor_path(exe)?;
        let quoted = format!("'{}'", executable.replace('\'', "'\"'\"'"));
        cmd.env("ZGIT_SOCKET", listener.address())
            .env("ZGIT_DIR", &self.trusted()?.dir)
            .env("ZGIT_SESSION", &token);
        if remote {
            cmd.env("GIT_ASKPASS", &executable)
                .env("SSH_ASKPASS", &executable)
                .env("SSH_ASKPASS_REQUIRE", "force");
        } else {
            cmd.env("GIT_SEQUENCE_EDITOR", format!("{quoted} --sequence"))
                .env("GIT_EDITOR", format!("{quoted} --message"));
        }
        let expected = if !remote && cmd.as_std().get_args().any(|a| a == "rebase") {
            Some(Position::from(&self.status()?))
        } else {
            None
        };
        let repo = self.clone();
        let stale = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let changed = stale.clone();
        let server = IO.spawn(async move {
            let mut seq = 0u64;
            while let Ok(mut stream) = listener.accept().await {
                seq += 1;
                let mut msg = [0u8; 65];
                if !matches!(
                    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut msg)).await,
                    Ok(Ok(_))
                ) {
                    continue;
                }
                if msg[..64] != *token.as_bytes() || !(1..=3).contains(&msg[64]) || (remote != (msg[64] == 3)) {
                    continue;
                }
                let mut reply = [0; 9];
                reply[0] = msg[64];
                reply[1..].copy_from_slice(&seq.to_be_bytes());
                let Ok(Ok(contents)) = timeout(HANDSHAKE, async {
                    stream.write_all(&reply).await?;
                    let mut response = [0; 9];
                    stream.read_exact(&mut response).await?;
                    ensure!(response == reply, msg!(session_expired));
                    let n = stream.read_u32().await?;
                    ensure!(n <= 1 << 20, msg!(request_exceeds_1_mib));
                    let mut data = vec![0; n as usize];
                    stream.read_exact(&mut data).await?;
                    Ok::<_, anyhow::Error>(String::from_utf8(data)?)
                })
                .await
                else {
                    continue;
                };
                {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    if prompts
                        .send(Prompt {
                            role: msg[64],
                            contents,
                            reply: tx,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                    if let Ok(Some(value)) = rx.await {
                        if msg[64] == 1
                            && let Some(before) = &expected
                        {
                            let check = repo.clone();
                            let current = tokio::task::spawn_blocking(move || check.status().map(|s| Position::from(&s))).await;
                            if !matches!(current,Ok(Ok(ref pos)) if pos==before) {
                                changed.store(true, std::sync::atomic::Ordering::Release);
                                continue;
                            }
                        }
                        if value.len() > 1 << 20 {
                            continue;
                        }
                        let _ = timeout(HANDSHAKE, async {
                            stream.write_all(&reply).await?;
                            stream.write_u32(value.len() as u32).await?;
                            stream.write_all(value.as_bytes()).await?;
                            let mut receipt = [0; 9];
                            stream.read_exact(&mut receipt).await?;
                            ensure!(receipt == reply, msg!(session_expired));
                            Ok::<_, anyhow::Error>(())
                        })
                        .await;
                    }
                }
            }
        });
        let result = execute_capture(cmd, &[], &self.cancel, true);
        server.abort();
        ensure!(
            !stale.load(std::sync::atomic::Ordering::Acquire),
            msg!(repository_state_changed_refresh_first)
        );
        if !remote {
            return result;
        }
        let mut output = result.map_err(|_| anyhow::anyhow!(msg!(remote_failed)))?;
        output.status = output.status.map_err(|_| anyhow::anyhow!(msg!(remote_failed)));
        Ok(output)
    }
}
