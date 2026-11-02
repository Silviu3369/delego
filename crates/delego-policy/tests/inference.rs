//! Inference as egress (security.md §3 rule 4, §9; M2 T2.10): which provider localities a
//! model call may connect to, from the workspace data policy and the data class of the run.

use delego_domain::{DataClass, Locality};
use delego_policy::{DataPolicy, InferenceDecision, InferenceDenial, decide_inference};
use std::collections::BTreeSet;

fn set(localities: &[Locality]) -> BTreeSet<Locality> {
    localities.iter().copied().collect()
}

const ANYWHERE: [Locality; 3] = [Locality::Local, Locality::Lan, Locality::Remote];

#[test]
fn the_default_policy_is_the_table_of_security_section_9() {
    let policy = DataPolicy::default();
    let table = [
        (DataClass::Public, &ANYWHERE[..]),
        (DataClass::Internal, &ANYWHERE[..]),
        (DataClass::Confidential, &[Locality::Local][..]),
        (DataClass::Secret, &[][..]),
    ];
    for (class, expected) in table {
        assert_eq!(policy.localities(class), set(expected), "{class:?}");
    }
}

#[test]
fn a_call_may_connect_only_where_both_policy_and_provider_allow() {
    let policy = DataPolicy::default();
    let remote_endpoint = set(&ANYWHERE);
    let loopback_endpoint = set(&[Locality::Local]);
    let cases = [
        // (class, what the provider endpoint permits, decision)
        (
            DataClass::Internal,
            &remote_endpoint,
            InferenceDecision::Allow {
                localities: set(&ANYWHERE),
            },
        ),
        (
            DataClass::Confidential,
            &remote_endpoint,
            InferenceDecision::Allow {
                localities: set(&[Locality::Local]),
            },
        ),
        (
            DataClass::Confidential,
            &loopback_endpoint,
            InferenceDecision::Allow {
                localities: set(&[Locality::Local]),
            },
        ),
        (
            DataClass::Public,
            &loopback_endpoint,
            InferenceDecision::Allow {
                localities: set(&[Locality::Local]),
            },
        ),
        (
            DataClass::Secret,
            &loopback_endpoint,
            InferenceDecision::Deny {
                reason: InferenceDenial::SecretData,
            },
        ),
    ];
    for (class, endpoint, expected) in cases {
        assert_eq!(
            decide_inference(&policy, class, endpoint, None),
            expected,
            "{class:?} {endpoint:?}"
        );
    }
    // An endpoint reachable only remotely cannot receive confidential data.
    assert_eq!(
        decide_inference(
            &policy,
            DataClass::Confidential,
            &set(&[Locality::Remote]),
            None
        ),
        InferenceDecision::Deny {
            reason: InferenceDenial::NoLocalityAllowed
        }
    );
}

#[test]
fn a_workspace_may_change_its_policy_but_secret_data_never_goes_to_a_model() {
    let lan = DataPolicy::default()
        .with(
            DataClass::Confidential,
            set(&[Locality::Local, Locality::Lan]),
        )
        .expect("confidential on the LAN");
    assert_eq!(
        lan.localities(DataClass::Confidential),
        set(&[Locality::Local, Locality::Lan])
    );
    let strict = DataPolicy::default()
        .with(DataClass::Internal, set(&[]))
        .expect("internal nowhere");
    assert_eq!(
        decide_inference(&strict, DataClass::Internal, &set(&ANYWHERE), None),
        InferenceDecision::Deny {
            reason: InferenceDenial::NoLocalityAllowed
        }
    );
    assert!(
        DataPolicy::default()
            .with(DataClass::Secret, set(&[Locality::Local]))
            .is_err()
    );
}

#[test]
fn a_policy_round_trips_through_its_stored_names() {
    let policy = DataPolicy::default()
        .with(
            DataClass::Confidential,
            set(&[Locality::Local, Locality::Lan]),
        )
        .expect("policy");
    let names = policy.to_names();
    assert_eq!(names["CONFIDENTIAL"], ["LOCAL", "LAN"]);
    assert_eq!(names["SECRET"], Vec::<String>::new());
    assert_eq!(DataPolicy::from_names(&names), Ok(policy));
    let mut bad = names.clone();
    bad.insert("SECRET".into(), vec!["LOCAL".into()]);
    assert!(
        DataPolicy::from_names(&bad).is_err(),
        "secret stays nowhere"
    );
    let mut unknown = names;
    unknown.insert("TOP_SECRET".into(), Vec::new());
    assert!(DataPolicy::from_names(&unknown).is_err());
}

#[test]
fn a_declared_locality_only_makes_things_stricter_both_ways() {
    let policy = DataPolicy::default();
    let deny = InferenceDecision::Deny {
        reason: InferenceDenial::NoLocalityAllowed,
    };
    // A loopback tunnel to a remote machine, declared REMOTE: no confidential data through it.
    assert_eq!(
        decide_inference(
            &policy,
            DataClass::Confidential,
            &set(&[Locality::Local]),
            Some(Locality::Remote)
        ),
        deny
    );
    // Declared LAN: confidential data stays home, internal data may go, but not farther than LAN.
    assert_eq!(
        decide_inference(
            &policy,
            DataClass::Confidential,
            &set(&ANYWHERE),
            Some(Locality::Lan)
        ),
        deny
    );
    assert_eq!(
        decide_inference(
            &policy,
            DataClass::Internal,
            &set(&ANYWHERE),
            Some(Locality::Lan)
        ),
        InferenceDecision::Allow {
            localities: set(&[Locality::Local, Locality::Lan])
        }
    );
    // Declared LOCAL: whatever the policy allows, the connection must be local.
    assert_eq!(
        decide_inference(
            &policy,
            DataClass::Public,
            &set(&ANYWHERE),
            Some(Locality::Local)
        ),
        InferenceDecision::Allow {
            localities: set(&[Locality::Local])
        }
    );
}
