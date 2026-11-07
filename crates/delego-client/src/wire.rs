//! Frames on a pipe: the 4-byte length prefix, then one envelope (architecture.md §10.2).
//! Clients and Core use the same functions.

use delego_protocol::{
    Envelope, HEADER_BYTES, Message, ProtocolError, decode_payload, encode_frame, payload_len,
};
use std::fmt;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

#[derive(Debug)]
pub enum WireError {
    Io(io::Error),
    Protocol(ProtocolError),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Io(error) => write!(f, "{error}"),
            WireError::Protocol(error) => write!(f, "{error}"),
        }
    }
}

impl From<io::Error> for WireError {
    fn from(error: io::Error) -> Self {
        WireError::Io(error)
    }
}

impl From<ProtocolError> for WireError {
    fn from(error: ProtocolError) -> Self {
        WireError::Protocol(error)
    }
}

/// The next envelope, or `None` when the other side closed the pipe between frames. The length
/// is checked before the payload buffer is allocated.
pub async fn read_envelope<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Envelope>, WireError> {
    let mut header = [0u8; HEADER_BYTES];
    match reader.read(&mut header[..1]).await {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    reader.read_exact(&mut header[1..]).await?;
    let len = payload_len(header)?;
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some(decode_payload(&payload)?))
}

pub async fn write_envelope<W: AsyncWrite + Unpin>(
    writer: &mut W,
    envelope: &Envelope,
) -> Result<(), WireError> {
    let frame = encode_frame(envelope)?;
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

/// A new request: its own id as correlation id.
pub fn request(message: Message) -> Envelope {
    let id = Uuid::now_v7();
    Envelope {
        id,
        corr: id,
        message,
    }
}

/// The answer to `request`.
pub fn reply(request: &Envelope, message: Message) -> Envelope {
    Envelope {
        id: Uuid::now_v7(),
        corr: request.id,
        message,
    }
}

/// The envelope as JSON text, as `ctl` prints it.
pub fn to_json(envelope: &Envelope) -> Result<String, WireError> {
    let frame = encode_frame(envelope)?;
    Ok(String::from_utf8_lossy(&frame[HEADER_BYTES..]).into_owned())
}
