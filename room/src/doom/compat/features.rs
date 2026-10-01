//! The capability vocabulary: one variant per behavior difference between
//! tiers. F2-M2 added the first variant (limit removal); `profiles.rs`
//! answers it per tier, and the matrix test in `mod.rs` pins every tier's
//! decision. Vanilla's profile stays empty (the capability is defined but
//! not enabled at this tier); F2-M3's Boom row is the first to answer it.

/// One behavior capability that tiers may disagree on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feature
{
    /// Logical engine limits read the `compat::limits` queries instead of
    /// the hardcoded caps; the Boom profile returns the removed values --
    /// the pool-growth activations are F2-M3-T4. Vanilla keeps every cap
    /// (visplane HOM, plats `I_Error`, the spechit store bound + trample):
    /// vanilla demo synchronization requires them.
    LimitRemoval,
}

/// Every capability, in definition order.
pub const ALL: &[Feature] = &[Feature::LimitRemoval];
