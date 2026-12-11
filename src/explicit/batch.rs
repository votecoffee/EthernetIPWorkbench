use super::{
    Class3Size, EipError, ReadPath, Reader, Route, RoutedReadError, SavedRead,
    connected::{
        Class3ConnectionSizes, ConnectedReadBatch, run_connected_packet_sized, run_connected_sized,
    },
    multiple::{
        FailedReadPacket, ReadPacketExchange, SavedReadOptions, SavedReadSizes,
        UnconnectedPacketLimit, packet_error_message, run_unconnected_packets,
    },
    validate_saved_reads,
};
use crate::scanner::CloseOutcome;
use std::net::Ipv4Addr;

pub(super) fn read_object_attributes(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    class: u32,
    instance: u32,
    route: Option<&Route>,
    attributes: &[(u32, &str)],
) -> Result<SavedReadBatch, String> {
    let reads = attributes
        .iter()
        .map(|&(attribute, name)| SavedRead {
            name: name.into(),
            path: ReadPath {
                class,
                instance,
                attribute: Some(attribute),
            },
            route: route.cloned(),
            selection: None,
            reply_bytes: None,
        })
        .collect();
    run_saved_reads(adapter, local, reads)
}

pub struct SavedReadBatch {
    pub adapter_or_bridge: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub results: Vec<SavedReadResult>,
}

pub struct SavedReadResult {
    pub request: SavedRead,
    pub outcome: SavedReadOutcome,
}

pub enum SavedReadOutcome {
    Reply(Vec<u8>),
    Rejected(RoutedReadError),
    ExchangeFailed(RoutedReadError),
    NotAttempted,
}

impl From<Result<Vec<u8>, RoutedReadError>> for SavedReadOutcome {
    fn from(reply: Result<Vec<u8>, RoutedReadError>) -> Self {
        match reply {
            Ok(bytes) => Self::Reply(bytes),
            Err(error @ RoutedReadError::Exchange(_)) => Self::ExchangeFailed(error),
            Err(error) => Self::Rejected(error),
        }
    }
}

impl SavedReadBatch {
    pub(super) fn is_usable_inspection(&self) -> bool {
        self.is_usable_inspection_with_raw_attribute(None)
    }

    pub(super) fn is_usable_inspection_with_raw_attribute(
        &self,
        raw_attribute: Option<u32>,
    ) -> bool {
        let mut usable_reply = false;
        for entry in &self.results {
            match &entry.outcome {
                SavedReadOutcome::Reply(bytes) => {
                    let raw_reply =
                        raw_attribute.is_some_and(|id| entry.request.path.attribute == Some(id));
                    if !raw_reply
                        && !matches!(entry.request.path.decode_reply(bytes, None), Ok(Some(_)))
                    {
                        return false;
                    }
                    usable_reply = true;
                }
                SavedReadOutcome::Rejected(RoutedReadError::Target(EipError::Cip {
                    status: 0x08 | 0x14,
                    ..
                })) => {}
                _ => return false,
            }
        }
        usable_reply
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedReadMode {
    #[default]
    Sequential,
    Packet,
    Connected,
    ConnectedPacket,
}

impl SavedReadMode {
    /// Every mode can now address routed reads subject to the mode's routing rules.
    #[deprecated(note = "Use validate_routes to check which reads can run together")]
    pub fn requires_direct(self) -> bool {
        false
    }

    /// Check whether the selected mode can address the saved requests together.
    pub fn validate_routes(self, reads: &[SavedRead]) -> Result<(), &'static str> {
        self.batch_route(reads).map(|_| ())
    }

    pub(super) fn batch_route(self, reads: &[SavedRead]) -> Result<Option<&Route>, &'static str> {
        let error = match self {
            Self::Sequential => return Ok(None),
            Self::Packet => "Multiple Service Packet requires one shared route or all direct reads",
            Self::Connected | Self::ConnectedPacket => {
                "Class 3 connected mode requires one shared route or all direct reads"
            }
        };
        let route = reads.first().and_then(|entry| entry.route.as_ref());
        if reads.iter().any(|entry| entry.route.as_ref() != route) {
            return Err(error);
        }
        Ok(route)
    }
}

pub struct SavedReadReport {
    pub mode: SavedReadMode,
    pub batch: SavedReadBatch,
    /// Path used by a routed Class 3 connection.
    pub connection_route: Option<Route>,
    /// Requested originator-to-target size when the batch used Class 3.
    pub class3_size: Option<Class3Size>,
    /// Requested target-to-originator size when the batch used Class 3.
    pub class3_reply_size: Option<Class3Size>,
    pub unconnected_packet_limit: Option<UnconnectedPacketLimit>,
    pub forward_close: Option<CloseOutcome>,
    pub packet_error: Option<EipError>,
    pub failed_packet: Option<FailedReadPacket>,
    pub packet_exchanges: Vec<ReadPacketExchange>,
}

impl SavedReadReport {
    fn new(mode: SavedReadMode, batch: SavedReadBatch) -> Self {
        Self {
            mode,
            batch,
            connection_route: None,
            class3_size: None,
            class3_reply_size: None,
            unconnected_packet_limit: None,
            forward_close: None,
            packet_error: None,
            failed_packet: None,
            packet_exchanges: Vec::new(),
        }
    }

    fn connected(mode: SavedReadMode, connected: ConnectedReadBatch) -> Self {
        Self {
            connection_route: connected.route,
            class3_size: Some(connected.size),
            class3_reply_size: Some(connected.reply_size),
            forward_close: Some(connected.forward_close),
            ..Self::new(mode, connected.batch)
        }
    }

    /// True when every request got a reply and any Class 3 close was confirmed.
    pub fn is_complete(&self) -> bool {
        self.packet_error.is_none()
            && self
                .forward_close
                .as_ref()
                .is_none_or(CloseOutcome::is_confirmed)
            && self
                .batch
                .results
                .iter()
                .all(|entry| matches!(entry.outcome, SavedReadOutcome::Reply(_)))
    }
}

/// Execute a saved batch in the selected mode and retain its read and connection outcomes.
pub fn run_saved_reads_with_mode(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
) -> Result<SavedReadReport, String> {
    run_saved_reads_with_class3_size(adapter, local, reads, mode, Class3Size::default())
}

/// Run a saved batch with the given size for Class 3 modes.
pub fn run_saved_reads_with_class3_size(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
    size: Class3Size,
) -> Result<SavedReadReport, String> {
    run_saved_reads_with_sizes(
        adapter,
        local,
        reads,
        mode,
        SavedReadSizes {
            class3: size,
            ..Default::default()
        },
    )
}

/// Run saved reads with the configured Class 3 and unconnected budgets.
pub fn run_saved_reads_with_sizes(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
    sizes: SavedReadSizes,
) -> Result<SavedReadReport, String> {
    run_saved_reads_with_options(
        adapter,
        local,
        reads,
        mode,
        SavedReadOptions {
            sizes,
            ..Default::default()
        },
    )
}

/// Run saved reads with configurable budgets and optional size-rejection splitting.
pub fn run_saved_reads_with_options(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
    options: SavedReadOptions,
) -> Result<SavedReadReport, String> {
    run_saved_reads_with_reply_size(adapter, local, reads, mode, options, options.sizes.class3)
}

/// Run saved reads with a separate Class 3 reply capacity.
pub fn run_saved_reads_with_reply_size(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
    options: SavedReadOptions,
    class3_reply_size: Class3Size,
) -> Result<SavedReadReport, String> {
    let sizes = options.sizes;
    let class3 = Class3ConnectionSizes {
        request: sizes.class3,
        reply: class3_reply_size,
    };
    let report = match mode {
        SavedReadMode::Sequential => {
            SavedReadReport::new(mode, run_saved_reads(adapter, local, reads)?)
        }
        SavedReadMode::Packet => {
            let packet = run_unconnected_packets(adapter, local, reads, options)?;
            let (packet_error, failed_packet) = match packet.failure {
                Some((_, error))
                    if packet.batch.results.is_empty() && packet.packet_exchanges.len() == 1 =>
                {
                    return Err(packet_error_message(
                        packet.route.as_ref(),
                        &error,
                        &packet.packet_exchanges,
                    ));
                }
                Some((range, error)) => {
                    let (error, reply_from) = match error {
                        RoutedReadError::Target(error) => (error, "target"),
                        RoutedReadError::Router(error) => (error, "router"),
                        RoutedReadError::Exchange(error) => (error, "exchange"),
                    };
                    (Some(error), Some(FailedReadPacket::new(range, reply_from)))
                }
                None => (None, None),
            };
            SavedReadReport {
                unconnected_packet_limit: Some(sizes.unconnected),
                packet_error,
                failed_packet,
                packet_exchanges: packet.packet_exchanges,
                ..SavedReadReport::new(mode, packet.batch)
            }
        }
        SavedReadMode::Connected => {
            SavedReadReport::connected(mode, run_connected_sized(adapter, local, reads, class3)?)
        }
        SavedReadMode::ConnectedPacket => {
            let packet = run_connected_packet_sized(
                adapter,
                local,
                reads,
                class3,
                options.split_on_size_rejection,
            )?;
            SavedReadReport {
                packet_error: packet.packet_error,
                failed_packet: packet.failed_packet,
                packet_exchanges: packet.packet_exchanges,
                ..SavedReadReport::connected(mode, packet.connection)
            }
        }
    };
    Ok(report)
}

/// Run the saved requests in order on one registered explicit session.
/// Retain CIP rejections and stop attempting requests after an exchange failure.
pub fn run_saved_reads(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
) -> Result<SavedReadBatch, String> {
    if reads.is_empty() {
        return Err("The profile has no saved CIP reads".into());
    }
    validate_saved_reads(&reads)?;
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let results = run_ordered(reads, |request| {
        reader.read_request(request.path, request.route.as_ref())
    });
    Ok(SavedReadBatch {
        adapter_or_bridge: adapter,
        local_ip: local,
        results,
    })
}

pub(super) fn run_ordered(
    reads: Vec<SavedRead>,
    mut query: impl FnMut(&SavedRead) -> Result<Vec<u8>, RoutedReadError>,
) -> Vec<SavedReadResult> {
    let mut session_lost = false;
    let mut results = Vec::with_capacity(reads.len());
    for request in reads {
        let outcome = if session_lost {
            SavedReadOutcome::NotAttempted
        } else {
            let outcome = SavedReadOutcome::from(query(&request));
            session_lost = matches!(outcome, SavedReadOutcome::ExchangeFailed(_));
            outcome
        };
        results.push(SavedReadResult { request, outcome });
    }
    results
}
