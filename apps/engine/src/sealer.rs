//! The sealer for opaque provider state in Delego builds: DPAPI, for the current user on this
//! computer (ADR-021, model-gateway.md §7). A blob made under another account does not open; a
//! changed blob does not open or yields the original data, never other data (see
//! `delego_win::dpapi`).

use delego_models::StateSealer;

use crate::paths::Paths;

/// Binds the blobs to this purpose (DPAPI optional entropy).
const PURPOSE: &[u8] = b"delego.provider-state.v1";

/// The file whose content stands in for another computer in a development build (M7 T7.4).
#[cfg(feature = "dev-fakes")]
pub const DEV_SEALER: &str = "dev-sealer";

#[derive(Clone, Debug)]
pub struct DpapiSealer {
    purpose: Vec<u8>,
}

impl Default for DpapiSealer {
    fn default() -> Self {
        DpapiSealer {
            purpose: PURPOSE.to_vec(),
        }
    }
}

impl DpapiSealer {
    /// The sealer of the worker of the data folder `paths`. In a development build a file
    /// `dev-sealer` in the data folder adds its content to the purpose: what was sealed without
    /// it (or with other content) does not open, as on another computer after a restore (gate
    /// Q15). A release build has no such file to read.
    #[cfg_attr(not(feature = "dev-fakes"), allow(unused_variables))]
    pub fn for_data(paths: &Paths) -> DpapiSealer {
        #[cfg(feature = "dev-fakes")]
        if let Ok(computer) = std::fs::read(paths.data.join(DEV_SEALER)) {
            let mut purpose = PURPOSE.to_vec();
            purpose.push(b'/');
            purpose.extend_from_slice(&computer);
            return DpapiSealer { purpose };
        }
        DpapiSealer::default()
    }
}

impl StateSealer for DpapiSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        delego_win::dpapi::protect(plain, &self.purpose).map_err(|error| error.to_string())
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        delego_win::dpapi::unprotect(sealed, &self.purpose).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_state_seals_with_dpapi_and_a_changed_signature_does_not_open() {
        let sealer = DpapiSealer::default();
        let sealed = sealer.seal(br#"[{"signature":"abc"}]"#).expect("seal");
        assert_eq!(
            sealer.open(&sealed).expect("open"),
            br#"[{"signature":"abc"}]"#
        );
        let last = sealed.len() - 1;
        let mut changed = sealed;
        changed[last] ^= 0x40;
        assert!(sealer.open(&changed).is_err());
    }

    #[cfg(feature = "dev-fakes")]
    #[test]
    fn a_dev_sealer_file_stands_in_for_another_computer() {
        let data = std::env::temp_dir().join(format!("delego-dev-sealer-{}", std::process::id()));
        std::fs::create_dir_all(&data).expect("data");
        let paths = Paths {
            logs: data.join("logs"),
            data: data.clone(),
        };
        let here = DpapiSealer::for_data(&paths).seal(b"state").expect("seal");
        std::fs::write(data.join(DEV_SEALER), "another computer").expect("file");
        let elsewhere = DpapiSealer::for_data(&paths);
        assert!(
            elsewhere.open(&here).is_err(),
            "sealed here, not opened there"
        );
        let there = elsewhere.seal(b"state").expect("seal");
        assert_eq!(elsewhere.open(&there).expect("open"), b"state");
        assert!(DpapiSealer::default().open(&there).is_err());
        let _ = std::fs::remove_dir_all(&data);
    }
}
