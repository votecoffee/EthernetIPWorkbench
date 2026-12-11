use super::{
    Class3Size, EipError, Reader, ReplyHeader, Result, Route, RoutedReadError, SavedRead,
    SavedReadBatch, SavedReadMode, SavedReadOutcome, SavedReadResult, cip_data,
    connected::connection_path, le16, protocol, read_message, reply_body, validate_saved_reads,
};
use std::{collections::VecDeque, net::Ipv4Addr, ops::Range};

const SERVICE: u8 = 0x0a;
const EMBEDDED_SERVICE_ERROR: u8 = 0x1e;

const MSP_REQUEST_HEADER: usize = 8;
const MSP_REPLY_HEADER: usize = 6;
const OFFSET_BYTES: usize = 2;
const CIP_REPLY_HEADER: usize = 4;

/// Indices of the saved reads in a failed packet. The first read is numbered one.
#[derive(Debug, serde::Serialize)]
pub struct FailedReadPacket {
    pub first_read: usize,
    pub read_count: usize,
    pub reply_from: &'static str,
}

/// CIP planning limit for unconnected Multiple Service Packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct UnconnectedPacketLimit(u16);

impl UnconnectedPacketLimit {
    // The smallest MSP holds one six-byte Get_Attributes_All request. The upper
    // bound excludes the 24-byte encapsulation header and 16-byte SendRRData prefix.
    pub const RANGE: std::ops::RangeInclusive<u16> = 16..=(u16::MAX - 24 - 16);

    pub fn bytes(self) -> u16 {
        self.0
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for UnconnectedPacketLimit {
    fn default() -> Self {
        Self(504)
    }
}

impl TryFrom<u16> for UnconnectedPacketLimit {
    type Error = String;

    fn try_from(bytes: u16) -> std::result::Result<Self, String> {
        if Self::RANGE.contains(&bytes) {
            Ok(Self(bytes))
        } else {
            Err(format!(
                "Unconnected CIP packet limit must be {}–{} bytes",
                Self::RANGE.start(),
                Self::RANGE.end()
            ))
        }
    }
}

impl From<UnconnectedPacketLimit> for u16 {
    fn from(limit: UnconnectedPacketLimit) -> Self {
        limit.bytes()
    }
}

/// Independent sizing options for the saved-read modes.
#[derive(Clone, Copy, Debug, Default)]
pub struct SavedReadSizes {
    pub class3: Class3Size,
    pub unconnected: UnconnectedPacketLimit,
}

/// Live saved-read options. Packet splitting is disabled by default.
#[derive(Clone, Copy, Debug, Default)]
pub struct SavedReadOptions {
    pub sizes: SavedReadSizes,
    pub split_on_size_rejection: bool,
}

/// A whole-packet CIP size rejection that caused a split.
#[derive(Debug, serde::Serialize)]
pub struct PacketSizeRejection {
    pub general_status: u8,
    pub extended_status: Vec<u16>,
    pub reply_from: &'static str,
}

pub(super) fn packet_size_rejection(
    error: &EipError,
    reply_from: &'static str,
) -> Option<PacketSizeRejection> {
    match error {
        EipError::Cip {
            status: status @ (0x1a | 0x1b),
            ext,
        } => Some(PacketSizeRejection {
            general_status: *status,
            extended_status: ext.clone(),
            reply_from,
        }),
        _ => None,
    }
}

/// Offline estimate for one direct or routed Multiple Service Packet batch.
#[derive(Debug, serde::Serialize)]
pub struct SavedReadPacketPlan {
    pub mode: SavedReadMode,
    pub route: Option<Route>,
    pub class3_size: Option<Class3Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class3_reply_size: Option<Class3Size>,
    pub request_limit_bytes: usize,
    pub reply_limit_bytes: usize,
    pub route_request_overhead_bytes: usize,
    pub packets: Vec<ReadPacketEstimate>,
}

/// One proposed packet. Read numbers are one-based and follow the saved order.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct ReadPacketEstimate {
    pub first_read: usize,
    pub read_count: usize,
    /// CIP request bytes, with the Unconnected Send wrapper when used.
    pub request_bytes: usize,
    /// CIP reply estimate using any declared payload lengths.
    pub estimated_reply_bytes: usize,
    pub replies_without_size: usize,
}

/// Measurements for one attempted Multiple Service Packet exchange.
#[derive(Debug, serde::Serialize)]
pub struct ReadPacketExchange {
    #[serde(flatten)]
    pub estimate: ReadPacketEstimate,
    /// Length of the available CIP reply, including its service header.
    pub reply_bytes: Option<usize>,
    /// True if the embedded results were decoded, including embedded rejections.
    pub decoded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_rejection: Option<PacketSizeRejection>,
}

pub(super) struct PacketExecution<E> {
    pub results: Vec<SavedReadResult>,
    pub failure: Option<(std::ops::Range<usize>, E)>,
    pub exchanges: Vec<ReadPacketExchange>,
}

impl ReadPacketEstimate {
    fn new(index: usize, route_overhead: usize) -> Self {
        Self {
            first_read: index + 1,
            read_count: 0,
            request_bytes: MSP_REQUEST_HEADER + route_overhead,
            estimated_reply_bytes: MSP_REPLY_HEADER,
            replies_without_size: 0,
        }
    }

    fn with_read(mut self, request: &[u8], read: &SavedRead) -> Self {
        self.request_bytes += OFFSET_BYTES + request.len();
        self.estimated_reply_bytes +=
            OFFSET_BYTES + CIP_REPLY_HEADER + usize::from(read.reply_bytes.unwrap_or(0));
        self.read_count += 1;
        self.replies_without_size += usize::from(read.reply_bytes.is_none());
        self
    }

    fn range(&self) -> Range<usize> {
        let start = self.first_read - 1;
        start..start + self.read_count
    }
}

/// Plan the packets without registering a session or sending data.
pub fn plan_saved_read_packets(
    reads: &[SavedRead],
    mode: SavedReadMode,
    size: Class3Size,
) -> std::result::Result<SavedReadPacketPlan, String> {
    plan_saved_read_packets_with_sizes(
        reads,
        mode,
        SavedReadSizes {
            class3: size,
            ..Default::default()
        },
    )
}

/// Plan an offline batch with the configured Class 3 and unconnected budgets.
pub fn plan_saved_read_packets_with_sizes(
    reads: &[SavedRead],
    mode: SavedReadMode,
    sizes: SavedReadSizes,
) -> std::result::Result<SavedReadPacketPlan, String> {
    plan_saved_read_packets_with_reply_size(reads, mode, sizes, sizes.class3)
}

/// Plan packets using a separate Class 3 reply capacity.
pub fn plan_saved_read_packets_with_reply_size(
    reads: &[SavedRead],
    mode: SavedReadMode,
    sizes: SavedReadSizes,
    class3_reply_size: Class3Size,
) -> std::result::Result<SavedReadPacketPlan, String> {
    PacketReads::plan(reads, mode, sizes, class3_reply_size).map(|batch| batch.plan)
}

pub(super) struct PacketReads {
    requests: Vec<Vec<u8>>,
    pub(super) plan: SavedReadPacketPlan,
}

impl PacketReads {
    pub(super) fn plan(
        reads: &[SavedRead],
        mode: SavedReadMode,
        sizes: SavedReadSizes,
        class3_reply_size: Class3Size,
    ) -> std::result::Result<Self, String> {
        if reads.is_empty() {
            return Err("The profile has no saved CIP reads".into());
        }
        validate_saved_reads(reads)?;
        let route = mode.batch_route(reads)?.cloned();
        let (request_limit, reply_limit, route_overhead, class3_size) = match mode {
            SavedReadMode::Packet => (
                usize::from(sizes.unconnected.bytes()),
                usize::from(sizes.unconnected.bytes()),
                // Encoded read paths and the packet offset table are word-aligned.
                route.as_ref().map_or(0, |route| route.wrap(&[]).len()),
                None,
            ),
            SavedReadMode::ConnectedPacket => {
                connection_path(route.as_ref())?;
                (
                    sizes.class3.cip_payload_limit(),
                    class3_reply_size.cip_payload_limit(),
                    0,
                    Some(sizes.class3),
                )
            }
            _ => return Err("Packet planning requires Multiple Service Packet mode".into()),
        };

        let requests: Vec<_> = reads.iter().map(|entry| read_message(entry.path)).collect();
        let mut packets = Vec::new();
        let mut packet = ReadPacketEstimate::new(0, route_overhead);
        for (index, (read, request)) in reads.iter().zip(&requests).enumerate() {
            let candidate = packet.with_read(request, read);
            if candidate.request_bytes > request_limit
                || candidate.estimated_reply_bytes > reply_limit
            {
                if packet.read_count > 0 {
                    packets.push(packet);
                }
                packet = ReadPacketEstimate::new(index, route_overhead).with_read(request, read);
                let request_bytes = packet.request_bytes;
                let reply_bytes = packet.estimated_reply_bytes;
                if request_bytes > request_limit {
                    return Err(format!(
                        "Saved read {:?} needs {request_bytes} CIP request bytes in one packet. The limit is {request_limit} bytes.",
                        read.name
                    ));
                }
                if reply_bytes > reply_limit {
                    return Err(format!(
                        "Saved read {:?} needs {reply_bytes} estimated CIP reply bytes in one packet. The limit is {reply_limit} bytes.",
                        read.name
                    ));
                }
            } else {
                packet = candidate;
            }
        }
        packets.push(packet);
        Ok(Self {
            requests,
            plan: SavedReadPacketPlan {
                mode,
                route,
                class3_size,
                class3_reply_size: class3_size
                    .filter(|request| *request != class3_reply_size)
                    .map(|_| class3_reply_size),
                request_limit_bytes: request_limit,
                reply_limit_bytes: reply_limit,
                route_request_overhead_bytes: route_overhead,
                packets,
            },
        })
    }

    fn estimate_range(&self, range: Range<usize>, reads: &[SavedRead]) -> ReadPacketEstimate {
        let initial = ReadPacketEstimate::new(range.start, self.plan.route_request_overhead_bytes);
        self.requests[range]
            .iter()
            .zip(reads)
            .fold(initial, |packet, (request, read)| {
                packet.with_read(request, read)
            })
    }

    pub(super) fn execute<E>(
        &self,
        reads: Vec<SavedRead>,
        split_on_size_rejection: bool,
        size_rejection: impl Fn(&E) -> Option<PacketSizeRejection>,
        mut exchange: impl FnMut(
            &[u8],
            &[Vec<u8>],
            &mut Option<usize>,
        ) -> std::result::Result<Vec<SavedReadOutcome>, E>,
    ) -> PacketExecution<E> {
        let mut execution = PacketExecution {
            results: Vec::with_capacity(reads.len()),
            failure: None,
            exchanges: Vec::with_capacity(self.plan.packets.len()),
        };
        let mut reads = reads.into_iter();
        let mut pending: VecDeque<_> = self.plan.packets.iter().copied().collect();
        while let Some(packet) = pending.pop_front() {
            let range = packet.range();
            let requests = &self.requests[range.clone()];
            let mut reply_bytes = None;
            let outcome = exchange(&request_packet(requests), requests, &mut reply_bytes);
            let split_rejection = if split_on_size_rejection && packet.read_count > 1 {
                outcome.as_ref().err().and_then(&size_rejection)
            } else {
                None
            };
            let split = split_rejection.is_some();
            execution.exchanges.push(ReadPacketExchange {
                estimate: packet,
                reply_bytes,
                decoded: outcome.is_ok(),
                split_rejection,
            });
            match outcome {
                Ok(outcomes) => execution.results.extend(
                    reads
                        .by_ref()
                        .take(packet.read_count)
                        .zip(outcomes)
                        .map(|(request, outcome)| SavedReadResult { request, outcome }),
                ),
                Err(_) if split => {
                    // Successful ranges consume reads. A rejected range leaves its reads pending.
                    let half = packet.read_count / 2;
                    let mid = range.start + half;
                    let remaining = reads.as_slice();
                    pending.push_front(
                        self.estimate_range(mid..range.end, &remaining[half..packet.read_count]),
                    );
                    pending.push_front(self.estimate_range(range.start..mid, &remaining[..half]));
                }
                Err(error) => {
                    execution.failure = Some((range, error));
                    break;
                }
            }
        }
        execution
    }
}

impl FailedReadPacket {
    pub(super) fn new(group: std::ops::Range<usize>, reply_from: &'static str) -> Self {
        Self {
            first_read: group.start + 1,
            read_count: group.len(),
            reply_from,
        }
    }
}

pub(super) struct UnconnectedPacketBatch {
    pub batch: SavedReadBatch,
    pub failure: Option<(std::ops::Range<usize>, RoutedReadError)>,
    pub route: Option<Route>,
    pub packet_exchanges: Vec<ReadPacketExchange>,
}

/// Run direct saved reads or reads with a shared route in unconnected Multiple Service Packets.
/// Return an error for a failed packet. Use the saved-read report for partial results.
pub fn run_saved_reads_packet(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
) -> std::result::Result<SavedReadBatch, String> {
    let packet = run_unconnected_packets(adapter, local, reads, SavedReadOptions::default())?;
    match packet.failure {
        Some((_, error)) => Err(packet_error_message(
            packet.route.as_ref(),
            &error,
            &packet.packet_exchanges,
        )),
        None => Ok(packet.batch),
    }
}

pub(super) fn run_unconnected_packets(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    options: SavedReadOptions,
) -> std::result::Result<UnconnectedPacketBatch, String> {
    let plan = PacketReads::plan(
        &reads,
        SavedReadMode::Packet,
        options.sizes,
        options.sizes.class3,
    )?;
    let route = plan.plan.route.as_ref();
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let execution = plan.execute(
        reads,
        options.split_on_size_rejection,
        |error| match error {
            RoutedReadError::Target(error) => packet_size_rejection(error, "target"),
            RoutedReadError::Router(error) => packet_size_rejection(error, "router"),
            RoutedReadError::Exchange(_) => None,
        },
        |packet, requests, reply_bytes| reader.read_packet(packet, requests, route, reply_bytes),
    );
    Ok(UnconnectedPacketBatch {
        batch: SavedReadBatch {
            adapter_or_bridge: adapter,
            local_ip: local,
            results: execution.results,
        },
        failure: execution.failure,
        route: plan.plan.route,
        packet_exchanges: execution.exchanges,
    })
}

pub(super) fn packet_error_message(
    route: Option<&Route>,
    error: &RoutedReadError,
    exchanges: &[ReadPacketExchange],
) -> String {
    let message = match (route, error) {
        (Some(route), error) => format!("Multiple Service Packet via {route}: {error}"),
        (
            None,
            RoutedReadError::Exchange(error)
            | RoutedReadError::Target(error)
            | RoutedReadError::Router(error),
        ) => format!("Multiple Service Packet: {error}"),
    };
    let Some(exchange) = exchanges.last() else {
        return message;
    };
    let reply = exchange.reply_bytes.map_or_else(
        || "reply size unavailable".into(),
        |bytes| format!("{bytes} reply CIP bytes"),
    );
    format!(
        "{message} ({} request CIP bytes, {reply})",
        exchange.estimate.request_bytes
    )
}

impl Reader {
    fn read_packet(
        &mut self,
        packet: &[u8],
        requests: &[Vec<u8>],
        route: Option<&Route>,
        reply_bytes: &mut Option<usize>,
    ) -> std::result::Result<Vec<SavedReadOutcome>, RoutedReadError> {
        let session = self
            .0
            .as_mut()
            .ok_or(RoutedReadError::Exchange(EipError::Closed))?;
        let request = route.map_or_else(|| packet.to_vec(), |route| route.wrap(packet));
        let reply = session
            .unconnected(request, None)
            .map_err(RoutedReadError::Exchange)?;
        let data = cip_data(&reply).map_err(RoutedReadError::Exchange)?;
        *reply_bytes = Some(data.len());
        if route.is_some() {
            return super::route::decode_routed_reply(data, |data| decode_packet(data, requests));
        }
        decode_packet(data, requests).map_err(|error| match error {
            error @ EipError::Cip { .. } => RoutedReadError::Target(error),
            error => RoutedReadError::Exchange(error),
        })
    }
}

pub(super) fn request_packet(requests: &[Vec<u8>]) -> Vec<u8> {
    // The validated profile contains at most 64 reads, each at most 20 bytes.
    let mut packet = vec![SERVICE, 2, 0x20, 2, 0x24, 1];
    packet.extend_from_slice(&(requests.len() as u16).to_le_bytes());
    let mut offset = 2 + 2 * requests.len();
    for request in requests {
        packet.extend_from_slice(&(offset as u16).to_le_bytes());
        offset += request.len();
    }
    for request in requests {
        packet.extend_from_slice(request);
    }
    packet
}

pub(super) fn decode_packet(data: &[u8], requests: &[Vec<u8>]) -> Result<Vec<SavedReadOutcome>> {
    let header = ReplyHeader::parse(data)?;
    if data[0] != (SERVICE | 0x80) {
        return Err(protocol("Unexpected Multiple Service Packet reply service"));
    }
    if !matches!(header.general_status, 0 | EMBEDDED_SERVICE_ERROR) {
        return Err(EipError::Cip {
            status: header.general_status,
            ext: header.extended_status,
        });
    }

    let payload = &data[header.body_offset..];
    let table_end = 2 + requests.len() * 2;
    let table = payload
        .get(..table_end)
        .ok_or_else(|| protocol("Truncated Multiple Service Packet reply table"))?;
    if usize::from(le16(table, 0)) != requests.len() {
        return Err(protocol(
            "Multiple Service Packet reply count differs from the request",
        ));
    }
    let mut offsets: Vec<_> = table[2..]
        .chunks_exact(2)
        .map(|bytes| usize::from(le16(bytes, 0)))
        .collect();
    if offsets.first() != Some(&table_end)
        || offsets.last().is_none_or(|last| *last >= payload.len())
        || offsets.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(protocol("Invalid Multiple Service Packet reply offsets"));
    }
    offsets.push(payload.len());

    let mut outcomes = Vec::with_capacity(requests.len());
    for (request, pair) in requests.iter().zip(offsets.windows(2)) {
        let outcome = match reply_body(&payload[pair[0]..pair[1]], request[0]) {
            Ok(body) => SavedReadOutcome::Reply(body.to_vec()),
            Err(error @ EipError::Cip { .. }) => {
                SavedReadOutcome::Rejected(RoutedReadError::Target(error))
            }
            Err(error) => return Err(error),
        };
        outcomes.push(outcome);
    }
    if header.general_status == EMBEDDED_SERVICE_ERROR
        && !outcomes
            .iter()
            .any(|outcome| matches!(outcome, SavedReadOutcome::Rejected(_)))
    {
        return Err(protocol(
            "Multiple Service Packet reports an embedded error without a rejected reply",
        ));
    }
    Ok(outcomes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_offsets_or_reply_counts_that_cannot_match_requests() {
        let requests = [vec![0x0e], vec![0x01]];
        let data = [
            0x8a, 0, 0, 0, 2, 0, 6, 0, 11, 0, 0x8e, 0, 0, 0, 7, 0x81, 0, 0, 0,
        ];
        assert!(matches!(
            decode_packet(&data, &requests).unwrap().as_slice(),
            [SavedReadOutcome::Reply(first), SavedReadOutcome::Reply(second)]
                if first == &[7] && second.is_empty()
        ));
        for (index, value) in [(2, 0x1e), (4, 1), (6, 4), (8, 6), (8, 25), (15, 0x8e)] {
            let mut changed = data;
            changed[index] = value;
            assert!(decode_packet(&changed, &requests).is_err());
        }
    }
}
