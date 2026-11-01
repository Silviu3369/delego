//! The committed JSON Schemas equal the generated ones (M0 T0.6).
//!
//! To regenerate after changing a message type:
//! `DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol --test schemas`

use delego_protocol::Message;
use delego_protocol::schema::{SCHEMA_DIR, schemas};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn schema_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(SCHEMA_DIR)
}

fn rendered(schema: &serde_json::Value) -> String {
    serde_json::to_string_pretty(schema).expect("schema renders") + "\n"
}

#[test]
fn committed_schemas_are_up_to_date() {
    let dir = schema_dir();
    let bless = std::env::var_os("DELEGO_BLESS_SCHEMAS").is_some();
    if bless {
        std::fs::create_dir_all(&dir).expect("schema dir");
    }
    let mut stale = Vec::new();
    for (name, schema) in schemas() {
        let path = dir.join(name);
        let expected = rendered(&schema);
        if bless {
            std::fs::write(&path, &expected).expect("write schema");
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        if committed.replace("\r\n", "\n") != expected {
            stale.push(name);
        }
    }
    assert!(
        stale.is_empty(),
        "out of date in {SCHEMA_DIR}: {stale:?}; run DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol --test schemas"
    );
}

#[test]
fn schema_dir_holds_exactly_the_generated_files() {
    let expected: BTreeSet<String> = schemas()
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect();
    let present: BTreeSet<String> = std::fs::read_dir(schema_dir())
        .expect("schema dir exists")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    assert_eq!(present, expected);
}

#[test]
fn every_message_kind_has_a_schema_and_the_envelope_lists_all_kinds() {
    let all = schemas();
    let names: BTreeSet<&str> = all.iter().map(|(name, _)| *name).collect();
    for kind in Message::KINDS {
        assert!(names.contains(format!("{kind}.json").as_str()), "{kind}");
    }
    let envelope = &all
        .iter()
        .find(|(name, _)| *name == "envelope.json")
        .expect("envelope")
        .1;
    let text = envelope.to_string();
    for kind in Message::KINDS {
        assert!(
            text.contains(&format!("\"{kind}\"")),
            "envelope schema lacks {kind}"
        );
    }
}
