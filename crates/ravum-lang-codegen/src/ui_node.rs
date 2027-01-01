/// Opaque generational node handle. Ravum cannot read or manufacture its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId(u64);
