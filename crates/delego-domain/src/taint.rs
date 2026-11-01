//! Taint: a monotonic marker that a run or datum incorporated untrusted input (security.md §3).

/// Whether something incorporated untrusted input.
///
/// Invariant: taint never decreases. The only operation is [`Taint::join`], which can only keep
/// or raise it. A clean value exists only at the start of something new (a run started from
/// untainted inputs); there is no method that clears an existing taint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Taint {
    tainted: bool,
}

impl Taint {
    /// Nothing untrusted was incorporated. Only for new runs and new trusted inputs.
    pub const CLEAN: Taint = Taint { tainted: false };

    /// Untrusted input was incorporated: a web page, an email, a document, a model response,
    /// tool output, MCP metadata, or anything derived from them.
    pub const UNTRUSTED: Taint = Taint { tainted: true };

    /// The taint of something that combines `self` and `other`: tainted if either is.
    #[must_use]
    pub const fn join(self, other: Taint) -> Taint {
        Taint {
            tainted: self.tainted || other.tainted,
        }
    }

    /// True once anything untrusted was incorporated.
    pub const fn is_tainted(self) -> bool {
        self.tainted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Taint; 2] = [Taint::CLEAN, Taint::UNTRUSTED];

    #[test]
    fn default_is_clean() {
        assert_eq!(Taint::default(), Taint::CLEAN);
        assert!(!Taint::CLEAN.is_tainted());
        assert!(Taint::UNTRUSTED.is_tainted());
    }

    #[test]
    fn join_truth_table() {
        assert_eq!(Taint::CLEAN.join(Taint::CLEAN), Taint::CLEAN);
        assert_eq!(Taint::CLEAN.join(Taint::UNTRUSTED), Taint::UNTRUSTED);
        assert_eq!(Taint::UNTRUSTED.join(Taint::CLEAN), Taint::UNTRUSTED);
        assert_eq!(Taint::UNTRUSTED.join(Taint::UNTRUSTED), Taint::UNTRUSTED);
    }

    #[test]
    fn join_never_lowers_either_side() {
        for a in ALL {
            for b in ALL {
                let joined = a.join(b);
                assert!(joined.is_tainted() || !a.is_tainted(), "{a:?} join {b:?}");
                assert!(joined.is_tainted() || !b.is_tainted(), "{a:?} join {b:?}");
            }
        }
    }

    #[test]
    fn join_is_commutative_associative_and_idempotent() {
        for a in ALL {
            assert_eq!(a.join(a), a);
            for b in ALL {
                assert_eq!(a.join(b), b.join(a));
                for c in ALL {
                    assert_eq!(a.join(b).join(c), a.join(b.join(c)));
                }
            }
        }
    }
}
