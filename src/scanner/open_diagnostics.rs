use super::{EipError, ForwardOpenRequest};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionDirection {
    OriginatorToTarget,
    TargetToOriginator,
}

/// Network parameter sizes from an explicitly rejected Forward_Open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ForwardOpenSizeRejection {
    pub service: u8,
    pub extended_code: u16,
    /// The legacy invalid-size code does not identify a direction.
    pub direction: Option<ConnectionDirection>,
    pub requested_ot_bytes: u16,
    pub requested_to_bytes: u16,
    /// The responding node may omit the maximum. This is a wire size.
    pub reported_max_bytes: Option<u16>,
}

impl ForwardOpenSizeRejection {
    pub(crate) fn from_cip(
        service: u8,
        open: &ForwardOpenRequest,
        error: &EipError,
    ) -> Option<Self> {
        let EipError::Cip { status: 1, ext } = error else {
            return None;
        };
        let &extended_code = ext.first()?;
        let direction = match extended_code {
            0x0109 => None,
            0x0127 => Some(ConnectionDirection::OriginatorToTarget),
            0x0128 => Some(ConnectionDirection::TargetToOriginator),
            _ => return None,
        };
        Some(Self {
            service,
            extended_code,
            direction,
            requested_ot_bytes: open.o_to_t_params.size,
            requested_to_bytes: open.t_to_o_params.size,
            reported_max_bytes: ext.get(1).copied(),
        })
    }
}

impl fmt::Display for ForwardOpenSizeRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ot, to) = (self.requested_ot_bytes, self.requested_to_bytes);
        match self.direction {
            Some(ConnectionDirection::OriginatorToTarget) => {
                write!(f, "O->T size rejected ({ot} wire bytes requested)")?
            }
            Some(ConnectionDirection::TargetToOriginator) => {
                write!(f, "T->O size rejected ({to} wire bytes requested)")?
            }
            None => write!(
                f,
                "Connection size rejected (O->T {ot}, T->O {to} wire bytes requested, direction unavailable)"
            )?,
        }
        if let Some(bytes) = self.reported_max_bytes {
            write!(f, ". Peer reported a maximum of {bytes} wire bytes")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RpiAdviceKind {
    RequestedAccepted,
    Alternate,
    Minimum,
    Maximum,
    Required,
    Reserved,
}

/// The peer's advice for one direction of a rejected Forward_Open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RpiAdvice {
    pub type_code: u8,
    pub kind: RpiAdviceKind,
    pub interval_us: Option<u32>,
}

impl RpiAdvice {
    fn from_words(type_code: u8, low: u16, high: u16) -> Self {
        let kind = match type_code {
            0 => RpiAdviceKind::RequestedAccepted,
            1 => RpiAdviceKind::Alternate,
            2 => RpiAdviceKind::Minimum,
            3 => RpiAdviceKind::Maximum,
            4 => RpiAdviceKind::Required,
            _ => RpiAdviceKind::Reserved,
        };
        let interval = u32::from(low) | (u32::from(high) << 16);
        Self {
            type_code,
            kind,
            interval_us: ((1..=4).contains(&type_code) && interval != 0).then_some(interval),
        }
    }
}

impl fmt::Display for RpiAdvice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let meaning = match self.kind {
            RpiAdviceKind::RequestedAccepted => {
                return f.write_str("requested interval acceptable");
            }
            RpiAdviceKind::Alternate => "alternate",
            RpiAdviceKind::Minimum => "minimum",
            RpiAdviceKind::Maximum => "maximum",
            RpiAdviceKind::Required => "required",
            RpiAdviceKind::Reserved => return write!(f, "reserved advice type {}", self.type_code),
        };
        match self.interval_us {
            Some(interval) => write!(f, "{meaning} {interval} µs"),
            None => write!(f, "{meaning} interval value unavailable"),
        }
    }
}

/// Requested packet intervals and any advice from an explicitly rejected Forward_Open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ForwardOpenRpiRejection {
    pub service: u8,
    pub extended_code: u16,
    pub requested_ot_us: u32,
    pub requested_to_us: u32,
    /// Absent for the legacy error or when the six-word reply cannot be interpreted.
    pub peer_ot: Option<RpiAdvice>,
    pub peer_to: Option<RpiAdvice>,
}

impl ForwardOpenRpiRejection {
    pub(crate) fn from_cip(
        service: u8,
        open: &ForwardOpenRequest,
        error: &EipError,
    ) -> Option<Self> {
        let EipError::Cip { status: 1, ext } = error else {
            return None;
        };
        let &extended_code = ext.first()?;
        if !matches!(extended_code, 0x0111 | 0x0112) {
            return None;
        }
        // The packed type bytes precede the two little-endian 32-bit intervals.
        let (peer_ot, peer_to) = match *ext.as_slice() {
            [0x0112, types, ot_low, ot_high, to_low, to_high] if types != 0 => {
                let [ot_kind, to_kind] = types.to_le_bytes();
                (
                    Some(RpiAdvice::from_words(ot_kind, ot_low, ot_high)),
                    Some(RpiAdvice::from_words(to_kind, to_low, to_high)),
                )
            }
            _ => (None, None),
        };
        Some(Self {
            service,
            extended_code,
            requested_ot_us: open.o_to_t_rpi_us,
            requested_to_us: open.t_to_o_rpi_us,
            peer_ot,
            peer_to,
        })
    }
}

impl fmt::Display for ForwardOpenRpiRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ot_us, to_us) = (self.requested_ot_us, self.requested_to_us);
        write!(
            f,
            "Timing rejected (requested RPI O->T {ot_us} µs, T->O {to_us} µs)"
        )?;
        if let (Some(ot), Some(to)) = (self.peer_ot, self.peer_to) {
            write!(f, ". Peer RPI advice O->T {ot}, T->O {to}")
        } else if self.extended_code == 0x0112 {
            f.write_str(". Peer RPI advice unavailable or invalid")
        } else {
            Ok(())
        }
    }
}
