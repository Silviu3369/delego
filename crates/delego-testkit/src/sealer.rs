//! A stand-in for DPAPI in tests: not secret, but never the plain bytes, and a changed blob
//! does not open.

use delego_models::StateSealer;
use std::sync::atomic::{AtomicU8, Ordering};

const TAG: &[u8; 4] = b"TSv1";

/// XORs the bytes with a constant and appends a tag and a checksum.
#[derive(Clone, Copy, Debug, Default)]
pub struct TestSealer;

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x17u8, |sum, b| sum.rotate_left(1) ^ b)
}

impl StateSealer for TestSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        let mut sealed: Vec<u8> = plain.iter().map(|b| b ^ 0x5a).collect();
        sealed.extend_from_slice(TAG);
        sealed.push(checksum(plain));
        Ok(sealed)
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        let (sum, rest) = sealed.split_last().ok_or("empty blob")?;
        let body = rest.strip_suffix(TAG).ok_or("not a test-sealed blob")?;
        let plain: Vec<u8> = body.iter().map(|b| b ^ 0x5a).collect();
        if checksum(&plain) != *sum {
            return Err("the blob was changed".to_string());
        }
        Ok(plain)
    }
}

/// A [`TestSealer`] on one of several computers (M7 T7.4): a blob opens only on the computer
/// that sealed it, as one sealed with DPAPI does, so a test can move the data to another one.
#[derive(Debug, Default)]
pub struct MovableSealer {
    computer: AtomicU8,
}

impl MovableSealer {
    /// From now on, seals and opens as computer `computer`.
    pub fn move_to(&self, computer: u8) {
        self.computer.store(computer, Ordering::SeqCst);
    }
}

impl StateSealer for MovableSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        let mut sealed = TestSealer.seal(plain)?;
        sealed.push(self.computer.load(Ordering::SeqCst));
        Ok(sealed)
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        let (computer, rest) = sealed.split_last().ok_or("empty blob")?;
        if *computer != self.computer.load(Ordering::SeqCst) {
            return Err("sealed on another computer".to_string());
        }
        TestSealer.open(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealing_round_trips_hides_the_bytes_and_detects_changes() {
        let sealed = TestSealer.seal(b"thought signature").expect("seal");
        assert!(!sealed.windows(7).any(|w| w == b"thought"));
        assert_eq!(
            TestSealer.open(&sealed).expect("open"),
            b"thought signature"
        );
        let mut changed = sealed.clone();
        changed[0] ^= 1;
        assert!(TestSealer.open(&changed).is_err());
        assert!(TestSealer.open(&[]).is_err());
    }

    #[test]
    fn a_movable_sealer_opens_only_what_its_own_computer_sealed() {
        let sealer = MovableSealer::default();
        let sealed = sealer.seal(b"signature").expect("seal");
        assert_eq!(sealer.open(&sealed).expect("open"), b"signature");
        sealer.move_to(2);
        assert!(sealer.open(&sealed).is_err());
        let here = sealer.seal(b"signature").expect("seal");
        assert_eq!(sealer.open(&here).expect("open"), b"signature");
    }
}
