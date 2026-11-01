//! Length-prefixed framing (architecture.md §10.2).

use crate::error::ProtocolError;
use crate::message::{Envelope, Message, PROTOCOL_VERSION, WireEnvelope};
use serde_json::Value;
use std::io::{ErrorKind, Read};

/// Size of the length prefix.
pub const HEADER_BYTES: usize = 4;

/// Largest payload accepted or sent: 4 MiB. Larger data travels by artifact or source id.
pub const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Reads the payload length from the 4-byte little-endian prefix.
///
/// Invariant: this check runs before any payload buffer is allocated, so a hostile prefix
/// cannot make the reader reserve more than [`MAX_PAYLOAD_BYTES`].
pub fn payload_len(header: [u8; HEADER_BYTES]) -> Result<usize, ProtocolError> {
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 {
        Err(ProtocolError::EmptyFrame)
    } else if len > MAX_PAYLOAD_BYTES {
        Err(ProtocolError::FrameTooLarge { len })
    } else {
        Ok(len)
    }
}

/// Decodes and validates one payload, in this order: UTF-8, JSON, version, envelope fields,
/// kind, body.
pub fn decode_payload(payload: &[u8]) -> Result<Envelope, ProtocolError> {
    let text = std::str::from_utf8(payload).map_err(|_| ProtocolError::InvalidUtf8)?;
    let value: Value = serde_json::from_str(text)
        .map_err(|error| ProtocolError::InvalidJson(error.to_string()))?;

    // The version decides how to read everything else, so it is checked first.
    let version = value
        .get("v")
        .ok_or_else(|| ProtocolError::InvalidEnvelope("missing field `v`".to_string()))?
        .as_u64()
        .ok_or_else(|| {
            ProtocolError::InvalidEnvelope("`v` is not an unsigned integer".to_string())
        })?;
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion { v: version });
    }

    let wire: WireEnvelope = serde_json::from_value(value)
        .map_err(|error| ProtocolError::InvalidEnvelope(error.to_string()))?;
    let message = Message::from_kind_and_body(&wire.kind, wire.body)?;
    Ok(Envelope {
        id: wire.id,
        corr: wire.corr,
        message,
    })
}

/// Encodes one envelope as a complete frame: prefix plus payload.
pub fn encode_frame(envelope: &Envelope) -> Result<Vec<u8>, ProtocolError> {
    let wire = WireEnvelope {
        v: PROTOCOL_VERSION,
        id: envelope.id,
        corr: envelope.corr,
        kind: envelope.message.kind().to_string(),
        body: envelope.message.body()?,
    };
    let payload =
        serde_json::to_vec(&wire).map_err(|error| ProtocolError::Encode(error.to_string()))?;
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(ProtocolError::FrameTooLarge { len: payload.len() });
    }
    let prefix = u32::try_from(payload.len())
        .map_err(|_| ProtocolError::FrameTooLarge { len: payload.len() })?
        .to_le_bytes();
    let mut frame = Vec::with_capacity(HEADER_BYTES + payload.len());
    frame.extend_from_slice(&prefix);
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Decodes the first frame of `buffer`. Returns the envelope and the number of bytes used.
pub fn decode_frame(buffer: &[u8]) -> Result<(Envelope, usize), ProtocolError> {
    let header: [u8; HEADER_BYTES] = buffer
        .get(..HEADER_BYTES)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(ProtocolError::Truncated)?;
    let len = payload_len(header)?;
    let payload = buffer
        .get(HEADER_BYTES..HEADER_BYTES + len)
        .ok_or(ProtocolError::Truncated)?;
    Ok((decode_payload(payload)?, HEADER_BYTES + len))
}

/// Reads one frame from a stream. A stream that ends before the first byte of a frame is
/// [`ProtocolError::Closed`]; one that ends inside a frame is [`ProtocolError::Truncated`].
pub fn read_frame(reader: &mut impl Read) -> Result<Envelope, ProtocolError> {
    let mut header = [0u8; HEADER_BYTES];
    let mut filled = 0;
    while filled < HEADER_BYTES {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Err(ProtocolError::Closed),
            Ok(0) => return Err(ProtocolError::Truncated),
            Ok(read) => filled += read,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(ProtocolError::Io(error)),
        }
    }
    let len = payload_len(header)?;
    // Allocated only after the length check above.
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).map_err(|error| {
        if error.kind() == ErrorKind::UnexpectedEof {
            ProtocolError::Truncated
        } else {
            ProtocolError::Io(error)
        }
    })?;
    decode_payload(&payload)
}
