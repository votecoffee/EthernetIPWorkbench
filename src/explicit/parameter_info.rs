//! Read-only inspection of one CIP Parameter Object instance.

use super::{Route, SavedReadBatch, SavedReadOutcome, batch::read_object_attributes};
use crate::model::{Kind, Selection, hex};
use std::net::Ipv4Addr;

mod scaling;
pub use scaling::{ParameterScaling, ScalingFlags};

pub const PARAMETER_CLASS: u32 = 0x0f;
pub(super) const ATTRIBUTES: &[(u32, &str)] = &[
    (1, "Parameter value"),
    (2, "Link path size"),
    (3, "Link path"),
    (4, "Descriptor"),
    (5, "Data type"),
    (6, "Data size"),
    (7, "Name"),
    (8, "Units"),
    (9, "Help"),
    (10, "Minimum value"),
    (11, "Maximum value"),
    (12, "Default value"),
    (13, "Scaling multiplier"),
    (14, "Scaling divisor"),
    (15, "Scaling base"),
    (16, "Scaling offset word"),
    (17, "Multiplier link"),
    (18, "Divisor link"),
    (19, "Base link"),
    (20, "Offset link"),
    (21, "Decimal precision"),
];

pub struct ParameterInfo {
    pub instance: u32,
    pub route: Option<Route>,
    pub batch: SavedReadBatch,
}

impl ParameterInfo {
    pub fn is_usable(&self) -> bool {
        self.reply(1).is_some()
            && self.batch.is_usable_inspection()
            && self.link_path_size_matches() != Some(false)
            && [1, 10, 11, 12]
                .into_iter()
                .all(|attribute| self.interpreted_value(attribute).is_ok())
    }

    pub fn link_path_size_matches(&self) -> Option<bool> {
        let &[size] = self.reply(2)? else { return None };
        Some(usize::from(size) == self.reply(3)?.len())
    }

    /// Interpret a value or bound using this instance's reported scalar type and size.
    pub fn interpreted_value(&self, attribute: u32) -> Result<Option<String>, String> {
        if !matches!(attribute, 1 | 10..=12) {
            return Ok(None);
        }
        let Some(value) = self.reply(attribute) else {
            return Ok(None);
        };
        if let Some(&[size]) = self.reply(6)
            && usize::from(size) != value.len()
        {
            return Err(format!(
                "Declared size is {size} bytes. Reply has {} bytes.",
                value.len()
            ));
        }
        let Some((name, kind)) = self.reply(5).and_then(scalar) else {
            return Ok(None);
        };
        let selection = Selection {
            kind,
            ..Selection::default()
        };
        let width = selection.validated_width()?;
        if value.len() != width {
            return Err(format!(
                "{name} requires {width} bytes. Reply has {} bytes.",
                value.len()
            ));
        }
        Ok(selection.decode(value).map(|value| value.to_string()))
    }

    fn reply(&self, attribute: u32) -> Option<&[u8]> {
        self.batch
            .results
            .iter()
            .find_map(|entry| match &entry.outcome {
                SavedReadOutcome::Reply(bytes)
                    if entry.request.path.attribute == Some(attribute) =>
                {
                    Some(bytes.as_slice())
                }
                _ => None,
            })
    }
}

/// Read a single parameter and its metadata through one registered explicit session.
pub fn read_parameter_info(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<ParameterInfo, String> {
    read_parameter_attributes(adapter, local, instance, route, &ATTRIBUTES[..12])
}

/// Read the parameter and its optional scaling coefficients and links on one session.
pub fn read_parameter_info_with_scaling(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<ParameterInfo, String> {
    read_parameter_attributes(adapter, local, instance, route, ATTRIBUTES)
}

fn read_parameter_attributes(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
    attributes: &[(u32, &str)],
) -> Result<ParameterInfo, String> {
    if instance == 0 {
        return Err("Parameter inspection requires a nonzero instance".into());
    }
    let batch = read_object_attributes(
        adapter,
        local,
        PARAMETER_CLASS,
        instance,
        route.as_ref(),
        attributes,
    )?;
    Ok(ParameterInfo {
        instance,
        route,
        batch,
    })
}

pub(super) fn decode(attribute: u32, bytes: &[u8]) -> Option<Result<String, String>> {
    Some(match (attribute, bytes) {
        (1 | 3 | 10..=12, _) => Ok(format!("{} bytes", bytes.len())),
        (2 | 6, [size]) => Ok(format!("{size} bytes")),
        (2 | 6, _) => Err("Size requires a one-byte USINT".into()),
        (4, &[lo, hi]) => {
            let word = u16::from_le_bytes([lo, hi]);
            let access = if word & 0x0010 != 0 {
                "Read only"
            } else {
                "Read/write"
            };
            Ok(format!("0x{word:04X} · {access}"))
        }
        (4, _) => Err("Descriptor requires a two-byte WORD".into()),
        (5, []) => Err("Data type is empty".into()),
        (5, _) => Ok(match scalar(bytes) {
            Some((name, _)) => format!("{name} (0x{:02X})", bytes[0]),
            None => format!("Encoded type {}", hex(bytes)),
        }),
        (7..=9, [len, text @ ..]) if usize::from(*len) == text.len() => {
            Ok(String::from_utf8_lossy(text).into_owned())
        }
        (7..=9, _) => Err("Text length does not match its SHORT_STRING".into()),
        _ => return scaling::decode(attribute, bytes),
    })
}

fn scalar(bytes: &[u8]) -> Option<(&'static str, Kind)> {
    Some(match bytes {
        [0xc1] => ("BOOL", Kind::Bool),
        [0xc2] => ("SINT", Kind::I8),
        [0xc3] => ("INT", Kind::I16),
        [0xc4] => ("DINT", Kind::I32),
        [0xc5] => ("LINT", Kind::I64),
        [0xc6] => ("USINT", Kind::U8),
        [0xc7] => ("UINT", Kind::U16),
        [0xc8] => ("UDINT", Kind::U32),
        [0xc9] => ("ULINT", Kind::U64),
        [0xca] => ("REAL", Kind::F32),
        [0xcb] => ("LREAL", Kind::F64),
        [0xd1] => ("BYTE", Kind::U8),
        [0xd2] => ("WORD", Kind::U16),
        [0xd3] => ("DWORD", Kind::U32),
        [0xd4] => ("LWORD", Kind::U64),
        _ => return None,
    })
}
