//! A_MonsterBulletAttack / A_MonsterMeleeAttack: the parameterized
//! monster hitscan and melee bodies drawing dsda's dedicated
//! `pr_mbf21` class, plus `P_CheckRange` (MBF's melee gate) -- the
//! `pr_mbf21` owners split out of the mbf21 campaign module (F10
//! per-mechanism anatomy).

use std::ffi::c_void;

use std::os::raw::c_int;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::deh::mbf21::MOBJ_EXT;

use crate::doom::info::{MF_FRIEND, MobjInfo};

use crate::doom::m_fixed::{fixed_t, FRACUNIT};

use crate::doom::m_random::{
    P_Random_class, P_RandomHitscanAngle, P_RandomHitscanSlope, PrClass,
};

use crate::doom::p_inter::P_DamageMobj;

use crate::doom::p_map::{P_AimLineAttack, P_LineAttack};

use crate::doom::p_maputl::P_AproxDistance;

use crate::doom::p_sight::P_CheckSight;

use crate::doom::p_telept::mobj_t;

use crate::doom::s_sound::S_StartSound;


use super::super::consts::CffiMobj;

use super::state_args;

//* --- Batch 4, rows 2-4: the attack triple ----------------------------------
//* `A_MonsterBulletAttack` / `A_MonsterMeleeAttack` / `A_RadiusDamage`
//* (dsda `p_enemy.c:3326-3403`, spec.md:271-320), plus the two leaf
//* helpers the reference reaches that this tree lacks: `P_CheckRange`
//* (`p_enemy.c:150-172`), and the doom-format core of dsda's
//* 5-parameter radius attack (`p_map.c:2798-2977`) ported
//* module-locally -- the freeze-zone `p_map/radius.rs` stays untouched.
/// `MISSILERANGE` (dsda `p_map.h:42`): the fixed hitscan reach both
/// attack bodies pass.
const MISSILERANGE: fixed_t = 32 * 64 * FRACUNIT;

/// `MELEERANGE` (dsda `p_map.h:41`): the melee default behind the
/// zero range arg (the same value the `MOBJ_EXT` meleerange column
/// seeds, `deh/mbf21.rs`).
const MELEERANGE: fixed_t = 64 * FRACUNIT;

/// `P_CheckRange` (dsda `p_enemy.c:150-172`, MBF's melee gate): the
/// caller's target exists, is not a same-team friend (the killough
/// 7/18/98 friendly-monster rule), is within `range` by the approximate
/// xy distance, and is visible. The `raven` disjunct (`:166-171`) is
/// dead here -- no Raven tier, so the z-overlap check never runs (the
/// batch-1 dead-arm posture), exactly like the reference at
/// `raven == false`.
///
/// # Safety
///
/// `actor` must be a live `mobj_t` with a valid (or null) `target`;
/// both things' `subsector`s must be valid for the sight call.
unsafe fn check_range(actor: *mut mobj_t, range: fixed_t) -> bool
{
    let pl = (*actor).target;

    if pl.is_null() { return false; }

    if ((*actor).flags & (*pl).flags) & MF_FRIEND != 0 { return false; }

    if P_AproxDistance((*pl).x - (*actor).x, (*pl).y - (*actor).y) >= range { return false; }

    P_CheckSight(actor, pl) != 0
}

/// `A_MonsterBulletAttack` (dsda `p_enemy.c:3326-3353`), the
/// parameterized monster bullet attack: faces the target, plays the
/// actor's attack sound, aims once down the view line, then fires
/// `args[2]` hitscans, each with its own damage roll and spread pair.
/// Args: `args[0]`/`args[1]` = h/v spread (fixed degrees),
/// `args[2]` = bullet count (default 1), `args[3]`/`args[4]` = the
/// damage NdM ladder (defaults 3d5, `d_deh.c:1517` -- Doom's own
/// monster damage, spec.md:296-298).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target`, `info`
/// and `state`; the map data must be initialised (the hitscan runs the
/// full traversal).
#[doc(alias = "A_MonsterBulletAttack")]
#[export_name = "A_MonsterBulletAttack"]
pub unsafe extern "C" fn action_monster_bullet_attack(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let hspread    = args[0] as c_int;
    let vspread    = args[1] as c_int;
    let numbullets = args[2] as c_int;
    let damagebase = args[3] as c_int;
    let damagemod  = args[4] as c_int;

    super::super::attacks::action_face_target(actor);
    // The reference's S_StartMobjSound wrapper lands on our single
    // sound entry; a `Sfx::None` id (0) drops before any origin deref
    // (the heal-test precedent).
    S_StartSound(actor as *mut c_void, (*((*actor).info as *mut MobjInfo)).attacksound as c_int);

    let aimslope = P_AimLineAttack(actor as *mut CffiMobj, (*actor).angle, MISSILERANGE);

    // ! The reference's `% damagemod` is a division by zero for a
    // patch-authored 0 (`p_enemy.c:3345` -- SIGFPE there, no defined
    // behavior to preserve). The port refuses the attack after the
    // reference's observable prefix (face, sound, aim) and documents:
    // every in-range modulus behaves bit-exactly.
    if damagemod == 0 { return; }

    for _ in 0..numbullets
    {
        // The per-bullet draw ladder, dsda's exact order and classes
        // (`:3345-3347`): one `P_Random(pr_mbf21)` for the damage roll,
        // then TWO draws through `P_RandomHitscanAngle` and TWO more
        // through `P_RandomHitscanSlope` (which re-calls the angle
        // helper, `m_random.c:189-191`) -- five `PrClass::Mbf21` draws
        // per bullet.
        let damage =
            (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);
        // `(int)actor->angle + int` in the reference (`:3346`): gcc's
        // wrapping int add, converted back to `angle_t` at the
        // `P_LineAttack` call -- the same bits through the i32
        // round trip.
        let angle = ((*actor).angle as c_int)
            .wrapping_add(P_RandomHitscanAngle(PrClass::Mbf21, hspread)) as u32;
        let slope = aimslope + P_RandomHitscanSlope(PrClass::Mbf21, vspread);

        P_LineAttack(actor as *mut CffiMobj, angle, MISSILERANGE, slope, damage);
    }
}

/// `A_MonsterMeleeAttack` (dsda `p_enemy.c:3363-3389`), the
/// parameterized monster melee: the NdM damage ladder (defaults 3d8,
/// `d_deh.c:1518`), a hit sound, and the MBF-style melee gate with the
/// target-radius range adjustment. Args: `args[0]`/`args[1]` =
/// damage base/modulus (defaults 3/8), `args[2]` = hit sound,
/// `args[3]` = range (fixed; 0 = the actor's `meleerange` property --
/// the mbf21 deh-authored column, `MOBJ_EXT.meleerange`).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target`, `info`,
/// `state` and `mobjtype`; the target's `info` must be valid when
/// non-null.
#[doc(alias = "A_MonsterMeleeAttack")]
#[export_name = "A_MonsterMeleeAttack"]
pub unsafe extern "C" fn action_monster_melee_attack(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let damagebase = args[0] as c_int;
    let damagemod  = args[1] as c_int;
    let hitsound   = args[2] as c_int;
    let mut range  = args[3] as c_int;

    // The zero range arg means the actor's meleerange property
    // (`:3374-3376`) -- the mbf21 deh column, what dsda's
    // `actor->info->meleerange` reads.
    if range == 0 { range = MOBJ_EXT[(*actor).mobjtype as usize].meleerange; }

    // The target-radius adjustment (`:3378`) -- wrapping like every
    // deh-authored arithmetic here (the `// !` policy on the sweep).
    range = range.wrapping_add(
        (*((*(*actor).target).info as *mut MobjInfo)).radius.wrapping_sub(20 * FRACUNIT),
    );

    super::super::attacks::action_face_target(actor);

    if !check_range(actor, range as fixed_t) { return; }

    S_StartSound(actor as *mut c_void, hitsound);

    // ! Same `% damagemod == 0` refusal as the bullet twin
    // (`p_enemy.c:3383`): the reference SIGFPEs; the port stops after
    // the observable prefix (face, range gate, sound).
    if damagemod == 0 { return; }

    let damage = (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);

    P_DamageMobj((*actor).target, actor, actor, damage);
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::test_support::{arm_args, boot_spawn_engine_once, mobj, place_subsector, World};

    use super::super::action_radius_damage;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MF_SHOOTABLE, S_VILE_HEAL1, states};

    /// The attack pair's DEFAULTS, pinned from the post-pass INTO the
    /// behavior (d_deh.c:3440-3443 against the d_deh.c:1517-1518 rows):
    /// a bullet patch that sets only the spreads carries {0,0,1,3,5}
    /// into STATE_EXT (the vanilla monster 3d5 damage ladder), a bare
    /// melee frame takes the full {3,8} pair -- and the default bullet
    /// count of ONE is observable in the body's draw count. Rows 2-3
    /// resolve tier-blind at apply time now (the last actor rows).
    #[test]
    fn attack_row_defaults_flow_through_the_pass_into_behavior()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        // Model fresh frames: the process-global states may carry a
        // sibling test's leftover action.
        unsafe
        {
            std::ptr::addr_of_mut!(states[6].action).write(None);
            std::ptr::addr_of_mut!(states[7].action).write(None);
        }

        let patch = "\
Frame 6\n\
Args1 = 45\n\
Args2 = 45\n\
\n\
Frame 7\n\
\n\
[CODEPTR]\n\
FRAME 6 = A_MonsterBulletAttack\n\
FRAME 7 = A_MonsterMeleeAttack\n";
        let doc = crate::doom::deh::parse_document("defaults-landed", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Both rows resolved at apply time (tier-blind, like a
            // vanilla pointer).
            for (slot, row, body) in [
                (6usize, 2usize, action_monster_bullet_attack as unsafe extern "C" fn(*mut mobj_t)),
                (7, 3, action_monster_melee_attack as unsafe extern "C" fn(*mut mobj_t))
            ]
            {
                let resolved = crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action;
                assert!(
                    std::ptr::fn_addr_eq(crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action.unwrap(), body),
                    "row {row} carries the landed body"
                );
                assert!(
                    std::ptr::fn_addr_eq(
                        std::ptr::addr_of!(states[slot].action).read().unwrap(),
                        resolved.unwrap()
                    ),
                    "FRAME {slot} resolved to its landed body"
                );
            }

            // The bullet row: patch spreads + the {1, 3, 5} defaults.
            assert_eq!(STATE_EXT[6].args[0], 45, "the patched hspread");
            assert_eq!(STATE_EXT[6].args[1], 45, "the patched vspread");
            assert_eq!(STATE_EXT[6].args[2], 1, "numbullets default");
            assert_eq!(STATE_EXT[6].args[3], 3, "damagebase default (3d5)");
            assert_eq!(STATE_EXT[6].args[4], 5, "damagedice default");

            // The melee row: the bare frame takes the whole {3, 8} pair.
            assert_eq!(STATE_EXT[7].args[0], 3, "melee damagebase default");
            assert_eq!(STATE_EXT[7].args[1], 8, "melee damagedice default");
            assert_eq!(STATE_EXT[7].args[2], 0, "no hit sound by default");
            assert_eq!(STATE_EXT[7].args[3], 0, "range 0 -> the actor's meleerange");

            // The default numbullets = 1 is observable in the void:
            // exactly FIVE pr_mbf21 draws for the single bullet (the
            // damage roll + two spread pairs, `p_enemy.c:3345-3347`).
            // The target only has to be non-null (the reference's own
            // guard); it stays unlinked, so the shots vanish into the
            // void with no side draws.
            let actor = mobj();
            let void_target = mobj();
            (*void_target).flags = MF_SHOOTABLE;
            (*actor).target = void_target;
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            crate::doom::m_random::boom::reseed();
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 5, "one default bullet, five draws");
        }

        let _ = &mut world;
    }

    //* --- Batch 4, rows 2-4: the attack triple -------------------------------
    /// The deterministic `pr_mbf21` draw replica behind the attack pins.
    /// `reseed()` seeds every class from Boom's compiled-in default
    /// rngseed (`boom m_random.c:71` = 1993) via `s = rngseed*2+1`, one
    /// `*= 69069` step per class in frozen order; slot 49 is
    /// `pr_all_in_one`, the collapse bucket every non-`pr_misc` class
    /// shares at `demo_insurance == 0` (the World latches no demo), and
    /// each draw returns `(seed >> 20) & 255` then advances
    /// `seed = seed*1664525 + 221297 + slot*2` (`boom m_random.c:95-102`).
    struct Mbf21Replica
    {
        cursor: u32
    }

    impl Mbf21Replica
    {
        /// The class cursor after a fresh `reseed()`.
        fn after_reseed() -> Mbf21Replica
        {
            let mut cursor: u32 = 1993u32.wrapping_mul(2).wrapping_add(1);

            for _ in 0..=49 { cursor = cursor.wrapping_mul(69069); }

            Mbf21Replica { cursor }
        }

        /// One draw, exactly the landed `draw()` arithmetic.
        fn draw(&mut self) -> c_int
        {
            let v = ((self.cursor >> 20) & 255) as c_int;

            self.cursor = self.cursor.wrapping_mul(1664525).wrapping_add(221297).wrapping_add(49 * 2);

            v
        }
    }

    /// The bullet attack's draw ladder (dsda `p_enemy.c:3345-3347`),
    /// pinned by count in the void: exactly FIVE `PrClass::Mbf21` draws
    /// per bullet (one damage roll, two in the hspread pair, two in the
    /// vspread pair), zero below the tier, zero without a target, zero
    /// for a zero count, and the `% damagemod == 0` refusal stops after
    /// the RNG-free prefix (face, sound, aim).
    #[test]
    fn monster_bullet_attack_draw_ladder_and_guards()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).target = target;
            // 2 bullets, wide spreads: ten draws total.
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 10, "two bullets, five draws each");

            // Zero count: no draws at all.
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 0, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "a zero bullet count never draws");

            // Null target: the reference's own guard, before any draw.
            (*actor).target = std::ptr::null_mut();
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "null target: no draws");

            // The damagemod-0 refusal: the face/sound/aim prefix is
            // RNG-free, so the stop is total.
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "damagemod 0: no draws");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "below the tier: no draws");
        }

        let _ = &mut world;
    }

    /// The bullet attack's damage ladder, EXACT: with zero spreads one
    /// hitscan lands on the linked fat target, and the health drop is
    /// `(v1 % 5 + 1) * 3` -- the replica's first draw, through the
    /// dsda defaults {1, 3, 5} (d_deh.c:1517).
    #[test]
    fn monster_bullet_attack_damage_is_the_replica_ladder()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).x = 320 * FRACUNIT; // two cells east of the actor
            (*target).y = 192 * FRACUNIT; // dead east: the aim is level
            (*target).health = 1000;
            (*target).radius = 32 * FRACUNIT;
            (*target).height = 56 * FRACUNIT;
            (*((*target).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            world.link_thing(2, 1, target);
            (*actor).target = target;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            // Zero spreads: the ray stands on the aim slope and hits.
            arm_args(actor, S_VILE_HEAL1, [0, 0, 1, 3, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 5 + 1) * 3;

            action_monster_bullet_attack(actor);

            assert_eq!(
                (*target).health,
                1000 - expected,
                "the health drop is the replica's 3d5 roll"
            );
        }

        let _ = &mut world;
    }

    /// The melee attack (dsda `p_enemy.c:3363-3389`): the {3,8} ladder
    /// lands `(v % 8 + 1) * 3` on the in-range target (`P_CheckRange`
    /// with the target-radius adjustment and the MBF friend gate), the
    /// out-of-range and same-team arms refuse before any draw, and the
    /// zero range arg reads the actor's `MOBJ_EXT` meleerange column.
    #[test]
    fn monster_melee_attack_ladder_gates_and_range()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*target).x = 224 * FRACUNIT; // 32 map units east: inside 64
            (*target).y = 192 * FRACUNIT;
            (*target).health = 100;
            (*((*target).info as *mut MobjInfo)).radius = 20 * FRACUNIT;
            (*((*target).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            (*actor).target = target;
            // The {3,8} ladder; zero sound, zero range -> the actor's
            // meleerange column (MELEERANGE 64, adjusted +20 -20).
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 8 + 1) * 3;

            action_monster_melee_attack(actor);

            assert_eq!(
                (*target).health,
                100 - expected,
                "the health drop is the replica's 3d8 roll"
            );

            // Out of range: the P_CheckRange gate refuses before the
            // draw (the face itself is RNG-free without MF_SHADOW).
            (*target).x = 492 * FRACUNIT;
            (*actor).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*target).health, 100 - expected, "the far target is untouched");
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "the range gate stops before the roll");

            // Back in range, but the same-team friend gate (MBF's
            // killough 7/18/98 rule, p_enemy.c:157-158) refuses too.
            (*target).x = 224 * FRACUNIT;
            (*actor).flags = MF_FRIEND;
            (*target).flags = MF_SHOOTABLE | MF_FRIEND;
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*target).health, 100 - expected, "the friend target is untouched");
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "the friend gate stops before the roll");
            (*actor).flags = 0;
            (*target).flags = MF_SHOOTABLE;

            // The damagemod-0 refusal: gate passes, sound drops, no roll.
            arm_args(actor, S_VILE_HEAL1, [3, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "damagemod 0: no roll");

            // Null target: the reference's own guard.
            (*actor).target = std::ptr::null_mut();
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "null target: no roll");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).health = 100;
            (*actor).target = target;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);

            action_monster_melee_attack(actor);

            assert_eq!((*target).health, 100, "below the tier: no damage");
        }

        let _ = &mut world;
    }

    /// The hspread/vspread PAIR ORDER, observed geometrically (fix-round
    /// 1 rider): with the reseeded chain the bullet's pairs are
    /// (v2,v3) = (10,193) for the angle and (v4,v5) = (98,219) for the
    /// slope, so an hspread of 2 degrees deviates the ray laterally by
    /// ~1.4 degrees (inside the 8-unit target radius at 256 map units)
    /// while a vspread of 30 degrees would throw the angle pair's
    /// 30*183/255 = 21.4-degree lateral swing far outside it. A body
    /// that swapped the two pairs would feed 30 degrees to the ANGLE
    /// (a clean miss) and 2 degrees to the SLOPE (level hit) -- the
    /// health outcome flips, so this pin fails under any swap.
    #[test]
    fn monster_bullet_attack_spread_pairs_are_not_swapped()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*target).x = 448 * FRACUNIT; // 256 map units due east
            (*target).y = 192 * FRACUNIT;
            (*target).health = 1000;
            (*target).radius = 8 * FRACUNIT; // thin: 1.4 degrees still lands
            (*target).height = 200 * FRACUNIT; // tall: the slope window is wide
            (*((*target).info as *mut MobjInfo)).mass = 100;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            world.link_thing(3, 1, target);
            (*actor).target = target;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [2 * FRACUNIT as i64, 30 * FRACUNIT as i64, 1, 3, 5, 0, 0, 0]
            );

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let _v1 = replica.draw();
            let v2 = replica.draw();
            let v3 = replica.draw();
            let v4 = replica.draw();
            let v5 = replica.draw();

            // The chain precondition, self-checked: the wide angle pair
            // belongs to hspread, the wide slope pair to vspread.
            assert_eq!(v2 - v3, -183, "the angle pair's spread bytes");
            assert_eq!(v4 - v5, -121, "the slope pair's spread bytes");

            action_monster_bullet_attack(actor);

            assert_eq!(
                (*target).health,
                1000 - (36 % 5 + 1) * 3,
                "the level-slope shot lands; a swapped pair would miss"
            );
        }

        let _ = &mut world;
    }

    /// Hostile deh-authored ints wrap like gcc instead of panicking in
    /// debug builds (fix-round 1): an `A_RadiusDamage` with damage
    /// 2^30 drives the sweep extent and the proportional splash product
    /// through their wrapping ops -- the product of 2^30 and 48 is 0
    /// mod 2^32, so the victim takes exactly the +1 floor; a bullet
    /// with damagebase 2^30 leaves `la_damage` at the wrapped ladder
    /// value (2 * 2^30 truncated to `i32::MIN`); and a melee target
    /// whose info radius is `i32::MAX` wraps the range adjustment
    /// negative, where the `P_CheckRange` gate refuses without a roll.
    #[test]
    fn hostile_int_args_wrap_like_gcc()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            // The radius leg: damage 2^30, radius 80.
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 240 * FRACUNIT;
            (*victim).y = 192 * FRACUNIT;
            (*victim).health = 1000;
            (*victim).radius = 16 * FRACUNIT;
            (*((*victim).info as *mut MobjInfo)).mass = 100;
            place_subsector(victim, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, victim);
            arm_args(spot, S_VILE_HEAL1, [1073741824, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!(
                (*victim).health,
                999,
                "2^30 * 48 wraps to 0 mod 2^32: the splash is the +1 floor"
            );

            // The bullet leg: damagebase 2^30 into the void. The
            // replica's first draw is 36, so the ladder is
            // (36 % 5 + 1) * 2^30, truncated to i32::MIN.
            let actor = mobj();
            let void_target = mobj();
            (*void_target).flags = MF_SHOOTABLE;
            (*actor).target = void_target;
            arm_args(actor, S_VILE_HEAL1, [0, 0, 1, 1073741824, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 5 + 1).wrapping_mul(1073741824);

            action_monster_bullet_attack(actor);

            // Copy the scratchpad out of the mutable static before the
            // comparison (the assert_eq! reference is what clippy
            // flags).
            let la_damage = crate::doom::p_map::la_damage;
            assert_eq!(
                la_damage,
                expected,
                "the ladder wrapped at the multiply, dsda's truncation"
            );

            // The melee leg: an i32::MAX target radius wraps the range
            // adjustment negative and the gate refuses before the roll.
            let meleer = mobj();
            let far = mobj();
            (*far).flags = MF_SHOOTABLE;
            (*far).x = 224 * FRACUNIT;
            (*far).y = 192 * FRACUNIT;
            (*far).health = 1000;
            (*((*far).info as *mut MobjInfo)).radius = 2147483647;
            (*((*far).info as *mut MobjInfo)).mass = 100;
            (*meleer).x = 192 * FRACUNIT;
            (*meleer).y = 192 * FRACUNIT;
            (*meleer).target = far;
            place_subsector(meleer, world._subsector_box.as_mut_ptr());
            place_subsector(far, world._subsector_box.as_mut_ptr());
            arm_args(meleer, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(meleer);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*far).health, 1000, "the wrapped range is refused");
            assert_eq!(
                after.wrapping_sub(before) & 0xff,
                0,
                "the gate stops before the roll"
            );
        }

        let _ = &mut world;
    }
}
