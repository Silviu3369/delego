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

impl DataClass {
    pub const ALL: [DataClass; 4] = [
        DataClass::Public,
        DataClass::Internal,
        DataClass::Confidential,
        DataClass::Secret,
    ];

    /// The stored name: `PUBLIC`, `INTERNAL`, `CONFIDENTIAL` or `SECRET`.
    pub const fn as_str(self) -> &'static str {
        match self {
            DataClass::Public => "PUBLIC",
            DataClass::Internal => "INTERNAL",
            DataClass::Confidential => "CONFIDENTIAL",
            DataClass::Secret => "SECRET",
        }
    }

    pub fn parse(name: &str) -> Option<DataClass> {
        DataClass::ALL
            .into_iter()
            .find(|class| class.as_str() == name)
    }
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

impl Locality {
    /// The stored name: `LOCAL`, `LAN` or `REMOTE`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Locality::Local => "LOCAL",
            Locality::Lan => "LAN",
            Locality::Remote => "REMOTE",
        }
    }

    pub fn parse(name: &str) -> Option<Locality> {
        [Locality::Local, Locality::Lan, Locality::Remote]
            .into_iter()
            .find(|locality| locality.as_str() == name)
    }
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
    fn data_class_names_round_trip_and_nothing_else_parses() {
        for class in DataClass::ALL {
            assert_eq!(DataClass::parse(class.as_str()), Some(class));
        }
        assert_eq!(DataClass::parse("Confidential"), None);
    }

    #[test]
    fn locality_names_round_trip_and_nothing_else_parses() {
        use Locality::*;
        for locality in [Local, Lan, Remote] {
            assert_eq!(Locality::parse(locality.as_str()), Some(locality));
        }
        assert_eq!(Locality::parse("local"), None);
        assert_eq!(Locality::parse(""), None);
    }

    #[test]
    fn localities_order_by_distance() {
        use Locality::*;
        assert!(Local < Lan && Lan < Remote);
    }
}
