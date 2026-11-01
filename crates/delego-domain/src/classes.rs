//! Classification labels used by policy. The labels live here; what they allow is decided only
//! by `delego-policy` (security.md §4.3, §9).

/// Side-effect class of a tool. Ordered from harmless to destructive: `R0 < R1 < … < R4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SideEffectClass {
    /// Pure computation: no data access, no side effect.
    R0,
    /// Scoped read of authorised data or network resources, including the egress of the request.
    R1,
    /// A new Delego-managed artifact or equivalent controlled state.
    R2,
    /// External side effect: message, publication, overwrite, remote change, permission or
    /// credential change.
    R3,
    /// Destructive, privilege-changing or bulk irreversible. Denied in the pilot.
    R4,
}

/// Sensitivity of data. Ordered from least to most sensitive: `Public < … < Secret`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DataClass {
    Public,
    Internal,
    Confidential,
    /// Credentials. Never sent to any model.
    Secret,
}

/// Where a provider endpoint is, computed from the address actually connected to, never from
/// its name. Ordered from closest to farthest: `Local < Lan < Remote`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Locality {
    /// Loopback.
    Local,
    /// A private address range.
    Lan,
    /// Anything else, including shared address space such as overlay VPNs.
    Remote,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_effect_classes_order_by_risk() {
        use SideEffectClass::*;
        assert!(R0 < R1 && R1 < R2 && R2 < R3 && R3 < R4);
    }

    #[test]
    fn data_classes_order_by_sensitivity() {
        use DataClass::*;
        assert!(Public < Internal && Internal < Confidential && Confidential < Secret);
    }

    #[test]
    fn localities_order_by_distance() {
        use Locality::*;
        assert!(Local < Lan && Lan < Remote);
    }
}
