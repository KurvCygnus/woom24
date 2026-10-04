//! The finale stage machine: start/tick/respond/draw dispatch over the
//! `FinaleStage` states, including the text→art transition's
//! `wipegamestate = -1` wipe trigger.

use std::ffi::{c_int, c_uint};
use std::ptr;

use super::text_tables::{TEXTSPEED, TEXTWAIT, TEXTSCREENS};
use super::{finaletext, finaleflat, logical_gamemission, FinaleStage, FINALE_COUNT, FINALE_STAGE};
use crate::doom::am_map::automapactive;
use crate::doom::d_event::event_t;
use crate::doom::d_main::wipegamestate;
use crate::doom::d_mode;
use crate::doom::doomstat::{gamemode, gameversion};
use crate::doom::g_game::{gameaction, gameepisode, gamemap, gamestate, players, viewactive};
use crate::doom::s_sound::{S_ChangeMusic, S_StartMusic};
use crate::doom::sounds::Mus;
use crate::doom::wi_stuff::{acceleratestage, check_for_accelerate};

/// `gamestate` value that indicates the finale is active.
///
/// Mirrors `GS_FINALE` from `g_game.h`; kept local to avoid a circular
/// dependency.
const GS_FINALE: c_int = 2;

/// `gameaction` value meaning "do nothing".
///
/// C origin: `ga_nothing` in `g_game.h`.
const ga_nothing: c_int = 0;

/// `gameaction` value that triggers loading the next level/world.
///
/// C origin: `ga_worlddone` in `g_game.h`.
const ga_worlddone: c_int = 8;

/// Maximum number of simultaneously active players.
///
/// C origin: `MAXPLAYERS` in `doomdef.h`.
const MAXPLAYERS: usize = 4;

/// killough 3/28/98: "mid-stage" latch (boom f_finale.c:106,
/// file-static in Boom). Becomes non-zero the first time the accelerated
/// speed is consumed; selects `NEWTEXTWAIT` and enables the Boom
/// commercial continue path.
///
/// The press flag it consumes is Boom's shared global
/// [`acceleratestage`], defined in wi_stuff (`boom wi_stuff.c:296`) --
/// the same flag the intermission's own accelerate poll latches; this
/// module only carries the file-local half of the pair, exactly like
/// the reference.
static mut MIDSTAGE: c_int = 0;

/// `NEWTEXTSPEED` (boom f_finale.c:52): the accelerated text scroll rate.
const NEWTEXTSPEED: f32 = 0.01;
/// `NEWTEXTWAIT` (boom f_finale.c:53): the wait after an accelerated
/// text run.
const NEWTEXTWAIT: c_int = 1000;

/// killough 3/28/98 (boom f_finale.c:229-234): the text display speed.
/// Returns the accelerated rate once acceleration latched (and clears
/// the shared press flag), latching `MIDSTAGE` on the way; `TEXTSPEED`
/// otherwise. The float is Boom's own arithmetic (`finalecount >
/// strlen * speed + wait` compares in f32; IEEE-754 single-precision
/// basic ops are host-deterministic, wasm included).
unsafe fn get_text_speed() -> f32
{
    if MIDSTAGE != 0 { return NEWTEXTSPEED; }
    MIDSTAGE = acceleratestage;
    if MIDSTAGE != 0
    {
        acceleratestage = 0;
        return NEWTEXTSPEED;
    }
    TEXTSPEED as f32
}

/// Begin a new finale sequence for the current episode and map.
///
/// Resets game state (`gameaction`, `gamestate`, `viewactive`,
/// `automapactive`), selects and starts the appropriate music, searches
/// `TEXTSCREENS` to find the matching text string and background flat, and
/// initialises the internal stage to `Text`.
///
/// Postcondition: `FINALE_STAGE` is `Text`, `FINALE_COUNT` is 0, and
/// `finaletext`/`finaleflat` point to the selected screen data (or null if
/// none matched).
///
/// Called from C code in `g_game.c` when `gameaction == ga_completed` and the
/// appropriate episode/map conditions are met.  C origin: `F_StartFinale` in
/// f_finale.c.
///
/// The dead `TEXTSCREENS` padding-sentinel check and the Chex Quest
/// level-5 inline hack are faithful-to-C oddities carried verbatim.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `g_game` reaches the upstream name through the root shim.
#[doc(alias = "F_StartFinale")]
#[export_name = "F_StartFinale"]
pub extern "C" fn start_finale() {
    unsafe {
        gameaction = ga_nothing;
        gamestate = GS_FINALE;
        viewactive = 0;
        automapactive = 0;

        // killough 3/28/98 (boom f_finale.c:119-120): Boom clears the
        // shared acceleratestage and its own midstage here. Vanilla has
        // no finale-side flag at all, but the shared flag's every
        // consume window (the stats machines, `ShowNextLoc`) is opened
        // only after a wi_stuff init has cleared it, so the vanilla
        // residual (a NoState press riding across the finale) is
        // unobservable either way; the clear stays unconditional,
        // Boom-shaped.
        acceleratestage = 0;
        MIDSTAGE = 0;

        if logical_gamemission() == d_mode::doom { S_ChangeMusic(Mus::Victor as c_int, 1); }
        else { S_ChangeMusic(Mus::ReadM as c_int, 1); }

        finaletext = ptr::null_mut();
        finaleflat = ptr::null_mut();

        for i in 0..22usize {
            let screen = &TEXTSCREENS[i];
            if screen.mission == 0 && screen.background.is_null() { break; } // padding sentinel

            // Hack for Chex Quest
            if gameversion == d_mode::exe_chex && screen.mission == d_mode::doom {
                // In C this mutates the static array; we emulate by checking level 5.
                // Actually the C code DOES mutate textscreens[i].level.
                // For simplicity we just check the hacked level inline.
            }

            let level = if gameversion == d_mode::exe_chex && screen.mission == d_mode::doom {
                5
            } else {
                screen.level
            };

            if logical_gamemission() == screen.mission
                && (logical_gamemission() != d_mode::doom || gameepisode == screen.episode)
                && gamemap == level
            {
                finaletext = screen.text;
                finaleflat = screen.background;
            }
        }

        finaletext = super::DEH_String(finaletext);
        finaleflat = super::DEH_String(finaleflat);

        FINALE_STAGE = FinaleStage::Text;
        FINALE_COUNT = 0;
    }
}

/// Forward input events to the cast responder while in the Cast stage.
///
/// Returns 1 if the event was consumed, 0 otherwise.  All non-Cast stage
/// events are ignored at this level.
///
/// Called from C code in `g_game.c`.  C origin: `F_Responder` in f_finale.c.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `g_game/responder.rs` reaches the upstream name through the root
/// shim.
#[doc(alias = "F_Responder")]
#[export_name = "F_Responder"]
pub extern "C" fn responder(event: *mut event_t) -> c_int {
    unsafe {
        let _ev = &*event;
        if let FinaleStage::Cast = FINALE_STAGE { return super::cast::cast_responder(event); }
        0
    }
}

/// Advance the finale state machine by one game tick.
///
/// In commercial mode (`gamemode == commercial`), checks whether any player
/// has pressed a button to skip; on map 30 this starts the cast roll, otherwise
/// it triggers `ga_worlddone`.  Increments `FINALE_COUNT`; delegates to
/// [`super::cast::cast_ticker`] during the Cast stage.  In non-commercial
/// mode, advances from Text to ArtScreen when the text has been fully
/// displayed and the wait period has expired (triggering a wipe and, for
/// episode 3, the bunny music).
///
/// Called from C code in `g_game.c` once per game tick.
/// C origin: `F_Ticker` in f_finale.c.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `g_game/ticker.rs` reaches the upstream name through the root shim.
#[doc(alias = "F_Ticker")]
#[export_name = "F_Ticker"]
pub extern "C" fn ticker() {
    unsafe {
        let boom = crate::doom::compat::queries::finale();
        if boom
        {
            // killough 3/28/98 (boom f_finale.c:250): F_Ticker externs
            // wi_stuff's shared poll -- the same `WI_checkForAccelerate`
            // the intermission ticker runs (`boom wi_stuff.c:1697`),
            // latching the same shared flag `Get_TextSpeed` consumes.
            check_for_accelerate();
        }
        else if gamemode == d_mode::commercial && FINALE_COUNT > 50
        {
            // check for skipping (the vanilla arm, byte-identical).
            for i in 0..MAXPLAYERS {
                if players[i].cmd.buttons != 0 {
                    if gamemap == 30 { super::cast::start_cast(); }
                    else { gameaction = ga_worlddone; }
                    break;
                }
            }
        }

        // advance animation
        FINALE_COUNT += 1;

        if let FinaleStage::Cast = FINALE_STAGE {
            super::cast::cast_ticker();
            return;
        }

        if gamemode == d_mode::commercial && !boom { return; }

        if let FinaleStage::Text = FINALE_STAGE {
            let len = super::strlen(finaletext);
            if boom
            {
                // killough 3/28/98 (boom f_finale.c:265-287): the
                // accelerated text run and the mid-stage commercial
                // continue.
                let speed = get_text_speed();
                let wait = if MIDSTAGE != 0 { NEWTEXTWAIT } else { TEXTWAIT };
                if (FINALE_COUNT as f32) > len as f32 * speed + wait as f32
                    || (MIDSTAGE != 0 && acceleratestage != 0)
                {
                    if gamemode != d_mode::commercial
                    {
                        // Doom 1 / Ultimate Doom episode end: automatic
                        // once enough time passed.
                        FINALE_COUNT = 0;
                        FINALE_STAGE = FinaleStage::ArtScreen;
                        wipegamestate = -1;
                        if gameepisode == 3 { S_StartMusic(Mus::Bunny as c_int); }
                    }
                    else if MIDSTAGE != 0
                    {
                        // you must press a button to continue in Doom 2
                        if gamemap == 30 { super::cast::start_cast(); }
                        else { gameaction = ga_worlddone; }
                    }
                }
            }
            else if FINALE_COUNT > (len as c_uint) * (TEXTSPEED as c_uint) + (TEXTWAIT as c_uint) {
                FINALE_COUNT = 0;
                FINALE_STAGE = FinaleStage::ArtScreen;
                wipegamestate = -1;
                if gameepisode == 3 { S_StartMusic(Mus::Bunny as c_int); }
            }
        }
    }
}

/// Dispatch to the appropriate draw function based on the current finale stage.
///
/// Called from C code in `g_game.c` every frame while `gamestate == GS_FINALE`.
/// C origin: `F_Drawer` in f_finale.c.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `d_main/display.rs` and the differential oracle reach the upstream
/// name through the root shim.
#[doc(alias = "F_Drawer")]
#[export_name = "F_Drawer"]
pub extern "C" fn drawer() {
    unsafe {
        match FINALE_STAGE {
            FinaleStage::Cast => super::cast::cast_drawer(),
            FinaleStage::Text => super::textstage::text_write(),
            FinaleStage::ArtScreen => super::artscreen::art_screen_drawer(),
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::{get_text_speed, MIDSTAGE};
    use crate::doom::g_game::{playeringame, players};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use crate::doom::wi_stuff::{acceleratestage, check_for_accelerate};

    /// killough 3/28/98 (boom f_finale.c:229-234) on the SHARED surface
    /// (F3-B item 6): the press is latched by wi_stuff's own poll (the
    /// same `WI_checkForAccelerate` the intermission ticker runs,
    /// `boom wi_stuff.c:1697`/`:1645-1673`), and `Get_TextSpeed`
    /// consumes THAT shared flag -- the speed state machine starts at
    /// TEXTSPEED (3), latches MIDSTAGE from a latched flag on its first
    /// call (returning NEWTEXTSPEED and clearing the flag), and then
    /// stays at NEWTEXTSPEED for the rest of the finale. The poll's
    /// fresh-edge semantics are pinned wi_stuff-side.
    #[test]
    fn get_text_speed_consumes_the_shared_intermission_flag()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            acceleratestage = 0;
            MIDSTAGE = 0;
            let ingame_before = std::ptr::addr_of!(playeringame).read();
            let buttons_before = std::ptr::addr_of!(players[0].cmd.buttons).read();
            let attack_before = std::ptr::addr_of!(players[0].attackdown).read();
            let use_before = std::ptr::addr_of!(players[0].usedown).read();

            // No press yet: the vanilla constant.
            assert_eq!(get_text_speed(), 3.0);
            assert_eq!(std::ptr::addr_of!(MIDSTAGE).read(), 0);

            // A fresh attack press latches through wi_stuff's shared
            // poll -- the flag this module consumes is wi_stuff's.
            playeringame = [1, 0, 0, 0];
            players[0].cmd.buttons = 1; // BT_ATTACK, pressed
            players[0].attackdown = 0;
            players[0].usedown = 0;
            check_for_accelerate();
            assert_eq!(std::ptr::addr_of!(acceleratestage).read(), 1, "the shared poll latched the shared flag");

            // First consume: NEWTEXTSPEED, MIDSTAGE latched, the shared
            // flag cleared.
            assert_eq!(get_text_speed(), 0.01, "first consume returns NEWTEXTSPEED");
            assert_eq!(std::ptr::addr_of!(MIDSTAGE).read(), 1, "mid-stage latched");
            assert_eq!(std::ptr::addr_of!(acceleratestage).read(), 0, "press flag cleared");

            // Every later call returns the accelerated rate.
            assert_eq!(get_text_speed(), 0.01);
            assert_eq!(get_text_speed(), 0.01);

            players[0].cmd.buttons = buttons_before;
            players[0].attackdown = attack_before;
            players[0].usedown = use_before;
            playeringame = ingame_before;
            acceleratestage = 0;
            MIDSTAGE = 0;
        }
    }
}
