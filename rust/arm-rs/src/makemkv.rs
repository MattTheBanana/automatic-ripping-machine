//! Typed parser for MakeMKV's line-oriented robot protocol.
//!
//! This module parses records emitted by `makemkvcon --robot`. It deliberately keeps
//! raw IDs and text values intact: ARM's title/track policy decides how to interpret
//! those values in a later stage.

use anyhow::{anyhow, bail, Result};
use csv::{ReaderBuilder, StringRecord};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveRecord {
    pub index: u32,
    pub visible: u32,
    pub enabled: u32,
    pub flags: u32,
    pub drive_name: String,
    pub disc_name: String,
    pub device_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscInfo {
    pub attribute_id: u32,
    pub code: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleInfo {
    pub title_id: u32,
    pub attribute_id: u32,
    pub code: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub title_id: u32,
    pub stream_id: u32,
    pub attribute_id: u32,
    pub code: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressValues {
    pub current: u32,
    pub total: u32,
    pub maximum: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressLabel {
    pub code: u32,
    pub operation_id: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRecord {
    pub code: u32,
    pub flags: u32,
    pub parameter_count: u32,
    pub message: String,
    pub format: String,
    pub parameters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RobotMessage {
    Drive(DriveRecord),
    DiscInfo(DiscInfo),
    TitleInfo(TitleInfo),
    StreamInfo(StreamInfo),
    TitleCount(u32),
    Progress(ProgressValues),
    CurrentProgress(ProgressLabel),
    TotalProgress(ProgressLabel),
    Message(MessageRecord),
}

fn field<'a>(record: &'a StringRecord, index: usize, kind: &str) -> Result<&'a str> {
    record
        .get(index)
        .ok_or_else(|| anyhow!("MakeMKV {kind} record is missing field {index}"))
}

fn number(record: &StringRecord, index: usize, kind: &str) -> Result<u32> {
    field(record, index, kind)?
        .parse::<u32>()
        .map_err(|error| anyhow!("invalid numeric field {index} in MakeMKV {kind}: {error}"))
}

fn text(record: &StringRecord, index: usize, kind: &str) -> Result<String> {
    Ok(field(record, index, kind)?.to_string())
}

fn csv_record(payload: &str, kind: &str) -> Result<StringRecord> {
    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(payload.as_bytes());
    let mut records = reader.records();
    records
        .next()
        .ok_or_else(|| anyhow!("empty MakeMKV {kind} record"))?
        .map_err(|error| anyhow!("invalid CSV in MakeMKV {kind} record: {error}"))
}

/// Parse one MakeMKV robot-output line into a typed record.
///
/// Supported prefixes are DRV, CINFO, TINFO, SINFO, TCOUNT, PRGV, PRGC, PRGT,
/// and MSG. Quoted CSV fields—including values containing commas—are preserved.
pub fn parse_line(line: &str) -> Result<RobotMessage> {
    let (kind, payload) = line
        .split_once(':')
        .ok_or_else(|| anyhow!("MakeMKV robot line has no message prefix"))?;
    let record = csv_record(payload, kind)?;

    match kind {
        "DRV" => Ok(RobotMessage::Drive(DriveRecord {
            index: number(&record, 0, kind)?,
            visible: number(&record, 1, kind)?,
            enabled: number(&record, 2, kind)?,
            flags: number(&record, 3, kind)?,
            drive_name: text(&record, 4, kind)?,
            disc_name: text(&record, 5, kind)?,
            device_path: text(&record, 6, kind)?,
        })),
        "CINFO" => Ok(RobotMessage::DiscInfo(DiscInfo {
            attribute_id: number(&record, 0, kind)?,
            code: number(&record, 1, kind)?,
            value: text(&record, 2, kind)?,
        })),
        "TINFO" => Ok(RobotMessage::TitleInfo(TitleInfo {
            title_id: number(&record, 0, kind)?,
            attribute_id: number(&record, 1, kind)?,
            code: number(&record, 2, kind)?,
            value: text(&record, 3, kind)?,
        })),
        "SINFO" => Ok(RobotMessage::StreamInfo(StreamInfo {
            title_id: number(&record, 0, kind)?,
            stream_id: number(&record, 1, kind)?,
            attribute_id: number(&record, 2, kind)?,
            code: number(&record, 3, kind)?,
            value: text(&record, 4, kind)?,
        })),
        "TCOUNT" => Ok(RobotMessage::TitleCount(number(&record, 0, kind)?)),
        "PRGV" => Ok(RobotMessage::Progress(ProgressValues {
            current: number(&record, 0, kind)?,
            total: number(&record, 1, kind)?,
            maximum: number(&record, 2, kind)?,
        })),
        "PRGC" => Ok(RobotMessage::CurrentProgress(ProgressLabel {
            code: number(&record, 0, kind)?,
            operation_id: number(&record, 1, kind)?,
            name: text(&record, 2, kind)?,
        })),
        "PRGT" => Ok(RobotMessage::TotalProgress(ProgressLabel {
            code: number(&record, 0, kind)?,
            operation_id: number(&record, 1, kind)?,
            name: text(&record, 2, kind)?,
        })),
        "MSG" => {
            if record.len() < 5 {
                bail!("MakeMKV MSG record has fewer than five fields");
            }
            let parameters = record.iter().skip(5).map(str::to_string).collect();
            Ok(RobotMessage::Message(MessageRecord {
                code: number(&record, 0, kind)?,
                flags: number(&record, 1, kind)?,
                parameter_count: number(&record, 2, kind)?,
                message: text(&record, 3, kind)?,
                format: text(&record, 4, kind)?,
                parameters,
            }))
        }
        _ => bail!("unsupported MakeMKV robot message type: {kind}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_drive_record_with_quoted_fields() {
        let parsed = parse_line(r#"DRV:6,256,999,0,"BD-Drive","THE TITLE","/dev/sr0""#)
            .expect("drive record");
        assert_eq!(
            parsed,
            RobotMessage::Drive(DriveRecord {
                index: 6,
                visible: 256,
                enabled: 999,
                flags: 0,
                drive_name: "BD-Drive".into(),
                disc_name: "THE TITLE".into(),
                device_path: "/dev/sr0".into(),
            })
        );
    }

    #[test]
    fn parses_metadata_values_that_contain_commas() {
        let parsed = parse_line(r#"CINFO:1,6209,"Blu-ray, Director's Cut""#)
            .expect("disc metadata");
        assert_eq!(
            parsed,
            RobotMessage::DiscInfo(DiscInfo {
                attribute_id: 1,
                code: 6209,
                value: "Blu-ray, Director's Cut".into(),
            })
        );
    }

    #[test]
    fn parses_title_stream_and_progress_records() {
        assert!(matches!(
            parse_line(r#"TINFO:2,9,0,"01:42:16""#).expect("title info"),
            RobotMessage::TitleInfo(TitleInfo {
                title_id: 2,
                attribute_id: 9,
                code: 0,
                value,
            }) if value == "01:42:16"
        ));
        assert_eq!(
            parse_line(r#"SINFO:2,1,1,6201,"Video""#).expect("stream info"),
            RobotMessage::StreamInfo(StreamInfo {
                title_id: 2,
                stream_id: 1,
                attribute_id: 1,
                code: 6201,
                value: "Video".into(),
            })
        );
        assert_eq!(
            parse_line("PRGV:35,100,1000").expect("progress"),
            RobotMessage::Progress(ProgressValues {
                current: 35,
                total: 100,
                maximum: 1000,
            })
        );
        assert_eq!(
            parse_line(r#"PRGC:5000,1,"Saving title""#).expect("current progress"),
            RobotMessage::CurrentProgress(ProgressLabel {
                code: 5000,
                operation_id: 1,
                name: "Saving title".into(),
            })
        );
    }

    #[test]
    fn parses_message_parameters_and_rejects_unknown_prefixes() {
        assert_eq!(
            parse_line(r#"MSG:1005,0,1,"MakeMKV started","%1 started","MakeMKV""#)
                .expect("message"),
            RobotMessage::Message(MessageRecord {
                code: 1005,
                flags: 0,
                parameter_count: 1,
                message: "MakeMKV started".into(),
                format: "%1 started".into(),
                parameters: vec!["MakeMKV".into()],
            })
        );
        assert!(parse_line("WHAT:1,2,3").is_err());
        assert!(parse_line("not-a-record").is_err());
    }
}
