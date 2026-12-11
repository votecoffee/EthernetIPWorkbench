use super::{
    EipError, Reader, ReplyHeader, Result, Route, RoutedReadError, SavedRead, SavedReadBatch,
    SavedReadMode, SavedReadOutcome, SavedReadResult, cip_data, le16, protocol, read_message,
    reply_body, validate_saved_reads,
};
use std::net::Ipv4Addr;

const SERVICE: u8 = 0x0a;
const EMBEDDED_SERVICE_ERROR: u8 = 0x1e;

const UNCONNECTED_CIP_BUDGET: usize = 504;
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

pub(super) struct PacketReads {
    requests: Vec<Vec<u8>>,
    groups: Vec<std::ops::Range<usize>>,
}

impl PacketReads {
    pub(super) fn plan(
        reads: &[SavedRead],
        request_limit: usize,
        reply_limit: usize,
    ) -> std::result::Result<Self, String> {
        let requests: Vec<_> = reads.iter().map(|entry| read_message(entry.path)).collect();
        let mut groups = Vec::new();
        let mut start = 0;
        let mut request_bytes = MSP_REQUEST_HEADER;
        let mut reply_bytes = MSP_REPLY_HEADER;
        for (index, (read, request)) in reads.iter().zip(&requests).enumerate() {
            let request_cost = OFFSET_BYTES + request.len();
            let reply_cost =
                OFFSET_BYTES + CIP_REPLY_HEADER + usize::from(read.reply_bytes.unwrap_or(0));
            if request_bytes + request_cost > request_limit
                || reply_bytes + reply_cost > reply_limit
            {
                if index > start {
                    groups.push(start..index);
                }
                start = index;
                request_bytes = MSP_REQUEST_HEADER;
                reply_bytes = MSP_REPLY_HEADER;
                if request_bytes + request_cost > request_limit {
                    return Err(format!(
                        "Saved read {:?} needs {} CIP request bytes in one packet. The limit is {request_limit} bytes.",
                        read.name,
                        request_bytes + request_cost
                    ));
                }
                if reply_bytes + reply_cost > reply_limit {
                    return Err(format!(
                        "Saved read {:?} needs {} estimated CIP reply bytes in one packet. The limit is {reply_limit} bytes.",
                        read.name,
                        reply_bytes + reply_cost
                    ));
                }
            }
            request_bytes += request_cost;
            reply_bytes += reply_cost;
        }
        if start < reads.len() {
            groups.push(start..reads.len());
        }
        Ok(Self { requests, groups })
    }

    pub(super) fn execute<E>(
        self,
        reads: Vec<SavedRead>,
        mut exchange: impl FnMut(&[u8], &[Vec<u8>]) -> std::result::Result<Vec<SavedReadOutcome>, E>,
    ) -> (Vec<SavedReadResult>, Option<(std::ops::Range<usize>, E)>) {
        let mut results = Vec::with_capacity(reads.len());
        let mut reads = reads.into_iter();
        for group in self.groups {
            let requests = &self.requests[group.clone()];
            match exchange(&request_packet(requests), requests) {
                Ok(outcomes) => results.extend(
                    reads
                        .by_ref()
                        .take(group.len())
                        .zip(outcomes)
                        .map(|(request, outcome)| SavedReadResult { request, outcome }),
                ),
                Err(error) => return (results, Some((group, error))),
            }
        }
        (results, None)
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
}

/// Run direct saved reads or reads with a shared route in unconnected Multiple Service Packets.
/// Return an error for a failed packet. Use the saved-read report for partial results.
pub fn run_saved_reads_packet(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
) -> std::result::Result<SavedReadBatch, String> {
    let route = SavedReadMode::Packet.batch_route(&reads)?.cloned();
    let packet = run_unconnected_packets(adapter, local, reads, route.as_ref())?;
    match packet.failure {
        Some((_, error)) => Err(packet_error_message(route.as_ref(), &error)),
        None => Ok(packet.batch),
    }
}

pub(super) fn run_unconnected_packets(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    route: Option<&Route>,
) -> std::result::Result<UnconnectedPacketBatch, String> {
    if reads.is_empty() {
        return Err("The profile has no saved CIP reads".into());
    }
    validate_saved_reads(&reads)?;
    // Encoded read paths and the packet offset table are word-aligned.
    let route_overhead = route.map_or(0, |route| route.wrap(&[]).len());
    let plan = PacketReads::plan(
        &reads,
        UNCONNECTED_CIP_BUDGET.saturating_sub(route_overhead),
        UNCONNECTED_CIP_BUDGET,
    )?;
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let (results, failure) = plan.execute(reads, |packet, requests| {
        reader.read_packet(packet, requests, route)
    });
    Ok(UnconnectedPacketBatch {
        batch: SavedReadBatch {
            adapter_or_bridge: adapter,
            local_ip: local,
            results,
        },
        failure,
    })
}

pub(super) fn packet_error_message(route: Option<&Route>, error: &RoutedReadError) -> String {
    match (route, error) {
        (Some(route), error) => format!("Multiple Service Packet via {route}: {error}"),
        (
            None,
            RoutedReadError::Exchange(error)
            | RoutedReadError::Target(error)
            | RoutedReadError::Router(error),
        ) => format!("Multiple Service Packet: {error}"),
    }
}

impl Reader {
    fn read_packet(
        &mut self,
        packet: &[u8],
        requests: &[Vec<u8>],
        route: Option<&Route>,
    ) -> std::result::Result<Vec<SavedReadOutcome>, RoutedReadError> {
        let session = self
            .0
            .as_mut()
            .ok_or(RoutedReadError::Exchange(EipError::Closed))?;
        if let Some(route) = route {
            return session.routed(packet, route, |data| decode_packet(data, requests));
        }
        session
            .unconnected(packet.to_vec(), None)
            .and_then(|reply| decode_packet(cip_data(&reply)?, requests))
            .map_err(|error| match error {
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
