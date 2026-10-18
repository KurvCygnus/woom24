//! MBF21 weapon codepointers (F3-C C3-T4a): the WEAPON half of the 28
//! -- `A_WeaponProjectile`, `A_WeaponBulletAttack`,
//! `A_WeaponMeleeAttack`, `A_WeaponSound`, `A_WeaponAlert`,
//! `A_WeaponJump`, `A_ConsumeAmmo`, `A_CheckAmmo`, `A_RefireTo`,
//! `A_GunFlashTo` -- fresh ports of the dsda implementations
//! (`reference/dsda-doom/prboom2/src/p_pspr.c:1227-1513`). The actor
//! half lives in `p_enemy/mbf21.rs` under the identical conventions.
//!
//! ## The weapon-player context and the psprite ABI
//!
//! These pointers run on WEAPON states: the psprite runner
//! (`P_SetPsprite` / `P_SetPspritePtr`, `p_pspr.c:124`) invokes
//! `state->action(player, psp)`, so every body here carries the
//! `(player_t *, pspdef_t *)` action ABI -- the same two-arg shape as
//! the vanilla weapon actions this module sits beside (`A_Punch` and
//! friends). dsda's deh table stores them in ONE unprototyped `cptr`
//! slot; our `MBF21_BEXPTRS` mirrors the two ABIs as two columns
//! (`deh/mbf21.rs` `BexptrArgs::weapon_action`). A deh patch CAN hang
//! one of these on a monster state (the mobj runner would call it with
//! a bare `mobj_t *`) -- that exposure is the vanilla weapon actions'
//! own (`A_Punch` on a monster state is the same wild read in every
//! tree, C and Rust alike); the null-player guard note below covers
//! what a body can soundly check.
//!
//! Every body opens with the reference's `CHECK_WEAPON_CODEPOINTER`
//! shape (`p_pspr.c:63-73`): `if (!player->mo->player) { I_Error(...);
//! return; }`. `// !` That macro is compiled ONLY under PRBOOM_DEBUG --
//! release dsda expands it to NOTHING, so the shipped reference has no
//! guard at all. This port keeps the check always-on (WAD input must
//! not fault) with the debug-only abort degraded to the macro's own
//! silent-return tail: every in-range call (a real weapon state:
//! `player->mo` set, `mo->player` back-linked) passes it unchanged.
//!
//! ## Tier-blind resolution, runtime-gated bodies
//!
//! Resolution is unconditional (the `p_enemy/mbf21.rs` module doc
//! carries the ruling): the reference deh path has no mbf21 gate, and
//! what the reference gates is the bodies themselves -- each opens with
//! `if (!mbf21 ...) return;` against the demo-load-scoped `mbf21`
//! global (`p_pspr.c:1235`, `:1286`, `:1324`, `:1376`, `:1390`,
//! `:1407`, `:1426`, `:1461`, `:1487`, `:1506`). Below the tier every
//! body here no-ops through `compat::queries::mbf21_codepointers()`.
//!
//! ## Args
//!
//! Read from the mbf21 side table (`deh::mbf21::STATE_EXT`) through the
//! running psprite's state index -- `psp->state->args[N]` in the
//! reference, the side-table probe here ([`state_args`], the
//! `p_enemy/mbf21.rs` address-arithmetic twin keyed off `psp` instead
//! of `actor`). The post-parse pass has already applied the row
//! defaults and the `TI_*` thing-index translation (the identity) by
//! the time a body runs.
//!
//! ## RNG
//!
//! `A_WeaponBulletAttack` / `A_WeaponMeleeAttack` / `A_WeaponJump`
//! draw `P_Random(pr_mbf21)` -- `// !` NOT the `pr_randomjump` class
//! the vanilla `A_RandomJump` uses (`p_enemy.c:3158`): the weapon jump
//! is a new mbf21 pointer and draws the new class, verified at
//! `p_pspr.c:1410` (`P_Random(pr_mbf21) < psp->state->args[1]`). The
//! bullet spreads route through `P_RandomHitscanAngle` /
//! `P_RandomHitscanSlope` (`PrClass::Mbf21`), the landed T3d-A helpers
//! in `m_random/random.rs`; dsda's own class for every draw here is
//! `pr_mbf21` (`p_pspr.c:1299-1301`, `:1336-1344`, `:1410`).
//!
//! ## The finetangent mandates
//!
//! `A_WeaponProjectile`'s pitch arg and `A_WeaponBulletAttack`'s
//! vspread arg go through the finetangent approximation, per the
//! developer annex -- "the `pitch` arg must use the same approximated
//! slope calculation that Doom's monster aim / autoaim uses (finetangent
//! table) & only adjust the projectile's z-velocity, rather than
//! calculate true 3D pitch" (`developer_spec.md` `A_WeaponProjectile`
//! notes, the annex line the task cites as :401; the monster twins
//! carry the identical mandate at :255/:268), and "the `vspread` arg
//! must use the same approximated slope calculation that Doom's monster
//! aim / autoaim uses (finetangent table), rather than calculate true
//! 3D pitch" (`developer_spec.md` `A_WeaponBulletAttack` notes, the
//! annex line cited as :416). The shared helpers are
//! `p_enemy/mbf21.rs`'s `deg_to_slope` (imported through
//! `crate::doom::p_enemy::mbf21`; the `pub(crate)` widening is the
//! only touch to the actor module) and the `m_random` spread pair --
//! one implementation, two consumer families.
use std::ffi::c_void;

use std::os::raw::c_int;

use crate::doom::c_ffi::mobj_t as CffiMobj;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::d_items::weaponinfo;

use crate::doom::d_player::{PlayerT, PspdefT};

use crate::doom::deh::mbf21::STATE_EXT;

use crate::doom::info::{states, MobjInfo, State, MF_FRIEND, NUMMOBJTYPES, NUMSTATES, S_PLAY_ATK2};

use crate::doom::m_fixed::{fixed_t, FixedMul, FRACBITS, FRACUNIT};

use crate::doom::m_random::{P_Random_class, P_RandomHitscanAngle, P_RandomHitscanSlope, PrClass};

use crate::doom::p_enemy::P_NoiseAlert;

use crate::doom::p_map::{aim_line_attack_masked, linetarget, P_AimLineAttack, P_LineAttack, P_TryMove};

use crate::doom::p_mobj::dtmc::tics_jitter_clamp;

use crate::doom::p_mobj::{P_ExplodeMissile, P_SetMobjState, P_SpawnMobj};

use crate::doom::p_pspr::engine::{P_CheckAmmo, P_SetPsprite, P_SetPspritePtr};

use crate::doom::p_pspr::state::{am_noammo, bulletslope, pw_strength, wp_nochange, BT_ATTACK, MISSILERANGE};

use crate::doom::p_pspr::weapons::P_BulletSlope;

use crate::doom::p_telept::mobj_t;

use crate::doom::r_main::R_PointToAngle2;

use crate::doom::s_sound::S_StartSound;

use crate::doom::sounds::Sfx;

use crate::doom::tables::{finecosine, finesine, ANG90, ANGLETOFINESHIFT};

/// The mbf21 player-projectile spawn range (dsda `dsda/aim.c:76`, the
/// ladder both aims run): `16 * 64 * FRACUNIT`, the vanilla
/// `P_BulletSlope` reach.
const PLAYER_MISSILE_RANGE: fixed_t = 16 * 64 * FRACUNIT;

/// `CF_INFINITE_AMMO` (dsda `d_player.h:72`, `0x04`): the cheat bit
/// `A_ConsumeAmmo` respects. `// !` The value collides with this
/// tree's vanilla `CF_NOMOMENTUM` byte -- dsda reworded that slot of
/// the `cheats` word -- and NOTHING in this tree sets the bit (the
/// vanilla cheat set only writes `CF_NOCLIP` / `CF_GODMODE`;
/// `CF_NOMOMENTUM` has no writer either), so the check is
/// structurally dead; it is carried because the reference body reads
/// it (`p_pspr.c:1431`) and its future writer must land with dsda's
/// semantics.
const CF_INFINITE_AMMO: c_int = 0x04;

/// `ps_flash`: the muzzle-flash psprite slot (`P_SetPsprite`'s
/// `position 1`, what every vanilla caller spells `ps_flash`;
/// `A_GunFlash` in `actions.rs` uses the same literal).
const PS_FLASH: c_int = 1;

/// The running psprite's mbf21 args row (dsda `psp->state->args[8]`):
/// the state index is recovered from the live `states` table by
/// address arithmetic -- the `p_enemy/mbf21.rs` `state_args` twin,
/// keyed off the psprite instead of the actor -- and the args read
/// through the [`STATE_EXT`] side table, post-pass already applied.
///
/// # Safety
///
/// `(*psp).state` must point into `info::states` (every
/// `P_SetPsprite`/`P_SetPspritePtr` write keeps that invariant).
unsafe fn state_args(psp: *mut PspdefT) -> [i64; 8]
{
    let state_ptr  = (*psp).state as *mut State;
    let states_ptr = std::ptr::addr_of!(states) as *const State;
    let state_idx  = (state_ptr as usize - states_ptr as usize) / std::mem::size_of::<State>();

    std::ptr::addr_of!(STATE_EXT[state_idx]).read().args
}

/// The jump-state range check (the actor batch's guard policy,
/// `p_enemy/mbf21.rs` `jump_state_in_table`): all four psprite jumps
/// hand `args[0]` straight to the state runner with no range check in
/// the reference (`p_pspr.c:1411`, `:1474`, `:1493`, `:1512` -- an
/// out-of-table index is UB there, while this tree's runners would
/// panic on the table access). Refusing the jump keeps every in-table
/// value bit-exact; `S_NULL` (state 0) stays in-table, exactly like
/// the reference (it removes the psprite).
fn jump_state_in_table(state: c_int) -> bool { (0..NUMSTATES as c_int).contains(&state) }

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
    // store is the whole observable (the `p_enemy/mbf21.rs`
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

/// `CHECK_WEAPON_CODEPOINTER` (dsda `p_pspr.c:63-73`) as this port can
/// soundly express it: null `mo` or a `mo` without a player back-link
/// returns before any body deref. `// !` The reference compiles this
/// only under PRBOOM_DEBUG (an `I_Error` there); release has NO
/// guard -- this always-on form passes every in-range call unchanged
/// and degrades the abort to the macro's silent-return tail. It does
/// NOT make a monster-state mis-dispatch (the mobj runner calling the
/// two-arg ABI) memory-safe -- no check on a wild first argument can;
/// that exposure is the vanilla weapon actions' own.
///
/// # Safety
///
/// `player` must be a readable `PlayerT` pointer (the in-range callers
/// pass a real player); see the module doc for the mis-dispatch case.
unsafe fn weapon_pointer_context_ok(player: *mut PlayerT) -> bool
{
    !(*player).mo.is_null() && !(*((*player).mo as *mut mobj_t)).player.is_null()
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

/// `A_WeaponBulletAttack` (dsda `p_pspr.c:1279-1305`), the
/// parameterized player bullet attack: auto-aims once
/// ([`P_BulletSlope`], the vanilla three-cone probe), then fires
/// `args[2]` hitscans, each with its own damage roll and spread pair.
/// Args: `args[0]`/`args[1]` = h/v spread (fixed degrees), `args[2]` =
/// bullet count (default 1), `args[3]`/`args[4]` = the damage NdM
/// ladder (defaults 5d3 -- Doom's own weapon damage,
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

    P_BulletSlope(mo);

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

/// `A_WeaponSound` (dsda `p_pspr.c:1372-1380`): plays the `args[0]`
/// sound -- at the player mobj when `args[1]` is zero, at a NULL
/// origin (full volume across the map) otherwise. Usable from
/// weapons, unlike `A_PlaySound`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT`; `psp` must point at a psprite whose `state` points into
/// `info::states`.
#[doc(alias = "A_WeaponSound")]
#[export_name = "A_WeaponSound"]
pub unsafe extern "C" fn action_weapon_sound(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);

    // `args[1] ? NULL : player->mo` (p_pspr.c:1379): the full-volume
    // arm's NULL origin rides [`S_StartSound`]'s own null-origin
    // no-attenuation path.
    S_StartSound(
        if args[1] != 0 { std::ptr::null_mut() } else { (*player).mo as *mut c_void },
        args[0] as c_int,
    );
}

/// `A_WeaponAlert` (dsda `p_pspr.c:1386-1394`): alerts monsters
/// within sound-travel distance of the player's presence. Handy when
/// combined with `WPF_SILENT`. No args.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT` whose `mo` field points to a valid `mobj_t` with a valid
/// `subsector`.
#[doc(alias = "A_WeaponAlert")]
#[export_name = "A_WeaponAlert"]
pub unsafe extern "C" fn action_weapon_alert(player: *mut PlayerT, _psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) { return; }

    P_NoiseAlert((*player).mo as *mut mobj_t, (*player).mo as *mut mobj_t);
}

/// `A_WeaponJump` (dsda `p_pspr.c:1403-1412`): jumps the running
/// psprite to `args[0]` with `args[1]`-in-256 random chance --
/// `P_Random(pr_mbf21) < args[1]`. `// !` The class is `pr_mbf21`,
/// NOT the vanilla `A_RandomJump`'s `pr_randomjump` (`p_enemy.c:3158`)
/// -- verified at `p_pspr.c:1410`; the module doc carries the ruling.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT`; `psp` must point at a psprite whose `state` points into
/// `info::states`.
#[doc(alias = "A_WeaponJump")]
#[export_name = "A_WeaponJump"]
pub unsafe extern "C" fn action_weapon_jump(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);

    if P_Random_class(PrClass::Mbf21) < args[1] as c_int
    {
        let state = args[0] as c_int;

        if jump_state_in_table(state) { P_SetPspritePtr(player, psp, state); }
    }
}

/// `A_ConsumeAmmo` (dsda `p_pspr.c:1419-1446`): subtracts `args[0]`
/// from the ready weapon's ammo pool, floored at zero -- a negative
/// arg therefore ADDS ammo (spec.md:434). `args[0]` zero means the
/// weapon's `ammopershot` (the landed C2 column, dsda
/// `weaponinfo[..].ammopershot` read raw -- the `WIF_ENABLEAPS`
/// marker gates only the deh-key write, never this read). Inert for
/// the no-ammo weapons, under the (structurally dead, see
/// [`CF_INFINITE_AMMO`]) cheat bit, or without a state.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT`; `psp` must point at a psprite whose `state` points into
/// `info::states`.
#[doc(alias = "A_ConsumeAmmo")]
#[export_name = "A_ConsumeAmmo"]
pub unsafe extern "C" fn action_consume_ammo(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) { return; }

    // Don't do dumb things, kids (p_pspr.c:1430-1432).
    let type_ = weaponinfo[(*player).readyweapon as usize].ammo;

    if (*player).cheats & CF_INFINITE_AMMO != 0 || (*psp).state.is_null() || type_ == am_noammo
    {
        return;
    }

    let args = state_args(psp);

    // Use the weapon's ammo-per-shot amount if zero
    // (p_pspr.c:1436-1439).
    let amount = if args[0] != 0
    {
        args[0] as c_int
    }
    else { weaponinfo[(*player).readyweapon as usize].ammopershot };

    // Subtract ammo, but don't let it get below zero
    // (p_pspr.c:1442-1445).
    if (*player).ammo[type_ as usize] >= amount
    {
        (*player).ammo[type_ as usize] -= amount;
    }
    else { (*player).ammo[type_ as usize] = 0; }
}

/// `A_CheckAmmo` (dsda `p_pspr.c:1454-1475`): jumps the running
/// psprite to `args[0]` when the ready weapon's ammo is BELOW
/// `args[1]` (spec.md:442 -- `A_CheckAmmo(420, 69)` jumps at 68 or
/// lower, `==` never jumps). `args[1]` zero means the weapon's
/// `ammopershot`. Inert for the no-ammo weapons and without a state.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT`; `psp` must point at a psprite whose `state` points into
/// `info::states`.
#[doc(alias = "A_CheckAmmo")]
#[export_name = "A_CheckAmmo"]
pub unsafe extern "C" fn action_check_ammo(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) { return; }

    let type_ = weaponinfo[(*player).readyweapon as usize].ammo;

    if (*psp).state.is_null() || type_ == am_noammo { return; }

    let args = state_args(psp);

    let amount = if args[1] != 0
    {
        args[1] as c_int
    }
    else { weaponinfo[(*player).readyweapon as usize].ammopershot };

    if (*player).ammo[type_ as usize] < amount
    {
        let state = args[0] as c_int;

        if jump_state_in_table(state) { P_SetPspritePtr(player, psp, state); }
    }
}

/// `A_RefireTo` (dsda `p_pspr.c:1483-1494`): jumps the running
/// psprite to `args[0]` when the fire button is held -- gated by the
/// ammo check ([`P_CheckAmmo`], whose dry-arm behavior rides along
/// exactly like the reference's call: at the Boom-family tiers the
/// switch is deferred to `G_BuildTiccmd`, so the check's own
/// side effects stay tier-shaped) unless `args[1]`, and by the
/// `A_ReFire` triple (no pending switch, alive).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT`; `psp` must point at a psprite whose `state` points into
/// `info::states`.
#[doc(alias = "A_RefireTo")]
#[export_name = "A_RefireTo"]
pub unsafe extern "C" fn action_refire_to(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);

    // The reference's short-circuit ORDER is observable: the ammo
    // check runs whenever args[1] is zero, BEFORE the
    // button/pending/health gates (p_pspr.c:1490-1492).
    if (args[1] != 0 || P_CheckAmmo(player) != 0)
        && ((*player).cmd.buttons & BT_ATTACK) != 0
        && (*player).pendingweapon == wp_nochange
        && (*player).health != 0
    {
        let state = args[0] as c_int;

        if jump_state_in_table(state) { P_SetPspritePtr(player, psp, state); }
    }
}

/// `A_GunFlashTo` (dsda `p_pspr.c:1502-1513`): the generic muzzle
/// flash -- sets the weapon flash layer to `args[0]`, any weapon's
/// sequence included (the jump is a raw state index, so a patch can
/// cross into another weapon's flash chain), and puts the player mobj
/// into the attack state first unless `args[1]`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised
/// `PlayerT` whose `mo` field points to a valid `mobj_t`; `psp` must
/// point at a psprite whose `state` points into `info::states`.
#[doc(alias = "A_GunFlashTo")]
#[export_name = "A_GunFlashTo"]
pub unsafe extern "C" fn action_gun_flash_to(player: *mut PlayerT, psp: *mut PspdefT)
{
    if !mbf21_codepointers() || !weapon_pointer_context_ok(player) || (*psp).state.is_null()
    {
        return;
    }

    let args = state_args(psp);

    // The third-person arm FIRST (p_pspr.c:1509-1510): the flash set
    // follows it even when this arm is skipped.
    if args[1] == 0
    {
        P_SetMobjState((*player).mo as *mut mobj_t, S_PLAY_ATK2);
    }

    let state = args[0] as c_int;

    if jump_state_in_table(state) { P_SetPsprite(player, PS_FLASH, state); }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use super::*;

    use crate::doom::c_ffi as cffi;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};

    use crate::doom::deh::mbf21::{MobjMbf21, StateMbf21};

    use crate::doom::info::{
        MF_SHOOTABLE, MT_PLAYER, MT_ROCKET, S_CHAIN1, S_PLAY, S_PLAY_ATK1, NUMMOBJTYPES,
    };

    use crate::doom::m_fixed::FRACUNIT as FU;

    use crate::doom::p_setup::{
        blocklinks, bmapheight, bmaporgx, bmaporgy, bmapwidth, nodes, numnodes, numsectors,
        numsubsectors, rejectmatrix, sectors, segs, subsectors,
    };

    use crate::doom::r_main::validcount;

    use crate::doom::tables::{finetangent, ANG45, ANG90, ANGLETOFINESHIFT as A2FS};

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::super::state::{am_clip, wp_fist, wp_pistol};

    /// A fabricated minimal map world under the shared engine-statics
    /// lock (the `p_enemy/mbf21.rs` World harness twin -- the actor
    /// fixture is module-private, so the pattern, not the item, is
    /// reused): one sector, one empty subsector (`numnodes = 0` routes
    /// both `R_PointInSubsector` and the sight BSP straight to it, and
    /// the zeroed REJECT row leaves the pair visible), and a 4x4 empty
    /// blockmap at origin 0. Every global it re-points is restored on
    /// drop, along with the complevel, the demo state and the mbf21
    /// side tables -- leave no trace under the lock.
    struct World
    {
        _lock: std::sync::MutexGuard<'static, ()>,
        _sector_box: Box<[cffi::sector_t; 1]>,
        _subsector_box: Box<[cffi::subsector_t; 1]>,
        _reject_box: Box<[u8; 64]>,
        _links_box: Box<[*mut c_void; 16]>,
        _nodes_box: Box<[cffi::node_t; 1]>,
        _segs_box: Box<[cffi::seg_t; 1]>,
        _bmap_box: Box<[std::os::raw::c_short; 32]>,
        old: Snapshot
    }

    struct Snapshot
    {
        sectors: *mut cffi::sector_t,
        numsectors: c_int,
        subsectors: *mut cffi::subsector_t,
        numsubsectors: c_int,
        nodes: *mut cffi::node_t,
        numnodes: c_int,
        segs: *mut cffi::seg_t,
        rejectmatrix: *mut u8,
        validcount: c_int,
        bmaporgx: c_int,
        bmaporgy: c_int,
        bmapwidth: c_int,
        bmapheight: c_int,
        blocklinks: *mut *mut c_void,
        blockmap: *mut std::os::raw::c_short,
        blockmaplump: *mut std::os::raw::c_short,
        state_ext: [StateMbf21; NUMSTATES],
        mobj_ext: [MobjMbf21; NUMMOBJTYPES],
        bulletslope: c_int,
        linetarget: *mut cffi::mobj_t,
        action6: Option<unsafe extern "C" fn()>
    }

    impl World
    {
        fn install() -> World
        {
            let lock = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

            // Pin the demo state the mbf21 queries read (the comp
            // vector defaults clear).
            clear_boom_demo_state();
            set_live_complevel(Complevel::Mbf21);

            // SAFETY: read-only views of each global under the lock;
            // the writes below re-point them for this test and Drop
            // puts every value back.
            let old = Snapshot
            {
                sectors: unsafe { std::ptr::addr_of!(sectors).read() },
                numsectors: unsafe { numsectors },
                subsectors: unsafe { std::ptr::addr_of!(subsectors).read() },
                numsubsectors: unsafe { numsubsectors },
                nodes: unsafe { std::ptr::addr_of!(nodes).read() },
                numnodes: unsafe { numnodes },
                segs: unsafe { std::ptr::addr_of!(segs).read() },
                rejectmatrix: unsafe { std::ptr::addr_of!(rejectmatrix).read() },
                validcount: unsafe { validcount },
                bmaporgx: unsafe { bmaporgx },
                bmaporgy: unsafe { bmaporgy },
                bmapwidth: unsafe { bmapwidth },
                bmapheight: unsafe { bmapheight },
                blocklinks: unsafe { std::ptr::addr_of!(blocklinks).read() },
                blockmap: unsafe { crate::doom::p_setup::blockmap },
                blockmaplump: unsafe { crate::doom::p_setup::blockmaplump },
                state_ext: unsafe { std::ptr::addr_of!(STATE_EXT).read() },
                mobj_ext: unsafe { std::ptr::addr_of!(crate::doom::deh::mbf21::MOBJ_EXT).read() },
                bulletslope: unsafe { bulletslope },
                linetarget: unsafe { linetarget },
                action6: unsafe { std::ptr::addr_of!(states[6].action).read() }
            };

            let mut sector_box: Box<[cffi::sector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::sector_t; 1]>()) };
            let mut subsector_box: Box<[cffi::subsector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::subsector_t; 1]>()) };
            let mut reject_box: Box<[u8; 64]> = unsafe { Box::new(std::mem::zeroed::<[u8; 64]>()) };
            let mut links_box: Box<[*mut c_void; 16]> =
                unsafe { Box::new(std::mem::zeroed::<[*mut c_void; 16]>()) };
            let mut nodes_box: Box<[cffi::node_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::node_t; 1]>()) };
            let mut segs_box: Box<[cffi::seg_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::seg_t; 1]>()) };
            // The blockmap lump: the 16 cells all point at offset 18,
            // where a run of -1 terminators sits. Every lines sweep in
            // the fabricated world then walks an empty line list.
            let mut bmap_box: Box<[std::os::raw::c_short; 32]> =
                unsafe { Box::new(std::mem::zeroed::<[std::os::raw::c_short; 32]>()) };

            for slot in bmap_box[2..18].iter_mut() { *slot = 18; }

            for slot in bmap_box[18..].iter_mut() { *slot = -1; }

            let bmap_base: *mut std::os::raw::c_short = bmap_box.as_mut_ptr();

            let sector_ptr: *mut cffi::sector_t = sector_box.as_mut_ptr();

            (*subsector_box)[0].sector = sector_ptr as *mut c_void;

            // A walkable sector: the zeroed ceiling would fail every
            // P_CheckPosition height probe (the rocket-spawn TryMove
            // needs headroom), so give the fabricated sector 128 units
            // of ceiling.
            unsafe
            {
                (*sector_ptr).floorheight = 0;
                (*sector_ptr).ceilingheight = 128 * FRACUNIT;
            }

            unsafe
            {
                sectors = sector_ptr;
                numsectors = 1;
                subsectors = subsector_box.as_mut_ptr();
                numsubsectors = 1;
                nodes = nodes_box.as_mut_ptr();
                numnodes = 0;
                segs = segs_box.as_mut_ptr();
                rejectmatrix = reject_box.as_mut_ptr();
                bmaporgx = 0;
                bmaporgy = 0;
                bmapwidth = 4;
                bmapheight = 4;
                blocklinks = links_box.as_mut_ptr();
                crate::doom::p_setup::blockmaplump = bmap_base;
                crate::doom::p_setup::blockmap = bmap_base.add(2);
            }

            World
            {
                _lock: lock,
                _sector_box: sector_box,
                _subsector_box: subsector_box,
                _reject_box: reject_box,
                _links_box: links_box,
                _nodes_box: nodes_box,
                _segs_box: segs_box,
                _bmap_box: bmap_box,
                old
            }
        }

        /// Links `thing` into blockmap cell `(x, y)`.
        fn link_thing(&mut self, x: c_int, y: c_int, thing: *mut mobj_t)
        {
            unsafe
            {
                let index = (y * bmapwidth + x) as isize; *
                self._links_box.as_mut_ptr().offset(index) = thing as *mut c_void;
            }
        }

        /// The fabricated subsector pointer (the sound flood and
        /// `P_CheckSight`'s sector lookup both go through it).
        fn subsector(&mut self) -> *mut cffi::subsector_t { self._subsector_box.as_mut_ptr() }
    }

    impl Drop for World
    {
        fn drop(&mut self)
        {
            unsafe
            {
                sectors = self.old.sectors;
                numsectors = self.old.numsectors;
                subsectors = self.old.subsectors;
                numsubsectors = self.old.numsubsectors;
                nodes = self.old.nodes;
                numnodes = self.old.numnodes;
                segs = self.old.segs;
                rejectmatrix = self.old.rejectmatrix;
                validcount = self.old.validcount;
                bmaporgx = self.old.bmaporgx;
                bmaporgy = self.old.bmaporgy;
                bmapwidth = self.old.bmapwidth;
                bmapheight = self.old.bmapheight;
                blocklinks = self.old.blocklinks;
                crate::doom::p_setup::blockmap = self.old.blockmap;
                crate::doom::p_setup::blockmaplump = self.old.blockmaplump;
                std::ptr::addr_of_mut!(STATE_EXT).write(self.old.state_ext);
                std::ptr::addr_of_mut!(crate::doom::deh::mbf21::MOBJ_EXT).write(self.old.mobj_ext);
                bulletslope = self.old.bulletslope;
                linetarget = self.old.linetarget;
                std::ptr::addr_of_mut!(states[6].action).write(self.old.action6);
            }

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// A zeroed heap mobj with a zeroed heap info record (the actor
    /// fixture's shape).
    unsafe fn mobj() -> *mut mobj_t
    {
        let mo = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

        (*mo).info = Box::into_raw(Box::new(std::mem::zeroed::<MobjInfo>()))
            as *mut crate::doom::p_telept::mobjinfo_t;
        mo
    }

    /// A zeroed heap player whose `mo` back-link is armed (what the
    /// reference's debug `CHECK_WEAPON_CODEPOINTER` probe reads).
    unsafe fn player_of(mo: *mut mobj_t) -> *mut PlayerT
    {
        let player = Box::into_raw(Box::new(std::mem::zeroed::<PlayerT>()));

        (*player).mo = mo as *mut crate::doom::d_player::mobj_t;
        (*mo).player = player as *mut crate::doom::p_telept::player_s;
        player
    }

    /// Points `psp` at `states[slot]` and writes `args` into the
    /// matching `STATE_EXT` row (what the deh post-pass leaves behind
    /// for a patch-authored frame).
    unsafe fn arm_args(psp: *mut PspdefT, slot: c_int, args: [i64; 8])
    {
        (*psp).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::d_player::state_t;
        STATE_EXT[slot as usize].args = args;
    }

    /// Points `psp` at `states[slot]` WITHOUT touching the STATE_EXT
    /// row (the post-pass already wrote the args this test asserts on).
    unsafe fn aim_psp_at(psp: *mut PspdefT, slot: c_int)
    {
        (*psp).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::d_player::state_t;
    }

    /// One-time zone/thinker boot for the spawn-driven probes (the
    /// actor fixture's shape): the real `spawn_mobj` `Z_Malloc`s from
    /// `PU_LEVEL` and registers the thinker.
    fn boot_spawn_engine_once()
    {
        static BOOT: std::sync::Once = std::sync::Once::new();

        BOOT.call_once(
            | | unsafe
        {
            crate::doom::z_zone::Z_Init();
            crate::doom::p_tick::P_InitThinkers();
            crate::doom::p_enemy::friends::mbf_init_thinkers();
        }
        );
    }

    /// The per-class draw replica behind the value pins: with an
    /// INSURED demo latched (byte 9 nonzero) every class draws its OWN
    /// seed slot (`pr_mbf21` is ordinal 63), so the pins discriminate
    /// the class too -- the uninsured collapse bucket would make
    /// `pr_randomjump` (slot 61) and `pr_mbf21` indistinguishable.
    /// `reseed()` seeds every slot from `s = rngseed*2+1`, one
    /// `*= 69069` step per class in frozen order; each draw returns
    /// `(seed >> 20) & 255` then advances
    /// `seed = seed*1664525 + 221297 + slot*2` (`boom m_random.c:95-102`).
    struct Replica
    {
        cursor: u32,
        slot: u32
    }

    impl Replica
    {
        /// The `slot` cursor after a fresh `reseed()` at `rngseed`.
        fn after_reseed(rngseed: u32, slot: u32) -> Replica
        {
            let mut cursor: u32 = rngseed.wrapping_mul(2).wrapping_add(1);

            for _ in 0..=slot { cursor = cursor.wrapping_mul(69069); }

            Replica { cursor, slot }
        }

        /// One draw, exactly the landed `draw()` arithmetic.
        fn draw(&mut self) -> c_int
        {
            let v = ((self.cursor >> 20) & 255) as c_int;

            self.cursor = self.cursor.wrapping_mul(1664525).wrapping_add(221297)
                .wrapping_add(self.slot * 2);

            v
        }
    }

    /// Latches an INSURED Mbf21 demo (byte 9 = 1: per-class seed
    /// slots) and reseeds from `rngseed`, with the level-start shuffle
    /// neutralized (`gametic == basetic` keeps the `(gametic - base)*7`
    /// addend at 0). Returns the saved words for [`restore_rng_words`].
    unsafe fn latch_insured(rngseed: u32) -> (c_int, c_int)
    {
        let saved = (crate::doom::d_loop::gametic, crate::doom::g_game::basetic);

        latch_boom_demo_state(
            true,
            BoomOptions { rngseed, demo_insurance: 1, ..Default::default() }
        );
        set_live_complevel(Complevel::Mbf21);
        crate::doom::m_random::boom::reseed();

        saved
    }

    /// Restores the RNG-adjacent words and the no-demo state.
    unsafe fn restore_rng_words(saved: (c_int, c_int))
    {
        crate::doom::d_loop::gametic = saved.0;
        crate::doom::g_game::basetic = saved.1;
        clear_boom_demo_state();
    }

    /// The shared guards: below the tier every body no-ops even with a
    /// live context, and a null `mo` (the reference's debug probe's
    /// failure shape) returns before any deref -- for ALL TEN bodies.
    #[test]
    fn weapon_bodies_guard_the_tier_and_the_null_player_context()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [1, 1, 1, 1, 1, 0, 0, 0]);
            let armed_state = psp.state;

            // Below the tier: no body may touch a thing.
            set_live_complevel(Complevel::Vanilla);

            action_weapon_projectile(player, &mut psp);
            action_weapon_bullet_attack(player, &mut psp);
            action_weapon_melee_attack(player, &mut psp);
            action_weapon_sound(player, &mut psp);
            action_weapon_alert(player, &mut psp);
            action_weapon_jump(player, &mut psp);
            action_consume_ammo(player, &mut psp);
            action_check_ammo(player, &mut psp);
            action_refire_to(player, &mut psp);
            action_gun_flash_to(player, &mut psp);

            assert_eq!(psp.state, armed_state, "the below-tier bodies touch nothing");
            assert_eq!((*mo).angle, 0, "no body ran below the tier");

            // Back at the tier: a null-mo context (the reference's
            // debug probe would I_Error) is refused silently.
            set_live_complevel(Complevel::Mbf21);
            (*player).mo = std::ptr::null_mut();

            action_weapon_projectile(player, &mut psp);
            action_weapon_bullet_attack(player, &mut psp);
            action_weapon_melee_attack(player, &mut psp);
            action_weapon_sound(player, &mut psp);
            action_weapon_alert(player, &mut psp);
            action_weapon_jump(player, &mut psp);
            action_consume_ammo(player, &mut psp);
            action_check_ammo(player, &mut psp);
            action_refire_to(player, &mut psp);
            action_gun_flash_to(player, &mut psp);

            assert_eq!(psp.state, armed_state, "the null-context bodies touch nothing");
        }
    }

    /// A_WeaponSound's routing (`p_pspr.c:1379`): `args[1]` picks the
    /// NULL origin (full volume) over the player mobj. The id stays
    /// `Sfx::None` (0) -- the engine's bogus-id guard drops the sound
    /// before any channel access, so the observable is the no-panic
    /// routing prefix plus the null-state guard (the channels heap
    /// does not exist under the test harness).
    #[test]
    fn weapon_sound_routes_fullvol_to_a_null_origin()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();

            // fullvol = 0: the player-mobj origin arm.
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [0, 0, 0, 0, 0, 0, 0, 0]);
            action_weapon_sound(player, &mut psp);

            // fullvol = 1: the NULL origin arm.
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [0, 1, 0, 0, 0, 0, 0, 0]);
            action_weapon_sound(player, &mut psp);

            // A null psp state is refused before the read.
            psp.state = std::ptr::null_mut();
            action_weapon_sound(player, &mut psp);
            assert!(psp.state.is_null(), "the null-state guard holds");
        }
    }

    /// A_WeaponAlert (`p_pspr.c:1393`): `P_NoiseAlert(mo, mo)` marks
    /// the player's sector sound target (what the AMBUSH monsters
    /// wake on).
    #[test]
    fn weapon_alert_marks_the_sector_sound_target()
    {
        let mut world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

            let sector = world._sector_box.as_mut_ptr();
            assert!((*sector).soundtarget.is_null(), "quiet sector before the alert");

            action_weapon_alert(player, std::ptr::null_mut());

            assert!(
                !(*sector).soundtarget.is_null(),
                "the alert wrote the sector sound target"
            );
        }
    }

    /// A_WeaponJump (p_pspr.c:1403-1412): the jump draws EXACTLY ONE
    /// `pr_mbf21` byte and jumps iff the byte is below `args[1]` --
    /// pinned against the insured-slot replica so the CLASS is
    /// discriminated too (the vanilla `A_RandomJump` draws
    /// `pr_randomjump`, slot 61: a body wired to the wrong class reads
    /// a different byte and flips the decision at this seed).
    #[test]
    fn weapon_jump_draws_the_mbf21_class_once()
    {
        let mut world = World::install();
        let _ = &mut world;

        // Pick a seed where the two classes' first bytes differ, then
        // park `chance` strictly between them so the decision
        // discriminates the slots.
        let mut seed = 1993u32;

        let (first_mbf21, first_randomjump) = loop
        {
            let mbf_byte = (((Replica::after_reseed(seed, 63).cursor) >> 20) & 255) as c_int;
            let rjump_byte = Replica::after_reseed(seed, 61).draw();

            if mbf_byte != rjump_byte { break (mbf_byte, rjump_byte); }

            seed += 1;
        };

        let chance = first_mbf21.max(first_randomjump);
        let jumps_under_mbf21 = first_mbf21 < chance;

        let rng_saved = unsafe { latch_insured(seed) };

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(
                &mut psp as *mut PspdefT,
                S_CHAIN1,
                [i64::from(S_PLAY), i64::from(chance), 0, 0, 0, 0, 0, 0]
            );
            let armed = psp.state;

            let before = crate::doom::m_random::rndindex;
            action_weapon_jump(player, &mut psp);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 1, "exactly one draw");

            if jumps_under_mbf21
            {
                assert_eq!(
                    psp.state,
                    std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                    "the pr_mbf21 byte clears the chance bar: the jump fires"
                );
            }
            else
            {
                assert_eq!(psp.state, armed, "the pr_mbf21 byte misses the bar: no jump");
            }

            // An out-of-table jump state is refused even on a TRUE
            // condition (the runner would index out of bounds); the
            // byte still got drawn.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [999_999, 256, 0, 0, 0, 0, 0, 0]);
            action_weapon_jump(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "the out-of-table jump state is refused"
            );
        }

        unsafe { restore_rng_words(rng_saved) };
    }

    /// A_ConsumeAmmo (p_pspr.c:1419-1446): subtract-with-floor; the
    /// zero arg reads the weapon's `ammopershot`; the no-ammo weapons
    /// and the (structurally dead) infinite-ammo bit are inert; a
    /// negative amount adds.
    #[test]
    fn consume_ammo_floors_reads_aps_and_guards()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [3, 0, 0, 0, 0, 0, 0, 0]);

            (*player).readyweapon = wp_pistol;
            (*player).ammo[am_clip as usize] = 10;

            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 7, "3 consumed");

            // Floor at zero: 3 more rounds drain the last 2.
            (*player).ammo[am_clip as usize] = 2;
            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 0, "floored at zero");

            // The zero arg reads the weapon's ammopershot (the landed
            // C2 column; the pistol row carries 1).
            (*player).ammo[am_clip as usize] = 5;
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [0, 0, 0, 0, 0, 0, 0, 0]);
            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 4, "the zero arg consumed ammopershot");

            // A negative amount adds ammo (spec.md:434).
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [-3, 0, 0, 0, 0, 0, 0, 0]);
            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 7, "the negative arg added");

            // The no-ammo weapons are inert (the fist row).
            (*player).readyweapon = wp_fist;
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [3, 0, 0, 0, 0, 0, 0, 0]);
            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 7, "am_noammo inert");

            // The infinite-ammo bit is inert (dsda d_player.h:72).
            (*player).readyweapon = wp_pistol;
            (*player).cheats = CF_INFINITE_AMMO;
            action_consume_ammo(player, &mut psp);
            assert_eq!((*player).ammo[am_clip as usize], 7, "the cheat bit inert");
            (*player).cheats = 0;
        }
    }

    /// A_CheckAmmo (p_pspr.c:1454-1475): jumps STRICTLY below the
    /// amount (the spec's own 69/68 example); at the amount and above
    /// it stays; the zero arg reads `ammopershot`; the no-ammo weapon
    /// is inert.
    #[test]
    fn check_ammo_jumps_strictly_below_and_reads_aps()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*player).readyweapon = wp_pistol;

            // The spec's own example shape: A_CheckAmmo(state, 69)
            // jumps at 68 or lower.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 69, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 68;
            action_check_ammo(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "68 < 69 jumps"
            );

            // At the amount: no jump.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 69, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 69;
            action_check_ammo(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "69 == 69 stays"
            );

            // The zero arg reads the weapon's ammopershot (1 here).
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 1;
            action_check_ammo(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "1 >= ammopershot stays"
            );
            (*player).ammo[am_clip as usize] = 0;
            action_check_ammo(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "0 < ammopershot jumps"
            );

            // The no-ammo weapon is inert.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 1, 0, 0, 0, 0, 0, 0]);
            (*player).readyweapon = wp_fist;
            action_check_ammo(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "am_noammo inert"
            );
        }
    }

    /// A_RefireTo (p_pspr.c:1483-1494): the three gates AND the ammo
    /// check in the reference's short-circuit order -- the ammo check
    /// runs whenever `args[1]` is zero, before the button gate, so a
    /// dry weapon with `args[1] = 0` never jumps while the same dry
    /// weapon with `args[1] = 1` does.
    #[test]
    fn refire_to_gates_in_the_reference_order()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*player).readyweapon = wp_pistol;
            (*player).health = 100;
            (*player).pendingweapon = wp_nochange;
            (*player).cmd.buttons = BT_ATTACK;

            // Held fire, ammo present: the jump fires.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 5;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "held fire + ammo: the jump fires"
            );

            // Button released: no jump.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).cmd.buttons = 0;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "no button: no jump"
            );
            (*player).cmd.buttons = BT_ATTACK;

            // Dry + args[1] = 0: the ammo check ran and failed --
            // no jump (at the Boom-family tiers the dry switch is
            // deferred to G_BuildTiccmd, so pendingweapon stays put --
            // the reference's own mbf21-session shape).
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 0;
            action_refire_to(player, &mut psp);
            assert_eq!((*player).pendingweapon, wp_nochange, "the dry check leaves the switch");
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "dry + ammo check: no jump"
            );

            // Dry + args[1] = 1 (noammocheck): the check is SKIPPED,
            // the jump fires anyway.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 1, 0, 0, 0, 0, 0, 0]);
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "noammocheck jumps on a dry weapon"
            );

            // A pending weapon switch blocks the jump.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 1, 0, 0, 0, 0, 0, 0]);
            (*player).pendingweapon = wp_pistol;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "a pending switch blocks the jump"
            );

            // Dead blocks the jump.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 1, 0, 0, 0, 0, 0, 0]);
            (*player).pendingweapon = wp_nochange;
            (*player).health = 0;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "death blocks the jump"
            );
        }
    }

    /// A_GunFlashTo (p_pspr.c:1502-1513): the flash psprite takes ANY
    /// state index -- a cross-sequence jump into ANOTHER weapon's
    /// chain -- and the third-person mobj arm runs first unless
    /// `args[1]`.
    #[test]
    fn gun_flash_to_jumps_across_sequences_and_respects_nothirdperson()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);

            // args[1] = 0: the player mobj takes S_PLAY_ATK2 and the
            // flash slot jumps into the PLAYER walk sequence (a raw
            // index: the running weapon was the saw-chain state; the
            // flash shows a state from an entirely different chain).
            // ! The flash set is POSITION-addressed (P_SetPsprite
            // writes player->psprites[ps_flash]), so the observable is
            // the player's flash slot, never the caller's psp value.
            P_SetMobjState(mo, S_PLAY_ATK1);
            action_gun_flash_to(player, &mut psp);

            let mo_state = (*mo).state as *mut State;
            assert!(std::ptr::eq(mo_state, std::ptr::addr_of!(states[S_PLAY_ATK2 as usize])));
            assert_eq!(
                (*player).psprites[1].state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "the flash slot took the other sequence's state"
            );

            // args[1] = 1 (nothirdperson): the mobj state stays put,
            // the flash set still runs.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 1, 0, 0, 0, 0, 0, 0]);
            P_SetMobjState(mo, S_PLAY_ATK1);
            action_gun_flash_to(player, &mut psp);

            let mo_state = (*mo).state as *mut State;
            assert!(std::ptr::eq(mo_state, std::ptr::addr_of!(states[S_PLAY_ATK1 as usize])));
            assert_eq!(
                (*player).psprites[1].state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "the flash set ran with the third-person arm skipped"
            );

            // An out-of-table flash state is refused (the runner would
            // index out of bounds) but the third-person arm ran first,
            // exactly the reference's arm order.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [999_999, 0, 0, 0, 0, 0, 0, 0]);
            P_SetMobjState(mo, S_PLAY_ATK1);
            action_gun_flash_to(player, &mut psp);
            assert_eq!(
                (*player).psprites[1].state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "the out-of-table flash state left the slot put"
            );
        }
    }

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

        // Geometry: shooter at (0, 128) facing east, shootz 36; victim
        // at (150, 128), 8 tall, z 0. Shoot window (FixedDiv
        // truncations carried): top = (8 - 36)/150 = -12231, bottom =
        // (0 - 36)/150 = -15729; the aim mid (bulletslope) = -13980.
        const HSPREAD: c_int = 2 * FU;
        const VSPREAD: c_int = 8 * FU;
        const BULLETSLOPE: c_int = -13980;
        const WINDOW_TOP: c_int = -12231;
        const WINDOW_BOTTOM: c_int = -15729;

        // Scan seeds until the CORRECT pairing misses above the window
        // while the SWAPPED pairing would land inside it.
        let mut seed = 1993u32;

        let expect_slope = loop
        {
            let mut replica = Replica::after_reseed(seed, 63);
            let _d1 = replica.draw();
            let _d2 = replica.draw();
            let _d3 = replica.draw();
            let d4 = replica.draw();
            let d5 = replica.draw();

            let correct = BULLETSLOPE + hitscan_slope(VSPREAD, d4, d5);
            let swapped = BULLETSLOPE + hitscan_slope(HSPREAD, d4, d5);

            if correct > WINDOW_TOP && swapped < WINDOW_TOP && swapped > WINDOW_BOTTOM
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
            (*mo).y = 128 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;

            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 150 * FU;
            (*victim).y = 128 * FU;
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
