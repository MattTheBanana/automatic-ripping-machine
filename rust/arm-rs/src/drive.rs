use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use serde::Serialize;

/// Linux CD-ROM drive status values from linux/cdrom.h.
const CDROM_DRIVE_STATUS: libc::c_ulong = 0x5326;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayStatus {
    NoInfo,
    NoDisc,
    Open,
    NotReady,
    DiscReady,
    Unknown,
}

impl TrayStatus {
    pub fn from_ioctl(value: i32) -> Self {
        match value {
            0 => Self::NoInfo,
            1 => Self::NoDisc,
            2 => Self::Open,
            3 => Self::NotReady,
            4 => Self::DiscReady,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscKind {
    Bluray,
    Dvd,
    AudioCd,
    Data,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct DriveInfo {
    pub device: String,
    pub tray: TrayStatus,
    pub media_present: bool,
    pub disc_kind: Option<DiscKind>,
    pub label: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub connection: Option<String>,
    pub can_read_cd: bool,
    pub can_read_dvd: bool,
    pub can_read_bluray: bool,
}

impl DriveInfo {
    pub fn inspect(device: impl AsRef<Path>) -> Result<Self> {
        let path = device.as_ref();
        let device_name = path.to_string_lossy().to_string();
        if !is_optical_device(path) {
            anyhow::bail!("not an optical drive device: {}", device_name);
        }

        let tray = tray_status(path);
        let properties = udev_properties(path);
        let property_true = |key: &str| {
            properties
                .get(key)
                .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        };
        let media_present = tray == TrayStatus::DiscReady || property_true("ID_CDROM_MEDIA");
        let audio_tracks = properties
            .get("ID_CDROM_MEDIA_TRACK_COUNT_AUDIO")
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);

        let disc_kind = if !media_present {
            None
        } else if property_true("ID_CDROM_MEDIA_BD") {
            Some(DiscKind::Bluray)
        } else if property_true("ID_CDROM_MEDIA_DVD") {
            Some(DiscKind::Dvd)
        } else if audio_tracks > 0 {
            Some(DiscKind::AudioCd)
        } else {
            Some(DiscKind::Data)
        };

        Ok(Self {
            device: device_name,
            tray,
            media_present,
            disc_kind,
            label: properties
                .get("ID_FS_LABEL")
                .cloned()
                .filter(|s| !s.is_empty()),
            manufacturer: properties
                .get("ID_VENDOR")
                .cloned()
                .filter(|s| !s.is_empty()),
            model: properties
                .get("ID_MODEL")
                .cloned()
                .filter(|s| !s.is_empty()),
            connection: properties.get("ID_BUS").cloned().filter(|s| !s.is_empty()),
            can_read_cd: property_true("ID_CDROM_CD"),
            can_read_dvd: property_true("ID_CDROM_DVD"),
            can_read_bluray: property_true("ID_CDROM_BD"),
        })
    }
}

pub fn is_optical_device(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|part| part.to_str()) else {
        return false;
    };
    name.strip_prefix("sr")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()))
}

pub fn scan_drives() -> Result<Vec<DriveInfo>> {
    let dev_dir = PathBuf::from("/dev");
    let entries = fs::read_dir(&dev_dir).context("reading /dev")?;
    let mut paths = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_optical_device(path))
        .collect::<Vec<_>>();
    paths.sort();

    paths
        .into_iter()
        .map(DriveInfo::inspect)
        .collect::<Result<Vec<_>>>()
}

pub fn tray_status(path: &Path) -> TrayStatus {
    let file = match open_device(path) {
        Ok(file) => file,
        Err(error) => {
            tracing::debug!(device = %path.display(), %error, "could not open optical drive for status");
            return TrayStatus::Unknown;
        }
    };

    // The Linux CDROM_DRIVE_STATUS ioctl returns the enum-like values documented above.
    let result = unsafe { libc::ioctl(file.as_raw_fd(), CDROM_DRIVE_STATUS, 0) };
    if result < 0 {
        return TrayStatus::Unknown;
    }
    TrayStatus::from_ioctl(result)
}

fn open_device(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .with_context(|| format!("opening optical drive {}", path.display()))
}

fn udev_properties(path: &Path) -> std::collections::HashMap<String, String> {
    let Ok(output) = Command::new("udevadm")
        .args(["info", "--query=property", "--name"])
        .arg(path)
        .output()
    else {
        return Default::default();
    };
    if !output.status.success() {
        return Default::default();
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

/// Eject only when explicitly requested by job-finalization policy. This never toggles.
pub fn eject(path: &Path) -> Result<()> {
    let output = Command::new("eject")
        .args(["--verbose", "--cdrom", "--scsi"])
        .arg(path)
        .output()
        .with_context(|| format!("starting eject for {}", path.display()))?;
    if !output.status.success() {
        anyhow::bail!(
            "eject failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stdout)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_status_values_match_linux_cdrom_header() {
        assert_eq!(TrayStatus::from_ioctl(1), TrayStatus::NoDisc);
        assert_eq!(TrayStatus::from_ioctl(2), TrayStatus::Open);
        assert_eq!(TrayStatus::from_ioctl(4), TrayStatus::DiscReady);
        assert_eq!(TrayStatus::from_ioctl(99), TrayStatus::Unknown);
    }

    #[test]
    fn only_sr_numbered_nodes_are_optical_devices() {
        assert!(is_optical_device(Path::new("/dev/sr0")));
        assert!(is_optical_device(Path::new("/dev/sr12")));
        assert!(!is_optical_device(Path::new("/dev/sda")));
        assert!(!is_optical_device(Path::new("/dev/sr")));
        assert!(!is_optical_device(Path::new("/dev/srX")));
    }
}
