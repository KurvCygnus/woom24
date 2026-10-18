//! A_RadiusDamage: the parameterized explosion pointer over the
//! doom-format core of dsda's 5-parameter radius attack -- the
//! module-local bomb statics, the splash-group/flags2 immunity
//! ladder and the independent damage/distance falloff -- split out
//! of the mbf21 campaign module (F10 per-mechanism anatomy).

use std::ffi::c_void;

use std::os::raw::c_int;

use std::os::raw::c_uint;

use crate::doom::c_ffi::MAPBLOCKSHIFT;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::deh::mbf21::{MF2_BOSS, MF2_FORCERADIUSDMG, MF2_NORADIUSDMG, MOBJ_EXT};

use crate::doom::info::{MF_BOUNCES, MF_SHOOTABLE};

use crate::doom::m_fixed::{FRACBITS, FRACUNIT};

use crate::doom::p_inter::P_DamageMobj;

use crate::doom::p_maputl::P_BlockThingsIterator;

use crate::doom::p_setup::{bmaporgx, bmaporgy};

use crate::doom::p_sight::P_CheckSight;

use crate::doom::p_telept::mobj_t;

use super::super::consts::CffiMobj;

use super::state_args;

/// `MAXRADIUS` (dsda `p_local.h:38` / doom `p_local.h`): the largest
/// thing radius, the block-sweep expansion of the radius attack
/// (`p_map.c:2948`). `p_map/consts.rs` keeps its copy `pub(super)`, so
/// the module-local port carries its own (the `MISSILERANGE`
/// precedent).
const MAXRADIUS: c_int = 32 * FRACUNIT;

/// `BF_DAMAGESOURCE` (dsda `p_map.h:55`): the only radius-attack flag
/// bit the reference's `A_RadiusDamage` passes (`p_enemy.c:3401`).
/// The doom-format pit consumes NO flag bits (the flag word is read
/// only in the hexen source-exemption and zdoom thrust arms, both
/// structurally dead here), so the port carries the constant at the
/// call and stores nothing.
const BF_DAMAGESOURCE: c_int = 0x01;

/// The explosion state of the in-flight mbf21 radius attack (dsda's
/// `static bomb_t bomb`, `p_map.c:2792` + `:2878-2884`): module-local
/// so the freeze-zone `bombspot` / `bombsource` / `bombdamage` words
/// keep serving the vanilla pit alone (the [`HEAL_RADIUS`] precedent
/// for parameterized module-local state).
static mut BOMB_SPOT: *mut mobj_t = std::ptr::null_mut();

/// The creature credited with the kill (may be null -- `A_RadiusDamage`
/// passes `actor->target`, `p_enemy.c:3401`).
static mut BOMB_SOURCE: *mut mobj_t = std::ptr::null_mut();

/// `bomb.damage`: the authored max damage (independent of the sweep
/// radius).
static mut BOMB_DAMAGE: c_int = 0;

/// `bomb.distance`: the authored blast radius in map units -- the
/// block-sweep extent (`:2880`) and the range cutoff (`:2902`), both
/// decoupled from the damage for the first time in mbf21.
static mut BOMB_DISTANCE: c_int = 0;

/// `P_SplashImmune` (dsda `p_map.c:2798-2803`): same non-default
/// splash group between the victim and the bomb spot -- the mbf21
/// deh-authored group columns (`MOBJ_EXT.splash_group`, engine slot
/// `SG_DEFAULT` = 0 when untouched).
///
/// # Safety
///
/// Both arguments must be live `mobj_t`s.
unsafe fn splash_immune(target: *mut mobj_t, spot: *mut mobj_t) -> bool
{
    let target_group = MOBJ_EXT[(*target).mobjtype as usize].splash_group;
    let spot_group = MOBJ_EXT[(*spot).mobjtype as usize].splash_group;

    target_group != 0 && target_group == spot_group
}

/// `P_SplashDamage` (dsda `p_map.c:2805-2817`, the "[XA] independent
/// damage/distance calculation", Eternity's formula): the vanilla
/// linear falloff exactly when damage equals distance (every
/// vanilla-shaped explosion, where the two args were one), else the
/// proportional form with the +1 floor-lift. Callers only reach the
/// proportional arm with `dist < bomb.distance` (the range cutoff,
/// `:2902`), so the divisor is never zero there -- the reference's
/// division is total on every reachable input.
///
/// # Safety
///
/// [`BOMB_DAMAGE`] / [`BOMB_DISTANCE`] must be set by
/// [`radius_attack_mbf21`].
unsafe fn splash_damage(dist: c_int) -> c_int
{
    if BOMB_DAMAGE == BOMB_DISTANCE
    {
        BOMB_DAMAGE - dist
    }
    else
    {
        BOMB_DAMAGE.wrapping_mul(BOMB_DISTANCE - dist) / BOMB_DISTANCE + 1
    }
}

/// The mbf21 radius-attack victim probe (dsda `PIT_RadiusAttack`,
/// `p_map.c:2819-2905`), doom-format core: the heretic/hexen/zdoom
/// arms (the raven source exemption, the 2*distance z gate, the
/// splash-thrust) are dead in this tree -- no Raven tier, no zdoom map
/// format (the batch-1 dead-arm posture). The mbf21 arms port
/// verbatim: the `MF_BOUNCES` join on the shootable test (`:2829`),
/// the splash-group immunity, the flags2 immunity arm with its
/// bouncer-cyborg special case (`:2849-2861`), the independent
/// distance cutoff, and the two-form splash damage.
///
/// # Safety
///
/// `thing` must be a live `mobj_t`; the [`BOMB_SPOT`] family of
/// statics must be set by [`radius_attack_mbf21`]; the blockmap
/// globals must be initialised.
unsafe extern "C" fn pit_mbf21_radius_attack(thing: *mut c_void) -> c_uint
{
    let thing = thing as *mut mobj_t;

    // killough 8/20/98 (`:2826-2829`): bouncers take splash damage
    // even though they are not shootable.
    if ((*thing).flags & (MF_SHOOTABLE | MF_BOUNCES)) == 0 { return 1; }

    if splash_immune(thing, BOMB_SPOT) { return 1; }

    // The immunity arm (`:2849-2861`). A BOUNCING bomb spot swaps the
    // whole ladder for the cyborg-vs-cyborg rule (killough 8/10/98:
    // grenades hurt everyone unless fired BY a cyborg); otherwise the
    // mbf21 flags2 gate -- a NORADIUSDMG or BOSS victim is immune
    // unless the SPOT carries FORCERADIUSDMG.
    // ! The reference derefs `bomb.source->type` unchecked in the
    // bouncer arm (`:2853`) -- `A_RadiusDamage` passes `actor->target`
    // as the source, and a target-less actor makes that null there
    // (C UB). The port reads the null as "not both cyborgs": the
    // immunity does not apply, every non-null source behaves
    // bit-exactly.
    let immune =
        if (*BOMB_SPOT).flags & MF_BOUNCES != 0
        {
            !BOMB_SOURCE.is_null() &&
                (*thing).mobjtype == crate::doom::info::MT_CYBORG &&
                (*BOMB_SOURCE).mobjtype == crate::doom::info::MT_CYBORG
        }
        else
        {
            ((*thing).flags2 & (MF2_NORADIUSDMG | MF2_BOSS)) != 0 &&
                ((*BOMB_SPOT).flags2 & MF2_FORCERADIUSDMG) == 0
        };

    if immune { return 1; }

    // Chebyshev xy distance, minus the victim radius, in map units
    // (`:2869-2882` -- the zdoom 3D arm is dead here).
    let dx = ((*thing).x - (*BOMB_SPOT).x).wrapping_abs();
    let dy = ((*thing).y - (*BOMB_SPOT).y).wrapping_abs();
    let mut dist = if dx > dy { dx } else { dy };
    dist -= (*thing).radius;
    if dist < 0 { dist = 0; }
    dist >>= FRACBITS;

    if dist >= BOMB_DISTANCE { return 1; }

    if P_CheckSight(thing, BOMB_SPOT) != 0
    {
        // must be in direct path (`:2908`)
        let damage = splash_damage(dist);

        P_DamageMobj(thing, BOMB_SPOT, BOMB_SOURCE, damage);
    }

    1
}

/// dsda's 5-parameter `P_RadiusAttack` (`p_map.c:2942-2976`), doom-
/// format core: the sweep extent comes from `distance` (decoupled from
/// the damage for the first time in mbf21), the per-victim ladder is
/// [`pit_mbf21_radius_attack`]. The `flags` parameter is consumed by no
/// doom-format arm (see [`BF_DAMAGESOURCE`]); `P_GetSafeBlockX/Y`
/// (`p_maputl.c:1136-1148`) reduce to the plain shift -- their
/// `comperr(comperr_blockmap)` wrap arm has no engine surface here.
/// The zdoom destructible sweep after the loop is dead (no zdoom map
/// format).
///
/// # Safety
///
/// `spot` must be a live `mobj_t` (`source` may be null); the blockmap
/// globals must be initialised; single-threaded sim only (the
/// [`BOMB_SPOT`] static family).
unsafe fn radius_attack_mbf21(spot: *mut mobj_t, source: *mut mobj_t, damage: c_int, distance: c_int)
{
    // dsda's `dist = (distance+MAXRADIUS)<<FRACBITS` (`:2948`): the
    // DISTANCE arg drives the sweep extent where the vanilla 3-param
    // attack used the damage.
    // ! Deh-authored ints are unbounded, so every arithmetic touched by
    // them wraps explicitly (`wrapping_*`, matching gcc's release-wrap
    // bit-for-bit at the extremes where debug builds would panic) --
    // the policy for the whole attack triple: the sweep extent, the
    // splash product, the damage ladders and the melee range below.
    let dist = distance.wrapping_add(MAXRADIUS) << FRACBITS;
    let yh = (*spot).y.wrapping_add(dist).wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;
    let yl = (*spot).y.wrapping_sub(dist).wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;
    let xh = (*spot).x.wrapping_add(dist).wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;
    let xl = (*spot).x.wrapping_sub(dist).wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;

    BOMB_SPOT = spot;
    // The heretic pod arm (`:2887-2892`) is dead: no Raven tier.
    BOMB_SOURCE = source;
    BOMB_DAMAGE = damage;
    BOMB_DISTANCE = distance;

    for y in yl..=yh
    {
        for x in xl..=xh
        {
            if P_BlockThingsIterator(
                x,
                y,
                Some(
                core::mem::transmute::<
                unsafe extern "C" fn(*mut c_void) -> c_uint,
                unsafe extern "C" fn(*mut CffiMobj) -> c_uint,
                >(pit_mbf21_radius_attack)
                )
                ) == 0
            {
                return;
            }
        }
    }
}

/// `A_RadiusDamage` (dsda `p_enemy.c:3397-3403`), the parameterized
/// A_Explode: hands the actor and its target to the mbf21 radius
/// attack with `args[0]` damage, `args[1]` radius (map units) and the
/// `BF_DAMAGESOURCE` flag (whose bits no doom-format arm reads -- see
/// [`BF_DAMAGESOURCE`]). The reference's `!actor->state` guard carries
/// over verbatim.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state` (the target may be
/// null); the blockmap globals must be initialised.
#[doc(alias = "A_RadiusDamage")]
#[export_name = "A_RadiusDamage"]
pub unsafe extern "C" fn action_radius_damage(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).state.is_null() { return; }

    let args = state_args(actor);

    radius_attack_mbf21(actor, (*actor).target, args[0] as c_int, args[1] as c_int);
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use super::*;

    use super::super::test_support::{arm_args, boot_spawn_engine_once, mobj, place_subsector, World};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::info::{MT_CYBORG, MT_POSSESSED, MT_TROOP, S_VILE_HEAL1, MobjInfo, states};

    /// `A_RadiusDamage`'s arg pass-through and the mbf21 pit arms: the
    /// independent damage/radius pair picks BOTH splash-damage forms
    /// (vanilla linear at damage == distance, proportional +1
    /// otherwise), the flags2 immunity gates on the per-thing word
    /// (NORADIUSDMG / BOSS victims, the spot's FORCERADIUSDMG
    /// override), the splash-group immunity reads the `MOBJ_EXT`
    /// columns, a bouncer victim takes splash without MF_SHOOTABLE,
    /// and a zero radius reaches nothing.
    #[test]
    fn radius_damage_passes_args_and_honors_the_pit_arms()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            // The vanilla linear form at damage == distance == 80: the
            // victim 48 map units east with radius 16 takes 80 - 32.
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 240 * FRACUNIT;
            (*victim).y = 192 * FRACUNIT;
            (*victim).health = 1000;
            (*victim).radius = 16 * FRACUNIT;
            (*((*victim).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(victim, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, victim);
            arm_args(spot, S_VILE_HEAL1, [80, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000 - (80 - 32), "the linear falloff");

            // The proportional form at damage 60, radius 80 (decoupled
            // args): 60 * (80 - 32) / 80 + 1 = 37.
            (*victim).health = 1000;
            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000 - (60 * (80 - 32) / 80 + 1), "the independent form");

            // The flags2 immunity: NORADIUSDMG on the victim -> nothing
            // (its fabricated flags2 starts at 0, so this isolates the
            // word itself); the spot's FORCERADIUSDMG pierces it.
            (*victim).health = 1000;
            (*victim).flags2 = MF2_NORADIUSDMG;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the NORADIUSDMG victim is immune");

            (*spot).flags2 = MF2_FORCERADIUSDMG;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000 - (60 * (80 - 32) / 80 + 1), "FORCE pierces the immunity");
            (*spot).flags2 = 0;
            (*victim).flags2 = 0;

            // The BOSS bit is the same gate's other half.
            (*victim).health = 1000;
            (*victim).flags2 = MF2_BOSS;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the BOSS victim is immune");
            (*victim).flags2 = 0;

            // The splash-group immunity (p_map.c:2798-2803): the spot
            // and the victim share a patched non-default group -> the
            // group-mate is spared while a default-group thing beside
            // it takes the splash.
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 5;
            (*spot).mobjtype = MT_TROOP;
            (*victim).mobjtype = MT_TROOP;
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the same splash group is immune");

            let outsider = mobj();
            (*outsider).flags = MF_SHOOTABLE;
            (*outsider).x = 240 * FRACUNIT;
            (*outsider).y = 192 * FRACUNIT;
            (*outsider).health = 1000;
            (*outsider).radius = 16 * FRACUNIT;
            (*outsider).mobjtype = MT_POSSESSED;
            (*((*outsider).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(outsider, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, outsider);
            action_radius_damage(spot);
            assert_eq!(
                (*outsider).health,
                1000 - (60 * (80 - 32) / 80 + 1),
                "the default-group thing beside it takes the splash"
            );
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 0;
            (*spot).mobjtype = 0;
            (*victim).mobjtype = 0;

            // A bouncer victim passes the pit's shootable test without
            // MF_SHOOTABLE (killough 8/20/98, p_map.c:2826-2829) -- but
            // the landed `P_DamageMobj` still refuses it: its first-line
            // gate is the vanilla `MF_SHOOTABLE`-only shape, while dsda
            // widened it to `MF_SHOOTABLE | MF_BOUNCES` (killough
            // 8/31/98, p_inter.c:1229-1230). That widening is a
            // p_inter-surface change outside this pointer's scope, so
            // the pin stays truthful to the current tree: the pit
            // selects, the damage entry refuses.
            (*victim).flags = MF_BOUNCES;
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the pit selects; the landed P_DamageMobj refuses");
            (*victim).flags = MF_SHOOTABLE;

            // Zero radius reaches nothing (the cutoff `dist >= 0`).
            arm_args(spot, S_VILE_HEAL1, [60, 0, 0, 0, 0, 0, 0, 0]);
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "a zero radius is inert");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let spot = mobj();
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).health = 1000;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());
            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000, "below the tier: no splash");
        }

        let _ = &mut world;
    }

    /// The seeded-default proof for the radius pit (the C3-T3d-B
    /// substrate): REAL spawns carry dsda's per-type flags2 end state,
    /// so a spawned Cyberdemon (NORADIUSDMG in its seed, `global.c:292`)
    /// shrugs off the blast while a spawned trooper beside it takes the
    /// proportional splash -- no fabricated flags needed. The
    /// bouncer-cyborg special case rides the same spawn path: a
    /// BOUNCING spot fired by a cyborg spares cyborg victims
    /// (killough 8/10/98, `p_map.c:2849-2853`).
    #[test]
    fn radius_damage_reads_the_seeded_flags2_defaults()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        // The spawns draw lastlook + tic jitter -- snapshot the cursors.
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let onfloorz: c_int = i32::MIN;

            // The damaged victims roll their pain states on real info
            // rows, and a real painsound id would walk the audio
            // listener path (players[0].mo is null in the fabricated
            // world) -- silence the two rows for the test and put them
            // back after (the shared-table save/restore shape).
            let troop_row = std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_TROOP as usize]);
            let cybie_row = std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_CYBORG as usize]);
            let troop_painsound = (*troop_row).painsound;
            let cybie_painsound = (*cybie_row).painsound;
            let troop_painchance = (*troop_row).painchance;
            let cybie_painchance = (*cybie_row).painchance;
            (*troop_row).painsound = crate::doom::sounds::Sfx::None;
            (*cybie_row).painsound = crate::doom::sounds::Sfx::None;
            // No pain states at all: a pain-state dispatch walks the
            // real state actions (the cyberdemon's run state carries
            // A_Hoof), and the audio listener path is not initialized
            // in the fabricated world.
            (*troop_row).painchance = 0;
            (*cybie_row).painchance = 0;

            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            // Both victims 48 map units east, on the floor.
            let cybie = crate::doom::p_mobj::P_SpawnMobj(240 * FRACUNIT, 192 * FRACUNIT, onfloorz, MT_CYBORG);
            let troop = crate::doom::p_mobj::P_SpawnMobj(240 * FRACUNIT, 192 * FRACUNIT, onfloorz, MT_TROOP);

            assert_eq!(
                (*cybie).flags2 & MF2_NORADIUSDMG,
                MF2_NORADIUSDMG,
                "the spawn seeded dsda's cyborg flags2"
            );

            // Take both victims out of their spawn states: the damage
            // path wakes a hurt monster that still stands in its
            // spawnstate by switching it to the seestate, and the
            // landed set_mobj_state dispatches the new state's action
            // immediately -- the cyberdemon's run state carries A_Hoof,
            // whose sound walks the uninitialized audio listener. The
            // S_NULL slot is a benign no-action target; the pointer
            // only has to differ from the spawnstate for the wake-up
            // arm to stay off.
            (*cybie).state = std::ptr::addr_of!(crate::doom::info::states[0]) as *mut crate::doom::p_telept::state_t;
            (*troop).state = std::ptr::addr_of!(crate::doom::info::states[0]) as *mut crate::doom::p_telept::state_t;

            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            // The expected splash for each victim, from its own radius:
            // Chebyshev 48 map units minus the radius, in map units.
            let cybie_health = (*cybie).health;
            let troop_health = (*troop).health;
            let troop_dist = 48 - ((*troop).radius >> FRACBITS);
            let troop_damage = 60 * (80 - troop_dist) / 80 + 1;

            action_radius_damage(spot);

            assert_eq!((*cybie).health, cybie_health, "the seeded NORADIUSDMG cyborg is immune");
            assert_eq!(
                (*troop).health,
                troop_health - troop_damage,
                "the trooper beside it takes the proportional splash"
            );

            // The bouncer-cyborg arm: a bouncing spot fired by a cyborg
            // spares cyborg victims even non-NORADIUSDMG ones (clear
            // the per-thing word to prove the arm, not the seed).
            (*spot).flags |= MF_BOUNCES;
            let shooter = mobj();
            (*shooter).mobjtype = MT_CYBORG;
            (*spot).target = shooter;
            (*cybie).flags2 = 0;
            action_radius_damage(spot);
            assert_eq!((*cybie).health, cybie_health, "the bouncer-cyborg rule spares the victim");

            // A non-cyborg source lifts the special case: the victim's
            // flags2 word is still zero, so the splash lands.
            let cybie_dist = 48 - ((*cybie).radius >> FRACBITS);
            let cybie_damage = 60 * (80 - cybie_dist) / 80 + 1;
            (*shooter).mobjtype = MT_TROOP;
            action_radius_damage(spot);
            assert_eq!(
                (*cybie).health,
                cybie_health - cybie_damage,
                "a non-cyborg source pierces the bouncer special case"
            );

            // Put the shared info rows back.
            (*troop_row).painsound = troop_painsound;
            (*cybie_row).painsound = cybie_painsound;
            (*troop_row).painchance = troop_painchance;
            (*cybie_row).painchance = cybie_painchance;
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }
}
