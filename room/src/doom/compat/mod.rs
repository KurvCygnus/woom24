//! L1 `compat` -- the compatibility backbone (F2). The `Complevel` enum and
//! its capability/profile tables live here; graduated modules ask semantic
//! questions through `queries` and never match on the tier (iron rule 3).
//! The demo format layer (`demo`) owns playback detection and the codec
//! policy boundary.
//!
//! ## Capability/profile matrix
//!
//! `features` defines the vocabulary (one variant per behavior difference),
//! `profiles` maps each tier to its set (exhaustive match), `queries` is the
//! only surface modules touch, and the matrix test in this file pins the
//! whole table. See the module tests.

pub mod complevel;
pub mod demo;
pub mod features;
pub mod limits;
pub mod profiles;
pub mod queries;

pub use complevel::{live_complevel, set_live_complevel, Complevel};
pub use demo::DemoFormat;
pub use queries::enabled;

#[cfg(test)]
mod tests
{
    use super::complevel::Complevel;
    use super::features::{Feature, ALL};
    use super::profiles::profile;
    use super::{live_complevel, set_live_complevel};

    /// The Feature x Complevel matrix is the compat layer's golden: `profile`
    /// is an exhaustive match (no wildcard), so M3/M4 tiers are compiler-forced
    /// to answer every capability, and this test pins the whole table per tier.
    /// M2 added `Feature::LimitRemoval`; Vanilla's profile stays empty (the
    /// capability is defined but not enabled at this tier), and F2-M3's Boom
    /// row is the first to answer it -- the tier lands with its profile arm in
    /// the same change, so the matrix pin and the arm move together.
    #[test]
    fn capability_profile_matrix_is_complete()
    {
        let tiers = [Complevel::Vanilla, Complevel::Boom];
        let mut seen: Vec<&[Feature]> = Vec::new();
        for tier in tiers
        {
            let row = profile(tier);
            assert!(!seen.contains(&row), "two tiers must not share a profile row by reference");
            for cap in row
            {
                assert!(ALL.contains(cap), "profile({:?}) enables {:?} which is absent from features::ALL", tier, cap);
            }
            seen.push(row);
        }
        assert_eq!(profile(Complevel::Vanilla), &[] as &[Feature]);
        assert_eq!(profile(Complevel::Boom), &[Feature::LimitRemoval, Feature::BoomRng] as &[Feature]);
    }

    /// The live tier defaults to Vanilla and round-trips through the setter.
    #[test]
    fn live_complevel_defaults_to_vanilla()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(matches!(live_complevel(), Complevel::Vanilla));
        set_live_complevel(Complevel::Vanilla);
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }
}
