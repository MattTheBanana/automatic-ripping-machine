use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub current_dir: Option<PathBuf>,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            args,
            current_dir: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandResult {
    pub exit_code: Option<i32>,
}

async fn forward_output<R>(reader: R, stream: &'static str)
where
    R: AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        tracing::info!(target: "arm::process", stream, "{}", line);
    }
}

/// Run an external ARM tool without a shell. On Unix a dedicated process group is
/// created so a tray-open cancellation terminates the tool and its descendants.
pub async fn run_command(
    spec: CommandSpec,
    cancellation: CancellationToken,
) -> Result<CommandResult> {
    if spec.program.trim().is_empty() {
        anyhow::bail!("refusing to run an empty command");
    }

    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    if let Some(directory) = spec.current_dir.as_ref() {
        command.current_dir(directory);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.as_std_mut().process_group(0);
    }

    tracing::info!(program = %spec.program, args = ?spec.args, "starting external ripper command");
    let mut child = command
        .spawn()
        .with_context(|| format!("starting external command {}", spec.program))?;
    let process_id = child.id();

    let stdout_task = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(forward_output(pipe, "stdout")));
    let stderr_task = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(forward_output(pipe, "stderr")));

    let status = tokio::select! {
        status = child.wait() => status.context("waiting for external command")?,
        _ = cancellation.cancelled() => {
            if let Some(pid) = process_id {
                terminate_process_group(pid, libc::SIGTERM);
            }

            if tokio::time::timeout(Duration::from_secs(5), child.wait()).await.is_err() {
                if let Some(pid) = process_id {
                    terminate_process_group(pid, libc::SIGKILL);
                }
                let _ = child.wait().await;
            }

            if let Some(task) = stdout_task {
                task.abort();
            }
            if let Some(task) = stderr_task {
                task.abort();
            }
            anyhow::bail!("external command was cancelled");
        }
    };

    if let Some(task) = stdout_task {
        task.await.context("joining command stdout reader")?;
    }
    if let Some(task) = stderr_task {
        task.await.context("joining command stderr reader")?;
    }

    if !status.success() {
        anyhow::bail!(
            "command {} exited with status {}",
            spec.program,
            status
                .code()
                .map_or_else(|| "signal".into(), |code| code.to_string())
        );
    }

    Ok(CommandResult {
        exit_code: status.code(),
    })
}

#[cfg(unix)]
fn terminate_process_group(pid: u32, signal: i32) {
    let process_group = -(pid as i32);
    // A process may exit between the cancellation notification and this syscall.
    unsafe {
        libc::kill(process_group, signal);
    }
}

#[cfg(not(unix))]
fn terminate_process_group(_pid: u32, _signal: i32) {}
