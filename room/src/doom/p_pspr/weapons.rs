//! The weapon action functions that roll dice and the hitscan helpers
//! they share: the melee attacks (`A_Punch`, `A_Saw`), the gunshots
//! (`P_BulletSlope`, `P_GunShot`, `A_FirePistol`, `A_FireShotgun`,
//! `A_FireShotgun2`, `A_FireCGun`), the projectiles (`A_FireMissile`,
//! `A_FirePlasma`, `A_FireBFG`), and the BFG tracer spray
//! (`A_BFGSpray`) -- bit-exact with the corresponding functions of
//! `vendor/doomgeneric/p_pspr.c`. The pure roll expressions live in
//! [`super::dtmc`]; every `P_Random` draw stays at these call sites.

#![allow(non_snake_case)]

use crate::doom::c_ffi::mobj_t as CffiMobj;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_player::{PlayerT, PspdefT};
use crate::doom::info::{
    self, State, MF_FRIEND, MF_JUSTATTACKED, MT_BFG, MT_EXTRABFG, MT_PLASMA, MT_ROCKET, S_CHAIN1,
    S_PLAY_ATK2
};
#[cfg(test)]
use crate::doom::info::{MT_PUFF, S_BFGEXP, S_BFGSHOT, S_PLASBALL, S_ROCKET};
use crate::doom::m_fixed::FRACUNIT;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_inter::P_DamageMobj;
use crate::doom::p_map::{linetarget, P_AimLineAttack, P_LineAttack};
use crate::doom::p_mobj::{P_SetMobjState, P_SpawnMobj, P_SpawnPlayerMissile};
use crate::doom::p_telept::mobj_t;
use crate::doom::r_main::R_PointToAngle2;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use std::ffi::c_void;
use std::os::raw::c_int;
use super::actions::DecreaseAmmo;
use super::dtmc;
use super::engine::P_SetPsprite;
use super::state::{
    bulletslope, deh_bfg_cells_per_shot, pw_strength, MELEERANGE, MISSILERANGE, ANG180, ANG90
};

/// Weapon action: perform a fist punch in the player's facing direction.
///
/// Damage is 2-20 (×10 with Berserk).  If a target is hit, the player turns
/// to face it.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_Punch(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo         = (*player).mo as *mut mobj_t;
    let mut damage = dtmc::melee_roll(P_Random_class(PrClass::Punch));

    if (*player).powers[pw_strength] != 0 { damage *= 10; }

    let mut angle = (*mo).angle;

    angle = angle.wrapping_add(dtmc::spread_angle(P_Random_class(PrClass::PunchAngle), P_Random_class(PrClass::PunchAngle), 18));

    // mbf21 (dsda `p_pspr.c:827-833`): the range reads the player
    // mobj's deh melee-range column (`range = (mbf21 ?
    // player->mo->info->meleerange : MELEERANGE)` -- our `MOBJ_EXT`
    // side table, defaults `MELEERANGE`; `spec.md:146-147`), and
    // killough 8/2/98's autoaim prefers enemies: the friend-masked
    // probe first, the mask-free retry on a miss (`spec.md:194`'s
    // `A_WeaponMeleeAttack` shape). `// !` dsda gates the mask at
    // `mbf_features` (mbf p_pspr.c A_Punch); this tree adopts both
    // arms at mbf21 -- the landed lower tiers stay byte-frozen.
    let (range, slope) =
        if crate::doom::compat::queries::mbf21_player_melee_aim()
        {
            let range = crate::doom::deh::mbf21::MOBJ_EXT[(*mo).mobjtype as usize].meleerange;
            let slope = crate::doom::p_map::aim_line_attack_masked(
                mo as *mut _ as *mut CffiMobj,
                angle,
                range,
                MF_FRIEND
            );
            let slope = if linetarget.is_null() { P_AimLineAttack(mo as *mut _ as *mut CffiMobj, angle, range) }
                else { slope };

            (range, slope)
        }
        else { (MELEERANGE, P_AimLineAttack(mo as *mut _ as *mut CffiMobj, angle, MELEERANGE)) };

    P_LineAttack(
        mo as *mut _ as *mut CffiMobj,
        angle,
        range,
        slope,
        damage
    );

    // Turn to face target.
    if !linetarget.is_null()
    {
        S_StartSound(mo as *mut c_void, Sfx::Punch as c_int);
        (*mo).angle = R_PointToAngle2((*mo).x, (*mo).y, (*linetarget).x, (*linetarget).y);
    }
}

/// Weapon action: perform a chainsaw attack.
///
/// Uses `MELEERANGE + 1` so the hit-puff does not skip the saw flash.  If
/// a target is hit, the player's angle is guided toward it gradually.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_Saw(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo        = (*player).mo as *mut mobj_t;
    let damage    = dtmc::melee_roll(P_Random_class(PrClass::Saw));
    let mut angle = (*mo).angle;

    angle = angle.wrapping_add(dtmc::spread_angle(P_Random_class(PrClass::Saw), P_Random_class(PrClass::Saw), 18));

    // mbf21 (dsda `p_pspr.c:868-874`): the punch's column read and the
    // masked two-probe pair at the saw's `+ 1` range ("Use meleerange +
    // 1 so that the puff doesn't skip the flash", the landed comment
    // and dsda's own). Same `mbf_features`-vs-mbf21 mask ruling as
    // [`A_Punch`].
    // ! The column is deh-authored and unbounded (`d_deh.c:2024` no
    // bound): the +1 wraps explicitly -- gcc's release wrap, bit-exact
    // for every in-range column (the T3d hardening posture; WAD input
    // must not panic a debug build).
    let (range, slope) =
        if crate::doom::compat::queries::mbf21_player_melee_aim()
        {
            let range = crate::doom::deh::mbf21::MOBJ_EXT[(*mo).mobjtype as usize].meleerange.wrapping_add(1);
            let slope = crate::doom::p_map::aim_line_attack_masked(
                mo as *mut _ as *mut CffiMobj,
                angle,
                range,
                MF_FRIEND
            );
            let slope = if linetarget.is_null() { P_AimLineAttack(mo as *mut _ as *mut CffiMobj, angle, range) }
                else { slope };

            (range, slope)
        }
        else { (MELEERANGE + 1, P_AimLineAttack(mo as *mut _ as *mut CffiMobj, angle, MELEERANGE + 1)) };

    P_LineAttack(
        mo as *mut _ as *mut CffiMobj,
        angle,
        range,
        slope,
        damage
    );

    if linetarget.is_null()
    {
        S_StartSound(mo as *mut c_void, Sfx::Sawful as c_int);
        return;
    }

    S_StartSound(mo as *mut c_void, Sfx::Sawhit as c_int);

    // Turn to face target.
    let angle = R_PointToAngle2((*mo).x, (*mo).y, (*linetarget).x, (*linetarget).y);
    let delta = angle.wrapping_sub((*mo).angle);

    if delta > ANG180
    {
        let signed_delta = delta as i32;

        if signed_delta < -(ANG90 as i32) / 20 { (*mo).angle = angle.wrapping_add(ANG90 / 21); }
        else { (*mo).angle = (*mo).angle.wrapping_sub(ANG90 / 20); }
    }
    else if delta > ANG90 / 20 { (*mo).angle = angle.wrapping_sub(ANG90 / 21); }
    else { (*mo).angle = (*mo).angle.wrapping_add(ANG90 / 20); }

    (*mo).flags |= MF_JUSTATTACKED;
}

/// Weapon action: consume one rocket and spawn an `MT_ROCKET` projectile.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FireMissile(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 1);
    P_SpawnPlayerMissile(mo, MT_ROCKET);
}

/// Weapon action: consume `deh_bfg_cells_per_shot` cells and spawn
/// an `MT_BFG` projectile.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FireBFG(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    DecreaseAmmo(
        player,
        weaponinfo[(*player).readyweapon as usize].ammo,
        deh_bfg_cells_per_shot
    );
    P_SpawnPlayerMissile(mo, MT_BFG);
}

/// Weapon action: consume one cell, randomise the flash frame, and spawn an
/// `MT_PLASMA` projectile.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FirePlasma(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 1);

    P_SetPsprite(
        player,
        1,
        weaponinfo[(*player).readyweapon as usize].flashstate + (P_Random_class(PrClass::Plasma) & 1)
    );

    P_SpawnPlayerMissile(mo, MT_PLASMA);
}

/// Compute `bulletslope` by aiming in the player's facing direction and two
/// small side offsets so that near-miss shots stay roughly at the intended
/// target's height.
///
/// At the mbf21 tier the aim rides the masked twin
/// ([`super::mbf21::bullet_slope_masked_mbf21`]): dsda's own
/// `P_BulletSlope` is ONE shared spot called with
/// `dsda_PlayerAimBad(mo, mo->angle, &aim, mbf_features ? MF_FRIEND : 0)`
/// (`p_pspr.c:1019-1026`), feeding the whole native fire path (`:1060`,
/// `:1081`, `:1103`, `:1142`) and the weapon pointer (`:1295`) alike --
/// at the tier the cone ladder runs under the `MF_FRIEND` target mask
/// with killough 8/2/98's mask-free second pass (the `dsda_PlayerAimBad`
/// do-while, `dsda/aim.c:102-121`; no reset arm -- dsda commit
/// `962cf9719` moved `P_BulletSlope` onto that helper because the
/// `dsda_PlayerAim` reset arm desyncs MBF demos).
/// Note: dsda gates the mask at `mbf_features`; this tree adopts it at
/// mbf21 (the landed lower tiers stay byte-frozen -- the MBF-tier
/// adoption is F2-M4's ledger). The ladder draws no RNG, so the arm is
/// byte-neutral wherever no friendly thing stands in the aim cone.
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an initialised `mobj_t`;
/// map data must be initialised (the ladder runs the full traversal).
#[no_mangle]
pub unsafe extern "C" fn P_BulletSlope(mo: *mut mobj_t)
{
    // The ONE shared aim spot (dsda `p_pspr.c:1019-1026`): every tier
    // routes through the killough 8/2/98 ladder (`dsda_PlayerAimBad`,
    // `dsda/aim.c:90-123`) -- the mask is `mbf_features ? MF_FRIEND : 0`,
    // so below Mbf the do-while degenerates to the byte-frozen vanilla
    // cone (+1<<26, then -2<<26 net -1<<26, no second pass), while the
    // Mbf+ tiers aim friend-masked first and re-run the whole ladder
    // mask-free once, with the probe angle WALKED OFF between the
    // passes (no reset arm; dsda commit `962cf9719`). The pre-landing
    // shape split the vanilla ladder from the mbf21 helper and missed
    // the walked-off second pass at the Mbf tier -- the HR MAP05 tic-
    // 6103 puff desync.
    super::mbf21::bullet_slope_masked_mbf21(mo);
}

/// Fire a single hitscan bullet from `mo`, using the pre-computed
/// `bulletslope`.  If `accurate` is zero, a random horizontal spread is
/// applied.
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an initialised `mobj_t`.
/// `P_BulletSlope` must have been called before this function so that
/// `bulletslope` is valid.
#[no_mangle]
pub unsafe extern "C" fn P_GunShot(mo: *mut mobj_t, accurate: c_int)
{
    let damage    = dtmc::gunshot_roll(P_Random_class(PrClass::GunShot));
    let mut angle = (*mo).angle;

    if accurate == 0
        { angle = angle.wrapping_add(dtmc::spread_angle(P_Random_class(PrClass::Misfire), P_Random_class(PrClass::Misfire), 18)); }

    P_LineAttack(
        mo as *mut _ as *mut CffiMobj,
        angle,
        MISSILERANGE,
        bulletslope,
        damage
    );
}

/// Weapon action: fire the pistol (one accurate bullet, then spread on refire).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FirePistol(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    S_StartSound(mo as *mut c_void, Sfx::Pistol as c_int);

    P_SetMobjState(mo, S_PLAY_ATK2);
    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 1);

    P_SetPsprite(
        player,
        1,
        weaponinfo[(*player).readyweapon as usize].flashstate
    );

    P_BulletSlope(mo);
    P_GunShot(mo, ((*player).refire == 0) as c_int);
}

/// Weapon action: fire the shotgun (7 inaccurate pellets, 1 shell consumed).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FireShotgun(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    S_StartSound(mo as *mut c_void, Sfx::Shotgn as c_int);
    P_SetMobjState(mo, S_PLAY_ATK2);

    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 1);

    P_SetPsprite(
        player,
        1,
        weaponinfo[(*player).readyweapon as usize].flashstate
    );

    P_BulletSlope(mo);

    for _ in 0..7 { P_GunShot(mo, 0); }
}

/// Weapon action: fire the super shotgun (20 pellets with extra spread, 2
/// shells consumed).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_FireShotgun2(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    S_StartSound(mo as *mut c_void, Sfx::Dshtgn as c_int);
    P_SetMobjState(mo, S_PLAY_ATK2);

    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 2);

    P_SetPsprite(
        player,
        1,
        weaponinfo[(*player).readyweapon as usize].flashstate
    );

    P_BulletSlope(mo);

    for _ in 0..20
    {
        let damage    = dtmc::gunshot_roll(P_Random_class(PrClass::Shotgun));
        let mut angle = (*mo).angle;

        angle = angle.wrapping_add(dtmc::spread_angle(P_Random_class(PrClass::Shotgun), P_Random_class(PrClass::Shotgun), 19));
        P_LineAttack(
            mo as *mut _ as *mut CffiMobj,
            angle,
            MISSILERANGE,
            bulletslope + (((P_Random_class(PrClass::Shotgun) - P_Random_class(PrClass::Shotgun)) as c_int) << 5),
            damage
        );
    }
}

/// Weapon action: fire one chaingun bullet, alternating the flash frame
/// between `S_CHAIN1` and `S_CHAIN2` to match the current psprite state.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.  `psp` must point to the
/// weapon psprite slot which must currently be in state `S_CHAIN1` or
/// `S_CHAIN2`.
#[no_mangle]
pub unsafe extern "C" fn A_FireCGun(player: *mut PlayerT, psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    S_StartSound(mo as *mut c_void, Sfx::Pistol as c_int);

    if (*player).ammo[weaponinfo[(*player).readyweapon as usize].ammo as usize] == 0 { return; }

    P_SetMobjState(mo, S_PLAY_ATK2);
    DecreaseAmmo(player, weaponinfo[(*player).readyweapon as usize].ammo, 1);

    let flashstate   = weaponinfo[(*player).readyweapon as usize].flashstate;
    let state_offset = (*psp).
        state.
        cast::<State>().
        offset_from(&info::states[S_CHAIN1 as usize]);

    P_SetPsprite(player, 1, flashstate + state_offset as c_int);

    P_BulletSlope(mo);
    P_GunShot(mo, ((*player).refire == 0) as c_int);
}

/// Mobj action: spray the BFG tracers across a 90-degree arc centered on the
/// BFG ball's angle, dealing between 15 and 120 damage to each visible enemy.
///
/// Iterates 40 evenly-spaced angles, aims from `mo->target` (the originating
/// player), and spawns an `MT_EXTRABFG` explosion object on every hit target.
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an `mobj_t` whose `target` field
/// points to a valid player `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_BFGSpray(mo: *mut mobj_t)
{
    for i in 0..40
    {
        // ! The cone starts ANG90/2 below the ball's angle: angles below
        // ! that underflow the u32 and the reference's gcc build wraps
        // ! silently (angle_t arithmetic mod 2^32 is the cone's actual
        // ! geometry). Debug builds must not panic on it.
        let an = (*mo).
            angle.
            wrapping_sub(ANG90 / 2).
            wrapping_add((ANG90 / 40).wrapping_mul(i as u32));

        P_AimLineAttack(
            (*mo).target as *mut _ as *mut CffiMobj,
            an,
            16 * 64 * FRACUNIT
        );

        if linetarget.is_null() { continue; }

        P_SpawnMobj(
            (*linetarget).x,
            (*linetarget).y,
            (*linetarget).z + ((*linetarget).height >> 2),
            MT_EXTRABFG
        );

        let mut damage = 0;

        //* The 15-draw ladder bound has no unit vector (a hit target needs
        //* a blockmap world); it is guarded by the demo goldens alone -- do
        //* not retune `0..15` casually.
        for _ in 0..15 { damage = dtmc::spray_step(damage, P_Random_class(PrClass::Bfg)); }

        P_DamageMobj(
            linetarget as *mut mobj_t,
            (*mo).target,
            (*mo).target,
            damage
        );
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    /// Regression tests for mobjtype constants used by weapon fire functions.
    /// These caught an off-by-one bug where MT_ROCKET/MT_PLASMA/MT_BFG were
    /// all 1 too high, causing A_FireMissile to spawn plasma balls instead
    /// of rockets (which then crashed on the missing PLSS sprite in the
    /// shareware WAD).
    #[test]
    fn mobjtype_constants_match_info()
    {
        assert_eq!(MT_ROCKET, 33);
        assert_eq!(MT_PLASMA, 34);
        assert_eq!(MT_BFG, 35);
        assert_eq!(MT_PUFF, 37);
        assert_eq!(MT_EXTRABFG, 42);
    }

    /// Verify that the mobjinfo table entries at the projectile indices
    /// have the expected spawnstates.  This catches index-vs-table drift.
    #[test]
    fn projectile_mobjinfo_entries()
    {
        unsafe 
        {
            assert_eq!(
                info::mobjinfo[MT_ROCKET as usize].spawnstate,
                S_ROCKET,
                "mobjinfo[MT_ROCKET] should spawn S_ROCKET"
            );
            assert_eq!(
                info::mobjinfo[MT_PLASMA as usize].spawnstate,
                S_PLASBALL,
                "mobjinfo[MT_PLASMA] should spawn S_PLASBALL"
            );
            assert_eq!(
                info::mobjinfo[MT_BFG as usize].spawnstate,
                S_BFGSHOT,
                "mobjinfo[MT_BFG] should spawn S_BFGSHOT"
            );
            assert_eq!(
                info::mobjinfo[MT_EXTRABFG as usize].spawnstate,
                S_BFGEXP,
                "mobjinfo[MT_EXTRABFG] should spawn S_BFGEXP"
            );
        }
    }
}
