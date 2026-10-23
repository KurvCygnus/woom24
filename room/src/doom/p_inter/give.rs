//! The `P_Give*` pickup helpers: ammo, weapon, body (health), armor,
//! card, and power grants over the shared `PlayerT` surfaces -- bit-
//! exact with the corresponding half of `vendor/doomgeneric/p_inter.c`
//! below the mbf21 tier, whose `P_GiveAmmoAutoSwitch` pickup-switch
//! ladder rides `p_give_ammo` (`T4b-i`).

#![allow(non_snake_case, non_upper_case_globals)]

use std::os::raw::c_int;

use crate::doom::d_items::table::{WPF_AUTOSWITCHFROM, WPF_NOAUTOSWITCHTO};
use crate::doom::d_items::weaponinfo;
use crate::doom::d_player::{consoleplayer, players, PlayerT, NUMWEAPONS};
use crate::doom::g_game::{deathmatch, gameskill, netgame};
use crate::i_error;
use crate::doom::info::MF_SHADOW;
use crate::doom::p_telept::mobj_t;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;

use super::consts::{
    am_cell, am_clip, am_misl, am_noammo, am_shell, pw_infrared, pw_invulnerability,
    pw_invisibility, pw_ironfeet,
    pw_strength, sk_baby, sk_nightmare, wp_chaingun, wp_fist, wp_missile, wp_pistol, wp_plasma,
    wp_shotgun, BONUSADD, INFRATICS, INVULNTICS, INVISTICS, IRONTICS, MAXHEALTH, NUMAMMO,
};
use super::state::clipammo;

// ---------------------------------------------------------------------------
// P_GiveAmmo
// ---------------------------------------------------------------------------

/// Attempt to give the player `num` clip-loads of ammo type `ammo`.
///
/// `num` is a multiplier applied to `clipammo[ammo]`.  A value of `0`
/// gives half a clip (used when picking up a dropped weapon).  On skill
/// levels `sk_baby` and `sk_nightmare` the final count is doubled.
///
/// Returns `1` if any ammo was actually added; `0` if the player was
/// already at maximum or the ammo type is `am_noammo`.  As a side-effect,
/// if the player had zero ammo of this type before the pickup, a more
/// appropriate weapon may be queued as `pendingweapon` -- at the mbf21
/// tier the queue decision is [`p_give_ammo_auto_switch`]'s flag/aps
/// ladder wholesale (run for ANY prior count, dsda `p_inter.c:191-192`),
/// the vanilla zero-then-ladder arm otherwise.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`.
/// Global mutable statics `maxammo`, `clipammo`, `gameskill` must only be
/// accessed from the game-logic thread.
#[no_mangle]
pub unsafe extern "C" fn P_GiveAmmo(player: *mut PlayerT, ammo: c_int, num: c_int) -> c_int { p_give_ammo(&mut *player, ammo, num) }

/// Rust-side body of [`P_GiveAmmo`]. Takes `&mut PlayerT` so callers can
/// pass an existing borrow without re-deriving a second `&mut` from the
/// same raw pointer (which would violate aliasing rules).
pub(super) unsafe fn p_give_ammo(player: &mut PlayerT, ammo: c_int, mut num: c_int) -> c_int
{
    if ammo == am_noammo { return 0; }
    if ammo > NUMAMMO as c_int { i_error!("P_GiveAmmo: bad type"); }
    let idx = ammo as usize;
    if player.ammo[idx] == player.maxammo[idx] { return 0; }
    if num != 0 { num *= clipammo[idx]; }
    else { num = clipammo[idx] / 2; }
    if gameskill == sk_baby || gameskill == sk_nightmare { num <<= 1; }
    let oldammo = player.ammo[idx];
    player.ammo[idx] += num;
    if player.ammo[idx] > player.maxammo[idx] { player.ammo[idx] = player.maxammo[idx]; }

    // mbf21 (dsda `p_inter.c:191-192`): the vanilla early-out and the
    // hardcoded ladder below do not run at the tier -- the pickup
    // switch decision is the flag/aps ladder wholesale
    // (`P_GiveAmmoAutoSwitch` always returns true).
    if crate::doom::compat::queries::mbf21_pickup_autoswitch()
    {
        p_give_ammo_auto_switch(player, ammo, oldammo);
        return 1;
    }

    if oldammo != 0 { return 1; }
    match ammo
    {
        am_clip if player.readyweapon == wp_fist =>
        {
            if player.weaponowned[wp_chaingun as usize] != 0 { player.pendingweapon = wp_chaingun; }
            else { player.pendingweapon = wp_pistol; }
        }
        am_shell
            if (player.readyweapon == wp_fist || player.readyweapon == wp_pistol)
                && player.weaponowned[wp_shotgun as usize] != 0 =>
        {
            player.pendingweapon = wp_shotgun;
        }
        am_cell
            if (player.readyweapon == wp_fist || player.readyweapon == wp_pistol)
                && player.weaponowned[wp_plasma as usize] != 0 =>
        {
            player.pendingweapon = wp_plasma;
        }
        am_misl
            if player.readyweapon == wp_fist && player.weaponowned[wp_missile as usize] != 0 => { player.pendingweapon = wp_missile; }
        _ => {}
    }
    1
}

/// dsda's `P_GiveAmmoAutoSwitch` (`p_inter.c:134-160`), the mbf21
/// pickup-switch decision dispatched from [`p_give_ammo`]: when the
/// ready weapon allows being switched away from (`WPF_AUTOSWITCHFROM`)
/// and the pickup is for a different ammo type, the HIGHEST-ranking
/// (by index) owned weapon that uses the picked-up ammo, is not
/// `WPF_NOAUTOSWITCHTO`, and crossed its `ammopershot`-counted
/// sufficiency boundary with THIS pickup (`ammopershot > oldammo &&
/// ammopershot <= new ammo`, `p_inter.c:149-150`, the spec.md:181-188
/// rows) is queued as the pending weapon. The vanilla tier's
/// "only from zero, one hardcoded target" shape is replaced outright:
/// the count reads the aps COLUMN raw (like `P_CheckAmmo`'s mbf21 arm,
/// the `WIF_ENABLEAPS` marker gates only the deh-key write), and the
/// `P_AutoSwitchWeapon` config gate (`p_inter.c:117-125`,
/// `switch_weapon_on_pickup`) has no counterpart in this tree -- the
/// queue is unconditional, the vanilla side-effect shape. `pub(crate)`
/// only so the F3-C C3 coverage census can name the fn; no production
/// caller outside this module exists.
pub(crate) unsafe fn p_give_ammo_auto_switch(player: &mut PlayerT, ammo: c_int, oldammo: c_int)
{
    let ready = player.readyweapon as usize;

    if (weaponinfo[ready].flags & WPF_AUTOSWITCHFROM) == 0
        || weaponinfo[ready].ammo == ammo
    {
        return;
    }

    // `for (i = NUMWEAPONS - 1; i > player->readyweapon; --i)`
    // (`p_inter.c:143`): from the top down, the first match is the
    // highest ranking; the ready weapon itself and everything below it
    // are out of the walk.
    let mut i = NUMWEAPONS as c_int - 1;
    while i > player.readyweapon
    {
        let w = i as usize;
        if player.weaponowned[w] != 0
            && (weaponinfo[w].flags & WPF_NOAUTOSWITCHTO) == 0
            && weaponinfo[w].ammo == ammo
            && weaponinfo[w].ammopershot > oldammo
            && weaponinfo[w].ammopershot <= player.ammo[ammo as usize]
        {
            player.pendingweapon = i;
            break;
        }
        i -= 1;
    }
}

// ---------------------------------------------------------------------------
// P_GiveWeapon
// ---------------------------------------------------------------------------

/// Attempt to give the player weapon `weapon`.
///
/// `dropped` is non-zero when the weapon was dropped by a dying monster
/// (half the normal ammo is given).  In a net-game without deathmatch-2,
/// weapons stay in the level and only ammo is given.
///
/// Returns `1` if either the weapon or its ammo was successfully added;
/// `0` otherwise.  The weapon is queued as `pendingweapon` when granted.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`.
/// Global mutable statics `netgame`, `deathmatch`, `consoleplayer`,
/// `players`, and `weaponinfo` must only be accessed from the game-logic
/// thread.
#[no_mangle]
pub unsafe extern "C" fn P_GiveWeapon(
    player: *mut PlayerT,
    weapon: c_int,
    dropped: c_int,
) -> c_int
{
    p_give_weapon(&mut *player, weapon, dropped)
}

/// Rust-side body of [`P_GiveWeapon`]. Takes `&mut PlayerT` so callers can
/// pass an existing borrow; avoids re-deriving a second `&mut` from the
/// same raw pointer.
pub(super) unsafe fn p_give_weapon(player: &mut PlayerT, weapon: c_int, dropped: c_int) -> c_int
{
    let widx = weapon as usize;
    let ammo_kind = weaponinfo[widx].ammo;
    if netgame != 0 && deathmatch != 2 && dropped == 0
    {
        if player.weaponowned[widx] != 0 { return 0; }
        player.bonuscount += BONUSADD;
        player.weaponowned[widx] = 1;
        if deathmatch != 0 { p_give_ammo(player, ammo_kind, 5); }
        else { p_give_ammo(player, ammo_kind, 2); }
        player.pendingweapon = weapon;
        let player_ptr = player as *mut PlayerT;
        if std::ptr::eq(
            player_ptr,
            std::ptr::addr_of_mut!(players[0]).add(consoleplayer as usize),
        )
        {
            S_StartSound(std::ptr::null_mut(), Sfx::Wpnup as c_int);
        }
        return 0;
    }
    let gaveammo: c_int = if ammo_kind != am_noammo
    {
        if dropped != 0 { p_give_ammo(player, ammo_kind, 1) }
        else { p_give_ammo(player, ammo_kind, 2) }
    }
    else { 0 };
    let gaveweapon: c_int;
    if player.weaponowned[widx] != 0 { gaveweapon = 0; }
    else
    {
        gaveweapon = 1;
        player.weaponowned[widx] = 1;
        player.pendingweapon = weapon;
    }
    (gaveweapon != 0 || gaveammo != 0) as c_int
}

// ---------------------------------------------------------------------------
// P_GiveBody
// ---------------------------------------------------------------------------

/// Attempt to add `num` health points to the player, capped at `MAXHEALTH`
/// (100).
///
/// Does nothing and returns `0` if the player is already at or above the
/// cap.  Also syncs `player.mo.health` to match.  Returns `1` on success.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`, and
/// `player.mo` must be a valid, non-null pointer to the player's map object.
#[no_mangle]
pub unsafe extern "C" fn P_GiveBody(player: *mut PlayerT, num: c_int) -> c_int { p_give_body(&mut *player, num) }

/// Rust-side body of [`P_GiveBody`]. See [`p_give_ammo`] for rationale.
pub(super) unsafe fn p_give_body(player: &mut PlayerT, num: c_int) -> c_int
{
    if player.health >= MAXHEALTH { return 0; }
    player.health += num;
    if player.health > MAXHEALTH { player.health = MAXHEALTH; }
    let mo = &mut *(player.mo as *mut mobj_t);
    mo.health = player.health;
    1
}

// ---------------------------------------------------------------------------
// P_GiveArmor
// ---------------------------------------------------------------------------

/// Attempt to give the player armor of `armortype` (1 = green, 2 = blue).
///
/// The effective armor-point value is `armortype * 100`.  Returns `0` if the
/// player already has at least that many armor points (i.e. the pick-up
/// would not help).  Otherwise sets `armortype` and `armorpoints` and
/// returns `1`.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_GiveArmor(player: *mut PlayerT, armortype: c_int) -> c_int { p_give_armor(&mut *player, armortype) }

/// Rust-side body of [`P_GiveArmor`]. See [`p_give_ammo`] for rationale.
pub(super) fn p_give_armor(player: &mut PlayerT, armortype: c_int) -> c_int
{
    let hits = armortype * 100;
    if player.armorpoints >= hits { return 0; }
    player.armortype = armortype;
    player.armorpoints = hits;
    1
}

// ---------------------------------------------------------------------------
// P_GiveCard
// ---------------------------------------------------------------------------

/// Give the player key `card` if they do not already have it.
///
/// Also adds `BONUSADD` to `bonuscount` to flash the HUD gold.  If the
/// player already owns the card the function returns immediately without
/// side-effects.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`.
#[no_mangle]
pub unsafe extern "C" fn P_GiveCard(player: *mut PlayerT, card: c_int) { p_give_card(&mut *player, card) }

/// Rust-side body of [`P_GiveCard`]. See [`p_give_ammo`] for rationale.
pub(super) fn p_give_card(player: &mut PlayerT, card: c_int)
{
    let idx = card as usize;
    if player.cards[idx] != 0 { return; }
    player.bonuscount = BONUSADD;
    player.cards[idx] = 1;
}

// ---------------------------------------------------------------------------
// P_GivePower
// ---------------------------------------------------------------------------

/// Attempt to activate power-up `power` for the player.
///
/// Sets the appropriate `powers[]` timer for timed power-ups.  The
/// invisibility power additionally sets `MF_SHADOW` on the player's mobj.
/// The strength (berserk) power calls `P_GiveBody` to restore health to
/// 100.  Power-ups that are already active return `0`.
///
/// Returns `1` if the power was granted, `0` if it was already active.
///
/// # Safety
///
/// `player` must be a valid, non-null pointer to a live `PlayerT`, and for
/// `pw_invisibility`, `player.mo` must also be valid.
#[no_mangle]
pub unsafe extern "C" fn P_GivePower(player: *mut PlayerT, power: c_int) -> c_int { p_give_power(&mut *player, power) }

/// Rust-side body of [`P_GivePower`]. See [`p_give_ammo`] for rationale.
pub(super) unsafe fn p_give_power(player: &mut PlayerT, power: c_int) -> c_int
{
    let power = power as usize;
    if power == pw_invulnerability
    {
        player.powers[power] = INVULNTICS;
        return 1;
    }
    if power == pw_invisibility
    {
        player.powers[power] = INVISTICS;
        let mo = &mut *(player.mo as *mut mobj_t);
        mo.flags |= MF_SHADOW;
        return 1;
    }
    if power == pw_infrared
    {
        player.powers[power] = INFRATICS;
        return 1;
    }
    if power == pw_ironfeet
    {
        player.powers[power] = IRONTICS;
        return 1;
    }
    if power == pw_strength
    {
        p_give_body(player, 100);
        player.powers[power] = 1;
        return 1;
    }
    if player.powers[power] != 0 { return 0; }
    player.powers[power] = 1;
    1
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::consts::{sk_baby, wp_bfg, wp_supershotgun};
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::clear_boom_demo_state;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// `WP_NOCHANGE` is `pub(super)` to `p_pspr::state` (`state.rs:33`,
    /// `NUMWEAPONS`); the test twin rides the same definition.
    const WP_NOCHANGE: c_int = NUMWEAPONS as c_int;

    /// The review-style discriminating case for the pickup ladder
    /// (dsda `p_inter.c:149-150`): holding the fist (the default row's
    /// `WPF_AUTOSWITCHFROM`), owning the BFG but NOT the plasma, and
    /// picking up cells -- the mbf21 aps accounting switches to the
    /// BFG (aps 40 > old 0, 40 <= 40) where the vanilla hardcoded
    /// ladder (which only knows the plasma target) stays put. One
    /// clip-load short of the boundary (20 < 40) the tier does not
    /// switch either: the sufficiency read is the aps column.
    #[test]
    fn pickup_switches_to_bfg_under_aps_accounting_not_under_vanilla()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_skill = unsafe { gameskill };
        unsafe { gameskill = 2 }; // not sk_baby: no doubling, exact clip-load math

        unsafe
        {
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            // 2 clip-loads: 40 cells, exactly the BFG aps boundary.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_fist;
            player.weaponowned[wp_bfg as usize] = 1;
            player.maxammo[am_cell as usize] = 300;
            assert_eq!(P_GiveAmmo(&mut player, am_cell, 2), 1);
            assert_eq!(player.ammo[am_cell as usize], 40);
            assert_eq!(
                player.pendingweapon, wp_bfg,
                "aps accounting switches to the BFG"
            );

            // 1 clip-load: 20 < 40, the boundary refuses.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_fist;
            player.weaponowned[wp_bfg as usize] = 1;
            player.maxammo[am_cell as usize] = 300;
            P_GiveAmmo(&mut player, am_cell, 1);
            assert_eq!(
                player.pendingweapon, WP_NOCHANGE,
                "20 < aps 40: no switch"
            );

            // Vanilla, identical 2-load setup: the hardcoded ladder has
            // no BFG arm, nothing is owned that it can switch to.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_fist;
            player.weaponowned[wp_bfg as usize] = 1;
            player.maxammo[am_cell as usize] = 300;
            P_GiveAmmo(&mut player, am_cell, 2);
            assert_eq!(
                player.pendingweapon, WP_NOCHANGE,
                "vanilla counting does not switch"
            );
        }

        unsafe { gameskill = saved_skill };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The ladder's ranking and flag reads (dsda
    /// `p_inter.c:143-151`): the walk runs from the TOP index down, so
    /// the ssg (aps 2, the default row) beats the vanilla ladder's
    /// shotgun target for a pistol holder; a candidate flagged
    /// `WPF_NOAUTOSWITCHTO` is skipped; the walk never offers the
    /// ready weapon's own ammo type back, and a ready weapon without
    /// `WPF_AUTOSWITCHFROM` (the shotgun's default row) is never
    /// switched away from at all.
    #[test]
    fn pickup_ladder_ranks_from_the_top_and_reads_the_flags()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_skill = unsafe { gameskill };
        unsafe { gameskill = 2 };

        let saved_ssg_flags = unsafe { weaponinfo[wp_supershotgun as usize].flags };

        unsafe
        {
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            // Pistol holder, shells from zero, shotgun + ssg owned:
            // the top-down walk lands on the ssg (i = 8 before i = 3).
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_shotgun as usize] = 1;
            player.weaponowned[wp_supershotgun as usize] = 1;
            player.maxammo[am_shell as usize] = 300;
            P_GiveAmmo(&mut player, am_shell, 1);
            assert_eq!(
                player.pendingweapon, wp_supershotgun,
                "the highest-ranking qualifying weapon wins"
            );

            // The NOAUTOSWITCHTO skip: flag the ssg out, the walk falls
            // to the shotgun.
            weaponinfo[wp_supershotgun as usize].flags |= WPF_NOAUTOSWITCHTO;
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_shotgun as usize] = 1;
            player.weaponowned[wp_supershotgun as usize] = 1;
            player.maxammo[am_shell as usize] = 300;
            P_GiveAmmo(&mut player, am_shell, 1);
            assert_eq!(player.pendingweapon, wp_shotgun, "the flagged-out ssg is skipped");
            weaponinfo[wp_supershotgun as usize].flags = saved_ssg_flags;

            // The same-ammo guard: picking up CLIPS while holding the
            // pistol offers nothing (the guard reads the ready weapon's
            // ammo column, p_inter.c:140).
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_chaingun as usize] = 1;
            player.maxammo[am_clip as usize] = 300;
            P_GiveAmmo(&mut player, am_clip, 1);
            assert_eq!(player.pendingweapon, WP_NOCHANGE, "the own-ammo type is not offered");

            // The entry gate: a ready weapon whose default row lacks
            // WPF_AUTOSWITCHFROM (the shotgun) is never switched away
            // from, even with a qualifying ssg owned.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_shotgun;
            player.weaponowned[wp_supershotgun as usize] = 1;
            player.maxammo[am_shell as usize] = 300;
            P_GiveAmmo(&mut player, am_shell, 1);
            assert_eq!(player.pendingweapon, WP_NOCHANGE, "no AUTOSWITCHFROM, no walk");

            // The fist's clip pickup without the chaingun: the walk's
            // top-down order falls through the dry candidates to the
            // pistol (the vanilla ladder's same target, reached through
            // the mbf21 ladder).
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_fist;
            player.weaponowned[wp_pistol as usize] = 1;
            player.maxammo[am_clip as usize] = 300;
            P_GiveAmmo(&mut player, am_clip, 1);
            assert_eq!(player.pendingweapon, wp_pistol, "the walk falls to the pistol");
        }

        unsafe
        {
            weaponinfo[wp_supershotgun as usize].flags = saved_ssg_flags;
            gameskill = saved_skill;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The sufficiency read counts from ANY prior amount at the tier
    /// (`aps > oldammo && aps <= new`, the spec.md:187 row): a pistol
    /// holder with 10 cells picking up 20 more switches to a plasma
    /// whose aps column was deh-authored to 15 -- the vanilla tier
    /// early-outs on the nonzero prior count. Strictly ABOVE the
    /// boundary already (old 15) the tier does not re-switch.
    #[test]
    fn pickup_counts_the_prior_amount_against_the_column()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_skill = unsafe { gameskill };
        unsafe { gameskill = 2 };

        let saved_aps = unsafe { weaponinfo[wp_plasma as usize].ammopershot };
        unsafe { weaponinfo[wp_plasma as usize].ammopershot = 15 };

        unsafe
        {
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_plasma as usize] = 1;
            player.ammo[am_cell as usize] = 10;
            player.maxammo[am_cell as usize] = 300;
            P_GiveAmmo(&mut player, am_cell, 1);
            assert_eq!(player.ammo[am_cell as usize], 30);
            assert_eq!(
                player.pendingweapon, wp_plasma,
                "15 > old 10 and 15 <= 30: the boundary was crossed"
            );

            // Already at the column: no re-switch.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_plasma as usize] = 1;
            player.ammo[am_cell as usize] = 15;
            player.maxammo[am_cell as usize] = 300;
            P_GiveAmmo(&mut player, am_cell, 1);
            assert_eq!(player.pendingweapon, WP_NOCHANGE, "old 15 >= aps 15: no switch");

            // Vanilla: the nonzero prior count early-outs.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_pistol;
            player.weaponowned[wp_plasma as usize] = 1;
            player.ammo[am_cell as usize] = 10;
            player.maxammo[am_cell as usize] = 300;
            P_GiveAmmo(&mut player, am_cell, 1);
            assert_eq!(
                player.pendingweapon, WP_NOCHANGE,
                "vanilla only switches from zero"
            );
        }

        unsafe
        {
            weaponinfo[wp_plasma as usize].ammopershot = saved_aps;
            gameskill = saved_skill;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// Lower-tier byte-freeze pins: Vanilla, Boom AND Mbf keep the
    /// hardcoded vanilla ladder exactly -- fist + cells switches to the
    /// owned plasma, pistol + shells switches to the shotgun (never the
    /// ssg), a nonzero prior count switches nothing -- so the mbf21
    /// ladder is unreachable below the tier even with the same table.
    #[test]
    fn pickup_ladder_lower_tiers_keep_the_vanilla_outcomes()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_skill = unsafe { gameskill };
        unsafe { gameskill = 2 };

        for tier in [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf]
        {
            set_live_complevel(tier);
            clear_boom_demo_state();

            unsafe
            {
                // fist + cells + plasma owned: the vanilla ladder's
                // plasma arm (NOT the owned BFG).
                let mut player = std::mem::zeroed::<PlayerT>();
                player.pendingweapon = WP_NOCHANGE;
                player.readyweapon = wp_fist;
                player.weaponowned[wp_plasma as usize] = 1;
                player.weaponowned[wp_bfg as usize] = 1;
                player.maxammo[am_cell as usize] = 300;
                P_GiveAmmo(&mut player, am_cell, 2);
                assert_eq!(player.pendingweapon, wp_plasma, "{tier:?}: the vanilla arm");

                // pistol + shells: the shotgun, never the ssg.
                let mut player = std::mem::zeroed::<PlayerT>();
                player.pendingweapon = WP_NOCHANGE;
                player.readyweapon = wp_pistol;
                player.weaponowned[wp_shotgun as usize] = 1;
                player.weaponowned[wp_supershotgun as usize] = 1;
                player.maxammo[am_shell as usize] = 300;
                P_GiveAmmo(&mut player, am_shell, 1);
                assert_eq!(player.pendingweapon, wp_shotgun, "{tier:?}: the hardcoded target");

                // A nonzero prior count early-outs.
                let mut player = std::mem::zeroed::<PlayerT>();
                player.pendingweapon = WP_NOCHANGE;
                player.readyweapon = wp_fist;
                player.weaponowned[wp_plasma as usize] = 1;
                player.ammo[am_cell as usize] = 5;
                player.maxammo[am_cell as usize] = 300;
                P_GiveAmmo(&mut player, am_cell, 2);
                assert_eq!(player.pendingweapon, WP_NOCHANGE, "{tier:?}: the early-out");
            }
        }

        unsafe { gameskill = saved_skill };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The mbf21 ladder still returns 1 (the pickup counts) and leaves
    /// `sk_baby`'s doubling untouched: a fist holder picking up a half
    /// clip of shells with only the shotgun owned switches to it
    /// through the new walk too (aps 1/2 shells... the boundary math
    /// rides `clipammo`, not the column).
    #[test]
    fn pickup_return_value_and_skill_doubling_ride_unmoved()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved_skill = unsafe { gameskill };
        unsafe { gameskill = sk_baby }; // the doubling arm

        unsafe
        {
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();

            // A dropped weapon's half-clip (num 0) of shells doubles to
            // 4 on the baby skill; the ssg (aps 2) qualifies.
            let mut player = std::mem::zeroed::<PlayerT>();
            player.pendingweapon = WP_NOCHANGE;
            player.readyweapon = wp_fist;
            player.weaponowned[wp_supershotgun as usize] = 1;
            player.maxammo[am_shell as usize] = 300;
            assert_eq!(P_GiveAmmo(&mut player, am_shell, 0), 1, "the pickup still counts");
            assert_eq!(player.ammo[am_shell as usize], 4, "the half-clip 2 doubled to 4");
            assert_eq!(player.pendingweapon, wp_supershotgun, "2 > 0 and 2 <= 4: switched");
        }

        unsafe { gameskill = saved_skill };

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
