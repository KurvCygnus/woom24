//! The psprite state-machine engine: `P_SetPsprite` (the runner that
//! invokes the `A_*` action functions stored in the `states` table),
//! the raise/lower/fire orchestration (`P_BringUpWeapon`,
//! `P_CheckAmmo`, `P_FireWeapon`, `P_DropWeapon`), the level-start
//! setup, and the per-tic clock (`P_SetupPsprites`,
//! `P_MovePsprites`) -- bit-exact with the corresponding functions of
//! `vendor/doomgeneric/p_pspr.c`. Also carries the dead-but-kept
//! `P_CalcSwing` (zero callers in both trees; anchor-kept for C
//! parity).

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::raw::c_int;

use crate::doom::c_ffi::WEAPONBOTTOM;
use crate::doom::d_items::table::WPF_SILENT;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_mode::{commercial, shareware};
use crate::doom::d_player::{PlayerT, PspdefT, NUMPSPRITES};
use crate::doom::doomstat::gamemode;
use crate::doom::info::{self, State, S_PLAY_ATK1};
use crate::doom::m_fixed::{FixedMul, FRACBITS, FRACUNIT};
use crate::doom::p_enemy::P_NoiseAlert;
use crate::doom::p_mobj::P_SetMobjState;
use crate::doom::p_telept::mobj_t;
use crate::doom::p_tick::leveltime;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::tables::{finesine, FINEANGLES, FINEMASK};

/// `CF_INFINITE_AMMO` (dsda `d_player.h:72`, `0x04`): the cheat bit
/// [`P_CheckAmmo`]'s early-true leads with (dsda `p_pspr.c:417`).
/// `// !` The value collides with this tree's vanilla `CF_NOMOMENTUM`
/// byte (dsda reworded that slot of the `cheats` word) and nothing WE
/// produce sets the bit -- but the savegame loader copies the `cheats`
/// word verbatim (`p_saveg/records.rs:550`), so a foreign save can arm
/// it (value-colliding with `CF_NOMOMENTUM`), and the ungated
/// early-true would then skip decrements at vanilla. Carried
/// reference-exact; its future writer must land with dsda's semantics
/// (the twin note in `p_pspr/mbf21/util.rs` covers the same bit for
/// `A_ConsumeAmmo`).
const CF_INFINITE_AMMO: c_int = 0x04;

use super::state::{
    am_cell, am_clip, am_misl, am_noammo, am_shell, deh_bfg_cells_per_shot, swingx, swingy,
    wp_bfg, wp_chainsaw, wp_chaingun, wp_fist, wp_missile, wp_nochange, wp_pistol, wp_plasma,
    wp_shotgun, wp_supershotgun,
};

/// Transition a psprite slot to a new state, running action functions until a
/// non-zero tic count is reached or the state chain ends.
///
/// Mirrors `P_SetPsprite` in `p_pspr.c`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
/// `position` must be in `0..NUMPSPRITES`.  `stnum` must be a valid state
/// index or `S_NULL` (0).
#[no_mangle]
pub unsafe extern "C" fn P_SetPsprite(player: *mut PlayerT, position: c_int, stnum: c_int)
{
    let psp = (*player).psprites.as_mut_ptr().add(position as usize);

    let mut stnum = stnum;
    loop
    {
        if stnum == 0
        {
            (*psp).state = std::ptr::null_mut();
            break;
        }

        let state = &mut info::states[stnum as usize] as *mut State;
        (*psp).state = state as *mut crate::doom::d_player::state_t;
        (*psp).tics = (*state).tics;

        if (*state).misc1 != 0
        {
            (*psp).sx = (*state).misc1 << FRACBITS;
            (*psp).sy = (*state).misc2 << FRACBITS;
        }

        // Call action routine.
        if let Some(action) = (*state).action
        {
            let action: unsafe extern "C" fn(*mut PlayerT, *mut PspdefT) =
                std::mem::transmute(action);
            action(player, psp);
            if(*psp).state.is_null() { break; }
        }

        // Read nextstate from psp->state (action may have changed it).
        stnum = ((*psp).state as *mut State).read().nextstate;

        if(*psp).tics != 0 { break; }
    }
}

/// dsda's `P_SetPspritePtr` (`p_pspr.c:97-155`): [`P_SetPsprite`]'s
/// state-runner loop on the CALLER's psprite slot -- the mbf21 weapon
/// jump family (`A_WeaponJump` / `A_CheckAmmo` / `A_RefireTo`) receives
/// the running `psp` and must re-point THAT slot, not a position-indexed
/// one (vanilla never needed the ptr spelling, so this landed with the
/// C3 weapon batch). The loop is [`P_SetPsprite`]'s verbatim twin minus
/// the slot computation; no C declarer exists for the dsda-only name,
/// so it stays an unexported Rust entry (zero wasm export churn).
///
/// # Safety
///
/// Same contract as [`P_SetPsprite`]: `player` must be a valid,
/// non-null pointer to an initialised `PlayerT`; `psp` must point into
/// that player's `psprites`; `stnum` must be a valid state index or 0.
pub unsafe extern "C" fn P_SetPspritePtr(player: *mut PlayerT, psp: *mut PspdefT, stnum: c_int)
{
    let mut stnum = stnum;
    loop
    {
        if stnum == 0
        {
            (*psp).state = std::ptr::null_mut();
            break;
        }

        let state = &mut info::states[stnum as usize] as *mut State;
        (*psp).state = state as *mut crate::doom::d_player::state_t;
        (*psp).tics = (*state).tics;

        if (*state).misc1 != 0
        {
            (*psp).sx = (*state).misc1 << FRACBITS;
            (*psp).sy = (*state).misc2 << FRACBITS;
        }

        // Call action routine.
        if let Some(action) = (*state).action
        {
            let action: unsafe extern "C" fn(*mut PlayerT, *mut PspdefT) =
                std::mem::transmute(action);
            action(player, psp);
            if(*psp).state.is_null() { break; }
        }

        // Read nextstate from psp->state (action may have changed it).
        stnum = ((*psp).state as *mut State).read().nextstate;

        if(*psp).tics != 0 { break; }
    }
}

/// Recompute the horizontal (`swingx`) and vertical (`swingy`) weapon-bob
/// offsets for the current tic using the player's `bob` amplitude.
///
/// Dead in both trees (zero callers upstream and here); anchor-kept for
/// C parity -- see the module mapping table.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_CalcSwing(player: *mut PlayerT)
{
    let swing = (*player).bob;

    let mut angle = (FINEANGLES as c_int / 70 * leveltime) & FINEMASK;
    swingx = FixedMul(swing, finesine[angle as usize]);

    angle = (FINEANGLES as c_int / 70 * leveltime + FINEANGLES as c_int / 2) & FINEMASK;
    swingy = -FixedMul(swingx, finesine[angle as usize]);
}

/// Begin the raise animation for the pending weapon by setting the weapon
/// psprite to its `upstate` and positioning it at `WEAPONBOTTOM`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_BringUpWeapon(player: *mut PlayerT)
{
    if(*player).pendingweapon == wp_nochange { (*player).pendingweapon = (*player).readyweapon; }

    if(*player).pendingweapon == wp_chainsaw { S_StartSound((*player).mo as *mut c_void, Sfx::Sawup as c_int); }

    let newstate = weaponinfo[(*player).pendingweapon as usize].upstate;

    (*player).pendingweapon = wp_nochange;
    // killough 12/98 (dsda `p_pspr.c`, P_BringUpWeapon tail): at the MBF
    // tiers the weapon starts raising from TWO units below the screen
    // bottom so the pistol never draws visibly at the low point; the
    // vanilla start stays byte-frozen below.
    (*player).psprites[0].sy = if crate::doom::compat::queries::mbf_engine_fixes()
    {
        WEAPONBOTTOM + 2 * FRACUNIT
    }
    else
    {
        WEAPONBOTTOM
    };

    P_SetPsprite(player, 0, newstate);
}

/// Return `1` if the player has enough ammo to fire the ready weapon, `0`
/// otherwise.  When out of ammo, selects the next best weapon and begins
/// lowering the current one.
///
/// At the mbf21 tier the count is the ready weapon's `ammopershot`
/// column, replacing the vanilla 1/2/BFG-cells ladder wholesale (dsda
/// `p_pspr.c:408-410` -- the BFG reads `weaponinfo[wp_bfg].ammopershot`
/// there, NOT `deh_bfg_cells_per_shot`), and the sufficient
/// early-return leads with the `CF_INFINITE_AMMO` cheat bit
/// (`:417`). Lower tiers keep the vanilla ladder byte-frozen.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_CheckAmmo(player: *mut PlayerT) -> c_int
{
    let ammo = weaponinfo[(*player).readyweapon as usize].ammo;

    let count: c_int = if crate::doom::compat::queries::mbf21_check_ammo_aps()
    {
        weaponinfo[(*player).readyweapon as usize].ammopershot
    }
    else if (*player).readyweapon == wp_bfg
    {
        deh_bfg_cells_per_shot
    }
    else if(*player).readyweapon == wp_supershotgun { 2 }
    else { 1 };

    if (*player).cheats & CF_INFINITE_AMMO != 0
        || ammo == am_noammo
        || (*player).ammo[ammo as usize] >= count
    {
        return 1;
    }

    // Out of ammo, pick a weapon to change to.
    //
    // killough 3/22/98 (boom p_pspr.c:250-262): for old demos the switch
    // happens here and now; for Boom games it belongs to the
    // G_BuildTiccmd interface -- during playback pendingweapon stays
    // untouched and the weapon is not lowered.
    if !crate::doom::compat::queries::check_ammo_no_switch()
    {
        loop
        {
            if (*player).weaponowned[wp_plasma as usize] != 0
                && (*player).ammo[am_cell as usize] != 0
                && gamemode != shareware
            {
                (*player).pendingweapon = wp_plasma;
            }
            else if(*player).weaponowned[wp_supershotgun as usize] != 0
                && (*player).ammo[am_shell as usize] > 2
                && gamemode == commercial
            {
                (*player).pendingweapon = wp_supershotgun;
            }
            else if(*player).weaponowned[wp_chaingun as usize] != 0
                && (*player).ammo[am_clip as usize] != 0
            {
                (*player).pendingweapon = wp_chaingun;
            }
            else if(*player).weaponowned[wp_shotgun as usize] != 0
                && (*player).ammo[am_shell as usize] != 0
            {
                (*player).pendingweapon = wp_shotgun;
            }
            else if(*player).ammo[am_clip as usize] != 0 { (*player).pendingweapon = wp_pistol; }
            else if(*player).weaponowned[wp_chainsaw as usize] != 0 { (*player).pendingweapon = wp_chainsaw; }
            else if(*player).weaponowned[wp_missile as usize] != 0
                && (*player).ammo[am_misl as usize] != 0
            {
                (*player).pendingweapon = wp_missile;
            }
            else if(*player).weaponowned[wp_bfg as usize] != 0
                && (*player).ammo[am_cell as usize] > 40
                && gamemode != shareware
            {
                (*player).pendingweapon = wp_bfg;
            }
            else { (*player).pendingweapon = wp_fist; }

            if(*player).pendingweapon != wp_nochange { break; }
        }

        P_SetPsprite(
            player,
            0,
            weaponinfo[(*player).readyweapon as usize].downstate,
        );
    }

    0
}

/// Check ammo and, if sufficient, put the player mobj into the attack state
/// and transition the weapon psprite to its attack state.  Also alerts nearby
/// monsters via `P_NoiseAlert`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn P_FireWeapon(player: *mut PlayerT)
{
    if P_CheckAmmo(player) == 0 { return; }

    P_SetMobjState((*player).mo as *mut mobj_t, S_PLAY_ATK1);
    let newstate = weaponinfo[(*player).readyweapon as usize].atkstate;
    P_SetPsprite(player, 0, newstate);

    // mbf21 (dsda `p_pspr.c:516`): `if (hexen || !(weaponinfo[..].flags
    // & WPF_SILENT)) P_NoiseAlert(...)` with hexen dead in this tree --
    // `WPF_SILENT` suppresses the monster-alert side effect, NOT the
    // fire sound (the sound dispatch stays with the atkstate's own
    // action frames in both trees). Below the tier the alert is
    // unconditional, byte-frozen.
    if !(crate::doom::compat::queries::mbf21_fire_silent()
        && (weaponinfo[(*player).readyweapon as usize].flags & WPF_SILENT) != 0)
    {
        P_NoiseAlert((*player).mo as *mut mobj_t, (*player).mo as *mut mobj_t);
    }
}

/// Begin lowering the current weapon (called on player death or weapon switch).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_DropWeapon(player: *mut PlayerT)
{
    P_SetPsprite(
        player,
        0,
        weaponinfo[(*player).readyweapon as usize].downstate,
    );
}

/// Initialise the player's psprite slots and begin raising the current weapon.
///
/// Called at the start of each level for every active player.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_SetupPsprites(player: *mut PlayerT)
{
    for i in 0..NUMPSPRITES { (*player).psprites[i].state = std::ptr::null_mut(); }

    (*player).pendingweapon = (*player).readyweapon;
    P_BringUpWeapon(player);
}

/// Advance the psprite state machine for all slots each tic and copy the
/// weapon slot's position to the flash slot.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_MovePsprites(player: *mut PlayerT)
{
    let mut psp = (*player).psprites.as_mut_ptr();

    for i in 0..NUMPSPRITES
    {
        let state = (*psp).state as *mut State;
        if !state.is_null()
        {
            // Drop tic count and possibly change state.
            // A -1 tic count never changes.
            if (*psp).tics != -1
            {
                (*psp).tics -= 1;
                if(*psp).tics == 0 { P_SetPsprite(player, i as c_int, (*state).nextstate); }
            }
        }
        psp = psp.add(1);
    }

    (*player).psprites[1].sx = (*player).psprites[0].sx;
    (*player).psprites[1].sy = (*player).psprites[0].sy;
}

#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::state::{am_misl, wp_fist, wp_missile, wp_nochange};
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// Site test for the `P_CheckAmmo` no-switch arm (`boom p_pspr.c
    /// :250-262`): out of ammo, the vanilla arm switches weapons here
    /// and now (pendingweapon + the lowering psprite), while the Boom
    /// arm leaves `pendingweapon` untouched -- the switch belongs to the
    /// recording-side `G_BuildTiccmd` and must not run during playback.
    /// The gate is a plain Boom-engine query: byte-INDEPENDENT.
    #[test]
    fn check_ammo_no_switch_leaves_pendingweapon_untouched_at_boom()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let out_of_ammo_player = || unsafe
        {
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_missile;
            player.pendingweapon = wp_nochange;
            player.ammo[am_misl as usize] = 0;
            player
        };

        // Vanilla: the switch happens here and now -- fist is the only
        // weapon left (everything else is unowned/dry).
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        let mut player = out_of_ammo_player();
        let rtn = unsafe { P_CheckAmmo(&mut player) };
        assert_eq!(rtn, 0);
        assert_eq!(player.pendingweapon, wp_fist, "vanilla switches to the fist");

        // Boom, byte 0: pendingweapon untouched, no lowering psprite.
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        let mut player = out_of_ammo_player();
        let rtn = unsafe { P_CheckAmmo(&mut player) };
        assert_eq!(rtn, 0);
        assert_eq!(player.pendingweapon, wp_nochange, "Boom keeps the pending weapon");
        assert!(player.psprites[0].state.is_null(), "no lowering psprite started");

        // Boom, byte 1: the gate is byte-INDEPENDENT -- still untouched.
        latch_boom_demo_state(true, Default::default());
        let mut player = out_of_ammo_player();
        let rtn = unsafe { P_CheckAmmo(&mut player) };
        assert_eq!(rtn, 0);
        assert_eq!(player.pendingweapon, wp_nochange);

        // Restore the session defaults.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The mbf21 count arm (fix round 1; dsda `p_pspr.c:408-410`)
    /// reads `weaponinfo[wp_bfg].ammopershot`, NOT
    /// `deh_bfg_cells_per_shot` (`:411-412` is the NON-mbf21 arm):
    /// with the Weapon-block aps column at 10 and the BFG cells/shot
    /// value at its 40 default, 20 cells pass (20 >= 10) where a
    /// bfgcells read would refuse (20 < 40). Plus the early-true's
    /// cheat lead (`:417`): the (writer-less, see
    /// [`CF_INFINITE_AMMO`]) `CF_INFINITE_AMMO` bit short-circuits a
    /// dry weapon before the switch arm.
    #[test]
    fn check_ammo_counts_the_bfg_aps_column_and_the_cheat_bit_at_the_tier()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        set_live_complevel(Complevel::Mbf21);
        clear_boom_demo_state();

        let saved_aps = unsafe { weaponinfo[wp_bfg as usize].ammopershot };
        unsafe { weaponinfo[wp_bfg as usize].ammopershot = 10 };

        unsafe
        {
            // 20 cells: the aps column passes; the bfgcells read would
            // refuse. The dry arm never runs, the switch stays put.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.pendingweapon = wp_nochange;
            player.ammo[am_cell as usize] = 20;
            assert_eq!(P_CheckAmmo(&mut player), 1, "20 >= aps 10");
            assert_eq!(player.pendingweapon, wp_nochange);

            // 5 cells: dry under the column (5 < 10); at the mbf21
            // tier the switch is deferred, pendingweapon stays put.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.pendingweapon = wp_nochange;
            player.ammo[am_cell as usize] = 5;
            assert_eq!(P_CheckAmmo(&mut player), 0, "5 < aps 10");
            assert_eq!(player.pendingweapon, wp_nochange);

            // The cheat early-true: a DRY pistol returns 1 before the
            // switch arm, then behaves normally with the bit cleared.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.pendingweapon = wp_nochange;
            player.ammo[am_clip as usize] = 0;
            player.cheats = CF_INFINITE_AMMO;
            assert_eq!(P_CheckAmmo(&mut player), 1, "the infinite-ammo bit early-trues");
            player.cheats = 0;
            assert_eq!(P_CheckAmmo(&mut player), 0, "dry without the bit refuses");
            assert_eq!(player.pendingweapon, wp_nochange);
        }

        unsafe { weaponinfo[wp_bfg as usize].ammopershot = saved_aps };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// Lower-tier byte-freeze (fix round 1): the vanilla 1/2/BFG-cells
    /// ladder survives below the mbf21 tier (dsda's `else` arms,
    /// `p_pspr.c:411-416`). The boundaries are picked so an aps-arm
    /// leak would flip them: the ssg column reads 1 (vanilla count 2),
    /// and the BFG boundary rides the MUTABLE BFGCELLS value (41 makes
    /// 40 cells dry while the weapon column, 40, would pass).
    #[test]
    fn check_ammo_lower_tiers_keep_the_vanilla_ladder()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_cells = unsafe { deh_bfg_cells_per_shot };
        unsafe { deh_bfg_cells_per_shot = 41 };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();

        unsafe
        {
            // TRUE boundaries: 1 clip / 2 shells / the cells value.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.ammo[am_clip as usize] = 1;
            assert_eq!(P_CheckAmmo(&mut player), 1, "the count-1 arm");

            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_supershotgun;
            player.ammo[am_shell as usize] = 2;
            assert_eq!(P_CheckAmmo(&mut player), 1, "the count-2 arm");

            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.ammo[am_cell as usize] = 41;
            assert_eq!(P_CheckAmmo(&mut player), 1, "the BFGCELLS arm");

            // FALSE boundaries: an aps leak would read the ssg column
            // (1) and the bfg column (40) and early-true both.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_supershotgun;
            player.pendingweapon = wp_nochange;
            player.ammo[am_shell as usize] = 1;
            assert_eq!(P_CheckAmmo(&mut player), 0, "1 < 2: dry under the ladder");
            assert_eq!(player.pendingweapon, wp_fist, "vanilla switches here");

            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.pendingweapon = wp_nochange;
            player.ammo[am_cell as usize] = 40;
            assert_eq!(P_CheckAmmo(&mut player), 0, "40 < 41: dry under BFGCELLS");

            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.pendingweapon = wp_nochange;
            player.ammo[am_clip as usize] = 0;
            assert_eq!(P_CheckAmmo(&mut player), 0, "0 < 1: dry");
        }

        // Boom, byte 0: the same ladder with the deferred switch.
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());

        unsafe
        {
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_supershotgun;
            player.pendingweapon = wp_nochange;
            player.ammo[am_shell as usize] = 1;
            assert_eq!(P_CheckAmmo(&mut player), 0, "the count-2 arm at Boom");
            assert_eq!(player.pendingweapon, wp_nochange, "Boom defers the switch");
        }

        unsafe { deh_bfg_cells_per_shot = saved_cells };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
