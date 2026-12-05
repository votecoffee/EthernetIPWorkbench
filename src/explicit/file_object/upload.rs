//! Bounded CIP File Object upload (device to originator).

use super::{FILE_OBJECT_CLASS, udint, usint};
use crate::explicit::{EipError, ReadPath, Reader, Route, RoutedReadError, encode_read_path};
use serde::Serialize;
use std::{
    net::Ipv4Addr,
    path::Path,
    time::{Duration, Instant},
};

const INITIATE_UPLOAD: u8 = 0x4b;
const UPLOAD_TRANSFER: u8 = 0x4f;
const REQUESTED_BLOCK_BYTES: u8 = 255;
const MAX_FILE_BYTES: u32 = 2 * 1024 * 1024;
const MAX_TRANSFER_PACKETS: usize = 16_384;
const UPLOAD_DEADLINE: Duration = Duration::from_secs(30);

pub struct DeviceFile {
    pub summary: DeviceFileSummary,
    bytes: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct DeviceFileSummary {
    pub adapter_or_bridge: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub route: Option<Route>,
    pub instance: u32,
    pub encoding_format: Option<u8>,
    pub size_bytes: u32,
    pub negotiated_block_bytes: u8,
    pub transfer_packets: usize,
    pub checksum_word: u16,
}

impl DeviceFile {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Save the verified bytes to an explicitly selected path without replacing an existing file.
    pub fn save_new(&self, path: &Path) -> Result<(), String> {
        crate::settings_file::write_new_bytes(path, &self.bytes)
            .map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// Retrieve one file on one explicit TCP session. Only a verified complete payload is returned.
pub fn read_file_content(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    instance: u32,
    route: Option<Route>,
) -> Result<DeviceFile, String> {
    if instance == 0 {
        return Err("File retrieval requires a nonzero File Object instance".into());
    }
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let path = ReadPath {
        class: FILE_OBJECT_CLASS,
        instance,
        attribute: None,
    };
    let read_attr = |reader: &mut Reader, attribute| {
        reader.read_request(
            ReadPath {
                attribute: Some(attribute),
                ..path
            },
            route.as_ref(),
        )
    };
    let size_bytes =
        udint(&read_attr(&mut reader, 6).map_err(|error| format!("File size: {error}"))?)?;
    if size_bytes > MAX_FILE_BYTES {
        return Err(format!(
            "File size {size_bytes} exceeds the {MAX_FILE_BYTES}-byte limit"
        ));
    }
    let encoding_format = match read_attr(&mut reader, 11) {
        Ok(bytes) => Some(usint(&bytes).map_err(|error| format!("File encoding: {error}"))?),
        Err(RoutedReadError::Target(EipError::Cip {
            status: 0x08 | 0x14,
            ..
        })) => None,
        Err(error) => return Err(format!("File encoding: {error}")),
    };

    let deadline = Instant::now() + UPLOAD_DEADLINE;
    let mut request = encode_read_path(INITIATE_UPLOAD, path);
    request.push(REQUESTED_BLOCK_BYTES);
    let initiation = reader
        .read_service(request, route.as_ref())
        .map_err(|error| format!("Initiate_Upload: {error}"))?;
    let &[a, b, c, d, block_bytes @ 1..=REQUESTED_BLOCK_BYTES] = initiation.as_slice() else {
        return Err("Initiate_Upload reply requires a file size and a nonzero block size".into());
    };
    let transfer_size = u32::from_le_bytes([a, b, c, d]);
    if transfer_size != size_bytes {
        return Err(format!(
            "File size changed from {size_bytes} to {transfer_size} bytes at Initiate_Upload"
        ));
    }
    let size = size_bytes as usize;
    let block_size = usize::from(block_bytes);
    if size / block_size + 1 > MAX_TRANSFER_PACKETS {
        return Err(format!(
            "File needs too many packets at the negotiated {block_bytes}-byte block size"
        ));
    }

    let mut bytes = Vec::with_capacity(size);
    for index in 0..=size / block_size {
        if Instant::now() >= deadline {
            return Err(format!(
                "File transfer timed out after {} bytes",
                bytes.len()
            ));
        }
        let number = index as u8;
        let mut request = encode_read_path(UPLOAD_TRANSFER, path);
        request.push(number);
        let reply = reader
            .read_service(request, route.as_ref())
            .map_err(|error| format!("Upload_Transfer packet {index}: {error}"))?;
        let (data, checksum) = decode_block(index, &reply, block_size)?;
        if data.len() > size - bytes.len() {
            return Err(format!(
                "Upload_Transfer packet {index} exceeds the declared file size"
            ));
        }
        bytes.extend_from_slice(data);
        if let Some(checksum_word) = checksum {
            verify_file(&bytes, size, checksum_word)?;
            return Ok(DeviceFile {
                summary: DeviceFileSummary {
                    adapter_or_bridge: adapter,
                    local_ip: local,
                    route,
                    instance,
                    encoding_format,
                    size_bytes,
                    negotiated_block_bytes: block_bytes,
                    transfer_packets: index + 1,
                    checksum_word,
                },
                bytes,
            });
        }
    }
    Err("Upload_Transfer ended without a final packet and checksum".into())
}

fn decode_block(
    index: usize,
    reply: &[u8],
    block_size: usize,
) -> Result<(&[u8], Option<u16>), String> {
    let &[number, packet_type, ref body @ ..] = reply else {
        return Err(format!(
            "Upload_Transfer packet {index} is missing its header"
        ));
    };
    if number != index as u8 {
        return Err(format!(
            "Upload_Transfer packet {index} has sequence {number}, expected {}",
            index as u8
        ));
    }
    match (index, packet_type) {
        // OpENer also emits the first block code when the eight-bit sequence wraps.
        (_, 0) if number == 0 && body.len() == block_size => Ok((body, None)),
        (1.., 1) if body.len() == block_size => Ok((body, None)),
        (0, 4) | (1.., 2) => {
            let (data, checksum) = body
                .split_last_chunk::<2>()
                .ok_or_else(|| format!("Upload_Transfer packet {index} lacks a final checksum"))?;
            if data.len() > block_size {
                return Err(format!(
                    "Upload_Transfer packet {index} exceeds the negotiated block size"
                ));
            }
            Ok((data, Some(u16::from_le_bytes(*checksum))))
        }
        (_, 3) => Err(format!("Device aborted Upload_Transfer at packet {index}")),
        _ => Err(format!(
            "Invalid Upload_Transfer packet type {packet_type} or length at packet {index}"
        )),
    }
}

fn verify_file(bytes: &[u8], size: usize, checksum: u16) -> Result<(), String> {
    if bytes.len() != size {
        return Err(format!(
            "File transfer ended at {} of {size} declared bytes",
            bytes.len()
        ));
    }
    let expected = bytes
        .iter()
        .fold(0u16, |sum, &byte| sum.wrapping_sub(u16::from(byte)));
    if checksum != expected {
        return Err(format!(
            "File checksum mismatch. Device 0x{checksum:04X}, calculated 0x{expected:04X}."
        ));
    }
    Ok(())
}
