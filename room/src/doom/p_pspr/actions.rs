//! The weapon action functions that do not roll dice: idle bob and
//! fire gating (`A_WeaponReady`), refire/reload checks (`A_ReFire`,
//! `A_CheckReload`), the raise/lower animation (`A_Lower`, `A_Raise`),
//! the muzzle-flash overlays (`A_GunFlash`, `A_Light0/1/2`), the BFG
//! charge sound (`A_BFGsound`), the vanilla ammo-array overflow
//! emulation in `DecreaseAmmo` with the mbf21 `P_SubtractAmmo` arms
//! (amount selection + negative-ammo fix) gated inside it -- bit-exact
//! with the corresponding functions of `vendor/doomgeneric/p_pspr.c`
//! below the mbf21 tier.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::raw::c_int;

use crate::doom::c_ffi::{LOWERSPEED, RAISESPEED, WEAPONBOTTOM, WEAPONTOP};
use crate::doom::d_items::table::WPF_NOAUTOFIRE;
use crate::doom::d_items::{weaponinfo, WIF_ENABLEAPS};
use crate::doom::d_player::{PlayerT, PspdefT, NUMAMMO};
use crate::doom::info::{self, State, S_PLAY, S_PLAY_ATK1, S_PLAY_ATK2, S_SAW, S_NULL};
use crate::doom::m_fixed::{FixedMul, FRACUNIT};
use crate::doom::p_mobj::P_SetMobjState;
use crate::doom::p_telept::mobj_t;
use crate::doom::p_tick::leveltime;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::tables::{finecosine, finesine, FINEANGLES, FINEMASK};

use super::engine::{P_CheckAmmo, P_FireWeapon, P_SetPsprite, P_BringUpWeapon};
use super::state::{am_noammo, wp_bfg, wp_chainsaw, wp_missile, wp_nochange, BT_ATTACK, PST_DEAD};

/// `CF_INFINITE_AMMO` (dsda `d_player.h:72`, `0x04`): the cheat bit
/// dsda's `P_SubtractAmmo` leads with (`p_pspr.c:458`). `// !` The
/// value collides with this tree's vanilla `CF_NOMOMENTUM` byte (dsda
/// reworded that slot of the `cheats` word) and nothing WE produce
/// sets the bit -- but the savegame loader copies the `cheats` word
/// verbatim (`p_saveg/records.rs:550`), so a foreign save can arm it;
/// carried reference-exact; the twin notes in `p_pspr/engine.rs` and
/// `p_pspr/mbf21/util.rs` cover the same bit for `P_CheckAmmo` and
/// `A_ConsumeAmmo`.
const CF_INFINITE_AMMO: c_int = 0x04;

/// Weapon action: idle state — bob the weapon, check for fire or weapon
/// change, and return the player mobj to the walking state if it is still in
/// an attack state.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.  `psp` must point to the
/// weapon psprite slot.
#[no_mangle]
pub unsafe extern "C" fn A_WeaponReady(player: *mut PlayerT, psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;

    // Get out of attack state.
    let state_ptr = (*mo).state as *mut State;
    if std::ptr::eq(state_ptr, &info::states[S_PLAY_ATK1 as usize])
        || std::ptr::eq(state_ptr, &info::states[S_PLAY_ATK2 as usize])
    {
        P_SetMobjState(mo, S_PLAY);
    }

    if (*player).readyweapon == wp_chainsaw
        && std::ptr::eq((*psp).state as *mut State, &info::states[S_SAW as usize])
    {
        S_StartSound(mo as *mut c_void, Sfx::Sawidl as c_int);
    }

    // Check for change: if player is dead, put the weapon away.
    if (*player).pendingweapon != wp_nochange || (*player).health == 0
    {
        let newstate = weaponinfo[(*player).readyweapon as usize].downstate;
        P_SetPsprite(player, 0, newstate);
        return;
    }

    // Check for fire: the missile launcher and bfg do not auto fire.
    // mbf21 (dsda `p_pspr.c:614-618`): the hardcoded no-fire pair
    // becomes the ready weapon's `WPF_NOAUTOFIRE` flag -- the fire arm
    // opens on `!attackdown || !(flags & WPF_NOAUTOFIRE)`, and a
    // refused refire leaves `attackdown` set (only the release clears
    // it), so the weapon fires on a fresh press, never while held. The
    // default rows flag exactly the vanilla pair (`d_items.c:119`,
    // `:145`); below the tier the hardcoded pair stands byte-frozen.
    if (*player).cmd.buttons & BT_ATTACK != 0
    {
        let may_fire = if crate::doom::compat::queries::mbf21_weapon_ready_noautofire()
        {
            (weaponinfo[(*player).readyweapon as usize].flags & WPF_NOAUTOFIRE) == 0
        }
        else
        {
            (*player).readyweapon != wp_missile && (*player).readyweapon != wp_bfg
        };

        if (*player).attackdown == 0 || may_fire
        {
            (*player).attackdown = 1;
            P_FireWeapon(player);
            return;
        }
    }
    else { (*player).attackdown = 0; }

    // Bob the weapon based on movement speed.
    let mut angle = (128 * leveltime) as u32 & FINEMASK as u32;
    (*psp).sx = FRACUNIT + FixedMul((*player).bob, *finecosine.0.add(angle as usize));
    angle &= (FINEANGLES / 2 - 1) as u32;
    (*psp).sy = WEAPONTOP + FixedMul((*player).bob, finesine[angle as usize]);
}

/// Weapon action: allow re-firing without fully lowering the weapon.
///
/// If the attack button is still held and no weapon change is pending, increment
/// `refire` and call `P_FireWeapon`; otherwise reset `refire` and check ammo.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn A_ReFire(player: *mut PlayerT, _psp: *mut PspdefT)
{
    if (*player).cmd.buttons & BT_ATTACK != 0
        && (*player).pendingweapon == wp_nochange
        && (*player).health != 0
    {
        (*player).refire += 1;
        P_FireWeapon(player);
    }
    else
    {
        (*player).refire = 0;
        P_CheckAmmo(player);
    }
}

/// dsda's record-side injection latch (`boom_weapon_state_injection`,
/// dsda `p_pspr.c:665`): set when [`A_CheckReload`]'s downstate injection
/// fires. Write-only today -- the latch feeds `G_BuildTiccmd`'s autoswitch
/// path, which this tree does not carry (the T8a audit row 14); it lands
/// with the injection so the future record-side consumer finds the
/// reference state in place.
#[allow(non_upper_case_globals)] // ! Reason: dsda's exact global name (p_pspr.c:665), kept for the audit-sanctioned future record-side consumer
pub static mut boom_weapon_state_injection: bool = false;

/// Weapon action: check ammo and switch weapons if insufficient.
///
/// Used by the super shotgun after firing to ensure the player still has
/// shells before returning to the ready state.
///
/// mbf21 (dsda `p_pspr.c:666-677`, the T8a audit row 5): when the
/// `P_CheckAmmo` report is negative the weapon's down state is injected
/// immediately (`boom_weapon_state_injection` latched alongside) -- in old
/// Doom `P_CheckAmmo` started the lowering itself, which Boom's rewritten
/// switching lost; the injection tells the engine the reload frames need
/// not complete. The `P_CheckAmmo` call itself runs at every tier (its
/// own arms are the frozen per-tier shape); below mbf21 this function
/// adds nothing.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn A_CheckReload(player: *mut PlayerT, _psp: *mut PspdefT)
{
    if P_CheckAmmo(player) == 0 && crate::doom::compat::queries::mbf21_checkreload_downstate()
    {
        boom_weapon_state_injection = true;
        // position 0 is ps_weapon.
        P_SetPsprite(
            player,
            0,
            weaponinfo[(*player).readyweapon as usize].downstate,
        );
    }
}

/// Weapon action: scroll the weapon psprite down by `LOWERSPEED` each tic.
///
/// When the sprite reaches `WEAPONBOTTOM`, switches to the pending weapon
/// (or parks the weapon off-screen if the player is dead).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
/// `psp` must point to the weapon psprite slot.
#[no_mangle]
pub unsafe extern "C" fn A_Lower(player: *mut PlayerT, psp: *mut PspdefT)
{
    (*psp).sy += LOWERSPEED;

    // Is already down.
    if(*psp).sy < WEAPONBOTTOM { return; }

    // Player is dead.
    if (*player).playerstate == PST_DEAD
    {
        (*psp).sy = WEAPONBOTTOM;
        return;
    }

    // The old weapon has been lowered off the screen, so change the weapon
    // and start raising it.
    if (*player).health == 0
    {
        P_SetPsprite(player, 0, S_NULL);
        return;
    }

    (*player).readyweapon = (*player).pendingweapon;
    P_BringUpWeapon(player);
}

/// Weapon action: scroll the weapon psprite up by `RAISESPEED` each tic.
///
/// When the sprite reaches `WEAPONTOP`, transitions to the weapon's ready
/// state.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
/// `psp` must point to the weapon psprite slot.
#[no_mangle]
pub unsafe extern "C" fn A_Raise(player: *mut PlayerT, psp: *mut PspdefT)
{
    (*psp).sy -= RAISESPEED;

    if(*psp).sy > WEAPONTOP { return; }

    (*psp).sy = WEAPONTOP;

    let newstate = weaponinfo[(*player).readyweapon as usize].readystate;
    P_SetPsprite(player, 0, newstate);
}

/// Weapon action: set the player mobj to attack state 2 and activate the
/// muzzle-flash psprite.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_GunFlash(player: *mut PlayerT, _psp: *mut PspdefT)
{
    let mo = (*player).mo as *mut mobj_t;
    P_SetMobjState(mo, S_PLAY_ATK2);
    P_SetPsprite(
        player,
        1,
        weaponinfo[(*player).readyweapon as usize].flashstate,
    );
}

/// Weapon action: clear the extra-light boost (normal sector lighting).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn A_Light0(player: *mut PlayerT, _psp: *mut PspdefT) { (*player).extralight = 0; }

/// Weapon action: set the extra-light boost to +1 (used by pistol/shotgun
/// muzzle flash).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn A_Light1(player: *mut PlayerT, _psp: *mut PspdefT) { (*player).extralight = 1; }

/// Weapon action: set the extra-light boost to +2 (used by plasma / BFG
/// muzzle flash).
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn A_Light2(player: *mut PlayerT, _psp: *mut PspdefT) { (*player).extralight = 2; }

/// Weapon action: play the BFG charging sound.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub unsafe extern "C" fn A_BFGsound(player: *mut PlayerT, _psp: *mut PspdefT) { S_StartSound((*player).mo as *mut c_void, Sfx::Bfg as c_int); }

/// Subtract `amount` from the player's ammo for slot `ammonum`, emulating
/// the original C array-overflow behaviour: if `ammonum >= NUMAMMO` the
/// excess indexes into `maxammo` instead (Dehacked compatibility).
///
/// This is dsda's `P_SubtractAmmo` (`p_pspr.c:453-470`) fused with the
/// anchor's overflow arm, keeping every caller a weapon action in
/// `weapons.rs` (the seven native fire pointers -- fist/saw never
/// subtract, `p_pspr.c:914..1138` has no melee caller, matching
/// `spec.md:198`). The mbf21 arms (`T4b-i`, the T8a audit row 13):
///
/// - the `CF_INFINITE_AMMO` lead (`:458`) skips the decrement entirely
///   (structurally dead, see [`CF_INFINITE_AMMO`]);
/// - `mbf21 && ammonum == am_noammo` returns early (`:458`) -- a
///   dehacked-repointed fire pointer on a no-ammo weapon must not
///   trample the sentinel slot;
/// - the amount is the ready weapon's `ammopershot` column exactly when
///   it is deh-authoritative (`WIF_ENABLEAPS`, `:461-464`), the
///   pointer's vanilla amount when the marker is UNSET. The BFG case
///   spelled out: the C2 misc alias (`deh/apply.rs:892-901`) writes
///   `weaponinfo[wp_bfg].ammopershot` + `bfgcells_modified` but never
///   raises the marker (dsda `d_deh.c:2803-2807` likewise; only the
///   Weapon-block `Ammo per shot` key does, `apply.rs:819`), so a
///   Misc-only patch takes the pointer amount here -- value-equal to
///   the column only because the alias wrote both; conflicting patches
///   are the post-load mismatch I_Error's domain (`apply.rs:1279-1286`
///   = dsda `:3410-3416`);
/// - the negative-ammo fix (`:468-469`): below mbf21 the vanilla wrap
///   stands; at the tier the aps gate runs first (`P_CheckAmmo`
///   refuses `held < aps`, e.g. 1 < 10, before any fire pointer), so
///   the T8a audit's `A_FireCGun` `== 0` dry-check reach needs an
///   intervening drain and a dehacked-repointed state machine is the
///   honest reach.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`.
/// `ammonum` may legally exceed `NUMAMMO - 1`; the function handles that case.
pub(super) unsafe fn DecreaseAmmo(player: *mut PlayerT, ammonum: c_int, amount: c_int)
{
    // The cheat lead and the no-ammo early return (`p_pspr.c:458`):
    // `if (player->cheats & CF_INFINITE_AMMO || (mbf21 && ammotype ==
    // am_noammo)) return;`.
    if (*player).cheats & CF_INFINITE_AMMO != 0 { return; }

    let mbf21 = crate::doom::compat::queries::mbf21_subtract_aps();

    if mbf21 && ammonum == am_noammo { return; }

    if ammonum < NUMAMMO as c_int
    {
        // Amount selection (`:461-464`): `if (mbf21 &&
        // (weaponinfo[player->readyweapon].intflags & WIF_ENABLEAPS))
        // amount = weaponinfo[player->readyweapon].ammopershot; else
        // amount = vanilla_amount;`.
        let subtract = if mbf21
            && (weaponinfo[(*player).readyweapon as usize].intflags & WIF_ENABLEAPS) != 0
        {
            weaponinfo[(*player).readyweapon as usize].ammopershot
        }
        else { amount };

        // `// !` `ammopershot` is patch-authored (the T3d wrapping
        // policy) -- the subtract wraps exactly like the C int
        // arithmetic instead of panicking a debug build on the wrap.
        (*player).ammo[ammonum as usize] =
            (*player).ammo[ammonum as usize].wrapping_sub(subtract);

        // The negative-ammo fix (`:468-469`): `if (mbf21 &&
        // player->ammo[ammotype] < 0) player->ammo[ammotype] = 0;`.
        if mbf21 && (*player).ammo[ammonum as usize] < 0
        {
            (*player).ammo[ammonum as usize] = 0;
        }
    }
    else { (*player).maxammo[(ammonum - NUMAMMO as c_int) as usize] -= amount; }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::state::{
        am_cell, am_clip, deh_bfg_cells_per_shot, wp_chaingun, wp_fist, wp_pistol,
    };
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::clear_boom_demo_state;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The subtraction arm (dsda `p_pspr.c:461-464`): at the mbf21 tier
    /// a deh-authored column (`WIF_ENABLEAPS`) replaces the pointer's
    /// vanilla amount -- aps 3 drains 10 -> 7 where the vanilla tier
    /// subtracts the pointer amount 1 (10 -> 9) from the identical
    /// setup. With the column UNSET the pointer amount subtracts even
    /// at the tier.
    #[test]
    fn subtract_aps_replaces_the_pointer_amount_at_the_tier()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_aps = unsafe { weaponinfo[wp_pistol as usize].ammopershot };
        let saved_intflags = unsafe { weaponinfo[wp_pistol as usize].intflags };

        unsafe
        {
            weaponinfo[wp_pistol as usize].ammopershot = 3;
            weaponinfo[wp_pistol as usize].intflags = WIF_ENABLEAPS;

            // mbf21, column authored: 10 - 3.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.ammo[am_clip as usize] = 10;
            DecreaseAmmo(&mut player, am_clip, 1);
            assert_eq!(player.ammo[am_clip as usize], 7, "the aps column subtracts");

            // Vanilla, identical setup: the pointer amount 1 subtracts.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.ammo[am_clip as usize] = 10;
            DecreaseAmmo(&mut player, am_clip, 1);
            assert_eq!(player.ammo[am_clip as usize], 9, "vanilla subtracts the pointer amount");

            // mbf21 with the column UNSET: the marker keeps the column
            // inert, the pointer amount applies (10 - 1).
            weaponinfo[wp_pistol as usize].intflags = 0;
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.ammo[am_clip as usize] = 10;
            DecreaseAmmo(&mut player, am_clip, 1);
            assert_eq!(player.ammo[am_clip as usize], 9, "an UNSET column subtracts vanilla");
        }

        unsafe
        {
            weaponinfo[wp_pistol as usize].ammopershot = saved_aps;
            weaponinfo[wp_pistol as usize].intflags = saved_intflags;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The BFG nuance: at the tier the aps column wins over the
    /// pointer's `deh_bfg_cells_per_shot` amount exactly when it is
    /// deh-authoritative -- a deh `BFG Cells/Shot` write lands the
    /// column (`deh/apply.rs` alias, spec.md:201), so the 10-cell
    /// column drains 20 -> 10 while the vanilla amount (40) would
    /// clamp. Without the marker the pointer amount subtracts and the
    /// negative-ammo fix floors the overdraft at zero (20 - 40 -> 0,
    /// not -20); the vanilla tier keeps the raw negative.
    #[test]
    fn bfg_column_wins_when_authored_and_the_overdraft_floors()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_aps = unsafe { weaponinfo[wp_bfg as usize].ammopershot };
        let saved_intflags = unsafe { weaponinfo[wp_bfg as usize].intflags };
        let saved_cells = unsafe { deh_bfg_cells_per_shot };
        unsafe { deh_bfg_cells_per_shot = 40 };

        unsafe
        {
            weaponinfo[wp_bfg as usize].ammopershot = 10;
            weaponinfo[wp_bfg as usize].intflags = WIF_ENABLEAPS;

            // mbf21, column authored: the pointer amount 40 loses to
            // the column 10.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.ammo[am_cell as usize] = 20;
            DecreaseAmmo(&mut player, am_cell, deh_bfg_cells_per_shot);
            assert_eq!(player.ammo[am_cell as usize], 10, "the column wins the subtraction");

            // mbf21, column UNSET: the pointer amount 40 overdrafts,
            // the fix floors at zero. `// !` this synthetic state
            // (marker UNSET, column 10, bfgcells 40) is unreachable
            // through the deh surface -- arm-selection unit test only;
            // the real conflicting case is the mismatch I_Error.
            weaponinfo[wp_bfg as usize].intflags = 0;
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.ammo[am_cell as usize] = 20;
            DecreaseAmmo(&mut player, am_cell, deh_bfg_cells_per_shot);
            assert_eq!(player.ammo[am_cell as usize], 0, "the overdraft floors at zero");

            // Vanilla, identical overdraft: the negative stands.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_bfg;
            player.ammo[am_cell as usize] = 20;
            DecreaseAmmo(&mut player, am_cell, deh_bfg_cells_per_shot);
            assert_eq!(player.ammo[am_cell as usize], -20, "vanilla keeps the negative wrap");
        }

        unsafe
        {
            weaponinfo[wp_bfg as usize].ammopershot = saved_aps;
            weaponinfo[wp_bfg as usize].intflags = saved_intflags;
            deh_bfg_cells_per_shot = saved_cells;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The negative-ammo fix (the T8a audit row 13, dsda
    /// `p_pspr.c:468-469`): an aps larger than the held count drives
    /// the pool to the zero floor at the tier (reachable through
    /// `A_FireCGun`'s `== 0` vanilla dry check: 3 - aps 10), while
    /// Vanilla and Boom subtract the pointer amount (3 - 1) -- the
    /// column is not even read below the tier, so the pre-fix
    /// arithmetic stands untouched.
    #[test]
    fn negative_ammo_floors_at_the_tier_and_wraps_below()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_aps = unsafe { weaponinfo[wp_chaingun as usize].ammopershot };
        let saved_intflags = unsafe { weaponinfo[wp_chaingun as usize].intflags };

        unsafe
        {
            weaponinfo[wp_chaingun as usize].ammopershot = 10;
            weaponinfo[wp_chaingun as usize].intflags = WIF_ENABLEAPS;

            for (tier, expected) in
                [(Complevel::Mbf21, 0), (Complevel::Vanilla, 2), (Complevel::Boom, 2)]
            {
                set_live_complevel(tier);
                clear_boom_demo_state();
                let mut player = std::mem::zeroed::<PlayerT>();
                player.readyweapon = wp_chaingun;
                player.ammo[am_clip as usize] = 3;
                DecreaseAmmo(&mut player, am_clip, 1);
                assert_eq!(
                    player.ammo[am_clip as usize],
                    expected,
                    "{tier:?}: the clamp follows the tier"
                );
            }
        }

        unsafe
        {
            weaponinfo[wp_chaingun as usize].ammopershot = saved_aps;
            weaponinfo[wp_chaingun as usize].intflags = saved_intflags;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The no-ammo early return (`p_pspr.c:458`, the
    /// `mbf21 && ammotype == am_noammo` half): a fire pointer reached
    /// through a dehacked repoint on a no-ammo weapon subtracts
    /// nothing at the tier -- this tree's anchor shape tramples the
    /// `maxammo` overflow slot (am_noammo 5 >= NUMAMMO 4), which the
    /// vanilla tier keeps doing.
    #[test]
    fn noammo_fire_pointer_is_inert_at_the_tier()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        for (tier, expected) in [(Complevel::Mbf21, 50), (Complevel::Vanilla, 49)]
        {
            set_live_complevel(tier);
            clear_boom_demo_state();
            unsafe
            {
                let mut player = std::mem::zeroed::<PlayerT>();
                player.readyweapon = wp_fist;
                player.maxammo[1] = 50;
                DecreaseAmmo(&mut player, am_noammo, 1);
                assert_eq!(player.maxammo[1], expected, "{tier:?}: the sentinel slot");
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The cheat lead (`p_pspr.c:458`, the `CF_INFINITE_AMMO` half):
    /// the bit skips the native decrement entirely. Structurally dead
    /// (no writer; see [`CF_INFINITE_AMMO`]) but carried
    /// reference-exact and tier-independent.
    #[test]
    fn the_infinite_ammo_bit_skips_the_decrement()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        for tier in [Complevel::Vanilla, Complevel::Mbf21]
        {
            set_live_complevel(tier);
            clear_boom_demo_state();
            unsafe
            {
                let mut player = std::mem::zeroed::<PlayerT>();
                player.readyweapon = wp_pistol;
                player.ammo[am_clip as usize] = 10;
                player.cheats = CF_INFINITE_AMMO;
                DecreaseAmmo(&mut player, am_clip, 1);
                assert_eq!(player.ammo[am_clip as usize], 10, "{tier:?}: the bit is inert");
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// Fire feasibility through the real `P_FireWeapon` gate (dsda
    /// `p_pspr.c:480`): aps 10 with 5 rounds refuses at the tier -- the
    /// mobj attack state, the psprite, the ammo and the pending weapon
    /// all stay put. The vanilla tier passes the identical setup
    /// through `P_CheckAmmo` (the count-1 arm; the full fire chain
    /// itself is the golden-suite surface, it needs a blockmap world).
    /// The `A_ReFire` refire-counting flow rides the same gate (dsda
    /// `:407` landed with the fix-round-1 count arm): `refire`
    /// increments before the refusing call, the psprite stays put.
    #[test]
    fn fire_gate_refuses_under_aps_at_the_tier()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_aps = unsafe { weaponinfo[wp_pistol as usize].ammopershot };
        unsafe { weaponinfo[wp_pistol as usize].ammopershot = 10 };

        unsafe
        {
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.pendingweapon = wp_nochange;
            player.ammo[am_clip as usize] = 5;
            P_FireWeapon(&mut player);
            assert!(player.psprites[0].state.is_null(), "the weapon did not fire");
            assert_eq!(player.ammo[am_clip as usize], 5, "no ammo moved");
            assert_eq!(player.pendingweapon, wp_nochange, "the switch stays deferred");

            // The refire flow: held fire counts `refire` first, then
            // the refusing gate stops the re-fire.
            player.refire = 0;
            player.cmd.buttons = BT_ATTACK;
            player.health = 100;
            A_ReFire(&mut player, std::ptr::null_mut());
            assert_eq!(player.refire, 1, "the refire counted");
            assert!(player.psprites[0].state.is_null(), "the re-fire was refused");
            assert_eq!(player.ammo[am_clip as usize], 5, "still no ammo moved");

            // Vanilla parity of the gate: the identical 5-round setup
            // passes (count 1), so the tier difference is the gate.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.readyweapon = wp_pistol;
            player.pendingweapon = wp_nochange;
            player.ammo[am_clip as usize] = 5;
            assert_eq!(P_CheckAmmo(&mut player), 1, "vanilla counts 1: the gate passes");
        }

        unsafe { weaponinfo[wp_pistol as usize].ammopershot = saved_aps };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The mbf21 downstate injection (T8a audit row 5; dsda
    /// `p_pspr.c:666-677`): an ammo-dry `A_CheckReload` drops the weapon
    /// into the ready weapon's down state at the tier and latches
    /// `boom_weapon_state_injection`. The frozen half: at Boom/Mbf the
    /// psprite stays put (`P_CheckAmmo` defers the switch, the codepointer
    /// adds nothing) and the latch never sets; at Vanilla the latch never
    /// sets either -- the same down state arrives through `P_CheckAmmo`'s
    /// own switch-here arm, not through the injection.
    #[test]
    fn checkreload_injects_the_downstate_at_the_tier_only()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let downstate_of_pistol = unsafe { weaponinfo[wp_pistol as usize].downstate };

        for (tier, injected, psprite_lowered_by_injection) in
            [
                (Complevel::Mbf21, true, true),
                (Complevel::Vanilla, false, false),
                (Complevel::Boom, false, false),
                (Complevel::Mbf, false, false),
            ]
        {
            set_live_complevel(tier);
            clear_boom_demo_state();
            unsafe { boom_weapon_state_injection = false };

            unsafe
            {
                let mut player = std::mem::zeroed::<PlayerT>();
                player.readyweapon = wp_pistol;
                player.pendingweapon = wp_nochange;
                player.ammo[am_clip as usize] = 0;
                assert_eq!(P_CheckAmmo(&mut player), 0, "{tier:?}: the dry gate");
                if tier == Complevel::Vanilla
                {
                    // P_CheckAmmo's own switch-here arm lowers the weapon
                    // at the vanilla tier (BoomCheckAmmoNoSwitch is off).
                    assert!(!player.psprites[0].state.is_null(), "{tier:?}: pre-lowered");
                }
                else
                {
                    // The deferred-switch tiers keep the psprite put.
                    assert!(player.psprites[0].state.is_null(), "{tier:?}: still put");
                }

                A_CheckReload(&mut player, std::ptr::null_mut());

                let psprite_state = player.psprites[0].state as *mut info::State;
                if psprite_lowered_by_injection
                {
                    assert_eq!(
                        psprite_state,
                        &info::states[downstate_of_pistol as usize] as *const info::State as *mut info::State,
                        "{tier:?}: the down state was injected"
                    );
                }
                else if tier == Complevel::Vanilla
                {
                    // Vanilla lowers through P_CheckAmmo's own arm; the
                    // injected latch stays cold.
                    assert_eq!(
                        psprite_state,
                        &info::states[downstate_of_pistol as usize] as *const info::State as *mut info::State,
                        "vanilla: P_CheckAmmo's own switch-here arm lowered"
                    );
                }
                else
                {
                    assert!(
                        psprite_state.is_null(),
                        "{tier:?}: the deferred-switch shape keeps the psprite put"
                    );
                }
                let latched = boom_weapon_state_injection;
                assert_eq!(
                    latched, injected,
                    "{tier:?}: the injection latch"
                );
            }
        }

        unsafe { boom_weapon_state_injection = false };
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
