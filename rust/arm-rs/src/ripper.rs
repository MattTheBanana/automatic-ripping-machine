use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio_util::sync::CancellationToken;

use crate::config::ArmConfig;
use crate::drive::{self, DiscKind, DriveInfo, TrayStatus};
use crate::process::{run_command, CommandSpec};
use crate::store::Store;

#[derive(Debug, Clone)]
pub struct RipPlan {
    pub device: String,
    pub disc_kind: DiscKind,
    pub output_dir: PathBuf,
    pub command: CommandSpec,
    pub description: String,
}

/// Build an explicit argument vector for a raw extraction operation. No shell is used.
pub fn build_raw_rip_plan(
    device: &str,
    disc_kind: DiscKind,
    output_dir: &Path,
    config: &ArmConfig,
) -> Result<RipPlan> {
    let output = output_dir.to_string_lossy().to_string();
    let command = match disc_kind {
        DiscKind::Bluray | DiscKind::Dvd => {
            let mut args = vec!["--robot".to_string(), "--noscan".to_string()];
            if !config.mkv_args.trim().is_empty() {
                args.extend(shell_words::split(&config.mkv_args).context("parsing MKV_ARGS")?);
            }

            let rip_method = if disc_kind == DiscKind::Bluray {
                &config.ripmethod_br
            } else {
                &config.ripmethod_dvd
            };
            let effective_method = if rip_method == "PLACEHOLDER" {
                config.ripmethod.as_str()
            } else {
                rip_method.as_str()
            };

            if effective_method.eq_ignore_ascii_case("backup")
                || effective_method.eq_ignore_ascii_case("backup_dvd")
            {
                args.push("backup".into());
                args.push("--decrypt".into());
                args.push(format!("dev:{device}"));
                args.push(output.clone());
            } else {
                args.push("mkv".into());
                args.push(format!("dev:{device}"));
                args.push("all".into());
                args.push(output.clone());
            }

            CommandSpec::new("makemkvcon", args)
        }
        DiscKind::AudioCd => {
            let mut args = vec![
                "-N".into(),
                "-d".into(),
                device.into(),
                "-o".into(),
                "flac".into(),
            ];
            if Path::new(&config.abcde_config_file).is_file() {
                args.push("-c".into());
                args.push(config.abcde_config_file.clone());
            }
            let mut command = CommandSpec::new("abcde", args);
            command.current_dir = Some(output_dir.to_path_buf());
            command
        }
        DiscKind::Data => {
            let image_path = output_dir.join("disc.iso");
            CommandSpec::new(
                "dd",
                vec![
                    format!("if={device}"),
                    format!("of={}", image_path.display()),
                    "bs=4M".into(),
                    "status=progress".into(),
                    "conv=noerror,sync".into(),
                ],
            )
        }
        DiscKind::Unknown => anyhow::bail!("cannot rip a disc with an unknown media type"),
    };

    Ok(RipPlan {
        device: device.into(),
        disc_kind,
        output_dir: output_dir.to_path_buf(),
        command,
        description: match disc_kind {
            DiscKind::Bluray => "MakeMKV raw Blu-ray extraction".into(),
            DiscKind::Dvd => "MakeMKV raw DVD extraction".into(),
            DiscKind::AudioCd => "abcde audio CD extraction".into(),
            DiscKind::Data => "dd sector image (ISO)".into(),
            DiscKind::Unknown => "unsupported media".into(),
        },
    })
}

#[derive(Clone)]
pub struct RipService {
    config: ArmConfig,
    store: Store,
}

impl RipService {
    pub fn new(config: ArmConfig, store: Store) -> Self {
        Self { config, store }
    }

    pub async fn execute_raw_rip(&self, device: &str) -> Result<i64> {
        if !ArmConfig::ripping_enabled() {
            anyhow::bail!(
                "Rust ripping is disabled. Set ARM_RS_ENABLE_RIPPING=true and pass --execute to opt in."
            );
        }

        let drive = DriveInfo::inspect(device)?;
        if drive.tray != TrayStatus::DiscReady || !drive.media_present {
            anyhow::bail!(
                "drive {} is not ready (tray state: {:?})",
                device,
                drive.tray
            );
        }
        let disc_kind = drive
            .disc_kind
            .context("disc type could not be identified; no job was started")?;

        let job_id = self
            .store
            .create_job(device, &format!("{disc_kind:?}").to_lowercase())
            .await?;
        let output_dir = PathBuf::from(&self.config.raw_path).join(format!("arm-rs-job-{job_id}"));
        if let Err(error) = tokio::fs::create_dir_all(&output_dir).await {
            self.store
                .update_status(job_id, "failed", Some(&error.to_string()))
                .await?;
            return Err(error).with_context(|| format!("creating {}", output_dir.display()));
        }
        self.store
            .set_output_dir(job_id, &output_dir.to_string_lossy())
            .await?;
        self.store.update_status(job_id, "ripping", None).await?;
        self.store
            .add_event(job_id, "raw_rip_started", Some(device))
            .await?;

        let plan = build_raw_rip_plan(device, disc_kind, &output_dir, &self.config)?;
        let cancellation = CancellationToken::new();
        let cancellation_reason = Arc::new(Mutex::new(None::<String>));

        let monitor_token = cancellation.clone();
        let monitor_reason = Arc::clone(&cancellation_reason);
        let monitored_device = device.to_string();
        let monitor = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = monitor_token.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {
                        let current = drive::tray_status(Path::new(&monitored_device));
                        if current == TrayStatus::Open {
                            if let Ok(mut reason) = monitor_reason.lock() {
                                *reason = Some(format!(
                                    "Optical drive tray opened during the read on {monitored_device}"
                                ));
                            }
                            monitor_token.cancel();
                            break;
                        }
                    }
                }
            }
        });

        let signal_token = cancellation.clone();
        let signal_watch = tokio::spawn(async move {
            #[cfg(unix)]
            {
                use tokio::signal::unix::{signal, SignalKind};
                let Ok(mut terminate) = signal(SignalKind::terminate()) else {
                    return;
                };
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
            signal_token.cancel();
        });

        let command_result = run_command(plan.command, cancellation.clone()).await;
        monitor.abort();
        signal_watch.abort();

        match command_result {
            Ok(_) => {
                self.store.update_status(job_id, "raw_ripped", None).await?;
                self.store
                    .add_event(
                        job_id,
                        "raw_rip_finished",
                        Some(&output_dir.to_string_lossy()),
                    )
                    .await?;
                if self.config.auto_eject
                    && drive::tray_status(Path::new(device)) != TrayStatus::Open
                {
                    if let Err(error) = drive::eject(Path::new(device)) {
                        tracing::warn!(device = %device, %error, "raw extraction completed but auto-eject failed");
                    }
                }
                tracing::info!(job_id, output = %output_dir.display(), "raw extraction finished; files preserved");
                Ok(job_id)
            }
            Err(error) => {
                let reason = cancellation_reason
                    .lock()
                    .ok()
                    .and_then(|value| value.clone());
                let status = if cancellation.is_cancelled() {
                    "cancelled"
                } else {
                    "failed"
                };
                let detail = reason.as_deref().unwrap_or_else(|| {
                    // This static fallback avoids retaining a large or sensitive command output.
                    "external ripper command failed or was cancelled"
                });
                self.store
                    .update_status(job_id, status, Some(detail))
                    .await?;
                self.store.add_event(job_id, status, Some(detail)).await?;
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluray_plan_uses_makemkv_without_a_shell() {
        let config = ArmConfig::default();
        let plan = build_raw_rip_plan(
            "/dev/sr0",
            DiscKind::Bluray,
            Path::new("/tmp/arm raw"),
            &config,
        )
        .expect("plan");
        assert_eq!(plan.command.program, "makemkvcon");
        assert!(plan.command.args.iter().any(|arg| arg == "dev:/dev/sr0"));
        assert!(plan.command.args.iter().any(|arg| arg == "/tmp/arm raw"));
    }

    #[test]
    fn data_plan_writes_a_named_iso() {
        let plan = build_raw_rip_plan(
            "/dev/sr1",
            DiscKind::Data,
            Path::new("/tmp/output"),
            &ArmConfig::default(),
        )
        .expect("plan");
        assert_eq!(plan.command.program, "dd");
        assert!(plan
            .command
            .args
            .iter()
            .any(|arg| arg == "of=/tmp/output/disc.iso"));
    }
}
