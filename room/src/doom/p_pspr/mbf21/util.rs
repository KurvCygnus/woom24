//! The seven utility weapon pointers: `A_WeaponSound`,
//! `A_WeaponAlert`, `A_WeaponJump`, `A_ConsumeAmmo`, `A_CheckAmmo`,
//! `A_RefireTo`, `A_GunFlashTo` -- sound/alert routing, the
//! `pr_mbf21` jump, the ammo-pool reads (the `ammopershot` zero-arg
//! forms) and the refire/flash state plumbing -- split out of the
//! mbf21 weapon campaign module (F10 per-mechanism anatomy).

use std::ffi::c_void;

use std::os::raw::c_int;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::d_items::weaponinfo;

use crate::doom::d_player::{PlayerT, PspdefT};

use crate::doom::info::{NUMSTATES, S_PLAY_ATK2};

use crate::doom::m_random::{P_Random_class, PrClass};

use crate::doom::p_enemy::P_NoiseAlert;

use crate::doom::p_mobj::P_SetMobjState;

use crate::doom::p_pspr::engine::{P_CheckAmmo, P_SetPsprite, P_SetPspritePtr};

use crate::doom::p_pspr::state::{am_noammo, wp_nochange, BT_ATTACK};

use crate::doom::p_telept::mobj_t;

use crate::doom::s_sound::S_StartSound;

use super::{state_args, weapon_pointer_context_ok};

/// `CF_INFINITE_AMMO` (dsda `d_player.h:72`, `0x04`): the cheat bit
/// `A_ConsumeAmmo` respects. `// !` The value collides with this
/// tree's vanilla `CF_NOMOMENTUM` byte -- dsda reworded that slot of
/// the `cheats` word -- and nothing WE produce sets the bit (the
/// vanilla cheat set only writes `CF_NOCLIP` / `CF_GODMODE`;
/// `CF_NOMOMENTUM` has no writer either; the savegame loader copies
/// the `cheats` word verbatim, `p_saveg/records.rs:550`, so a foreign
/// save can arm it); carried because the reference body reads
/// it (`p_pspr.c:1431`) and its future writer must land with dsda's
/// semantics.
const CF_INFINITE_AMMO: c_int = 0x04;

/// `ps_flash`: the muzzle-flash psprite slot (`P_SetPsprite`'s
/// `position 1`, what every vanilla caller spells `ps_flash`;
/// `A_GunFlash` in `actions.rs` uses the same literal).
const PS_FLASH: c_int = 1;

/// The jump-state range check (the actor batch's guard policy,
/// `p_enemy/mbf21/` `jump_state_in_table`): all four psprite jumps
/// hand `args[0]` straight to the state runner with no range check in
/// the reference (`p_pspr.c:1411`, `:1474`, `:1493`, `:1512` -- an
/// out-of-table index is UB there, while this tree's runners would
/// panic on the table access). Refusing the jump keeps every in-table
/// value bit-exact; `S_NULL` (state 0) stays in-table, exactly like
/// the reference (it removes the psprite).
fn jump_state_in_table(state: c_int) -> bool { (0..NUMSTATES as c_int).contains(&state) }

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
/// `P_Random(pr_mbf21) < psp->state->args[1]` (`:1410`). `// !` The
/// class is `pr_mbf21`, NOT the vanilla `A_RandomJump`'s
/// `pr_randomjump` (`p_enemy.c:3158`, `PrClass::RandomJump` = 60;
/// slot 61 is `pr_defect`) -- verified at `p_pspr.c:1410`; the module
/// doc carries the ruling. `// !` The compare is C's `int < long
/// long` promotion (`:1410`, the args row is int64): the byte-sized
/// draw promotes to i64 against the UNTRUNCATED arg -- an
/// `as c_int` narrowing here would flip the 2^31 boundary.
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

    if i64::from(P_Random_class(PrClass::Mbf21)) < args[1]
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
/// switch is deferred to `G_BuildTiccmd`, and at this tier the check
/// counts the weapon's `ammopershot` column (`p_pspr.c:408-410`), so
/// the check's own side effects stay tier-shaped) unless `args[1]`,
/// and by the `A_ReFire` triple (no pending switch, alive).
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
    use super::*;

    use super::super::test_support::{
        arm_args, latch_insured, mobj, player_of, restore_rng_words, Replica, World,
    };

    use crate::doom::info::{S_CHAIN1, S_PLAY, S_PLAY_ATK1, State, states};

    use crate::doom::p_pspr::state::{am_clip, wp_fist, wp_pistol};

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
    /// `pr_randomjump` = `PrClass::RandomJump`, slot 60: a body wired
    /// to the wrong class reads a different byte and flips the
    /// decision at this seed; slot 61 is `pr_defect`, not this
    /// class). Fix-round-1 recomputation at the landed seed 1993:
    /// slot-60 byte 51, slot-63 byte 205, chance 205 -- the wrong
    /// class (51 < 205) would jump where the right one (205 < 205)
    /// does not.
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
            let rjump_byte = Replica::after_reseed(seed, 60).draw();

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

    /// The chance compare is C's `int < long long` promotion (dsda
    /// `p_pspr.c:1410`, the args row is int64): the byte-sized draw
    /// promotes to i64 against the UNTRUNCATED arg (fix round 1 -- an
    /// `as c_int` narrowing flips the 2^31 boundary to INT_MIN and
    /// never jumps).
    #[test]
    fn weapon_jump_chance_promotes_like_c()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();

            // args[1] = 2^31: any byte (0..=255) clears the bar once
            // promoted; truncated it would read as INT_MIN.
            arm_args(
                &mut psp as *mut PspdefT,
                S_CHAIN1,
                [i64::from(S_PLAY), 1 << 31, 0, 0, 0, 0, 0, 0]
            );

            let before = crate::doom::m_random::rndindex;
            action_weapon_jump(player, &mut psp);
            let after = crate::doom::m_random::rndindex;

            assert_eq!(after.wrapping_sub(before) & 0xff, 1, "exactly one draw");
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "2^31 clears the bar untruncated"
            );
        }
    }

    /// The A_RefireTo ammo gate rides `P_CheckAmmo`'s mbf21 arm (dsda
    /// `p_pspr.c:408-410`): the ready weapon's `ammopershot` column is
    /// the count, so 5 rounds with aps 10 refuses the refire where the
    /// vanilla count (1) would pass it, and 10 rounds pass exactly.
    #[test]
    fn refire_to_gate_counts_ammopershot_at_the_tier()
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

            let saved_aps = weaponinfo[wp_pistol as usize].ammopershot;
            weaponinfo[wp_pistol as usize].ammopershot = 10;

            // 5 rounds < aps 10: the gate refuses (the vanilla count
            // would pass), the dry switch stays deferred.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 5;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize]) as *mut crate::doom::d_player::state_t,
                "5 < ammopershot 10: no jump"
            );
            assert_eq!((*player).pendingweapon, wp_nochange);

            // 10 rounds >= aps 10: the gate passes, the jump fires.
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [i64::from(S_PLAY), 0, 0, 0, 0, 0, 0, 0]);
            (*player).ammo[am_clip as usize] = 10;
            action_refire_to(player, &mut psp);
            assert_eq!(
                psp.state,
                std::ptr::addr_of!(states[S_PLAY as usize]) as *mut crate::doom::d_player::state_t,
                "10 >= ammopershot 10: the jump fires"
            );

            weaponinfo[wp_pistol as usize].ammopershot = saved_aps;
        }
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
}
