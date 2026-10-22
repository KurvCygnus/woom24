//! The per-tic environmental damage a player standing in a special
//! sector takes: `player_in_special_sector` -- bit-exact with the
//! `P_PlayerInSpecialSector` function of `vendor/doomgeneric/p_spec.c`.

use std::ffi::c_int;
use std::ptr;

use crate::doom::c_ffi::{mobj_t, sector_t, subsector_t};
use crate::doom::d_player::MAXPLAYERS;
use crate::doom::d_player::{PlayerT, CF_GODMODE};
use crate::doom::g_game::{playeringame, G_ExitLevel, G_SecretExitLevel};
use crate::i_error;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_inter::P_DamageMobj;
use crate::doom::p_tick::leveltime;

use super::consts::{pw_invulnerability, pw_ironfeet, DAMAGE_MASK, DAMAGE_SHIFT, DEATH_MASK};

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
/// exits at health <= 10). At the mbf21 tier, any sector carrying the
/// DEATH_MASK bit (0x1000) takes the alternate-damage arm instead of the
/// unknown-special abort: damage bits 5-6 select kill-unless-invuln-suited
/// / kill / kill-all+normal-exit / kill-all+secret-exit with uncadenced
/// 10000 damage (F3-C C3-T6, dsda `p_spec.c:2785-2816`). Unknown specials
/// `i_error!` like C `I_Error`.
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
        //* mbf21 alternate damage mode (F3-C C3-T6; dsda `p_spec.c:2785-2816`,
        //* the `mbf21 && sector->special & DEATH_MASK` arm of
        //* `P_PlayerInCompatibleSector`'s extended-damage half). The damage
        //* bits 5-6 re-mean as a kill selector -- 0: kill unless
        //* invulnerable or suited, 1: kill, 2: kill all players + normal
        //* exit, 3: kill all players + secret exit (`mbf21/docs/spec.md:7-21`)
        //* -- and the 10000 damage is UNCADENCED (every tic while standing,
        //* no `leveltime & 0x1f` gate, no RNG draw). Below the tier the arm
        //* is gated off and the unknown-special `I_Error` stands byte-frozen.
        _ if crate::doom::compat::queries::mbf21_sector_specials()
            && (*sector).special as c_int & DEATH_MASK != 0 =>
        {
            match ((*sector).special as c_int & DAMAGE_MASK) >> DAMAGE_SHIFT
            {
                0 =>
                {
                    if (*player).powers[pw_invulnerability] == 0
                        && (*player).powers[pw_ironfeet] == 0
                    {
                        P_DamageMobj(
                            (*player).mo as *mut TeleptMobj,
                            ptr::null_mut(),
                            ptr::null_mut(),
                            10000,
                        );
                    }
                }
                1 =>
                {
                    P_DamageMobj(
                        (*player).mo as *mut TeleptMobj,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        10000,
                    );
                }
                2 | 3 =>
                {
                    // The kill-all-players sweep runs BEFORE the exit, in
                    // player order (dsda `p_spec.c:2801-2813`).
                    for i in 0..MAXPLAYERS
                    {
                        // An in-game player's `mo` is always linked, but the
                        // reference would deref a null blindly here (WAD-
                        // authored session state) -- the null check skips
                        // instead of faulting (no observable in-range change).
                        let victim = crate::doom::g_game::players[i].mo as *mut mobj_t;
                        if playeringame[i] != 0 && !victim.is_null()
                        {
                            P_DamageMobj(
                                victim as *mut TeleptMobj,
                                ptr::null_mut(),
                                ptr::null_mut(),
                                10000,
                            );
                        }
                    }
                    if ((*sector).special as c_int & DAMAGE_MASK) >> DAMAGE_SHIFT == 2
                    {
                        G_ExitLevel();
                    }
                    else { G_SecretExitLevel(); }
                }
                _ =>
                {
                    // Damage bits are two (>> 5); this arm is unreachable.
                    // The reference's switch simply has no default.
                }
            }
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

    /// The mbf21 alternate damage mode (F3-C C3-T6; dsda
    /// `p_spec.c:2785-2816`): damage bits 5-6 under DEATH_MASK (0x1000)
    /// select kill-unless-invulnerable-or-suited (0), kill (1),
    /// kill-all+normal-exit (2) and kill-all+secret-exit (3), with the
    /// 10000 damage UNCADENCED (the run happens at `leveltime == 1`, where
    /// every vanilla arm's `leveltime & 0x1f` gate would skip). The exit
    /// arms assert through `gameaction`/`secretexit` (the T5 boss-test
    /// pattern). Fixture note: the mobj carries 20000 health so the damage
    /// tick lands WITHOUT completing the kill (the player kill path owns
    /// `frags[]` indexing that a stack fixture cannot host) -- the
    /// protected-vs-bare split reads `player.health`, which the damage
    /// entry clamps at 0 exactly when the 10000 tick lands. The vanilla
    /// ladder itself is untouched below the tier: the arm sits behind
    /// `mbf21_sector_specials()` (the query matrix pins the gate), and the
    /// un-decoded specials keep the frozen `I_Error` (review-verified
    /// exit, the C2 precedent).
    #[test]
    fn death_mask_remeans_the_damage_bits_at_the_tier()
    {
        use crate::doom::g_game::{gameaction, playeringame, players, secretexit};

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Not the baby skill: its damage halving would shrink the 10000.
        let gameskill_before = unsafe { gameskill };
        unsafe { gameskill = 2 };

        // The one painchance draw (the damage tail) is snapshot-isolated
        // like every RNG-sensitive sibling.
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        let run = |special: c_int, powers: [c_int; 6], leveltime_now: c_int| -> c_int
        {
            let mut sec: sector_t = unsafe { std::mem::zeroed() };
            sec.special = special as i16;
            sec.floorheight = 0;
            let mut sub: subsector_t = unsafe { std::mem::zeroed() };
            sub.sector = &mut sec as *mut sector_t as *mut _;
            let mut minfo: crate::doom::info::MobjInfo = unsafe { std::mem::zeroed() };
            let mut mo: mobj_t = unsafe { std::mem::zeroed() };
            mo.z = 0;
            mo.flags = crate::doom::info::MF_SHOOTABLE;
            mo.health = 20000; // survives the tick: no kill path (see the doc)
            mo.subsector = &mut sub as *mut subsector_t as *mut _;
            mo.info = &mut minfo as *mut crate::doom::info::MobjInfo as *mut _;
            let mut player = unsafe { std::mem::zeroed::<PlayerT>() };
            player.mo = &mut mo as *mut mobj_t as *mut _;
            player.health = 100;
            player.powers = powers;
            mo.player = &mut player as *mut PlayerT as *mut _;
            // The wiring read: P_DamageMobj reaches the player only through
            // this back-pointer (and the never-read lint cannot see through
            // the FFI deref).
            debug_assert!(std::ptr::eq(mo.player as *mut PlayerT, &player));

            unsafe
            {
                leveltime = leveltime_now; // 1: no vanilla cadence would fire
                player_in_special_sector(&mut player);
                leveltime = 0;
            }

            player.health
        };

        set_live_complevel(Complevel::Mbf21);
        clear_boom_demo_state();

        unsafe
        {
            let saved_action = gameaction;
            let saved_secret = secretexit;
            let ingame0 = playeringame[0];
            let health0 = players[0].health;
            gameaction = 0;
            secretexit = 0;

            // Case 0: kill unless invulnerable or suited -- both protect.
            assert_eq!(run(0x1000, [1, 0, 0, 0, 0, 0], 1), 100, "invulnerability spares case 0");
            assert_eq!(run(0x1000, [0, 0, 0, 1, 0, 0], 1), 100, "the rad suit spares case 0");
            // ...and the bare player takes the 10000 (health clamps at 0),
            // UNCADENCED (leveltime == 1 skips nothing here).
            assert_eq!(run(0x1000, [0; 6], 1), 0, "case 0 kills the bare player");

            // Case 1: kill regardless of protection.
            assert_eq!(run(0x1020, [1, 0, 0, 1, 0, 0], 1), 0, "case 1 kills through protection");

            // Case 2: kill all + normal exit. The ENTERING player is NOT
            // damaged by cases 2/3 -- only the in-game sweep is (dsda
            // `p_spec.c:2801-2813`); with no in-game players the sweep is
            // empty and the exit still fires.
            playeringame[0] = 0;
            gameaction = 0;
            secretexit = 9;
            assert_eq!(run(0x1040, [0; 6], 1), 100, "case 2 spares the entering player");
            let action = gameaction;
            let secret = secretexit;
            assert_eq!(action, 6 /* ga_completed */, "case 2 exits the map");
            assert_eq!(secret, 0, "case 2 is the NORMAL exit");

            // Case 3: kill all + secret exit.
            gameaction = 0;
            secretexit = 0;
            assert_eq!(run(0x1060, [0; 6], 1), 100);
            let action = gameaction;
            let secret = secretexit;
            assert_eq!(action, 6, "case 3 exits the map");
            assert_eq!(secret, 1, "case 3 is the SECRET exit");

            // The kill-all sweep hits every in-game player mobj in order
            // (player 0 wired, the rest empty). The victim mobj carries
            // 20000 health so the 10000 tick lands WITHOUT completing the
            // kill (the removal path's sound stop needs the audio channel
            // table no test boots).
            playeringame[0] = 1;
            players[0].health = 100;
            let mut victim_info: crate::doom::info::MobjInfo = std::mem::zeroed();
            let mut victim: mobj_t = std::mem::zeroed();
            victim.health = 20000;
            victim.flags = crate::doom::info::MF_SHOOTABLE;
            victim.info = &mut victim_info as *mut crate::doom::info::MobjInfo as *mut _;
            players[0].mo = &mut victim as *mut mobj_t as *mut _;
            gameaction = 0;
            secretexit = 0;
            assert_eq!(run(0x1040, [0; 6], 1), 100);
            assert_eq!(
                victim.health, 10000,
                "the sweep ran the 10000 kill on the in-game player mobj"
            );
            let action = gameaction;
            assert_eq!(action, 6, "case 2 still exits after the sweep");

            gameaction = saved_action;
            secretexit = saved_secret;
            playeringame[0] = ingame0;
            players[0].health = health0;
            players[0].mo = std::ptr::null_mut();
        }

        unsafe
        {
            crate::doom::m_random::rndindex = rnd_before;
            gameskill = gameskill_before;
        }

        // Freeze pin: the query gate is off below the tier -- the DEATH_MASK
        // special falls through to the frozen vanilla ladder (whose
        // unknown-special exit is review-verified, the C2 precedent).
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(!crate::doom::compat::queries::mbf21_sector_specials());
    }
}