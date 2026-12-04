//! CIP STRINGI file names using the SHORT_STRING representation.

use crate::model::hex;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalizedFileName {
    pub language: String,
    pub character_set: u16,
    pub text: Option<String>,
    pub data_hex: String,
}

impl LocalizedFileName {
    pub fn preferred(names: &[Self]) -> Option<&str> {
        names
            .iter()
            .find(|name| name.language == "eng" && name.text.is_some())
            .or_else(|| names.iter().find(|name| name.text.is_some()))
            .and_then(|name| name.text.as_deref())
    }
}

pub(super) fn exact(bytes: &[u8]) -> Result<Vec<LocalizedFileName>, String> {
    let (names, trailing) = prefix(bytes)?;
    if !trailing.is_empty() {
        return Err("Extra bytes after STRINGI file name".into());
    }
    Ok(names)
}

pub(super) fn prefix(bytes: &[u8]) -> Result<(Vec<LocalizedFileName>, &[u8]), String> {
    let (&count, mut remaining) = bytes
        .split_first()
        .ok_or("STRINGI is missing its string count")?;
    let mut names = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let ([a, b, c, data_type, lo, hi], string) = remaining
            .split_first_chunk::<6>()
            .ok_or("Incomplete STRINGI language or type header")?;
        let language = [*a, *b, *c];
        if !language.is_ascii() {
            return Err("STRINGI language code requires three ASCII bytes".into());
        }
        if *data_type != 0xda {
            return Err(format!(
                "Unsupported STRINGI string type 0x{data_type:02X}. Expected SHORT_STRING."
            ));
        }
        let (&width, payload) = string
            .split_first()
            .ok_or("SHORT_STRING is missing its length")?;
        let (data, next) = payload
            .split_at_checked(usize::from(width))
            .ok_or("SHORT_STRING exceeds the remaining file name bytes")?;
        let character_set = u16::from_le_bytes([*lo, *hi]);
        let text = match character_set {
            3 if data.is_ascii() => str::from_utf8(data).ok().map(str::to_owned),
            4 => Some(data.iter().copied().map(char::from).collect()),
            106 => str::from_utf8(data).ok().map(str::to_owned),
            _ => None,
        };
        names.push(LocalizedFileName {
            language: String::from_utf8_lossy(&language).into_owned(),
            character_set,
            text,
            data_hex: hex(data),
        });
        remaining = next;
    }
    Ok((names, remaining))
}
