//! Read-only LLDP Management Object diagnostics.

use super::{Route, SavedReadBatch, SavedReadOutcome, batch::read_object_attributes};
use serde::Serialize;
use std::net::Ipv4Addr;

pub const LLDP_MANAGEMENT_CLASS: u32 = 0x0109;
pub(super) const ATTRIBUTES: &[(u32, &str)] = &[
    (1, "LLDP enable"),
    (2, "Transmit interval"),
    (3, "Transmit hold multiplier"),
    (4, "Neighbor datastore"),
    (5, "Time since datastore change"),
];

pub struct LldpManagementReport {
    pub instance: u32,
    pub route: Option<Route>,
    pub batch: SavedReadBatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LldpManagement {
    pub enable: Option<LldpEnable>,
    pub transmit_interval_seconds: Option<u16>,
    pub transmit_hold_multiplier: Option<u8>,
    pub datastore_flags: Option<u16>,
    pub last_change_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LldpEnable {
    pub globally_enabled: bool,
    pub highest_link_instance: u16,
    /// Configured bits for Ethernet Link Object instances. The global bit governs their effect.
    pub tx_configured_link_instances: Vec<u16>,
}

impl LldpManagementReport {
    pub fn is_usable(&self) -> bool {
        self.batch.is_usable_inspection()
    }

    pub fn globally_enabled(&self) -> Option<bool> {
        self.reply(1)
            .and_then(|bytes| bitmap(bytes).ok())
            .map(|(_, bits)| bits[0] & 1 != 0)
    }

    /// Return decoded settings. The batch retains each original attribute outcome.
    pub fn settings(&self) -> LldpManagement {
        let reply = |id| self.reply(id);
        LldpManagement {
            enable: reply(1).and_then(|bytes| enable(bytes).ok()),
            transmit_interval_seconds: reply(2).and_then(|bytes| uint(bytes).ok()),
            transmit_hold_multiplier: reply(3).and_then(|bytes| usint(bytes).ok()),
            datastore_flags: reply(4).and_then(|bytes| uint(bytes).ok()),
            last_change_seconds: reply(5).and_then(|bytes| udint(bytes).ok()),
        }
    }

    fn reply(&self, id: u32) -> Option<&[u8]> {
        let row = self
            .batch
            .results
            .iter()
            .find(|row| row.request.path.attribute == Some(id))?;
        match &row.outcome {
            SavedReadOutcome::Reply(bytes) => Some(bytes.as_slice()),
            _ => None,
        }
    }
}

/// Inspect local LLDP settings without sending LLDP frames or changing the device.
pub fn read_lldp_management(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<LldpManagementReport, String> {
    if instance == 0 {
        return Err("LLDP management inspection requires a nonzero instance".into());
    }
    let batch = read_object_attributes(
        adapter,
        local,
        LLDP_MANAGEMENT_CLASS,
        instance,
        route.as_ref(),
        ATTRIBUTES,
    )?;
    Ok(LldpManagementReport {
        instance,
        route,
        batch,
    })
}

pub(super) fn decode(attribute: u32, bytes: &[u8]) -> Option<Result<String, String>> {
    Some(match attribute {
        1 => enable(bytes).map(|enable| {
            let global = if enable.globally_enabled {
                "enabled"
            } else {
                "disabled"
            };
            let links = &enable.tx_configured_link_instances;
            if links.is_empty() {
                return format!("Globally {global} · No link instances configured for Tx");
            }
            let instances = links
                .iter()
                .take(12)
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let rest = links.len().saturating_sub(12);
            let mut label =
                format!("Globally {global} · Tx configured on link instances {instances}");
            if rest > 0 {
                label.push_str(&format!(" and {rest} more"));
            }
            label
        }),
        2 => uint(bytes).map(|interval| match interval {
            5..=32768 => format!("{interval} s"),
            _ => format!("Reserved ({interval})"),
        }),
        3 => usint(bytes).map(|multiplier| match multiplier {
            1..=100 => multiplier.to_string(),
            _ => format!("Reserved ({multiplier})"),
        }),
        4 => uint(bytes).map(|flags| {
            let methods = [
                "CIP LLDP Data Table",
                "SNMP",
                "NETCONF YANG",
                "RESTCONF YANG",
            ]
            .into_iter()
            .enumerate()
            .filter_map(|(bit, name)| (flags & (1 << bit) != 0).then_some(name))
            .collect::<Vec<_>>();
            if methods.is_empty() {
                format!("0x{flags:04X} · No known method advertised")
            } else {
                format!("0x{flags:04X} · {}", methods.join(", "))
            }
        }),
        5 => udint(bytes).map(|seconds| format!("{seconds} s")),
        _ => return None,
    })
}

fn bitmap(bytes: &[u8]) -> Result<(u16, &[u8]), String> {
    let (count, bits) = bytes
        .split_first_chunk::<2>()
        .ok_or("LLDP enable reply requires a two-byte bit count")?;
    let count = u16::from_le_bytes(*count);
    if count == 0 || bits.len() != usize::from(count).div_ceil(8) {
        return Err(format!(
            "LLDP enable bit count {count} is invalid for {} bitmap bytes",
            bits.len()
        ));
    }
    Ok((count, bits))
}

fn enable(bytes: &[u8]) -> Result<LldpEnable, String> {
    let (count, bits) = bitmap(bytes)?;
    let tx_configured_link_instances = (1..count)
        .filter(|&instance| bits[usize::from(instance / 8)] & (1 << (instance % 8)) != 0)
        .collect();
    Ok(LldpEnable {
        globally_enabled: bits[0] & 1 != 0,
        highest_link_instance: count - 1,
        tx_configured_link_instances,
    })
}

fn uint(bytes: &[u8]) -> Result<u16, String> {
    bytes
        .try_into()
        .map(u16::from_le_bytes)
        .map_err(|_| "Expected a two-byte UINT or WORD".into())
}

fn usint(bytes: &[u8]) -> Result<u8, String> {
    let &[value] = bytes else {
        return Err("Expected a one-byte USINT".into());
    };
    Ok(value)
}

fn udint(bytes: &[u8]) -> Result<u32, String> {
    bytes
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| "Expected a four-byte UDINT".into())
}
