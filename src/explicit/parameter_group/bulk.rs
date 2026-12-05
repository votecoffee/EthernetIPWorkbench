//! Get_Attributes_All for the instance layout of the CIP Parameter Group Object.

use super::{PARAMETER_GROUP_CLASS, ParameterGroupMember, group_name, member_id, word};
use crate::explicit::{ReadPath, Reader, Route, RoutedReadError, encode_read_path};
use std::net::Ipv4Addr;

const GET_ATTRIBUTES_ALL: u8 = 0x01;

pub struct ParameterGroupSnapshot {
    pub adapter_or_bridge: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub instance: u32,
    pub route: Option<Route>,
    reply: Result<Vec<u8>, RoutedReadError>,
    decoded: Option<Result<ParameterGroupContents, String>>,
}

pub struct ParameterGroupContents {
    pub name: String,
    pub members: Vec<ParameterGroupMember>,
}

impl ParameterGroupSnapshot {
    pub fn reply(&self) -> Result<&[u8], &RoutedReadError> {
        self.reply.as_deref()
    }

    pub fn decoded(&self) -> Result<Option<&ParameterGroupContents>, &str> {
        self.decoded
            .as_ref()
            .map(|group| group.as_ref().map_err(String::as_str))
            .transpose()
    }

    pub(in crate::explicit) fn path(&self) -> ReadPath {
        instance_path(self.instance)
    }
}

/// Read a complete group in one CIP Get_Attributes_All request.
pub fn read_parameter_group_all(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<ParameterGroupSnapshot, String> {
    if instance == 0 {
        return Err("Parameter group inspection requires a nonzero instance".into());
    }
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let request = encode_read_path(GET_ATTRIBUTES_ALL, instance_path(instance));
    let reply = reader.read_service(request, route.as_ref());
    let decoded = reply.as_ref().ok().map(|bytes| decode(bytes));
    Ok(ParameterGroupSnapshot {
        adapter_or_bridge: adapter,
        local_ip: local,
        instance,
        route,
        reply,
        decoded,
    })
}

fn instance_path(instance: u32) -> ReadPath {
    ReadPath {
        class: PARAMETER_GROUP_CLASS,
        instance,
        attribute: None,
    }
}

fn decode(bytes: &[u8]) -> Result<ParameterGroupContents, String> {
    let name_end = usize::from(
        *bytes
            .first()
            .ok_or("Parameter group reply has no name length")?,
    ) + 1;
    let (name, rest) = bytes
        .split_at_checked(name_end)
        .ok_or("Parameter group name exceeds the reply length")?;
    let name = group_name(name)?;
    let (count, slots) = rest
        .split_first_chunk::<2>()
        .ok_or("Parameter group reply is missing its member count")?;
    let count = word(count)?;
    if slots.len() != usize::from(count) * 2 {
        return Err(format!(
            "Parameter group declares {count} members. Reply has {} bytes after the count.",
            slots.len()
        ));
    }
    let members = (1..=count)
        .zip(slots.chunks_exact(2))
        .map(|(slot, bytes)| {
            Ok(ParameterGroupMember {
                slot,
                parameter_instance: member_id(bytes)
                    .map_err(|error| format!("Member {slot}: {error}"))?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ParameterGroupContents { name, members })
}
