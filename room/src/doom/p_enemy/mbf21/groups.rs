//! The mbf21 deh thing-GROUP systems (F3-C C3-T5): the three
//! same-group immunity/refusal predicates of dsda's `p_inter.c` /
//! `p_map.c` -- infighting (`P_InfightingImmune`), projectile
//! (`P_ProjectileImmune`), splash (`P_SplashImmune`) -- as shared
//! helpers so the freeze-zone consumer sites (`p_inter/damage.rs`,
//! `p_map/move.rs`, `p_map/radius.rs`) and the T3d mbf21 radius pit
//! read one implementation each. All three read the INFO-LEVEL
//! `MOBJ_EXT` group columns (dsda's `mobjinfo[..].<group>` fields):
//! groups have no per-thing runtime word -- `A_AddFlags` cannot touch
//! them, so a type's group is fixed at deh time, exactly like the
//! reference.
//!
//! ## Subjects (the classic error surface)
//!
//! Each predicate's argument ROLES are the reference's, not symmetric:
//! infighting compares the DAMAGE TARGET's group against the SOURCE's
//! (`p_inter.c:1218-1219`); projectile compares the BLOCKED thing's
//! group against the MISSILE'S TARGET's (the shooter -- dsda passes
//! `tmthing->target` as the source, `p_map.c:1046-1047`); splash
//! compares the VICTIM's group against the BOMB SPOT's (the exploding
//! thing, `p_map.c:2801-2802`).

use std::os::raw::c_int;

use crate::doom::deh::mbf21::{MOBJ_EXT, PG_BARON, PG_DEFAULT, PG_GROUPLESS};

use crate::doom::p_telept::mobj_t;

/// `P_InfightingImmune` (dsda `p_inter.c:1216-1220`): the damage
/// target refuses to retarget onto `source` when both carry the same
/// non-default infighting group. `IG_DEFAULT` (0) is the vanilla
/// species behavior -- never immune through the columns.
///
/// # Safety
///
/// Both arguments must be live `mobj_t`s with in-range `mobjtype`s.
pub unsafe fn infighting_immune(target: *mut mobj_t, source: *mut mobj_t) -> bool
{
    let target_group = MOBJ_EXT[(*target).mobjtype as usize].infighting_group;

    target_group != 0 && target_group == MOBJ_EXT[(*source).mobjtype as usize].infighting_group
}

/// `P_ProjectileImmune` (dsda `p_map.c:686-703`, verbatim clause
/// structure): `thing` is immune to `tmthing`'s damage when
/// `source` (= the missile's target, the shooter) shares its
/// projectile group -- with the three reference exceptions spelled by
/// the same expression:
/// - `PG_GROUPLESS` (-1): NO immunity at all, not even same-species,
///   unless the blocked thing IS the shooter (`target == source`,
///   which the caller turns into the vanilla don't-hit-self skip);
/// - `PG_DEFAULT` (0): the vanilla shape -- same TYPE only (which
///   reproduces the vanilla same-species arm);
/// - any deh group: same group, any types (which reproduces the
///   vanilla baron/knight cross-immunity through the seeded
///   `PG_BARON` pair).
///
/// # Safety
///
/// Both arguments must be live `mobj_t`s with in-range `mobjtype`s.
pub unsafe fn projectile_immune(target: *mut mobj_t, source: *mut mobj_t) -> bool
{
    let target_type = (*target).mobjtype;
    let target_group = MOBJ_EXT[target_type as usize].projectile_group;

    (target_group != PG_GROUPLESS || std::ptr::eq(target, source))
        && ((target_group == PG_DEFAULT && (*source).mobjtype == target_type)
            || (target_group != PG_DEFAULT
                && target_group == MOBJ_EXT[(*source).mobjtype as usize].projectile_group))
}

/// `P_SplashImmune` (dsda `p_map.c:2798-2803`): the radius-attack
/// victim skips the blast when it and the exploding spot share a
/// non-default splash group.
///
/// # Safety
///
/// Both arguments must be live `mobj_t`s with in-range `mobjtype`s.
pub unsafe fn splash_immune(target: *mut mobj_t, spot: *mut mobj_t) -> bool
{
    let target_group = MOBJ_EXT[(*target).mobjtype as usize].splash_group;

    target_group != 0 && target_group == MOBJ_EXT[(*spot).mobjtype as usize].splash_group
}

/// The seeded vanilla pair the projectile predicate must reproduce:
/// the baron and the hell knight fireballs share `PG_BARON`
/// (`dsda/global.c:302-303`), so a baron fireball spares a knight and
/// vice versa -- the vanilla `(KNIGHT, BRUISER)` / `(BRUISER, KNIGHT)`
/// type ladder. Pinned here (and by the freeze-pin test) so a group
/// refactor cannot silently unseed the pair.
pub const SEEDED_BARON_PAIR: (c_int, c_int) = (PG_BARON, PG_BARON);

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::test_support::{boot_spawn_engine_once, mobj, World};

    use crate::doom::deh::mbf21::{decode_infighting_group, decode_projectile_group};

    use crate::doom::info::{MT_BRUISER, MT_CYBORG, MT_KNIGHT, MT_SPIDER, MT_TROOP};

    /// The three predicates against the deh group columns, with the
    /// reference clause structure pinned per predicate: infighting
    /// refuses same non-default group only; projectile carries the
    /// GROUPLESS self-hit exception, the DEFAULT same-type shape and
    /// the authored same-group shape; splash refuses same non-default
    /// group. The spawned baron/knight pair pins the seeded
    /// `PG_BARON` cross-immunity (the vanilla type ladder's mbf21
    /// image).
    #[test]
    fn group_predicates_follow_the_reference_clauses()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        unsafe
        {
            let troop = mobj();
            let troop2 = mobj();
            (*troop).mobjtype = MT_TROOP;
            (*troop2).mobjtype = MT_TROOP;
            let spider = mobj();
            (*spider).mobjtype = MT_SPIDER;

            // -- infighting: default groups never immune; an authored
            // shared group refuses; a one-sided group does not.
            assert!(!infighting_immune(troop, troop2), "IG_DEFAULT is vanilla infighting");
            MOBJ_EXT[MT_TROOP as usize].infighting_group = decode_infighting_group(3).unwrap();
            MOBJ_EXT[MT_SPIDER as usize].infighting_group = decode_infighting_group(3).unwrap();
            assert!(infighting_immune(troop, spider), "same authored group refuses");
            MOBJ_EXT[MT_SPIDER as usize].infighting_group = 0;
            assert!(!infighting_immune(troop, spider), "one-sided group still infights");
            MOBJ_EXT[MT_TROOP as usize].infighting_group = 0;

            // -- projectile: the seeded baron/knight pair (PG_BARON)
            // spares the opposite member -- the vanilla ladder's image.
            let baron = mobj();
            let knight = mobj();
            let baron_ball = mobj();
            (*baron).mobjtype = MT_BRUISER;
            (*knight).mobjtype = MT_KNIGHT;
            (*baron_ball).mobjtype = MT_TROOP;
            assert_eq!(
                MOBJ_EXT[MT_BRUISER as usize].projectile_group,
                SEEDED_BARON_PAIR.0,
                "the baron row seeds PG_BARON"
            );
            assert_eq!(
                MOBJ_EXT[MT_KNIGHT as usize].projectile_group,
                SEEDED_BARON_PAIR.1,
                "the knight row seeds PG_BARON"
            );
            assert!(
                projectile_immune(knight, baron),
                "a baron-fired missile spares the knight (seeded pair)"
            );
            assert!(
                !projectile_immune(knight, troop),
                "a trooper-fired missile still hurts the knight"
            );

            // Same-type default group: the vanilla same-species arm --
            // ANY trooper-type shooter is immune against a trooper; a
            // DIFFERENT default-group type (the cyberdemon) is not.
            let cybie_shooter = mobj();
            (*cybie_shooter).mobjtype = MT_CYBORG;
            assert!(
                projectile_immune(troop, troop2),
                "same-type default group is immune (the shooter's species)"
            );
            assert!(
                !projectile_immune(troop, cybie_shooter),
                "a different default-group shooter still hurts"
            );

            // GROUPLESS: no immunity even same-species -- except the
            // shooter itself (the caller's don't-hit-self skip).
            MOBJ_EXT[MT_TROOP as usize].projectile_group = PG_GROUPLESS;
            assert!(!projectile_immune(troop, troop2), "groupless ignores species");
            assert!(projectile_immune(troop, troop), "the shooter itself is still skipped");

            // Authored group: same group across types is immune.
            MOBJ_EXT[MT_TROOP as usize].projectile_group = decode_projectile_group(2);
            MOBJ_EXT[MT_CYBORG as usize].projectile_group = decode_projectile_group(2);
            (*spider).mobjtype = MT_CYBORG;
            assert!(projectile_immune(troop, spider), "same authored group is immune");
            MOBJ_EXT[MT_TROOP as usize].projectile_group = 0;
            MOBJ_EXT[MT_CYBORG as usize].projectile_group = 0;

            // -- splash: same non-default group spares; default does not.
            assert!(!splash_immune(troop, troop2), "SG_DEFAULT takes splash");
            MOBJ_EXT[MT_TROOP as usize].splash_group = 4;
            MOBJ_EXT[MT_SPIDER as usize].splash_group = 4;
            (*spider).mobjtype = MT_SPIDER;
            assert!(splash_immune(troop, spider), "same splash group spares");
            MOBJ_EXT[MT_SPIDER as usize].splash_group = 0;
            assert!(!splash_immune(troop, spider), "one-sided splash still lands");
            MOBJ_EXT[MT_TROOP as usize].splash_group = 0;
        }
    }
}
