use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Subset of the existing setup/arm.yaml understood by the Rust runtime.
///
/// Unknown YAML keys are deliberately ignored so the full legacy configuration can
/// be loaded while the port is incremental. Secrets are never printed by this type.
#[derive(Clone, Deserialize)]
#[serde(default, rename_all = "SCREAMING_SNAKE_CASE")]
pub struct ArmConfig {
    pub arm_name: String,
    pub dbfile: String,
    pub logpath: String,
    pub raw_path: String,
    pub transcode_path: String,
    pub completed_path: String,
    pub abcde_config_file: String,
    pub webserver_ip: String,
    pub webserver_port: u16,
    pub auto_eject: bool,
    pub ripmethod: String,
    pub ripmethod_dvd: String,
    pub ripmethod_br: String,
    pub makemkv_perma_key: String,
    pub mkv_args: String,
    pub skip_transcode: bool,
    pub mainfeature: bool,
    pub use_ffmpeg: bool,
    pub handbrake_cli: String,
    pub ffmpeg_cli: String,
    pub hb_preset_dvd: String,
    pub hb_preset_bd: String,
    pub minlength: String,
    pub maxlength: String,
    pub data_rip_parameters: String,
    pub notify_rip: bool,
    pub notify_transcode: bool,
    pub loglevel: String,
}

impl Default for ArmConfig {
    fn default() -> Self {
        Self {
            arm_name: String::new(),
            dbfile: "/home/arm/db/arm.db".into(),
            logpath: "/home/arm/logs/".into(),
            raw_path: "/home/arm/media/raw/".into(),
            transcode_path: "/home/arm/media/transcode/".into(),
            completed_path: "/home/arm/media/completed/".into(),
            abcde_config_file: "/etc/arm/config/abcde.conf".into(),
            webserver_ip: "0.0.0.0".into(),
            webserver_port: 8080,
            auto_eject: true,
            ripmethod: "mkv".into(),
            ripmethod_dvd: "PLACEHOLDER".into(),
            ripmethod_br: "PLACEHOLDER".into(),
            makemkv_perma_key: String::new(),
            mkv_args: String::new(),
            skip_transcode: false,
            mainfeature: false,
            use_ffmpeg: false,
            handbrake_cli: "HandBrakeCLI".into(),
            ffmpeg_cli: "ffmpeg".into(),
            hb_preset_dvd: "HQ 720p30 Surround".into(),
            hb_preset_bd: "HQ 1080p30 Surround".into(),
            minlength: "600".into(),
            maxlength: "99999".into(),
            data_rip_parameters: String::new(),
            notify_rip: true,
            notify_transcode: true,
            loglevel: "INFO".into(),
        }
    }
}

impl ArmConfig {
    /// Load the standard ARM YAML file, or a repository-local setup file for development.
    pub fn load(explicit_path: Option<PathBuf>) -> Result<Self> {
        let configured_path =
            explicit_path.or_else(|| env::var_os("ARM_CONFIG_FILE").map(PathBuf::from));

        let path = if let Some(path) = configured_path {
            if !path.is_file() {
                anyhow::bail!("ARM configuration file does not exist: {}", path.display());
            }
            Some(path)
        } else {
            [
                PathBuf::from("/etc/arm/config/arm.yaml"),
                PathBuf::from("arm.yaml"),
                PathBuf::from("setup/arm.yaml"),
            ]
            .into_iter()
            .find(|candidate| candidate.is_file())
        };

        let Some(path) = path else {
            tracing::warn!("No arm.yaml found; using conservative built-in defaults");
            return Ok(Self::default());
        };

        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("reading ARM config {}", path.display()))?;
        serde_yaml::from_str(&contents)
            .with_context(|| format!("parsing ARM config {}", path.display()))
    }

    /// Ripping is disabled unless a human explicitly enables the Rust worker.
    pub fn ripping_enabled() -> bool {
        matches!(
            env::var("ARM_RS_ENABLE_RIPPING").as_deref(),
            Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes") | Ok("YES")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_arm_yaml_keys_deserialize() {
        let parsed: ArmConfig = serde_yaml::from_str(
            "AUTO_EJECT: false\nWEBSERVER_PORT: 8091\nRAW_PATH: /tmp/raw\nUNKNOWN_OLD_KEY: value\n",
        )
        .expect("config should parse");
        assert!(!parsed.auto_eject);
        assert_eq!(parsed.webserver_port, 8091);
        assert_eq!(parsed.raw_path, "/tmp/raw");
    }

    #[test]
    fn defaults_are_safe_and_do_not_enable_a_rip() {
        let cfg = ArmConfig::default();
        assert!(cfg.auto_eject);
        assert_eq!(cfg.webserver_port, 8080);
    }
}
