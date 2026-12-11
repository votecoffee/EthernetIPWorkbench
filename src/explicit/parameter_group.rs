//! Bounded read-only browsing of one CIP Parameter Group Object instance.

use super::{
    ReadPath, Reader, Route, SavedRead, SavedReadBatch, SavedReadOutcome, SavedReadResult,
    batch::run_ordered,
};
use serde::Serialize;
use std::net::Ipv4Addr;

mod bulk;
pub use bulk::{ParameterGroupContents, ParameterGroupSnapshot, read_parameter_group_all};

pub const PARAMETER_GROUP_CLASS: u32 = 0x10;
pub const PARAMETER_GROUP_PAGE_SIZE: u16 = 32;
pub(super) const ATTRIBUTES: &[(u32, &str)] = &[(1, "Group name"), (2, "Member count")];

pub struct ParameterGroupPage {
    pub instance: u32,
    pub after: u16,
    pub route: Option<Route>,
    pub batch: SavedReadBatch,
}

#[derive(Serialize)]
pub struct ParameterGroupMember {
    pub slot: u16,
    pub parameter_instance: u16,
}

impl ParameterGroupPage {
    pub fn name(&self) -> Option<String> {
        group_name(reply(self.batch.results.first()?)?).ok()
    }

    pub fn declared_members(&self) -> Option<u16> {
        word(reply(self.batch.results.get(1)?)?).ok()
    }

    pub fn members(&self) -> impl Iterator<Item = ParameterGroupMember> + '_ {
        self.batch.results.iter().skip(2).filter_map(|row| {
            let slot = row.request.path.attribute?.checked_sub(2)?;
            Some(ParameterGroupMember {
                slot: u16::try_from(slot).ok()?,
                parameter_instance: member_id(reply(row)?).ok()?,
            })
        })
    }

    pub fn is_usable(&self) -> bool {
        self.declared_members()
            .is_some_and(|count| self.after <= count)
            && self.batch.results.iter().all(|row| {
                let (Some(id), Some(bytes)) = (row.request.path.attribute, reply(row)) else {
                    return false;
                };
                decode(id, bytes).is_ok()
            })
    }

    /// Cursor for the next page after a complete set of replies.
    pub fn next_after(&self) -> Option<u16> {
        let after = self.after.saturating_add(PARAMETER_GROUP_PAGE_SIZE);
        (after < self.declared_members()? && self.is_usable()).then_some(after)
    }
}

/// Read group metadata and at most one page of member slots, all on one session.
pub fn read_parameter_group(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    after: u16,
    route: Option<Route>,
) -> Result<ParameterGroupPage, String> {
    if instance == 0 {
        return Err("Parameter group inspection requires a nonzero instance".into());
    }
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let request = |attribute, name| SavedRead {
        name,
        path: ReadPath {
            class: PARAMETER_GROUP_CLASS,
            instance,
            attribute: Some(attribute),
        },
        route: route.clone(),
        selection: None,
        reply_bytes: None,
    };
    let mut query = |request: &SavedRead| reader.read_request(request.path, request.route.as_ref());
    let mut results = run_ordered(
        ATTRIBUTES
            .iter()
            .map(|&(id, name)| request(id, name.into()))
            .collect(),
        &mut query,
    );
    if let Some(count) = results
        .get(1)
        .and_then(reply)
        .and_then(|bytes| word(bytes).ok())
    {
        let end = u32::from(count.min(after.saturating_add(PARAMETER_GROUP_PAGE_SIZE)));
        let reads = (u32::from(after) + 1..=end)
            .map(|slot| request(slot + 2, format!("Member {slot}")))
            .collect();
        results.extend(run_ordered(reads, query));
    }
    Ok(ParameterGroupPage {
        instance,
        after,
        route,
        batch: SavedReadBatch {
            adapter_or_bridge: adapter,
            local_ip: local,
            results,
        },
    })
}

pub(super) fn decode(attribute: u32, bytes: &[u8]) -> Result<String, String> {
    match attribute {
        1 => group_name(bytes),
        2 => word(bytes).map(|count| count.to_string()),
        _ => member_id(bytes).map(|id| id.to_string()),
    }
}

fn reply(row: &SavedReadResult) -> Option<&[u8]> {
    match &row.outcome {
        SavedReadOutcome::Reply(bytes) => Some(bytes),
        _ => None,
    }
}

fn word(bytes: &[u8]) -> Result<u16, String> {
    bytes
        .try_into()
        .map(u16::from_le_bytes)
        .map_err(|_| "Parameter group attribute requires a two-byte UINT".into())
}

fn member_id(bytes: &[u8]) -> Result<u16, String> {
    let id = word(bytes)?;
    if id == 0 {
        return Err("Parameter instance must be nonzero".into());
    }
    Ok(id)
}

fn group_name(bytes: &[u8]) -> Result<String, String> {
    match bytes {
        [len, text @ ..] if usize::from(*len) == text.len() => {
            Ok(String::from_utf8_lossy(text).into_owned())
        }
        _ => Err("Group name length does not match its SHORT_STRING".into()),
    }
}
