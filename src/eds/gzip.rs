use flate2::bufread::GzDecoder;
use std::io::{self, Read};

pub(super) const MAGIC: [u8; 2] = [0x1f, 0x8b];
pub(super) const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_MEMBERS: usize = 16;

/// Read one EDS member and verify the entire bundle, including any companion icon.
pub(super) fn extract(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut remaining = MAX_BYTES;
    let mut count = 0;
    let mut eds = None;
    let mut unnamed = None;
    while !input.is_empty() {
        count += 1;
        if count > MAX_MEMBERS {
            return Err(format!("EDS gzip bundle exceeds {MAX_MEMBERS} members"));
        }
        let mut member = GzDecoder::new(input);
        let invalid = |error| format!("Invalid EDS gzip member {count}: {error}");
        let header = member
            .header()
            .ok_or_else(|| format!("Invalid EDS gzip header in member {count}"))?;
        let name = header.filename();
        let is_eds = name
            .is_some_and(|name| name[name.len().saturating_sub(4)..].eq_ignore_ascii_case(b".eds"));
        if is_eds && eds.is_some() {
            return Err("EDS gzip bundle contains multiple .eds members".into());
        }

        let only_unnamed_candidate = count == 1 && name.is_none();
        let mut reader = member.by_ref().take(remaining + 1);
        let decoded = if is_eds || only_unnamed_candidate {
            let mut bytes = Vec::new();
            let size = reader.read_to_end(&mut bytes).map_err(invalid)? as u64;
            if is_eds {
                eds = Some(bytes);
            } else {
                unnamed = Some(bytes);
            }
            size
        } else {
            io::copy(&mut reader, &mut io::sink()).map_err(invalid)?
        };
        remaining = remaining
            .checked_sub(decoded)
            .ok_or("EDS gzip bundle expands beyond 8 MiB")?;
        input = member.into_inner();
    }
    eds.or(unnamed.filter(|_| count == 1))
        .ok_or_else(|| "EDS gzip bundle has no .eds member".into())
}
