//! A_WeaponProjectile: the parameterized player missile spawn --
//! the masked `dsda_PlayerAim` ladder, the returning
//! `P_SpawnPlayerMissile` twin with dsda's bool-check-missile-spawn
//! tail, and the re-aim/pitch/offset body -- split out of the mbf21
//! weapon campaign module (F10 per-mechanism anatomy).

use std::ffi::c_void;

use std::os::raw::c_int;

use crate::doom::c_ffi::mobj_t as CffiMobj;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::d_player::{PlayerT, PspdefT};

use crate::doom::info::{MF_FRIEND, MobjInfo, NUMMOBJTYPES};

use crate::doom::m_fixed::{fixed_t, FixedMul, FRACUNIT};

use crate::doom::m_random::{P_Random_class, PrClass};

use crate::doom::p_map::{aim_line_attack_masked, linetarget, P_TryMove};

use crate::doom::p_mobj::dtmc::tics_jitter_clamp;

use crate::doom::p_mobj::{P_ExplodeMissile, P_SpawnMobj};

use crate::doom::p_telept::mobj_t;

use crate::doom::s_sound::S_StartSound;

use crate::doom::sounds::Sfx;

use crate::doom::tables::{finecosine, finesine, ANG90, ANGLETOFINESHIFT};

use super::{state_args, weapon_pointer_context_ok};

/// The mbf21 player-projectile spawn range (dsda `dsda/aim.c:76`, the
/// ladder both aims run): `16 * 64 * FRACUNIT`, the vanilla
/// `P_BulletSlope` reach.
const PLAYER_MISSILE_RANGE: fixed_t = 16 * 64 * FRACUNIT;

/// `dsda_PlayerAim` (dsda `dsda/aim.c:52-87`), free-aim off / raven
/// off -- the doom-format core: the vanilla three-cone ladder run with
/// the target mask, then (killough 8/2/98's
/// `while (target_mask && (target_mask = 0, !linetarget))`) a SECOND,
/// mask-free ladder when the masked pass still found nothing. Leaves
/// `linetarget` holding the final pass's aim (what
/// `A_WeaponProjectile`'s tracer arm reads) and returns
/// `(aim->angle, aim->slope)`. `aim->z_offset` is 0 (the raven arm is
/// dead here), so the spawn z stays the vanilla
/// `source->z + 4*8*FRACUNIT`.
///
/// # Safety
///
/// `source` must be a valid non-null player `mobj_t`; map data must be
/// initialised (the ladder runs the full traversal).
unsafe fn player_aim_mbf21(source: *mut mobj_t) -> (u32, fixed_t)
{
    let start_angle = (*source).angle;
    let mut angle = start_angle;
    let mut mask = MF_FRIEND;
    let mut slope: fixed_t;

    loop
    {
        // One full vanilla cone ladder under the current mask
        // (`aim.c:69-83`).
        slope = aim_line_attack_masked(source as *mut CffiMobj, angle, PLAYER_MISSILE_RANGE, mask);

        if linetarget.is_null()
        {
            angle = angle.wrapping_add(1 << 26);
            slope = aim_line_attack_masked(source as *mut CffiMobj, angle, PLAYER_MISSILE_RANGE, mask);
        }

        if linetarget.is_null()
        {
            angle = angle.wrapping_sub(2 << 26);
            slope = aim_line_attack_masked(source as *mut CffiMobj, angle, PLAYER_MISSILE_RANGE, mask);
        }

        if linetarget.is_null()
        {
            angle = start_angle;
            slope = 0;
        }

        // killough 8/2/98 (`aim.c:85`): repeat once, mask-free, when
        // the masked pass still found nothing.
        if mask == 0 || !linetarget.is_null() { break; }

        mask = 0;
    }

    (angle, slope)
}

/// `P_SpawnPlayerMissile` (dsda `p_mobj.c:2938-3016`), doom-format
/// core, as a RETURNING twin: this tree's vanilla
/// `P_SpawnPlayerMissile` (`p_mobj/spawn.rs`) runs the same spawn
/// ladder but no mask and no `mobj_t *` return, and its pinned C
/// export ABI must not move. The twin ports dsda's shape exactly: the
/// masked [`player_aim_mbf21`] ladder, the vanilla spawn z, the
/// seesound, `target`/angle/momentum, then dsda's bool-returning
/// `P_CheckMissileSpawn` tail (`p_mobj.c:2805-2826`: the tics jitter
/// draw, the half-step, killough 8/12/98's non-missile early TRUE --
/// the MBF grenade arm this tree's void-returning vanilla primitive
/// lacks -- and the `P_TryMove` explode arm whose FALSE produces the
/// NULL return `A_WeaponProjectile` refuses on).
///
/// # Safety
///
/// `source` must be a valid non-null player `mobj_t`; `type_` a valid
/// `mobjtype_t` index; the zone heap and map data must be initialised.
unsafe fn spawn_player_missile_mbf21(source: *mut mobj_t, type_: c_int) -> *mut mobj_t
{
    let (angle, slope) = player_aim_mbf21(source);

    let x = (*source).x;
    let y = (*source).y;
    let z = (*source).z + 4 * 8 * FRACUNIT;

    let th = P_SpawnMobj(x, y, z, type_);
    let info = (*th).info as *mut MobjInfo;

    if (*info).seesound != Sfx::None
    {
        S_StartSound(th as *mut c_void, (*info).seesound as c_int);
    }

    // A fresh spawn: both pointer slots start null, so the direct
    // store is the whole observable (the `p_enemy/mbf21/`
    // P_SetTarget note).
    (*th).target = source;
    (*th).angle = angle;

    let fine_idx = (angle >> ANGLETOFINESHIFT) as usize;

    (*th).momx = FixedMul((*info).speed, *finecosine.0.add(fine_idx));
    (*th).momy = FixedMul((*info).speed, finesine[fine_idx]);
    (*th).momz = FixedMul((*info).speed, slope);

    // dsda's bool-returning P_CheckMissileSpawn tail (p_mobj.c:2805-2826);
    // the heretic ultra-fast arm and the raven tic gate are dead here.
    (*th).tics = tics_jitter_clamp((*th).tics, P_Random_class(PrClass::Missile));
    (*th).x += (*th).momx >> 1;
    (*th).y += (*th).momy >> 1;
    (*th).z += (*th).momz >> 1;

    // killough 8/12/98: for non-missile objects (e.g. grenades) skip
    // the immediate-move probe (p_mobj.c:2823-2824) -- mbf21 is
    // mbf_features, so the arm is live under this pointer.
    if (*th).flags & crate::doom::info::MF_MISSILE == 0 { return th; }

    if P_TryMove(th as *mut CffiMobj, (*th).x, (*th).y) == 0
    {
        // Exploded immediately: the NULL return A_WeaponProjectile's
        // `if (!mo) return` arm refuses (p_pspr.c:1245-1246).
        P_ExplodeMissile(th);
        return std::ptr::null_mut();
    }

    th
}

/// `A_WeaponProjectile` (dsda `p_pspr.c:1227-1268`), the parameterized
/// player projectile: spawns the `args[0]` missile via the masked
/// player-spawn twin, re-aims it by `args[1]` degrees, tilts `momz`
/// by the `args[2]` finetangent pitch (the annex mandate quoted on the
/// module doc), offsets the spawn position by `args[3]` side-steps and
/// `args[4]` z steps, and sets the spawnee's `tracer` to the aim
/// ladder's `linetarget` (the player's autoaim target, the annex
/// `A_WeaponProjectile` notes). No ammo consumed, no flash, no sound
/// -- unlike the native attacks.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT` whose `mo` field points to a valid `mobj_t`; `psp` must
/// point at a psprite whose `state` points into `info::states`.
#[doc(alias = "A_WeaponProjectile")]
#[export_name = "A_WeaponProjectile"]
pub unsafe extern "C" fn action_weapon_projectile(player: *mut PlayerT, psp: *mut PspdefT)
{
    // The reference's guard order (p_pspr.c:1235): tier, state, then
    // the unset-type inert arm.
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);

    // The reference's own inert arm (p_pspr.c:1235): an UNSET (zero)
    // type arg never spawns.
    if args[0] == 0 { return; }

    // ! The type arg is the deh numbering (the TI translation is the
    // identity on this tree's fixed table) and the reference subtracts
    // the marker off with no range check (p_pspr.c:1238
    // `type = args[0] - 1` -- out-of-table is `mobjinfo[]` UB there).
    // This port refuses the spawn for anything outside the table;
    // every in-table value is bit-exact (the actor spawner's guard).
    let type_ = (args[0] - 1) as c_int;

    if !(0..NUMMOBJTYPES as c_int).contains(&type_) { return; }

    let angle       = args[1] as c_int;
    let pitch       = args[2] as c_int;
    let spawnofs_xy = args[3] as c_int;
    let spawnofs_z  = args[4] as c_int;

    let mo = spawn_player_missile_mbf21((*player).mo as *mut mobj_t, type_);

    // The reference's null arm (p_pspr.c:1245-1246) is LIVE here: the
    // twin returns null when the missile exploded immediately.
    if mo.is_null() { return; }

    // Adjust angle (p_pspr.c:1249-1252): re-aim, then recompute xy
    // momentum from the missile's own speed at the NEW angle.
    (*mo).angle = (*mo).angle.wrapping_add(crate::doom::p_enemy::mbf21::deg_to_bam(angle));

    let an = ((*mo).angle >> ANGLETOFINESHIFT) as usize;

    (*mo).momx = FixedMul((*((*mo).info as *mut MobjInfo)).speed, *finecosine.0.add(an));
    (*mo).momy = FixedMul((*((*mo).info as *mut MobjInfo)).speed, finesine[an]);

    // Adjust pitch (p_pspr.c:1256), approximated via the finetangent
    // table -- the annex mandate ("same method as autoaim").
    (*mo).momz += FixedMul((*((*mo).info as *mut MobjInfo)).speed,
        crate::doom::p_enemy::mbf21::deg_to_slope(pitch));

    // Adjust position (p_pspr.c:1259-1262): the xy offset steps
    // SIDEWAYS relative to the player's facing (angle - ANG90), the z
    // offset is plain units.
    let an = (((*((*player).mo as *mut mobj_t)).angle.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT) as usize;

    (*mo).x += FixedMul(spawnofs_xy, *finecosine.0.add(an));
    (*mo).y += FixedMul(spawnofs_xy, finesine[an]);
    (*mo).z += spawnofs_z;

    // Set tracer to the player's autoaim target (p_pspr.c:1267): the
    // aim ladder's last `linetarget`. The reference routes the store
    // through `P_SetTarget` (a refcount bookkeeping wrapper this tree
    // does not carry) -- a fresh spawn's tracer slot is null, so the
    // store IS the whole observable (the actor-spawner note).
    (*mo).tracer = linetarget as *mut mobj_t;
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::test_support::{arm_args, boot_spawn_engine_once, mobj, player_of, World};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MF_FRIEND, MF_SHOOTABLE, MT_ROCKET, S_CHAIN1, states};

    use crate::doom::m_fixed::FRACUNIT as FU;

    use crate::doom::tables::{finecosine, finesine, ANG45, ANG90, ANGLETOFINESHIFT as A2FS};

    /// Finds the freshest spawned rocket owned by `owner` (the
    /// thinker ring scan).
    unsafe fn find_rocket(owner: *mut mobj_t) -> *mut mobj_t
    {
        let mut th = crate::doom::p_tick::thinkercap.next;

        while !std::ptr::eq(th, std::ptr::addr_of!(crate::doom::p_tick::thinkercap))
        {
            let mo = th as *mut mobj_t;

            if (*mo).mobjtype == MT_ROCKET && (*mo).target == owner { return mo; }

            th = (*th).next;
        }

        std::ptr::null_mut()
    }

    /// A_WeaponProjectile end-to-end (p_pspr.c:1227-1268): the TI
    /// marker row resolves through the full patch path, and the body
    /// spawns the aimed missile with the re-aimed angle, the sideways
    /// offset, the z offset and the autoaim tracer; an out-of-table
    /// type arg refuses.
    #[test]
    fn weapon_projectile_end_to_end_with_the_ti_row()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe { std::ptr::addr_of_mut!(states[6].action).write(None); }

        // The type arg is the deh numbering (1-based); the post-pass
        // TI translation is the identity on this tree's fixed table.
        let patch = format!(
            "[CODEPTR]\nFRAME 6 = A_WeaponProjectile\n\nFrame 6\nArgs1 = {}\nArgs2 = {}\n",
            MT_ROCKET + 1,
            45 * FU
        );
        let doc = crate::doom::deh::parse_document("weapon-projectile", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[18];
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    std::mem::transmute::<
                        unsafe extern "C" fn(*mut PlayerT, *mut PspdefT),
                        unsafe extern "C" fn(),
                    >(row.weapon_action.unwrap())
                ),
                "FRAME 6 resolved to the A_WeaponProjectile body"
            );
            assert_eq!(STATE_EXT[6].args[0], i64::from(MT_ROCKET) + 1, "the TI identity");
            assert_eq!(STATE_EXT[6].args[1], i64::from(45 * FU), "the patched angle");
            assert_eq!(STATE_EXT[6].args[2], 0, "the pitch row default");

            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            // Face EAST; the autoaim target sits straight ahead.
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;

            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).x = 400 * FU;
            (*target).y = 0;
            (*target).z = 0;
            (*target).height = 56 * FU;
            (*target).radius = 16 * FU;
            (*target).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(3, 0, target);

            let mut psp: PspdefT = std::mem::zeroed();
            // Numeric re-arm: pitch 0, xy offset +8 units, z offset
            // +4 units.
            arm_args(
                &mut psp as *mut PspdefT,
                6,
                [
                    i64::from(MT_ROCKET) + 1,
                    i64::from(45 * FU),
                    0,
                    i64::from(8 * FU),
                    i64::from(4 * FU),
                    0, 0, 0
                ]
            );

            // The aim-slope expectation runs the ladder's exact winning
            // probe (masked, angle 0) BEFORE the body -- draw-free, and
            // against the identical world state (the spawned rocket
            // would otherwise sit in the swept path).
            let aim_slope = aim_line_attack_masked(mo as *mut CffiMobj, 0, PLAYER_MISSILE_RANGE, MF_FRIEND);

            // The spawned rocket's info IS the live mobjinfo row
            // (sfx_rlaunc seesound); the harness has no sound listener
            // (players[0].mo is null), so rig the row silent for the
            // call and restore after.
            let saved_seesound = std::ptr::addr_of!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound).read();
            std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound)
                .write(Sfx::None);

            action_weapon_projectile(player, &mut psp);

            std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound)
                .write(saved_seesound);

            let rocket = find_rocket(mo);
            assert!(!rocket.is_null(), "the projectile spawned");

            assert_eq!((*rocket).mobjtype, MT_ROCKET, "the TI row selected the rocket");
            assert_eq!((*rocket).tracer, target, "the tracer took the autoaim target");
            assert_eq!((*rocket).target, mo, "the player owns the missile");

            // The angle: spawn aim (the first cone probe hit straight
            // ahead, so the raw 0) re-aimed by 45 degrees -- the
            // division form ((45 << 16) / 360 in BAM), the actor
            // batch's deg_to_bam pin.
            assert_eq!((*rocket).angle, ANG45, "the 45-degree re-aim (the division form)");

            // The z momentum carries the aim slope PLUS the pitch
            // term -- and the table's DegToSlope(0) is the small
            // nonzero finetangent[ANG90 >> 19] = 25, not 0 (the
            // reference body adds it at pitch 0 too, p_pspr.c:1256).
            let speed = (*((*rocket).info as *mut MobjInfo)).speed;
            assert_eq!(
                (*rocket).momz,
                FixedMul(speed, aim_slope) +
                    FixedMul(speed, crate::doom::p_enemy::mbf21::deg_to_slope(0)),
                "the z momentum carries the aim slope plus the pitch term"
            );

            // The position stack: the tail half-step of the AIM
            // momentum (angle 0) plus the sideways offsets. Every term
            // rides the SAME table rows the body reads -- the vendored
            // table's samples are NOT the exact quarter values
            // (finesine[0] = 25, finecosine[0] = 65535,
            // finesine[(0-ANG90)>>19] = -65535), so the expectations
            // evaluate the rows, never hand-written constants.
            let offset_an = (0u32.wrapping_sub(ANG90) >> A2FS) as usize;
            assert_eq!(
                (*rocket).y,
                (FixedMul(speed, finesine[0]) >> 1) + FixedMul(8 * FU, finesine[offset_an]),
                "the y tail plus the sideways offset (south)"
            );

            // x: spawn 0 + the tail half-step of the AIM momentum
            // (angle 0) plus the table-cos offset term.
            assert_eq!(
                (*rocket).x,
                (FixedMul(speed, *finecosine.0.add(0)) >> 1) +
                    FixedMul(8 * FU, *finecosine.0.add(offset_an)),
                "the x tail plus the table-cos offset"
            );

            // The z offsets stacked: spawn 32 + the arg 4, plus the
            // tail half-step of the PRE-pitch z momentum (the tail runs
            // inside the spawn, before the body's pitch add).
            assert_eq!(
                (*rocket).z,
                4 * 8 * FU + 4 * FU + (FixedMul(speed, aim_slope) >> 1),
                "the z offsets stacked"
            );

            // An out-of-table type arg refuses the spawn (reference
            // UB there).
            let before = find_rocket(mo);
            arm_args(
                &mut psp as *mut PspdefT,
                6,
                [i64::from(NUMMOBJTYPES as i32) + 2, 0, 0, 0, 0, 0, 0, 0]
            );
            action_weapon_projectile(player, &mut psp);
            assert!(std::ptr::eq(find_rocket(mo), before), "the out-of-table type refused");
        }
    }

    /// The projectile pitch arm pinned for a NONZERO arg: the momz
    /// moves by `speed * DegToSlope(pitch)` (the finetangent mandate).
    #[test]
    fn weapon_projectile_pitch_uses_the_finetangent_slope()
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

            // No autoaim target anywhere: the ladder's fallback aims
            // straight ahead at zero slope.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(
                &mut psp as *mut PspdefT,
                S_CHAIN1,
                [i64::from(MT_ROCKET) + 1, 0, i64::from(20 * FU), 0, 0, 0, 0, 0]
            );

            let saved_seesound = std::ptr::addr_of!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound).read();
            std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound)
                .write(Sfx::None);

            action_weapon_projectile(player, &mut psp);

            std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_ROCKET as usize].seesound)
                .write(saved_seesound);

            let rocket = find_rocket(mo);
            assert!(!rocket.is_null());

            let speed = (*((*rocket).info as *mut MobjInfo)).speed;
            let expect = crate::doom::p_enemy::mbf21::deg_to_slope(20 * FU);
            assert_eq!(
                (*rocket).momz,
                FixedMul(speed, expect),
                "the pitch rode the finetangent approximation"
            );
        }
    }
}
