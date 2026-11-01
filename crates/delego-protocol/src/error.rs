//! Protocol errors.

use crate::message::{ErrorBody, ErrorCode};
use std::fmt;

/// Longest piece of client input echoed back in an error message.
const ECHO_LIMIT: usize = 64;

/// Why a frame could not be read, decoded or encoded.
#[derive(Debug)]
pub enum ProtocolError {
    /// The peer closed the stream cleanly before a new frame started.
    Closed,
    /// The length prefix is zero.
    EmptyFrame,
    /// The length prefix exceeds [`crate::MAX_PAYLOAD_BYTES`]; nothing was allocated or read.
    FrameTooLarge {
        len: usize,
    },
    /// The stream or buffer ended inside a frame.
    Truncated,
    InvalidUtf8,
    InvalidJson(String),
    /// Missing, extra or mistyped envelope fields.
    InvalidEnvelope(String),
    UnsupportedVersion {
        v: u64,
    },
    UnknownKind {
        kind: String,
    },
    InvalidBody {
        kind: &'static str,
        reason: String,
    },
    /// A message could not be serialized, or is too large to send.
    Encode(String),
    Io(std::io::Error),
}

impl ProtocolError {
    /// The code to send back to the client, or `None` when there is nobody to answer
    /// (the stream closed or failed).
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            ProtocolError::Closed | ProtocolError::Io(_) => None,
            ProtocolError::EmptyFrame => Some(ErrorCode::EmptyFrame),
            ProtocolError::FrameTooLarge { .. } => Some(ErrorCode::FrameTooLarge),
            ProtocolError::Truncated => Some(ErrorCode::Truncated),
            ProtocolError::InvalidUtf8 => Some(ErrorCode::InvalidUtf8),
            ProtocolError::InvalidJson(_) => Some(ErrorCode::InvalidJson),
            ProtocolError::InvalidEnvelope(_) => Some(ErrorCode::InvalidEnvelope),
            ProtocolError::UnsupportedVersion { .. } => Some(ErrorCode::UnsupportedVersion),
            ProtocolError::UnknownKind { .. } => Some(ErrorCode::UnknownKind),
            ProtocolError::InvalidBody { .. } => Some(ErrorCode::InvalidBody),
            ProtocolError::Encode(_) => Some(ErrorCode::Internal),
        }
    }

    /// The typed error response for this failure, if there is a client to send it to.
    pub fn to_error_body(&self) -> Option<ErrorBody> {
        self.code().map(|code| ErrorBody {
            code,
            message: self.to_string(),
        })
    }
}

fn truncated(text: &str) -> String {
    match text.char_indices().nth(ECHO_LIMIT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::Closed => write!(f, "connection closed"),
            ProtocolError::EmptyFrame => write!(f, "frame length is zero"),
            ProtocolError::FrameTooLarge { len } => write!(
                f,
                "frame of {len} bytes exceeds the {} byte limit",
                crate::MAX_PAYLOAD_BYTES
            ),
            ProtocolError::Truncated => write!(f, "frame ends before its declared length"),
            ProtocolError::InvalidUtf8 => write!(f, "frame is not valid UTF-8"),
            ProtocolError::InvalidJson(reason) => {
                write!(f, "frame is not valid JSON: {}", truncated(reason))
            }
            ProtocolError::InvalidEnvelope(reason) => {
                write!(f, "invalid envelope: {}", truncated(reason))
            }
            ProtocolError::UnsupportedVersion { v } => {
                write!(f, "unsupported protocol version {v}; this build speaks 1")
            }
            ProtocolError::UnknownKind { kind } => {
                write!(f, "unknown message kind `{}`", truncated(kind))
            }
            ProtocolError::InvalidBody { kind, reason } => {
                write!(f, "invalid body for `{kind}`: {}", truncated(reason))
            }
            ProtocolError::Encode(reason) => write!(f, "cannot encode message: {reason}"),
            ProtocolError::Io(error) => write!(f, "I/O error: {error}"),
        }
    }
}

impl std::error::Error for ProtocolError {}
