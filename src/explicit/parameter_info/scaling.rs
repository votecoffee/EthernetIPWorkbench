//! Report the Parameter Object's optional scaling metadata.

use super::ParameterInfo;
use serde::Serialize;

const MULTIPLIER: u32 = 13;
const DIVISOR: u32 = 14;
const BASE: u32 = 15;
const OFFSET: u32 = 16;
const MULTIPLIER_LINK: u32 = 17;
const DIVISOR_LINK: u32 = 18;
const BASE_LINK: u32 = 19;
const OFFSET_LINK: u32 = 20;
const PRECISION: u32 = 21;

#[derive(Serialize)]
pub struct ParameterScaling {
    pub flags: Option<ScalingFlags>,
    pub multiplier: Option<u16>,
    pub divisor: Option<u16>,
    pub base: Option<u16>,
    pub offset_word: Option<u16>,
    pub multiplier_link: Option<u16>,
    pub divisor_link: Option<u16>,
    pub base_link: Option<u16>,
    pub offset_link: Option<u16>,
    pub decimal_precision: Option<u8>,
}

#[derive(Serialize)]
pub struct ScalingFlags {
    pub scaling: bool,
    pub links: bool,
    pub extended_precision: bool,
}

impl ParameterInfo {
    /// Return the reported coefficients and links if scaling was requested.
    pub fn scaling(&self) -> Option<ParameterScaling> {
        if !self
            .batch
            .results
            .iter()
            .any(|row| row.request.path.attribute == Some(MULTIPLIER))
        {
            return None;
        }
        let word_at = |attribute| self.reply(attribute).and_then(word);
        let flags = word_at(4).map(|descriptor| ScalingFlags {
            scaling: descriptor & 0x0004 != 0,
            links: descriptor & 0x0008 != 0,
            extended_precision: descriptor & 0x0040 != 0,
        });
        Some(ParameterScaling {
            flags,
            multiplier: word_at(MULTIPLIER),
            divisor: word_at(DIVISOR),
            base: word_at(BASE),
            offset_word: word_at(OFFSET),
            multiplier_link: word_at(MULTIPLIER_LINK),
            divisor_link: word_at(DIVISOR_LINK),
            base_link: word_at(BASE_LINK),
            offset_link: word_at(OFFSET_LINK),
            decimal_precision: self.reply(PRECISION).and_then(precision),
        })
    }
}

pub(super) fn decode(attribute: u32, bytes: &[u8]) -> Option<Result<String, String>> {
    Some(match attribute {
        MULTIPLIER..=OFFSET_LINK => word(bytes)
            .map(|value| match attribute {
                OFFSET => format!("0x{value:04X}"),
                MULTIPLIER_LINK..=OFFSET_LINK if value == 0 => "No linked parameter".into(),
                MULTIPLIER_LINK..=OFFSET_LINK => format!("Parameter {value}"),
                _ => value.to_string(),
            })
            .ok_or_else(|| "Scaling field requires a two-byte word".into()),
        PRECISION => precision(bytes)
            .map(|value| value.to_string())
            .ok_or_else(|| "Decimal precision requires a one-byte USINT".into()),
        _ => return None,
    })
}

fn word(bytes: &[u8]) -> Option<u16> {
    bytes.try_into().ok().map(u16::from_le_bytes)
}

fn precision(bytes: &[u8]) -> Option<u8> {
    let &[precision] = bytes else { return None };
    Some(precision)
}
