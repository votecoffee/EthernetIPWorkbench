//! Read the CIP File Object directory or metadata for one file instance.

use super::{Route, SavedReadBatch, SavedReadOutcome, batch::read_object_attributes};
use serde::Serialize;
use std::{collections::HashSet, net::Ipv4Addr};

mod stringi;
mod upload;
pub use stringi::LocalizedFileName;
pub use upload::{DeviceFile, DeviceFileSummary, read_file_content};

pub const FILE_OBJECT_CLASS: u32 = 0x37;
pub(super) const DIRECTORY: (u32, &str) = (32, "File directory");
pub(super) const CLASS_ATTRIBUTES: &[(u32, &str)] = &[
    (1, "Class revision"),
    (2, "Maximum instance ID"),
    (3, "Instance count"),
    (4, "Optional instance attributes"),
    (5, "Optional services"),
    (6, "Maximum class attribute ID"),
    (7, "Maximum instance attribute ID"),
    DIRECTORY,
];
pub(super) const INSTANCE_ATTRIBUTES: &[(u32, &str)] = &[
    (1, "File state"),
    (2, "Instance name"),
    (3, "File format version"),
    (4, "File name"),
    (5, "File revision"),
    (6, "File size"),
    (7, "File checksum"),
    (10, "File access rule"),
    (11, "File encoding format"),
];

pub struct FileObjectReport {
    pub instance: u32,
    pub route: Option<Route>,
    pub batch: SavedReadBatch,
    pub directory: Option<Vec<FileDirectoryEntry>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileDirectoryEntry {
    pub instance: u16,
    pub instance_names: Vec<LocalizedFileName>,
    pub file_names: Vec<LocalizedFileName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileMetadata {
    pub state_code: Option<u8>,
    pub instance_names: Option<Vec<LocalizedFileName>>,
    pub format_version: Option<u16>,
    pub file_names: Option<Vec<LocalizedFileName>>,
    pub revision: Option<[u8; 2]>,
    pub size_bytes: Option<u32>,
    pub checksum_word: Option<u16>,
    pub access_rule: Option<u8>,
    pub encoding_format: Option<u8>,
}

impl FileObjectReport {
    pub fn is_usable(&self) -> bool {
        self.batch.is_usable_inspection()
    }

    pub fn metadata(&self) -> Option<FileMetadata> {
        (self.instance != 0).then(|| {
            let reply = |id| reply(&self.batch, id);
            FileMetadata {
                state_code: reply(1).and_then(|bytes| usint(bytes).ok()),
                instance_names: reply(2).and_then(|bytes| stringi::exact(bytes).ok()),
                format_version: reply(3).and_then(|bytes| uint(bytes).ok()),
                file_names: reply(4).and_then(|bytes| stringi::exact(bytes).ok()),
                revision: reply(5).and_then(|bytes| bytes.try_into().ok()),
                size_bytes: reply(6).and_then(|bytes| udint(bytes).ok()),
                checksum_word: reply(7).and_then(|bytes| uint(bytes).ok()),
                access_rule: reply(10).and_then(|bytes| usint(bytes).ok()),
                encoding_format: reply(11).and_then(|bytes| usint(bytes).ok()),
            }
        })
    }
}

/// Read the directory at instance 0, or read metadata at a nonzero file instance.
pub fn read_file_object(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<FileObjectReport, String> {
    let attributes = if instance == 0 {
        std::slice::from_ref(&DIRECTORY)
    } else {
        INSTANCE_ATTRIBUTES
    };
    let batch = read_object_attributes(
        adapter,
        local,
        FILE_OBJECT_CLASS,
        instance,
        route.as_ref(),
        attributes,
    )?;
    let directory = reply(&batch, DIRECTORY.0).and_then(|bytes| directory(bytes).ok());
    Ok(FileObjectReport {
        instance,
        route,
        batch,
        directory,
    })
}

pub(super) fn decode(
    instance: u32,
    attribute: u32,
    bytes: &[u8],
) -> Option<Result<String, String>> {
    if instance == 0 {
        return (attribute == DIRECTORY.0)
            .then(|| directory(bytes).map(|entries| format!("{} file instances", entries.len())));
    }
    Some(match attribute {
        1 => usint(bytes).map(|code| {
            label_code(
                code,
                &[
                    "Nonexistent",
                    "Empty",
                    "Loaded",
                    "Upload initiated",
                    "Download initiated",
                    "Uploading",
                    "Downloading",
                    "Storing",
                ],
            )
        }),
        2 | 4 => stringi::exact(bytes).map(|names| {
            LocalizedFileName::preferred(&names)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if names.is_empty() {
                        "Empty name".into()
                    } else {
                        "Name encoding unavailable".into()
                    }
                })
        }),
        3 => uint(bytes).map(|version| version.to_string()),
        5 => match bytes {
            [major, minor] => Ok(format!("{major}.{minor}")),
            _ => Err("File revision requires two USINT bytes".into()),
        },
        6 => udint(bytes).map(|size| format!("{size} bytes")),
        7 => uint(bytes).map(|checksum| format!("0x{checksum:04X}")),
        10 => usint(bytes).map(|code| label_code(code, &["Read/write", "Read-only"])),
        11 => usint(bytes).map(|code| {
            if code == 11 {
                "ASCII text (11)".into()
            } else {
                label_code(code, &["Binary", "Compressed"])
            }
        }),
        _ => return None,
    })
}

fn label_code(code: u8, names: &[&str]) -> String {
    let label = names.get(usize::from(code)).copied().unwrap_or("Unknown");
    format!("{label} ({code})")
}

fn reply(batch: &SavedReadBatch, id: u32) -> Option<&[u8]> {
    let row = batch
        .results
        .iter()
        .find(|row| row.request.path.attribute == Some(id))?;
    match &row.outcome {
        SavedReadOutcome::Reply(bytes) => Some(bytes.as_slice()),
        _ => None,
    }
}

fn directory(mut bytes: &[u8]) -> Result<Vec<FileDirectoryEntry>, String> {
    let mut entries = Vec::new();
    let mut instances = HashSet::new();
    while !bytes.is_empty() {
        let (instance, names) = bytes
            .split_first_chunk::<2>()
            .ok_or("File directory entry is missing its instance number")?;
        let instance = u16::from_le_bytes(*instance);
        if instance == 0 || !instances.insert(instance) {
            return Err(format!(
                "Invalid or duplicate file directory instance {instance}"
            ));
        }
        let (instance_names, rest) = stringi::prefix(names)?;
        let (file_names, rest) = stringi::prefix(rest)?;
        entries.push(FileDirectoryEntry {
            instance,
            instance_names,
            file_names,
        });
        bytes = rest;
    }
    Ok(entries)
}

fn usint(bytes: &[u8]) -> Result<u8, String> {
    let &[value] = bytes else {
        return Err("Expected a one-byte USINT".into());
    };
    Ok(value)
}

fn uint(bytes: &[u8]) -> Result<u16, String> {
    bytes
        .try_into()
        .map(u16::from_le_bytes)
        .map_err(|_| "Expected a two-byte UINT or INT".into())
}

fn udint(bytes: &[u8]) -> Result<u32, String> {
    bytes
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| "Expected a four-byte UDINT".into())
}
