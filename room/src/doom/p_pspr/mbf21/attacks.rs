//! A_WeaponBulletAttack / A_WeaponMeleeAttack: the parameterized
//! player hitscan (the auto-aim probe plus the spread-pair draws)
//! and melee (the NdM ladder, the berserk multiplier, the
//! friend-preferring two-probe aim) -- the player-half twins of the
//! monster attack pair, split out of the mbf21 weapon campaign
//! module (F10 per-mechanism anatomy).
//!
//! ## The masked bulletslope (fix round 1; shared-spot adoption T4b-ii)
//!
//! The bullet attack aims through [`bullet_slope_masked_mbf21`], the
//! masked twin of the tree's vanilla `weapons::P_BulletSlope`: dsda's
//! own `P_BulletSlope` is ONE shared spot called with
//! `dsda_PlayerAimBad(mo, mo->angle, &aim, mbf_features ? MF_FRIEND :
//! 0)` (`p_pspr.c:1023`), so at every mbf-feature tier its aim is the
//! friend-masked cone ladder plus killough 8/2/98's mask-free second
//! pass. T4b-ii adopted the shared spot at the mbf21 tier: the native
//! fire path's `weapons::P_BulletSlope` dispatches to this twin through
//! `queries::mbf21_masked_fire_aim()` (the whole native fire path gets
//! the masked aim, exactly like the reference), and the twin is
//! `pub(crate)` for it. Note: dsda gates the mask at `mbf_features`;
//! this tree adopts at mbf21 so the landed lower tiers stay byte-frozen
//! (the MBF-tier adoption is F2-M4's ledger, not this one).

use std::ffi::c_void;

use std::os::raw::c_int;

use crate::doom::c_ffi::mobj_t as CffiMobj;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::d_player::{PlayerT, PspdefT};



use crate::doom::info::MF_FRIEND;

use crate::doom::m_fixed::{FRACBITS, FRACUNIT};

use crate::doom::p_pspr::state::pw_strength;

use crate::doom::m_random::{
    P_Random_class, P_RandomHitscanAngle, P_RandomHitscanSlope, PrClass,
};

use crate::doom::p_map::{aim_line_attack_masked, linetarget, P_AimLineAttack, P_LineAttack};

use crate::doom::p_pspr::state::{bulletslope, MISSILERANGE};

use crate::doom::p_telept::mobj_t;

use crate::doom::r_main::R_PointToAngle2;

use crate::doom::s_sound::S_StartSound;

use super::{state_args, weapon_pointer_context_ok};

/// dsda's `P_BulletSlope` (`p_pspr.c:1019-1026`) as the mbf-feature
/// tiers run it: one call to `dsda_PlayerAimBad(mo, mo->angle, &aim,
/// mbf_features ? MF_FRIEND : 0)` (`:1023`) -- the vanilla three-cone
/// ladder under the friend target mask, then killough 8/2/98's
/// mask-free second pass (the `dsda_PlayerAimBad` do-while,
/// `dsda/aim.c:102-121`) -- with the ladder's
/// slope written into the SHARED `bulletslope` static, exactly the
/// reference's data flow (the body reads the static back, `:1301`).
/// The raven/heretic fallback arms of `dsda_PlayerAimBad` are dead
/// here; a ladder that finds nothing leaves `bulletslope` at the last
/// probe's zero return, like the reference.
///
/// This is the masked TWIN of the tree's vanilla
/// `weapons::P_BulletSlope` (three-parameter aim, no mask, no second
/// pass). T4b-ii wired the shared spot: the vanilla entry dispatches
/// here at the mbf21 tier (`queries::mbf21_masked_fire_aim`), so the
/// twin is `pub(crate)` for `weapons.rs` -- see the module doc.
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an initialised `mobj_t`;
/// map data must be initialised (the ladder runs the full traversal).
pub(crate) unsafe fn bullet_slope_masked_mbf21(mo: *mut mobj_t)
{
    let mut angle = (*mo).angle;
    // The mask rides `mbf_features` (dsda `p_pspr.c:1023`: `mbf_features
    // ? MF_FRIEND : 0`) -- this helper is P_BulletSlope's ONE shared
    // route at EVERY tier, not just mbf21; below Mbf the mask is 0 and
    // the do-while degenerates to the vanilla cone.
    let mut mask = if crate::doom::compat::queries::mbf_friends()
    {
        MF_FRIEND
    }
    else
    {
        0
    };

    loop
    {
        // One full vanilla cone ladder under the current mask
        // (`dsda_PlayerAimBad`'s probes, `aim.c:104-116`); each probe
        // writes the shared static.
        bulletslope = aim_line_attack_masked(mo as *mut CffiMobj, angle, 16 * 64 * FRACUNIT, mask);

        if linetarget.is_null()
        {
            angle = angle.wrapping_add(1 << 26);
            bulletslope =
                aim_line_attack_masked(mo as *mut CffiMobj, angle, 16 * 64 * FRACUNIT, mask);
        }

        if linetarget.is_null()
        {
            angle = angle.wrapping_sub(2 << 26);
            bulletslope =
                aim_line_attack_masked(mo as *mut CffiMobj, angle, 16 * 64 * FRACUNIT, mask);
        }

        // ! NO reset arm: the `if (!linetarget) { aim->angle = angle;
        // aim->slope = 0; }` re-center lives only in `dsda_PlayerAim`
        // (`aim.c:79-82`), which `P_BulletSlope` never calls -- the
        // shared spot routes through the reset-arm-free
        // `dsda_PlayerAimBad` (`aim.c:90-123`, its only miss arm the
        // dead heretic one, `:118-119`). A fully missed pass therefore
        // leaves the probe angle WALKED OFF (net start - 1<<26), and
        // the killough retry below re-runs the whole ladder from that
        // walked angle. dsda's own commit `962cf9719` ("Fix
        // dsda_PlayerAim desync") moved `P_BulletSlope` onto
        // `dsda_PlayerAimBad` precisely because the reset arm desyncs
        // MBF demos.

        // killough 8/2/98 (`dsda_PlayerAimBad`'s do-while, `aim.c:121`):
        // repeat once, mask-free, when the masked pass still found
        // nothing.
        if mask == 0 || !linetarget.is_null() { break; }

        mask = 0;
    }
}

/// `A_WeaponBulletAttack` (dsda `p_pspr.c:1279-1305`), the
/// parameterized player bullet attack: auto-aims once
/// ([`bullet_slope_masked_mbf21`], the friend-masked ladder with the
/// mask-free second pass, writing the shared `bulletslope`), then
/// fires `args[2]` hitscans, each with its own damage roll and spread
/// pair. Args: `args[0]`/`args[1]` = h/v spread (fixed degrees),
/// `args[2]` = bullet count (default 1), `args[3]`/`args[4]` = the
/// damage NdM ladder (defaults 5d3 -- Doom's own weapon damage,
/// `developer_spec.md` `A_WeaponBulletAttack`; intentionally different
/// from the monsters' 3d5). No ammo consumed, no flash, no sound.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT` whose `mo` field points to a valid `mobj_t`; `psp` must
/// point at a psprite whose `state` points into `info::states`; the
/// map data must be initialised (the hitscans run the full
/// traversal).
#[doc(alias = "A_WeaponBulletAttack")]
#[export_name = "A_WeaponBulletAttack"]
pub unsafe extern "C" fn action_weapon_bullet_attack(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);
    let hspread    = args[0] as c_int;
    let vspread    = args[1] as c_int;
    let numbullets = args[2] as c_int;
    let damagebase = args[3] as c_int;
    let damagemod  = args[4] as c_int;

    let mo = (*player).mo as *mut mobj_t;

    // The masked P_BulletSlope (p_pspr.c:1295 at the mbf tiers): the
    // ladder writes the shared `bulletslope`, the loop reads it back.
    bullet_slope_masked_mbf21(mo);

    // ! The reference's `% damagemod` is a division by zero for a
    // patch-authored 0 (`p_pspr.c:1299` -- SIGFPE there, no defined
    // behavior to preserve). The port refuses the attack after the
    // reference's observable prefix (the auto-aim probe) and
    // documents: every in-range modulus behaves bit-exactly (the
    // actor twin's refusal, at the same point in the prefix).
    if damagemod == 0 { return; }

    for _ in 0..numbullets
    {
        // The per-bullet draw ladder, dsda's exact order and class
        // (`p_pspr.c:1299-1301`): one `P_Random(pr_mbf21)` for the
        // damage roll, then TWO draws through `P_RandomHitscanAngle`
        // and TWO more through `P_RandomHitscanSlope` (which re-calls
        // the angle helper) -- five `PrClass::Mbf21` draws per bullet.
        let damage =
            (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);
        // `(int)player->mo->angle + int` in the reference
        // (`p_pspr.c:1300`): gcc's wrapping int add, converted back to
        // `angle_t` at the `P_LineAttack` call -- the same bits
        // through the i32 round trip.
        let angle = ((*mo).angle as c_int)
            .wrapping_add(P_RandomHitscanAngle(PrClass::Mbf21, hspread)) as u32;
        let slope = bulletslope + P_RandomHitscanSlope(PrClass::Mbf21, vspread);

        P_LineAttack(mo as *mut CffiMobj, angle, MISSILERANGE, slope, damage);
    }
}

/// `A_WeaponMeleeAttack` (dsda `p_pspr.c:1316-1364`), the
/// parameterized player melee: the NdM damage ladder (defaults 2d10,
/// `d_deh.c:1534`), the berserk multiplier, the vanilla "slight
/// randomization" spread pair, the friend-preferring two-probe aim,
/// and the hit tail (sound + face the target). Args: `args[0]` /
/// `args[1]` = damage base/modulus (defaults 2/10), `args[2]` =
/// berserk multiplier (fixed; default 1.0), `args[3]` = hit sound,
/// `args[4]` = range (fixed; 0 = the player mobj's `meleerange`
/// property -- the mbf21 deh column, `MOBJ_EXT`).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT` whose `mo` field points to a valid `mobj_t` with valid
/// `info`; `psp` must point at a psprite whose `state` points into
/// `info::states`; the map data must be initialised.
#[doc(alias = "A_WeaponMeleeAttack")]
#[export_name = "A_WeaponMeleeAttack"]
pub unsafe extern "C" fn action_weapon_melee_attack(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);
    let damagebase = args[0] as c_int;
    let damagemod  = args[1] as c_int;
    let zerkfactor = args[2] as c_int;
    let hitsound   = args[3] as c_int;
    let mut range  = args[4] as c_int;

    let mo = (*player).mo as *mut mobj_t;

    // The zero range arg means the player mobj's meleerange property
    // (`p_pspr.c:1333-1334`) -- the mbf21 deh column, what dsda's
    // `player->mo->info->meleerange` reads.
    if range == 0
    {
        range = crate::doom::deh::mbf21::MOBJ_EXT[(*mo).mobjtype as usize].meleerange;
    }

    // ! Same `% damagemod == 0` refusal as every attack twin
    // (`p_pspr.c:1336`): the reference SIGFPEs; the port stops before
    // the roll, with no observable prefix lost (nothing observable
    // runs before it in the reference body).
    if damagemod == 0 { return; }

    let mut damage =
        (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);

    if (*player).powers[pw_strength] != 0
    {
        // The berserk multiplier (`p_pspr.c:1338`, fixed point):
        // `(damage * zerkfactor) >> FRACBITS`. Deh-authored ints are
        // unbounded, so the product wraps explicitly (the T3d
        // hardening policy -- matching gcc's release wrap at the
        // extremes where debug builds would panic); the shift then
        // truncates like the reference's `>> 16`.
        damage = damage.wrapping_mul(zerkfactor) >> FRACBITS;
    }

    // Slight randomization; weird vanillaism here (p_pspr.c:1341-1344):
    // `(t - P_Random(pr_mbf21)) << 18`, both draws `pr_mbf21`. The
    // byte-sized draws make the subtraction overflow-free; the
    // `<< 18` discards high bits exactly like gcc's int shift.
    let mut angle = (*mo).angle;

    let t = P_Random_class(PrClass::Mbf21);
    angle = angle.wrapping_add(((t - P_Random_class(PrClass::Mbf21)) << 18) as u32);

    // Make autoaim prefer enemies (p_pspr.c:1347-1349): the
    // friend-masked probe first, then the mask-free vanilla probe --
    // the 4-parameter `P_AimLineAttack` pair the reference calls.
    let mut slope = aim_line_attack_masked(mo as *mut CffiMobj, angle, range, MF_FRIEND);

    if linetarget.is_null()
    {
        slope = P_AimLineAttack(mo as *mut CffiMobj, angle, range);
    }

    // Attack, dammit (p_pspr.c:1352)!
    P_LineAttack(mo as *mut CffiMobj, angle, range, slope, damage);

    // Missed? Ah, welp (p_pspr.c:1355-1356).
    if linetarget.is_null() { return; }

    // Un-missed (p_pspr.c:1359): the arg sound on the attacker.
    S_StartSound(mo as *mut c_void, hitsound);

    // Turn to face target (p_pspr.c:1362).
    (*mo).angle = R_PointToAngle2((*mo).x, (*mo).y, (*linetarget).x, (*linetarget).y);

    // `R_SmoothPlaying_Reset(player)` (p_pspr.c:1363) is dsda's
    // uncapped-view smoothing hook (smooth.c) -- a RENDER-side view
    // concern with no core surface in this tree (the shell owns view
    // interpolation), structurally dead like the reference's own
    // raven arms.
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use super::*;

    use super::super::test_support::{
        aim_psp_at, arm_args, boot_spawn_engine_once, latch_insured, mobj, player_of,
        restore_rng_words, Replica, World,
    };

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MF_SHOOTABLE, MT_PLAYER, S_CHAIN1, MobjInfo, states};

    use crate::doom::m_fixed::{FixedDiv, FRACBITS, FRACUNIT as FU};

    use crate::doom::p_pspr::state::{bulletslope, pw_strength};

    use crate::doom::tables::{finesine, finetangent, ANG45, ANG90, ANGLETOFINESHIFT as A2FS};

    use crate::doom::p_pspr::weapons::P_BulletSlope;

    /// A_WeaponBulletAttack (p_pspr.c:1279-1305): the {0,0,1,5,3}
    /// default row flows through the full patch path into exactly ONE
    /// bullet's five draws (the count pin), and the row resolves
    /// tier-blind at apply time.
    #[test]
    fn weapon_bullet_attack_default_row_flows_into_one_bullet()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        // Model fresh frames: the process-global states may carry a
        // sibling test's leftover action.
        unsafe { std::ptr::addr_of_mut!(states[6].action).write(None); }

        let patch = "[CODEPTR]\nFRAME 6 = A_WeaponBulletAttack\n\nFrame 6\nArgs1 = 45\nArgs2 = 30\n";
        let doc = crate::doom::deh::parse_document("weapon-bullet", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Row 19 (A_WeaponBulletAttack) resolved tier-blind.
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[19];
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    std::mem::transmute::<
                        unsafe extern "C" fn(*mut PlayerT, *mut PspdefT),
                        unsafe extern "C" fn(),
                    >(row.weapon_action.unwrap())
                ),
                "FRAME 6 resolved to the A_WeaponBulletAttack body"
            );
            // The patched spreads + the {1, 5, 3} defaults.
            assert_eq!(STATE_EXT[6].args[0], 45, "the patched hspread");
            assert_eq!(STATE_EXT[6].args[1], 30, "the patched vspread");
            assert_eq!(STATE_EXT[6].args[2], 1, "numbullets default");
            assert_eq!(STATE_EXT[6].args[3], 5, "damagebase default (5d3)");
            assert_eq!(STATE_EXT[6].args[4], 3, "damagedice default");

            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            let mut psp: PspdefT = std::mem::zeroed();
            aim_psp_at(&mut psp as *mut PspdefT, 6);

            // Shots into the void: the unlinked world gives every
            // probe an empty traversal, so the only class draws are
            // the bullet's five.
            let rng_saved = latch_insured(1993);

            let before = crate::doom::m_random::rndindex;
            action_weapon_bullet_attack(player, &mut psp);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 5, "one default bullet, five draws");

            restore_rng_words(rng_saved);
        }
    }

    /// The bullet spread PAIR-SWAP discriminator: the victim's shoot
    /// window is TIGHT (8 units tall at 150 units), so the fired slope
    /// decides hit vs miss. With `bulletslope` aimed at the victim
    /// (the aim mid, -13980), the CORRECT vspread of 8 fixed degrees
    /// lands the shot ABOVE the window (miss) exactly when the replica
    /// slope is large-positive, while the SWAPPED assignment (h<->v,
    /// 2 degrees) would land INSIDE the window (hit) -- asserted via
    /// the replica model below. A body that swaps its args (or either
    /// spread pair's draw order feeding the helpers) flips the outcome;
    /// the zero-damage result is coupled to a firing proof by the
    /// five-draw count assert.
    ///
    /// Fix round 1: the seed search also pins the HORIZONTAL-pair
    /// draws (d2/d3) -- the fired ray must stay inside the victim's
    /// lateral cone (the `finesine` ray-vs-radius bound at 150 units,
    /// 16-unit radius, both pairings' spreads) so the flip is carried
    /// by the vertical slope alone and cannot go seed-fragile through
    /// a lateral miss. The shooter and victim sit mid-cell-row
    /// (y = 160, off the row boundary) so both lateral deviations
    /// still cross the victim's blockmap cell.
    #[test]
    fn weapon_bullet_attack_spread_pairs_are_order_discriminated()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        // The reference ladder's expectation pieces, replica-fed:
        // fixed_to_angle (dsda tables.h:113-117) and the slope table
        // read (m_random.c:187-200, the landed helper's exact arms),
        // computed OFF the live RNG.
        let fixed_to_angle = |a: c_int| -> i64
        {
            ((a as i64 as u64).wrapping_mul((ANG45 / 45) as u64) >> 16) as i64
        };
        let hitscan_angle = |spread: c_int, t1: c_int, t2: c_int| -> i64
        {
            let spread_bam = fixed_to_angle(spread.abs());

            spread_bam * i64::from(t1.wrapping_sub(t2)) / 255
        };
        let hitscan_slope = |spread: c_int, t1: c_int, t2: c_int| -> c_int
        {
            let spread_bam = fixed_to_angle(spread.abs());
            let angle = (spread_bam * i64::from(t1.wrapping_sub(t2)) / 255) as c_int;

            if angle > ANG90 as c_int { finetangent[0] }
            else if angle.wrapping_neg() > ANG90 as c_int { finetangent[4095] }
            else
            {
                let index = ((ANG90 as c_int).wrapping_sub(angle) >> A2FS) as usize;

                finetangent[index.min(4095)]
            }
        };
        // The lateral cone: the engine's own ray-vs-radius idiom
        // (`FixedMul(dist, finesine[angle >> A2FS]) <= radius`); the
        // 150-unit ray must still cross the 16-unit victim for BOTH
        // pairings' angle draws.
        let lateral_inside = |angle_bam: i64| -> bool
        {
            let index = (angle_bam.unsigned_abs() >> A2FS) as usize;

            ((i64::from(150 * FU) * i64::from(finesine[index.min(2048)])) >> 16) <= i64::from(16 * FU)
        };

        // Geometry: shooter at (0, 160) facing east, shootz 36; victim
        // at (150, 160), 8 tall, z 0. Shoot window (FixedDiv
        // truncations carried): top = (8 - 36)/150 = -12231, bottom =
        // (0 - 36)/150 = -15729; the aim mid (bulletslope) = -13980.
        const HSPREAD: c_int = 2 * FU;
        const VSPREAD: c_int = 8 * FU;
        const BULLETSLOPE: c_int = -13980;
        const WINDOW_TOP: c_int = -12231;
        const WINDOW_BOTTOM: c_int = -15729;

        // Scan seeds until the CORRECT pairing misses above the window
        // while the SWAPPED pairing would land inside it, BOTH
        // pairings' h-pair angles riding inside the lateral cone.
        let mut seed = 1993u32;

        let expect_slope = loop
        {
            let mut replica = Replica::after_reseed(seed, 63);
            let _d1 = replica.draw();
            let d2 = replica.draw();
            let d3 = replica.draw();
            let d4 = replica.draw();
            let d5 = replica.draw();

            let correct = BULLETSLOPE + hitscan_slope(VSPREAD, d4, d5);
            let swapped = BULLETSLOPE + hitscan_slope(HSPREAD, d4, d5);

            let lateral =
                lateral_inside(hitscan_angle(HSPREAD, d2, d3))
                && lateral_inside(hitscan_angle(VSPREAD, d2, d3));

            if correct > WINDOW_TOP
                && swapped < WINDOW_TOP
                && swapped > WINDOW_BOTTOM
                && lateral
            {
                break correct;
            }

            seed += 1;
        };

        let rng_saved = unsafe { latch_insured(seed) };

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).x = 0;
            (*mo).y = 160 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;

            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 150 * FU;
            (*victim).y = 160 * FU;
            (*victim).z = 0;
            (*victim).height = 8 * FU;
            (*victim).radius = 16 * FU;
            (*victim).health = 1000;
            (*victim).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(1, 1, victim);

            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(
                &mut psp as *mut PspdefT,
                S_CHAIN1,
                [i64::from(HSPREAD), i64::from(VSPREAD), 1, 5, 3, 0, 0, 0]
            );

            let before = crate::doom::m_random::rndindex;
            action_weapon_bullet_attack(player, &mut psp);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 5, "the body fired one bullet");

            assert_eq!(
                (*victim).health,
                1000,
                "the correct h/v pairing missed above the window (slope {expect_slope})"
            );

            restore_rng_words(rng_saved);
        }
    }

    /// The bullet aim is the MASKED ladder (fix round 1; dsda
    /// `p_pspr.c:1023`, `dsda_PlayerAimBad(mo, mo->angle, &aim,
    /// mbf_features ? MF_FRIEND : 0)` plus the mask-free second pass,
    /// `dsda/aim.c:102-121`): a FRIENDLY monster in the aim cone is
    /// skipped as an aim (the killough triple-AND mask arm needs the
    /// shooter friendly too, `p_map.c:2282`), so `bulletslope` rides
    /// the shootable thing BEHIND it and the fired bullet clears the
    /// friend -- the elevated rear target gives the fired slope
    /// headroom over the friend's hit window. The tree's unmasked
    /// vanilla `weapons::P_BulletSlope` ladders onto the friend
    /// instead (the pre-fix shape), and the test proves the
    /// discriminator both ways: the body's `bulletslope` is the back
    /// thing's mid-window slope, the back thing takes the replica
    /// damage, the friend is untouched, and the unmasked ladder re-run
    /// on the same world aims INTO the friend's hit window.
    #[test]
    fn weapon_bullet_attack_aim_skips_a_friend_for_the_thing_behind()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).x = 0;
            (*mo).y = 160 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;
            // The killough aim-mask arm is a three-way AND (target &
            // shooter & mask): the shooter carries MF_FRIEND so the
            // friend in the cone is actually skipped.
            (*mo).flags = MF_FRIEND;

            // Friend dead ahead at 100 units (z 0, top 56); shootz 36.
            let friend = mobj();
            (*friend).flags = MF_SHOOTABLE | MF_FRIEND;
            (*friend).x = 100 * FU;
            (*friend).y = 160 * FU;
            (*friend).z = 0;
            (*friend).height = 56 * FU;
            (*friend).radius = 16 * FU;
            (*friend).health = 1000;
            (*((*friend).info as *mut MobjInfo)).mass = 1000;
            (*friend).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 1, friend);

            // Shootable thing BEHIND, elevated (z 100, top 156): the
            // masked aim rides its mid-window slope, which clears the
            // friend's top pitch yet lands inside the back thing's own
            // window (the hit is asserted through the health below).
            let behind = mobj();
            (*behind).flags = MF_SHOOTABLE;
            (*behind).x = 300 * FU;
            (*behind).y = 160 * FU;
            (*behind).z = 100 * FU;
            (*behind).height = 56 * FU;
            (*behind).radius = 16 * FU;
            (*behind).health = 1000;
            (*((*behind).info as *mut MobjInfo)).mass = 1000;
            (*behind).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(2, 1, behind);

            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [0, 0, 1, 5, 3, 0, 0, 0]);

            // The aim-slope expectation runs the ladder's exact winning
            // probe (masked, angle 0) BEFORE the body -- draw-free,
            // against the identical world state (the projectile e2e's
            // pattern; the intercept fracs are projections along the
            // trace ray, so the constant is evaluated, never
            // hand-written).
            let expect_slope =
                aim_line_attack_masked(mo as *mut CffiMobj, 0, 16 * 64 * FRACUNIT, MF_FRIEND);

            // The friend's pitch window (FixedDiv truncations carried):
            // top = (56 - 36)/100 = 13107, bottom = (0 - 36)/100 =
            // -23592. The masked slope must clear the top for the
            // bullets to pass the friend.
            let friend_top = FixedDiv((56 - 36) * FU, 100 * FU);
            let friend_bottom = FixedDiv((0 - 36) * FU, 100 * FU);

            assert!(
                expect_slope > friend_top,
                "the masked aim rides the back thing (slope {expect_slope} > top {friend_top})"
            );

            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, 63);
            let damage_expect = (replica.draw() % 3 + 1).wrapping_mul(5);

            action_weapon_bullet_attack(player, &mut psp);

            assert_eq!(
                std::ptr::addr_of!(bulletslope).read(),
                expect_slope,
                "the body aimed through the masked ladder"
            );
            assert_eq!(
                (*behind).health,
                1000 - damage_expect,
                "the bullet passed the friend into the back thing"
            );
            assert_eq!((*friend).health, 1000, "the friendly monster was not the aim");

            // The unmasked vanilla probe on the SAME world aims the
            // friend instead: its mid-window slope sits inside the
            // friend's hit window [bottom, top] (the 100-based
            // constants are NARROWER than the probed window -- the
            // projection tilt only widens it -- so the membership claim
            // is conservative), and strictly below the masked slope.
            // T4b-ii adopted the shared spot at the tier
            // (`queries::mbf21_masked_fire_aim`): `P_BulletSlope` now
            // dispatches to the masked twin, so the shared static reads
            // the masked ladder's slope -- the pre-adoption shape this
            // tail once pinned (`P_BulletSlope` == the unmasked probe)
            // is the thing the adoption removed, at the tier.
            let unmasked_probe = P_AimLineAttack(mo as *mut CffiMobj, 0, 16 * 64 * FRACUNIT);
            assert!(
                friend_bottom <= unmasked_probe && unmasked_probe <= friend_top,
                "the unmasked aim lands inside the friend's hit window"
            );
            assert!(
                unmasked_probe < expect_slope,
                "the unmasked probe rode the friend, not the back thing"
            );

            P_BulletSlope(mo);
            assert_eq!(
                std::ptr::addr_of!(bulletslope).read(),
                expect_slope,
                "the shared spot aims masked at the tier"
            );

            restore_rng_words(rng_saved);
        }
    }

    /// A_WeaponMeleeAttack (p_pspr.c:1316-1364): the {2,10,65536,0,0}
    /// default row via the full patch path; the hit tail (sound +
    /// face turn) on a connected victim with the replica damage.
    #[test]
    fn weapon_melee_attack_defaults_and_hit_tail()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe { std::ptr::addr_of_mut!(states[6].action).write(None); }

        let patch = "[CODEPTR]\nFRAME 6 = A_WeaponMeleeAttack\n";
        let doc = crate::doom::deh::parse_document("weapon-melee", patch.as_bytes());
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // The bare frame takes the whole {2, 10, 1.0} default row.
            assert_eq!(STATE_EXT[6].args[0], 2, "melee damagebase default");
            assert_eq!(STATE_EXT[6].args[1], 10, "melee damagedice default");
            assert_eq!(STATE_EXT[6].args[2], 65536, "zerkfactor default 1.0");
            assert_eq!(STATE_EXT[6].args[3], 0, "no hit sound by default");
            assert_eq!(STATE_EXT[6].args[4], 0, "range 0 -> the mobj's meleerange");

            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;
            (*mo).mobjtype = MT_PLAYER;

            // The victim stands at point-blank, connected (the zeroed
            // REJECT row leaves the pair visible).
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 40 * FU;
            (*victim).y = 0;
            (*victim).z = 0;
            (*victim).height = 56 * FU;
            (*victim).radius = 16 * FU;
            (*victim).health = 1000;
            (*((*victim).info as *mut MobjInfo)).mass = 1000;
            (*victim).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 0, victim);

            let mut psp: PspdefT = std::mem::zeroed();
            aim_psp_at(&mut psp as *mut PspdefT, 6);

            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, 63);

            // The expected damage: 2d10, zerk 1.0 -> the roll itself;
            // draws 2-3 are the unused spread pair.
            let damage_expect = (replica.draw() % 10 + 1).wrapping_mul(2);
            let _ = replica.draw();
            let _ = replica.draw();

            action_weapon_melee_attack(player, &mut psp);

            assert_eq!(
                (*victim).health,
                1000 - damage_expect,
                "the melee landed the replica damage"
            );
            assert_eq!(
                (*mo).angle,
                crate::doom::r_main::R_PointToAngle2((*mo).x, (*mo).y, (*victim).x, (*victim).y),
                "the attacker turned to face the victim"
            );

            restore_rng_words(rng_saved);
        }
    }

    /// The berserk multiplier (`p_pspr.c:1337-1338`): with
    /// `powers[pw_strength]` set the roll scales by the fixed-point
    /// `zerkfactor` (here 3.0 -> the product >> 16).
    #[test]
    fn weapon_melee_attack_berserk_scales_the_roll()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).angle = 0;
            (*mo).height = 56 * FU;
            (*mo).mobjtype = MT_PLAYER;
            (*player).powers[pw_strength] = 1;

            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 40 * FU;
            (*victim).y = 0;
            (*victim).z = 0;
            (*victim).height = 56 * FU;
            (*victim).radius = 16 * FU;
            (*victim).health = 1000;
            (*((*victim).info as *mut MobjInfo)).mass = 1000;
            (*victim).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 0, victim);

            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(
                &mut psp as *mut PspdefT,
                S_CHAIN1,
                [2, 10, i64::from(3 * FU), 0, 0, 0, 0, 0]
            );

            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, 63);

            let damage_expect =
                ((replica.draw() % 10 + 1).wrapping_mul(2).wrapping_mul(3 * FU)) >> FRACBITS;
            let _ = replica.draw();
            let _ = replica.draw();

            action_weapon_melee_attack(player, &mut psp);

            assert_eq!((*victim).health, 1000 - damage_expect, "the berserk roll scaled");

            restore_rng_words(rng_saved);
        }
    }

    /// A hostile-arg wrap (the T3d policy): an unbounded berserk
    /// zerkfactor whose product overflows the int lands at gcc's
    /// release wrap, not a panic -- the victim's health carries the
    /// wrapped damage exactly.
    #[test]
    fn weapon_melee_attack_hostile_zerkfactor_wraps()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).angle = 0;
            (*mo).height = 56 * FU;
            (*mo).mobjtype = MT_PLAYER;
            (*player).powers[pw_strength] = 1;

            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 40 * FU;
            (*victim).y = 0;
            (*victim).z = 0;
            (*victim).height = 56 * FU;
            (*victim).radius = 16 * FU;
            (*victim).health = 1000;
            (*((*victim).info as *mut MobjInfo)).mass = 1000;
            (*victim).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 0, victim);

            let mut psp: PspdefT = std::mem::zeroed();
            let zerk = i32::MAX / 2;
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [2, 10, i64::from(zerk), 0, 0, 0, 0, 0]);

            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, 63);

            let roll = (replica.draw() % 10 + 1).wrapping_mul(2);
            let damage_expect = roll.wrapping_mul(zerk) >> FRACBITS;
            let _ = replica.draw();
            let _ = replica.draw();

            action_weapon_melee_attack(player, &mut psp);

            assert_eq!(
                (*victim).health,
                1000 - damage_expect,
                "the wrapped product >> 16 landed exactly"
            );

            restore_rng_words(rng_saved);
        }
    }
}
