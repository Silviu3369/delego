//! A stand-in for DPAPI in tests: not secret, but never the plain bytes, and a changed blob
//! does not open.

use delego_models::StateSealer;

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
}
