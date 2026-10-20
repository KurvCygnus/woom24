//! Radius (explosion) splash damage: the explosion-state statics and the
//! blockmap sweep that damages everything shootable in line-of-sight --
//! bit-exact with the radius-attack half of
//! `vendor/doomgeneric/p_map.c`.

use std::ffi::{c_int, c_uint};
use std::ptr;

use crate::doom::c_ffi::{mobj_t, MAPBLOCKSHIFT};
use crate::doom::m_fixed::FRACBITS;
use crate::doom::p_inter::P_DamageMobj;
use crate::doom::p_maputl::P_BlockThingsIterator;
use crate::doom::p_setup::{bmaporgx, bmaporgy};
use crate::doom::p_sight::P_CheckSight;

use super::consts::{MAXRADIUS, MF_SHOOTABLE, MT_CYBORG, MT_SPIDER};
use super::state::TeleptMobj;

/// The creature that triggered the explosion (may differ from `bombspot`).
///
/// Used as the `inflictor` when calling `P_DamageMobj` so that frag
/// credit goes to the right entity (e.g. the player who fired the rocket,
/// not the explosion object itself).
#[no_mangle]
pub static mut bombsource: *mut mobj_t = ptr::null_mut();

/// The map object at the centre of the current explosion.
///
/// Used by `pit_radius_attack` to measure distance and check line-of-sight.
#[no_mangle]
pub static mut bombspot: *mut mobj_t = ptr::null_mut();

/// Maximum damage (and effective radius in map units) of the current explosion.
///
/// Damage falls off linearly with Chebyshev distance from `bombspot`:
/// `damage = bombdamage - dist`.
#[no_mangle]
pub static mut bombdamage: c_int = 0;

/// Blockmap thing iterator callback for `radius_attack`.
///
/// Skips non-shootable things and the two boss types immune to splash
/// (Cyberdemon and Spider Mastermind) -- below the mbf21 tier, where
/// the skip is exactly the landed vanilla shape; at the tier the skip
/// generalizes to dsda's single-pit entry gate (non-shootable
/// non-bouncers only, `p_map.c:2826-2829`) and the Cyberdemon /
/// Mastermind immunity rides the flags2 ladder instead. Computes
/// Chebyshev distance from `bombspot`, subtracts the thing's radius,
/// and if in range and in line-of-sight, deals `bombdamage - dist`
/// damage.
///
/// Always returns 1 (continues blockmap iteration).
///
/// ## Technical Details
///
/// The Chebyshev `max(|dx|, |dy|)` with the radius subtraction (clamped
/// at 0) and the immunity list (`MT_CYBORG` / `MT_SPIDER`) are the
/// damage-decision surface; the `P_CheckSight` gate then decides whether
/// the splash penetrates walls. All three feed health/RNG-free state the
/// F9 goldens hash through behavior.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockThingsIterator` by `radius_attack`
/// (retained via the `PIT_RadiusAttack` export pin); never call it
/// directly. `thing` must be a valid, non-null pointer to an initialised
/// `mobj_t`; `bombspot`, `bombsource`, and `bombdamage` must be set by
/// `radius_attack` before iteration.
///
/// # Safety
///
/// Raw `mobj_t` dereferences; see On Calling.
#[doc(alias = "PIT_RadiusAttack")]
#[export_name = "PIT_RadiusAttack"]
pub unsafe extern "C" fn pit_radius_attack(thing: *mut mobj_t) -> c_uint
{
    let thing = &*thing;
    // mbf21 (the vanilla ladder's mbf21 relationship; dsda runs ONE pit
    // for every splash source, `p_map.c:2819-2905`): the entry gate is
    // part of the generalization -- dsda's pit skips only non-shootable
    // NON-bouncers (`:2826-2829`, killough 8/20/98's `MF_SHOOTABLE |
    // MF_BOUNCES` join; a deh-authored MF_BOUNCES thing takes splash
    // without being shootable), so at the tier the landed SHOOTABLE-
    // only early return widens with the same join. Below the tier the
    // frozen vanilla shape stands.
    if crate::doom::compat::queries::mbf21_radius_flags()
    {
        if thing.flags & (MF_SHOOTABLE | crate::doom::info::MF_BOUNCES) == 0 { return 1; }
    }
    else if thing.flags & MF_SHOOTABLE == 0 { return 1; }
    // The immunity ladder generalizes with the tier too: the
    // splash-group immunity (`P_SplashImmune`, `p_map.c:2833`) and the
    // flags2 arm (`:2849-2862`) replace the hardcoded
    // Cyberdemon/Mastermind type check (the seeded NORADIUSDMG rows
    // reproduce it). The bouncer-spot arm keeps the T3d pit's
    // null-source guard for the reference's unchecked
    // `bomb.source->type` deref (`:2853`). Below the tier the vanilla
    // type check stands byte-frozen (the recorded gate-drift posture).
    if crate::doom::compat::queries::mbf21_radius_flags()
    {
        let thing_pt = thing as *const _ as *mut crate::doom::p_telept::mobj_t;
        let spot_pt = bombspot as *mut crate::doom::p_telept::mobj_t;

        if crate::doom::p_enemy::mbf21::splash_immune(thing_pt, spot_pt) { return 1; }

        let immune = if (*spot_pt).flags & crate::doom::info::MF_BOUNCES != 0
        {
            !bombsource.is_null()
                && thing.type_ == MT_CYBORG
                && (*(bombsource as *mut crate::doom::p_telept::mobj_t)).mobjtype == MT_CYBORG
        }
        else
        {
            (*thing_pt).flags2
                & (crate::doom::deh::mbf21::MF2_NORADIUSDMG | crate::doom::deh::mbf21::MF2_BOSS)
                != 0
                && (*spot_pt).flags2 & crate::doom::deh::mbf21::MF2_FORCERADIUSDMG == 0
        };

        if immune { return 1; }
    }
    else if thing.type_ == MT_CYBORG || thing.type_ == MT_SPIDER { return 1; }
    let dx = (thing.x - (*bombspot).x).wrapping_abs();
    let dy = (thing.y - (*bombspot).y).wrapping_abs();
    let mut dist = if dx > dy
    {
        dx
    }
    else { dy };
    dist = (dist - thing.radius) >> FRACBITS;
    if dist < 0 { dist = 0; }
    if dist >= bombdamage { return 1; }
    let pt_mobj_t = thing as *const _ as *mut crate::doom::p_telept::mobj_t;
    let pt_bombspot = bombspot as *mut crate::doom::p_telept::mobj_t;
    if P_CheckSight(pt_mobj_t, pt_bombspot) != 0
    {
        P_DamageMobj(
            thing as *const _ as *mut TeleptMobj,
            bombspot as *mut TeleptMobj,
            bombsource as *mut TeleptMobj,
            bombdamage - dist,
        );
    }
    1
}

/// Apply splash damage from an explosion at `spot` to all nearby things.
///
/// Iterates over all blockmap cells within `damage + MAXRADIUS` of `spot`
/// and calls `pit_radius_attack` for each thing found. The Cyberdemon and
/// Spider Mastermind are immune; all other shootable things in line-of-sight
/// take linearly decreasing damage.
///
/// `source` is the creature credited with the kill (may differ from `spot`).
///
/// ## Technical Details
///
/// The block-range expansion (`(damage + MAXRADIUS) << FRACBITS`) and the
/// y-outer/x-inner iteration order decide which things are visited in
/// what order -- damage application order is observable through
/// infighting and death order, so it is pinned.
///
/// ## On Calling
///
/// `spot` and `source` must be valid, non-null pointers to live
/// `mobj_t`s; map and blockmap data must be fully initialised.
/// Mutates the three statics above; single-threaded sim only.
///
/// # Safety
///
/// Raw `mobj_t` dereferences and global explosion-state mutation; see On
/// Calling.
#[doc(alias = "P_RadiusAttack")]
#[export_name = "P_RadiusAttack"]
pub unsafe extern "C" fn radius_attack(spot: *mut mobj_t, source: *mut mobj_t, damage: c_int)
{
    let dist = (damage + MAXRADIUS) << FRACBITS;
    let yh = ((*spot).y + dist - bmaporgy) >> MAPBLOCKSHIFT;
    let yl = ((*spot).y - dist - bmaporgy) >> MAPBLOCKSHIFT;
    let xh = ((*spot).x + dist - bmaporgx) >> MAPBLOCKSHIFT;
    let xl = ((*spot).x - dist - bmaporgx) >> MAPBLOCKSHIFT;
    bombspot = spot;
    bombsource = source;
    bombdamage = damage;
    for y in yl..=yh { for x in xl..=xh { P_BlockThingsIterator(x, y, Some(pit_radius_attack)); } }
}

// ---------------------------------------------------------------------------
// Tests (C3-T5: the vanilla pit's mbf21 arm)
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::{
        MF2_BOSS, MF2_FORCERADIUSDMG, MF2_NORADIUSDMG,
    };

    use crate::doom::info::{MF_BOUNCES, MT_CYBORG, MT_TROOP, MobjInfo};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::p_enemy::mbf21::test_support::{
        boot_spawn_engine_once, mobj, place_subsector, World,
    };

    use crate::doom::p_telept::mobj_t as TeleptMobjT;

    /// The vanilla radius pit's mbf21 arm (dsda runs ONE pit for every
    /// splash source): at the tier the barrel/rocket explosion honors
    /// the splash-group immunity and the flags2 ladder (a Cyberdemon
    /// with its seeded NORADIUSDMG word CLEARED takes the splash that
    /// the vanilla type check below the tier still refuses; a
    /// FORCERADIUSDMG spot pierces the immunity; the bouncer-spot
    /// cyborg rule rides along).
    #[test]
    fn vanilla_radius_pit_honors_the_flags2_ladder_at_the_tier()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        // The TROOP pain row is silenced for BOTH phases (a rolled
        // pain sound would walk the uninitialized audio listener the
        // house tests avoid); restored after the freeze pin.
        let troop_row = unsafe
        {
            std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_TROOP as usize])
        };
        let (troop_painsound, troop_painchance) = unsafe
        {
            let row = std::ptr::addr_of!(*troop_row).read();
            (*troop_row).painsound = crate::doom::sounds::Sfx::None;
            (*troop_row).painchance = 0;
            (row.painsound, row.painchance)
        };

        unsafe
        {
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).mobjtype = MT_TROOP;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 240 * FRACUNIT;
            (*victim).y = 192 * FRACUNIT;
            (*victim).health = 1000;
            (*victim).radius = 16 * FRACUNIT;
            (*((*victim).info as *mut MobjInfo)).mass = 100;
            place_subsector(victim, world._subsector_box.as_mut_ptr());

            // The seeded-default image at the tier: a spawned Cyberdemon
            // victim shrugs the blast off its NORADIUSDMG seed; with the
            // per-thing word cleared it takes the splash the vanilla
            // type check would still have refused.
            let cyborg_health = |v: *mut TeleptMobjT| {
                (*v).flags = MF_SHOOTABLE;
                (*v).health = 1000;
                (*v).x = 240 * FRACUNIT;
                (*v).y = 192 * FRACUNIT;
                (*v).radius = 16 * FRACUNIT;
                (*((*v).info as *mut MobjInfo)).mass = 100;
                (*v).mobjtype = MT_CYBORG;
                (*v).health
            };

            let bombspot_before = bombspot;
            let bombsource_before = bombsource;
            let bombdamage_before = bombdamage;
            bombspot = spot as *mut crate::doom::c_ffi::mobj_t;
            bombsource = std::ptr::null_mut();
            bombdamage = 60;

            // A REAL spawn carries dsda's per-type seed (the T3d
            // spawn-seed path); the fabricated mobj() would carry a
            // zeroed word. The TROOP victim's pain row is silenced for
            let onfloorz: c_int = i32::MIN;
            let cyborg = crate::doom::p_mobj::P_SpawnMobj(240 * FRACUNIT, 192 * FRACUNIT, onfloorz, MT_CYBORG);
            (*cyborg).state = std::ptr::addr_of!(crate::doom::info::states[0]) as *mut crate::doom::p_telept::state_t;
            let hp = (*cyborg).health;
            assert!((*cyborg).flags2 & MF2_NORADIUSDMG != 0, "the spawn seeds NORADIUSDMG");
            pit_radius_attack(cyborg as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*cyborg).health, hp, "the seeded cyborg is immune");

            (*cyborg).flags2 = 0;
            pit_radius_attack(cyborg as *mut crate::doom::c_ffi::mobj_t);
            // The real spawn carries its true radius (the cyberdemon's
            // 40), so the falloff is 60 - (48 - 40).
            assert_eq!(
                (*cyborg).health,
                hp - (60 - (48 - ((*cyborg).radius >> FRACBITS))),
                "the cleared word takes the splash (the type check is gone)"
            );

            // The FORCERADIUSDMG spot pierces the seeded immunity.
            (*cyborg).health = 4000;
            (*cyborg).flags2 = MF2_NORADIUSDMG;
            let spot_pt = spot;
            (*spot_pt).flags2 = MF2_FORCERADIUSDMG;
            pit_radius_attack(cyborg as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!(
                (*cyborg).health,
                4000 - (60 - (48 - ((*cyborg).radius >> FRACBITS))),
                "FORCE pierces the immunity"
            );
            (*spot_pt).flags2 = 0;

            // The BOSS bit rides the same gate.
            let troop = mobj();
            let hp = cyborg_health(troop);
            (*troop).mobjtype = MT_TROOP;
            (*troop).flags2 = MF2_BOSS;
            pit_radius_attack(troop as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*troop).health, hp, "a BOSS-flagged victim is immune");
            (*troop).flags2 = 0;

            // The bouncer-spot cyborg rule: a bouncing spot fired by a
            // cyborg spares cyborg victims even word-less ones.
            (*spot).flags = MF_BOUNCES as c_int;
            (*cyborg).health = 1000;
            let shooter = mobj();
            (*shooter).mobjtype = MT_CYBORG;
            bombsource = shooter as *mut crate::doom::c_ffi::mobj_t;
            (*cyborg).flags2 = 0;
            pit_radius_attack(cyborg as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*cyborg).health, 1000, "the bouncer-cyborg rule spares the victim");
            (*spot).flags = 0;

            // The entry-gate join (killough 8/20/98,
            // `p_map.c:2826-2829`): a NON-shootable MF_BOUNCES thing
            // takes the splash at the tier (fix round 1 -- the landed
            // SHOOTABLE-only early return would have spared it).
            let bouncer = mobj();
            (*bouncer).flags = crate::doom::info::MF_BOUNCES;
            (*bouncer).x = 240 * FRACUNIT;
            (*bouncer).y = 192 * FRACUNIT;
            (*bouncer).health = 1000;
            (*bouncer).radius = 16 * FRACUNIT;
            (*((*bouncer).info as *mut MobjInfo)).mass = 100;
            (*bouncer).mobjtype = MT_TROOP;
            place_subsector(bouncer, world._subsector_box.as_mut_ptr());
            (*spot).flags = 0;
            pit_radius_attack(bouncer as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!(
                (*bouncer).health,
                1000 - (60 - (48 - 16)),
                "the non-shootable bouncer takes the splash at the tier"
            );

            // The splash-group immunity: an authored shared group
            // spares the group-mate from a trooper-typed blast.
            (*spot).mobjtype = MT_TROOP;
            (*troop).mobjtype = MT_TROOP;
            (*troop).flags2 = 0;
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 5;
            (*troop).health = 1000;
            pit_radius_attack(troop as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*troop).health, 1000, "the same splash group is spared");
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 0;

            bombspot = bombspot_before;
            bombsource = bombsource_before;
            bombdamage = bombdamage_before;
        }

        // Freeze pin: below the tier the vanilla type check stands --
        // the word-less cyborg is immune again and the authored splash
        // group is unread.
        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).mobjtype = MT_TROOP;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            let troop = mobj();
            (*troop).flags = MF_SHOOTABLE;
            (*troop).x = 240 * FRACUNIT;
            (*troop).y = 192 * FRACUNIT;
            (*troop).health = 1000;
            (*troop).radius = 16 * FRACUNIT;
            (*troop).mobjtype = MT_TROOP;
            (*((*troop).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(troop, world._subsector_box.as_mut_ptr());

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 5;
            bombspot = spot as *mut crate::doom::c_ffi::mobj_t;
            bombsource = std::ptr::null_mut();
            bombdamage = 60;

            pit_radius_attack(troop as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*troop).health, 1000 - (60 - 32), "below the tier the splash lands");

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 0;
            let cyborg = mobj();
            (*cyborg).flags = MF_SHOOTABLE;
            (*cyborg).x = 240 * FRACUNIT;
            (*cyborg).y = 192 * FRACUNIT;
            (*cyborg).health = 1000;
            (*cyborg).mobjtype = MT_CYBORG;
            pit_radius_attack(cyborg as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*cyborg).health, 1000, "the vanilla type check holds");

            // Freeze pin: below the tier the SHOOTABLE-only entry
            // gate stands -- the same non-shootable bouncer is immune.
            let bouncer = mobj();
            (*bouncer).flags = crate::doom::info::MF_BOUNCES;
            (*bouncer).x = 240 * FRACUNIT;
            (*bouncer).y = 192 * FRACUNIT;
            (*bouncer).health = 1000;
            (*bouncer).radius = 16 * FRACUNIT;
            (*bouncer).mobjtype = MT_TROOP;
            place_subsector(bouncer, world._subsector_box.as_mut_ptr());
            pit_radius_attack(bouncer as *mut crate::doom::c_ffi::mobj_t);
            assert_eq!((*bouncer).health, 1000, "below the tier the bouncer is immune");

            bombspot = std::ptr::null_mut();
            bombsource = std::ptr::null_mut();
            bombdamage = 0;
        }

        unsafe
        {
            (*troop_row).painsound = troop_painsound;
            (*troop_row).painchance = troop_painchance;
        }
    }
}
