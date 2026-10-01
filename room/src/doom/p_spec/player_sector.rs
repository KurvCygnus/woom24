//! The per-tic environmental damage a player standing in a special
//! sector takes: `player_in_special_sector` -- bit-exact with the
//! `P_PlayerInSpecialSector` function of `vendor/doomgeneric/p_spec.c`.

use std::ffi::c_int;
use std::ptr;

use crate::doom::c_ffi::{mobj_t, sector_t, subsector_t};
use crate::doom::d_player::{PlayerT, CF_GODMODE};
use crate::doom::g_game::G_ExitLevel;
use crate::i_error;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_inter::P_DamageMobj;
use crate::doom::p_tick::leveltime;

use super::consts::pw_ironfeet;

/// `mobj_t` as seen by `p_telept` - `#[repr(C)]` layout identical to `c_ffi::mobj_t`.
type TeleptMobj = crate::doom::p_telept::mobj_t;

/// Applies the environmental effect of a special sector to the player each tic.
///
/// Mirrors `P_PlayerInSpecialSector` in `p_spec.c`; called per-tic from
/// p_user's `P_PlayerThink`.
///
/// ## Technical Details
///
/// The `leveltime & 0x1f` damage cadence and the `P_Random() < 5`
/// radiation-suit bypass draw are the demo surface: the draw happens only
/// for specials 4/16, only when a suit is worn, and only after the suit
/// check short-circuits false -- its exact position in the per-tic RNG
/// stream is pinned by the F9 goldens. Handled specials: 5 (Hellslime,
/// 10 hp / 32 tics), 7 (Nukage, 5 hp / 32 tics), 4/16 (Strobe
/// Hurt / Super Hellslime, 20 hp / 32 tics, suit bypassed when the draw
/// is under 5), 9 (Secret: `secretcount` increment then `special = 0`,
/// one-shot), 11 (end-level damage: strips God Mode unless Boom 2.02's
/// byte-0 god arm keeps it, 20 hp / 32 tics,
/// exits at health <= 10). Unknown specials `i_error!` like C `I_Error`.
/// Airborne players (`mo->z != floorheight`) return before any effect.
///
/// ## On Calling
///
/// `player` navigates to its sector via `mo->subsector` (the Rust port's
/// documented divergence from the C pointer chain, same result). The
/// `leveltime` gate stays at the call sites -- only the suit-bypass draw
/// is module-visible RNG.
///
/// # Safety
///
/// `player` must be a valid, non-null player whose `mo` is linked into a
/// loaded subsector/sector.
#[doc(alias = "P_PlayerInSpecialSector")]
#[export_name = "P_PlayerInSpecialSector"]
pub unsafe extern "C" fn player_in_special_sector(player: *mut PlayerT)
{
    let mo = (*player).mo as *mut mobj_t;
    let sub = (*mo).subsector as *mut subsector_t;
    let sector = (*sub).sector as *mut sector_t;

    if(*mo).z != (*sector).floorheight { return; }

    match (*sector).special as c_int
    {
        5 =>
        {
            if (*player).powers[pw_ironfeet] == 0 && leveltime & 0x1f == 0
            {
                P_DamageMobj(
                    (*player).mo as *mut TeleptMobj,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    10,
                );
            }
        }
        7 =>
        {
            if (*player).powers[pw_ironfeet] == 0 && leveltime & 0x1f == 0
            {
                P_DamageMobj(
                    (*player).mo as *mut TeleptMobj,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    5,
                );
            }
        }
        16 | 4 =>
        {
            if ((*player).powers[pw_ironfeet] == 0 || P_Random_class(PrClass::SlimeHurt) < 5) && leveltime & 0x1f == 0
            {
                P_DamageMobj(
                    (*player).mo as *mut TeleptMobj,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    20,
                );
            }
        }
        9 =>
        {
            (*player).secretcount += 1;
            (*sector).special = 0;
        }
        11 =>
        {
            // killough 2/21/98 (boom p_spec.c:2196-2200): the god-strip
            // runs only when Boom's `compatibility` switch is set -- the
            // demo header's byte 1. At byte 0 (Boom 2.02 proper) god mode
            // survives the death-exit sector: 100% god blocks the
            // 20-damage ticks, so the level never exits under the cheat.
            // `god_mode()` is true exactly at the byte-0 state, so the
            // clear is gated to the vanilla / byte-1 arm.
            if !crate::doom::compat::queries::god_mode()
            {
                (*player).cheats &= !CF_GODMODE;
            }
            if leveltime & 0x1f == 0
            {
                P_DamageMobj(
                    (*player).mo as *mut TeleptMobj,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    20,
                );
            }
            if(*player).health <= 10 { G_ExitLevel(); }
        }
        _ =>
        {
            i_error!(
                "P_PlayerInSpecialSector: unknown special {}",
                (*sector).special
            );
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};
    use crate::doom::g_game::gameskill;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// Site test for the special-11 god strip (M1 fix round, review
    /// finding M1): `boom p_spec.c:2196-2200` clears `CF_GODMODE` only
    /// when Boom's `compatibility` switch (demo byte 1) is set. Vanilla
    /// strips unconditionally; Boom byte 0 (2.02 proper) KEEPS the cheat
    /// -- 100% god (boom p_inter.c:754-759) blocks the 20-damage ticks,
    /// so the health <= 10 exit never fires under the cheat.
    #[test]
    fn sector_11_god_strip_follows_the_compatibility_byte()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Not the baby skill: its damage halving would skew the ticks.
        let gameskill_before = unsafe { gameskill };
        unsafe { gameskill = 2 };

        let run_sector_11 = |cheats: &mut c_int, health: &mut c_int| {
            let mut sec: sector_t = unsafe { std::mem::zeroed() };
            sec.special = 11;
            sec.floorheight = 0;
            let mut sub: subsector_t = unsafe { std::mem::zeroed() };
            sub.sector = &mut sec as *mut sector_t as *mut _;
            let mut minfo: crate::doom::info::MobjInfo = unsafe { std::mem::zeroed() };
            let mut mo: mobj_t = unsafe { std::mem::zeroed() };
            mo.z = 0;
            mo.flags = crate::doom::info::MF_SHOOTABLE;
            mo.health = *health; // the mobj mirrors the player's health
            mo.subsector = &mut sub as *mut subsector_t as *mut _;
            mo.info = &mut minfo as *mut crate::doom::info::MobjInfo as *mut _;
            let mut player = unsafe { std::mem::zeroed::<PlayerT>() };
            player.mo = &mut mo as *mut mobj_t as *mut _;
            player.health = *health;
            player.cheats = *cheats;
            mo.player = &mut player as *mut PlayerT as *mut _;
            // The wiring read: P_DamageMobj reaches the player only
            // through this back-pointer (and `unused_assignments`
            // cannot see through the FFI deref).
            debug_assert!(std::ptr::eq(mo.player as *mut PlayerT, &player));

            unsafe
            {
                leveltime = 32; // `leveltime & 0x1f == 0`: the damage tick fires
                player_in_special_sector(&mut player);
                leveltime = 0;
            }

            *cheats = player.cheats;
            *health = player.health;
        };

        // Boom, byte 0: the cheat survives the sector and the 100% god
        // arm eats the 20-damage tick.
        let mut cheats = CF_GODMODE;
        let mut health = 100;
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        run_sector_11(&mut cheats, &mut health);
        assert_ne!(cheats & CF_GODMODE, 0, "byte 0 keeps god mode");
        assert_eq!(health, 100, "100% god blocks the damage tick");

        // Boom, byte 1 (Boom's vanilla-bug mode): the strip fires and
        // the 20 damage lands through the cleared cheat.
        latch_boom_demo_state(true, Default::default());
        run_sector_11(&mut cheats, &mut health);
        assert_eq!(cheats & CF_GODMODE, 0, "byte 1 strips god mode");
        assert_eq!(health, 80, "the 20-damage tick applies once stripped");

        // Vanilla: unconditional strip, same damage.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        cheats = CF_GODMODE;
        health = 100;
        run_sector_11(&mut cheats, &mut health);
        assert_eq!(cheats & CF_GODMODE, 0, "vanilla strips god mode");
        assert_eq!(health, 80);

        // The exit gate stays shut on all runs (health never <= 10), so
        // `G_ExitLevel` is never reached here.
        unsafe { gameskill = gameskill_before };
    }
}
