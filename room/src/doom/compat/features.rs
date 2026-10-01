//! The capability vocabulary: one variant per behavior difference between
//! tiers. F2-M1 has zero capabilities (Vanilla is the only tier) -- the
//! empty enum is the honest scaffold, and `profiles.rs` already answers it.
//! F2-M2 (limit-removing) adds the first variants; the matrix test in
//! `mod.rs` then pins every tier's decision.

/// One behavior capability that tiers may disagree on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feature
{
}

/// Every capability, in definition order (empty in F2-M1).
pub const ALL: &[Feature] = &[];
