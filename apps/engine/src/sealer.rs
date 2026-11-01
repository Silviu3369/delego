//! The sealer for opaque provider state in Delego builds: DPAPI, for the current user on this
//! computer (ADR-021, model-gateway.md §7). A blob made under another account does not open; a
//! changed blob does not open or yields the original data, never other data (see
//! `delego_win::dpapi`).

use delego_models::StateSealer;

/// Binds the blobs to this purpose (DPAPI optional entropy).
const PURPOSE: &[u8] = b"delego.provider-state.v1";

#[derive(Clone, Copy, Debug, Default)]
pub struct DpapiSealer;

impl StateSealer for DpapiSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        delego_win::dpapi::protect(plain, PURPOSE).map_err(|error| error.to_string())
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        delego_win::dpapi::unprotect(sealed, PURPOSE).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_state_seals_with_dpapi_and_a_changed_signature_does_not_open() {
        let sealed = DpapiSealer.seal(br#"[{"signature":"abc"}]"#).expect("seal");
        assert_eq!(
            DpapiSealer.open(&sealed).expect("open"),
            br#"[{"signature":"abc"}]"#
        );
        let last = sealed.len() - 1;
        let mut changed = sealed;
        changed[last] ^= 0x40;
        assert!(DpapiSealer.open(&changed).is_err());
    }
}
