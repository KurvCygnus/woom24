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
    /// The killough per-class RNG drives simulation draws: Boom's seeded
    /// LCG set (49 frozen classes + `pr_misc` + `pr_all_in_one`,
    /// `boom m_random.c:73-133`) replaces the vanilla rndtable walk, each
    /// call site drawing from its Boom RNG class. Vanilla keeps the
    /// `dtmc::random_advance` rndtable path byte-identical -- the whole
    /// golden suite pins it (F2-M3-T2; the callsite classification is the
    /// task report's completeness table).
    BoomRng,
}

/// Every capability, in definition order.
pub const ALL: &[Feature] = &[Feature::LimitRemoval, Feature::BoomRng];
