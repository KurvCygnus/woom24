//! The mbf21 boss-death flag generalization (F3-C C3-T5, adjudication
//! 7): the seven level-boss `flags2` rows as the `A_BossDeath` gate
//! keys, replacing the hardcoded boss-type checks -- the freeze-zone
//! `p_enemy/map_events.rs` calls these helpers through one-line gated
//! arms and keeps its pinned matrix below the tier.
//!
//! dsda's `A_BossDeath` shape this module mirrors
//! (`reference/dsda-doom/prboom2/src/p_enemy.c:2636-2744`):
//!
//! - the `dsda_BossAction(mo)` head is the mapinfo boss-action
//!   registry (UBossAction/LegacyBossAction, `dsda/mapinfo.c:340-348`)
//!   -- a subsystem this tree does not carry; with no registry the
//!   reference call is a no-op false, so the port has no arm there;
//! - the commercial gate keys `MF2_MAP07BOSS1 | MF2_MAP07BOSS2`
//!   (`:2644`) in place of the vanilla Mancubus/Arachnotron types;
//! - the doom episode/map gate keys `MF2_E?M?BOSS` per level
//!   (`:2662-2706`). The reference keys its two shapes on
//!   `comp[comp_666] && gameepisode < 4`; this tree keeps the landed
//!   `check_boss_end` gameversion matrix (the same semantic split:
//!   pre-ultimate map-8 shape, ultimate per-episode shape) with the
//!   type terms swapped for the flags -- byte-identical on every
//!   (episode, map) both keyings agree on, which is all of them for
//!   un-patched tables.
//!   - LEDGER (C3-T5 fix round 1, MINOR 3): at mbf21 dsda FORCES
//!     `comp[comp_666] = 0` (`g_game.c:2721`), so the tier itself has
//!     no version split -- dsda at 221 always runs the per-episode
//!     switch. This tree honors the v1.9 map-8 pass-through for
//!     unflagged deaths on pre-ultimate gameversions, so a residual
//!     divergence window remains against dsda-at-221 for deaths with
//!     authored rows (or unflagged `[CODEPTR]`-routed boss deaths)
//!     landing on pre-ultimate gameversions: our pre-ultimate arm can
//!     pass a death dsda's per-episode arm would refuse (and vice
//!     versa for E1M8's episode guard). Recorded, not reconciled: the
//!     comp-vector write is a tier-boot surface this task does not
//!     own;
//! - the multi-boss count scan (`P_CheckBossDeath`, `:2600-2624`)
//!   stays TYPE-keyed in dsda too -- same type, other instance, alive
//!   -- and the freeze-zone inline scan is already exactly that;
//! - the exit dispatch keys `MF2_MAP07BOSS1/2` for the 666/667 tags
//!   (`:2731-2744`); the doom1 episode dispatch has no type terms in
//!   either tree.

use std::os::raw::c_int;

use crate::doom::compat::queries::mbf21_boss_death_flags;

use crate::doom::deh::mbf21::{
    MF2_E1M8BOSS, MF2_E2M8BOSS, MF2_E3M8BOSS, MF2_E4M6BOSS, MF2_E4M8BOSS, MF2_MAP07BOSS1,
    MF2_MAP07BOSS2,
};

use crate::doom::g_game::{gameepisode, gamemap};

use crate::types::Boolean;

use super::super::consts::{exe_ultimate, mobjtype_t};

use crate::doom::doomstat::gameversion;

/// The commercial (Doom II map 7) boss gate at the tier: the dying
/// thing's `flags2` must carry one of the two MAP07 rows. The vanilla
/// type pair (Mancubus/Arachnotron) stays in the freeze-zone caller --
/// the query is checked FIRST there, so this helper only ever runs at
/// the tier.
pub fn map07_boss_gate(flags2: u64) -> bool
{
    flags2 & (MF2_MAP07BOSS1 | MF2_MAP07BOSS2) != 0
}

/// The doom1 episode/map boss gate at the tier: the landed
/// `check_boss_end` gameversion matrix with the type terms replaced by
/// the five `E?M?BOSS` flag rows (dsda `p_enemy.c:2659-2706`; see the
/// module doc for the comp_666 keying note). Returns the caller's
/// early-return verdict.
///
/// # Safety
///
/// `flags2` must be the dying boss's per-thing word;
/// `gameversion`/`gameepisode`/`gamemap` must be initialised.
pub unsafe fn episode_boss_gate(flags2: u64) -> Boolean
{
    if (gameversion as c_int) < exe_ultimate
    {
        // The e6y pre-ultimate shape (`:2659-2668`): map 8 only, and
        // the baron row ignores the death outside episode 1.
        if gamemap != 8 { return Boolean::FALSE; }
        if flags2 & MF2_E1M8BOSS != 0 && gameepisode != 1 { return Boolean::FALSE; }
        Boolean::TRUE
    }
    else
    {
        match gameepisode
        {
            1 => Boolean::from(gamemap == 8 && flags2 & MF2_E1M8BOSS != 0),
            2 => Boolean::from(gamemap == 8 && flags2 & MF2_E2M8BOSS != 0),
            3 => Boolean::from(gamemap == 8 && flags2 & MF2_E3M8BOSS != 0),
            4 => Boolean::from(
                gamemap == 6 && flags2 & MF2_E4M6BOSS != 0
                    || gamemap == 8 && flags2 & MF2_E4M8BOSS != 0,
            ),
            _ => Boolean::from(gamemap == 8),
        }
    }
}

/// The commercial exit dispatch's 666 arm at the tier: `true` when the
/// dying thing carries `MF2_MAP07BOSS1` (tag 666 floor lower), taking
/// dsda's if-chain precedence over the 667 arm for a both-rows thing
/// (`p_enemy.c:2731-2738`). `false` means the caller's 667 arm decides
/// (behind the entry gate it carries `MF2_MAP07BOSS2`; a both-rows
/// thing never reaches it because this predicate already returned
/// true).
pub fn map07_boss1_exit(flags2: u64) -> bool { flags2 & MF2_MAP07BOSS1 != 0 }

/// The mbf21 query folded with the freeze-zone type arms -- the single
/// gate expression `map_events.rs` reads, so the freeze-zone fn keeps
/// ONE branch shape per arm (the T5 minimal-arm posture).
///
/// # Safety
///
/// See [`episode_boss_gate`].
pub unsafe fn episode_boss_gate_tiered(mo_type: mobjtype_t, flags2: u64) -> Boolean
{
    if mbf21_boss_death_flags() { episode_boss_gate(flags2) }
    else { super::super::map_events::check_boss_end(mo_type) }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use std::sync::Mutex;

    use super::*;

    use crate::doom::doomstat::gameversion;

    use crate::doom::info::{MT_BABY, MT_BRUISER, MT_CYBORG, MT_FATSO, MT_SPIDER};

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The seeded per-type rows (`dsda/global.c:291-300`, our
    /// `dsda_init_end_state`): each vanilla boss's flags2 as the
    /// trigger matrix's intended input.
    fn seeded_flags2(mo_type: c_int) -> u64
    {
        match mo_type
        {
            MT_CYBORG => MF2_E2M8BOSS | MF2_E4M6BOSS,
            MT_SPIDER => MF2_E3M8BOSS | MF2_E4M8BOSS,
            MT_BRUISER => MF2_E1M8BOSS,
            MT_FATSO => MF2_MAP07BOSS1,
            MT_BABY => MF2_MAP07BOSS2,
            _ => 0,
        }
    }

    /// The trigger matrix over (version, episode, map, boss type): the
    /// seeded flags decide exactly where the vanilla type matrix
    /// decides (the generalization's parity proof), and a flag-less
    /// thing dies silently at every boss level (the deh-gate arm).
    /// Sweeps both gameversion arms x episodes 0..=5 x maps 1/6/7/8/9
    /// x the five boss types, cross-checking
    /// `episode_boss_gate(seeded_flags2)` against the landed
    /// `check_boss_end(type)` and asserting the unseeded input never
    /// triggers (except the pre-ultimate map-8 pass-through, whose
    /// vanilla shape is type-blind for non-barons -- mirrored).
    #[test]
    fn boss_flag_matrix_matches_the_type_matrix_for_seeded_rows()
    {
        static LOCK: Mutex<()> = Mutex::new(());

        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let types: [c_int; 5] = [MT_BRUISER, MT_CYBORG, MT_SPIDER, MT_FATSO, MT_BABY];

        unsafe
        {
            let saved = (gameversion, gameepisode, gamemap);

            for &version in &[4 as c_int, 6] // exe_doom_1_9, exe_ultimate
            {
                gameversion = version;

                for episode in 0..=5
                {
                    for &map in &[1, 6, 7, 8, 9]
                    {
                        gameepisode = episode;
                        gamemap = map;

                        for &mo_type in types.iter()
                        {
                            let seeded = episode_boss_gate(seeded_flags2(mo_type)).is_truthy();
                            let typed =
                                crate::doom::p_enemy::map_events::check_boss_end(mo_type)
                                    .is_truthy();

                            assert_eq!(
                                seeded, typed,
                                "seeded row diverges: v={version} e{episode}m{map} t={mo_type}"
                            );

                            // The deh gate: no rows -> no trigger,
                            // except the two type-blind vanilla arms
                            // the flag shape reproduces (the
                            // pre-ultimate map-8 pass-through and the
                            // post-episode default arm -- episode 0
                            // and episode >4 both ride it).
                            let bare = episode_boss_gate(0).is_truthy();
                            if version < exe_ultimate
                            {
                                assert_eq!(bare, map == 8, "bare flags pre-ultimate: e{episode}m{map}");
                            }
                            else if episode == 0 || episode > 4
                            {
                                assert_eq!(bare, map == 8, "bare flags default arm: e{episode}m{map}");
                            }
                            else
                            {
                                assert!(!bare, "bare flags never trigger per-episode arms");
                            }
                        }
                    }
                }
            }

            (gameversion, gameepisode, gamemap) = saved;
        }
    }

    /// The commercial arm: only the MAP07 rows pass the entry gate and
    /// the 666 row wins the exit precedence over the 667 row when both
    /// are authored (dsda's if-chain order, `p_enemy.c:2731-2744`).
    #[test]
    fn map07_gate_and_exit_precedence_follow_the_reference()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Seeded rows: mancubus 666, arachnotron 667.
        assert!(map07_boss_gate(MF2_MAP07BOSS1));
        assert!(map07_boss_gate(MF2_MAP07BOSS2));
        assert!(!map07_boss_gate(MF2_E1M8BOSS), "a doom1 row is not a map07 boss");
        assert!(!map07_boss_gate(0), "an unflagged death never opens map07");

        // Exit precedence: the 666 row wins a both-rows input.
        assert!(map07_boss1_exit(MF2_MAP07BOSS1 | MF2_MAP07BOSS2));
        assert!(!map07_boss1_exit(MF2_MAP07BOSS2));
    }
}
