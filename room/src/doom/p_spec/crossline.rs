//! Line-crossing and line-shooting special activation: the big
//! `line->special` dispatch (one-shot vs retriggerable, the
//! special-clear writes) and the impact-trigger trio -- bit-exact with
//! the `P_CrossSpecialLine` / `P_ShootSpecialLine` half of
//! `vendor/doomgeneric/p_spec.c`.

use crate::doom::c_ffi::{line_t, mobj_t};
use crate::doom::g_game::{G_ExitLevel, G_SecretExitLevel};
use crate::doom::info::{MT_BFG, MT_BRUISERSHOT, MT_HEADSHOT, MT_PLASMA, MT_ROCKET, MT_TROOPSHOT};
use crate::doom::p_ceilng::{EV_CeilingCrushStop, EV_DoCeiling};
use crate::doom::p_doors::EV_DoDoor;
use crate::doom::p_floor::{EV_BuildStairs, EV_DoFloor};
use crate::doom::p_lights::{EV_LightTurnOn, EV_StartLightStrobing, EV_TurnTagLightsOff};
use crate::doom::p_plats::{EV_DoPlat, EV_StopPlat};
use crate::doom::p_setup::lines;
use crate::doom::p_switch::P_ChangeSwitchTexture;
use crate::doom::p_telept::EV_Teleport;
use std::ffi::c_int;
use super::consts::{
    blazeDWUS, build8, crushAndRaise, downWaitUpStay, fastCrushAndRaise, lowerAndChange,
    lowerAndCrush, lowerFloor, lowerFloorToLowest, perpetualRaise, raiseFloor, raiseFloor24,
    raiseFloor24AndChange, raiseFloorCrush, raiseFloorToNearest, raiseFloorTurbo, raiseToHighest,
    raiseToNearestAndChange, raiseToTexture, silentCrushAndRaise, turbo16, turboLower,
    vld_blazeClose, vld_blazeOpen, vld_blazeRaise, vld_close, vld_close30ThenOpen, vld_normal,
    vld_open
};

/// `line_t` as seen by `p_lights` - `#[repr(C)]` layout identical to `c_ffi::line_t`.
type LightsLine = crate::doom::p_lights::line_t;

/// `line_t` as seen by `p_telept` - `#[repr(C)]` layout identical to `c_ffi::line_t`.
type TeleptLine = crate::doom::p_telept::line_t;

/// `mobj_t` as seen by `p_telept` - `#[repr(C)]` layout identical to `c_ffi::mobj_t`.
type TeleptMobj = crate::doom::p_telept::mobj_t;

/// Whether `line` may dispatch with a zero tag (boom p_spec.c:964-1023
/// `P_CheckTag`): any tag, or a special on the zero-tag-allowed list.
/// Only the walkover/push/shoot-activated specials are checked by this
/// routine; at the vanilla tier the check is bypassed entirely (the
/// `compatibility` arm returns 1 for everything).
///
/// # Safety
///
/// `line` must be a valid, non-null linedef pointer.
pub unsafe fn check_tag(line: *const line_t) -> bool
{
    if !crate::doom::compat::queries::zero_tags() { return true; }

    if (*line).tag != 0 { return true; }

    matches!(
        (*line).special as c_int,
        // Manual doors
        1 | 26 | 27 | 28 | 31 | 32 | 33 | 34 | 117 | 118
        // Lighting
        | 139 | 170 | 79 | 35 | 138 | 171 | 81 | 13 | 192 | 169 | 80 | 12
        | 194 | 173 | 157 | 104 | 193 | 172 | 156 | 17
        // Thing teleporters
        | 195 | 174 | 97 | 39 | 126 | 125 | 210 | 209 | 208 | 207
        // Exits
        | 11 | 52 | 197 | 51 | 124 | 198
        // Scrolling walls
        | 48 | 85
    )
}

/// Processes the special action for a linedef that a map object has just crossed.
///
/// Mirrors `P_CrossSpecialLine` in `p_spec.c`; called from the `try_move`
/// drain in p_map (whose `spechit drain -> P_CrossSpecialLine` ordering is
/// pinned by `p_map/mod.rs`).
///
/// ## Technical Details
///
/// The dispatch order and the special-clear writes are the demo surface.
/// Non-player things are filtered first: projectiles (rockets, plasma, BFG
/// balls, trooper/head/bruiser shots) are always ignored; other monsters may
/// only activate specials 4, 10, 39, 88, 97, 125, and 126. One-shot
/// specials (2-71, 130-141) run their `EV_*` handler and then write
/// `line->special = 0` so the line cannot fire again; retriggerable
/// specials (72-129) leave it armed. Special 52/124 exit the level without
/// clearing. Specials 125/126 carry the monster-only teleport guard
/// (`thing` must have no player) as a match guard, so the arm itself
/// re-checks -- moving that check would change which specials a monster
/// consumes.
///
/// ## On Calling
///
/// `linenum` indexes the global `lines` array, `side` is the approach side
/// (0 = front), `thing` the crossing mobj. The handler order inside each
/// arm (EV_* call, then the clear) is verbatim upstream.
///
/// # Safety
///
/// `linenum` must index a loaded linedef and `thing` must be a valid,
/// non-null mobj pointer.
#[doc(alias = "P_CrossSpecialLine")]
#[export_name = "P_CrossSpecialLine"]
pub unsafe extern "C" fn cross_special_line(linenum: c_int, side: c_int, thing: *mut mobj_t)
{
    let line = lines.offset(linenum as isize);

    if (*thing).player.is_null()
    {
        match (*thing).type_
        {
            MT_ROCKET | MT_PLASMA | MT_BFG | MT_TROOPSHOT | MT_HEADSHOT | MT_BRUISERSHOT => { return; }
            _ => {}
        }
    }

    // jff 02/04/98 (boom p_spec.c:1114-1198): the generalized ladder sits
    // between the projectile filter and the walkable-specials monster
    // list; it returns for every line it consumes. At the Vanilla tier
    // the capability query is dead and generalized numbers keep the
    // classic fall-through (the F2-M3 window closed here).
    if crate::doom::p_genlin::cross_generalized(line as *mut LightsLine, thing) { return; }

    if (*thing).player.is_null()
    {
        let mut ok = 0;

        match (*line).special as c_int
        {
            39 | 97 | 125 | 126 | 4 | 10 | 88 => ok = 1,
            _ => {}
        }

        if ok == 0 { return; }
    }

    // jff 2/27/98 (boom p_spec.c:1232): disallow zero tags on the
    // restricted special types.
    if !check_tag(line) { return; }

    match (*line).special as c_int
    {
        2 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_open) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        3 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_close) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        4 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_normal) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        5 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloor) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        6 =>
        {
            if EV_DoCeiling(line as *mut LightsLine, fastCrushAndRaise) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        8 =>
        {
            if EV_BuildStairs(line as *mut LightsLine, build8) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        10 =>
        {
            if EV_DoPlat(line as *mut LightsLine, downWaitUpStay, 0) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        12 =>
        {
            if EV_LightTurnOn(line as *mut LightsLine, 0) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        13 =>
        {
            if EV_LightTurnOn(line as *mut LightsLine, 255) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        16 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_close30ThenOpen) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        17 =>
        {
            if EV_StartLightStrobing(line as *mut LightsLine) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        19 =>
        {
            if EV_DoFloor(line as *mut LightsLine, lowerFloor) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        22 =>
        {
            if EV_DoPlat(line as *mut LightsLine, raiseToNearestAndChange, 0) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        25 =>
        {
            if EV_DoCeiling(line as *mut LightsLine, crushAndRaise) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        30 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseToTexture) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        35 =>
        {
            if EV_LightTurnOn(line as *mut LightsLine, 35) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        36 =>
        {
            if EV_DoFloor(line as *mut LightsLine, turboLower) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        37 =>
        {
            if EV_DoFloor(line as *mut LightsLine, lowerAndChange) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        38 =>
        {
            if EV_DoFloor(line as *mut LightsLine, lowerFloorToLowest) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        39 =>
        {
            EV_Teleport(line as *mut TeleptLine, side, thing as *mut TeleptMobj);
            (*line).special = 0;
        }
        40 =>
        {
            // jff 02/12/98 (dsda p_spec.c:1918-1929): the vanilla-compat
            // arm runs both movers and clears unconditionally; the Boom+
            // arm clears only when the ceiling mover actually acted.
            if demo_compatibility()
            {
                EV_DoCeiling(line as *mut LightsLine, raiseToHighest);
                if EV_DoFloor(line as *mut LightsLine, lowerFloorToLowest) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
            }
            else if EV_DoCeiling(line as *mut LightsLine, raiseToHighest) != 0
            {
                (*line).special = 0;
            }
        }
        44 =>
        {
            if EV_DoCeiling(line as *mut LightsLine, lowerAndCrush) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        52 => { G_ExitLevel(); }
        53 =>
        {
            if EV_DoPlat(line as *mut LightsLine, perpetualRaise, 0) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        54 =>
        {
            if EV_StopPlat(line as *mut LightsLine) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        56 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloorCrush) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        57 =>
        {
            if EV_CeilingCrushStop(line as *mut LightsLine) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        58 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloor24) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        59 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloor24AndChange) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        104 =>
        {
            if EV_TurnTagLightsOff(line as *mut LightsLine) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        108 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_blazeRaise) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        109 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_blazeOpen) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        100 =>
        {
            if EV_BuildStairs(line as *mut LightsLine, turbo16) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        110 =>
        {
            if EV_DoDoor(line as *mut LightsLine, vld_blazeClose) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        119 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloorToNearest) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        121 =>
        {
            if EV_DoPlat(line as *mut LightsLine, blazeDWUS, 0) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        124 => { G_SecretExitLevel(); }
        125 if (*thing).player.is_null() =>
        {
            EV_Teleport(line as *mut TeleptLine, side, thing as *mut TeleptMobj);
            (*line).special = 0;
        }
        130 =>
        {
            if EV_DoFloor(line as *mut LightsLine, raiseFloorTurbo) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        141 =>
        {
            if EV_DoCeiling(line as *mut LightsLine, silentCrushAndRaise) != 0 || demo_compatibility()
            {
                (*line).special = 0;
            }
        }
        // RETRIGGERS
        72 => { EV_DoCeiling(line as *mut LightsLine, lowerAndCrush); }
        73 => { EV_DoCeiling(line as *mut LightsLine, crushAndRaise); }
        74 => { EV_CeilingCrushStop(line as *mut LightsLine); }
        75 => { EV_DoDoor(line as *mut LightsLine, vld_close); }
        76 => { EV_DoDoor(line as *mut LightsLine, vld_close30ThenOpen); }
        77 => { EV_DoCeiling(line as *mut LightsLine, fastCrushAndRaise); }
        79 => { EV_LightTurnOn(line as *mut LightsLine, 35); }
        80 => { EV_LightTurnOn(line as *mut LightsLine, 0); }
        81 => { EV_LightTurnOn(line as *mut LightsLine, 255); }
        82 => { EV_DoFloor(line as *mut LightsLine, lowerFloorToLowest); }
        83 => { EV_DoFloor(line as *mut LightsLine, lowerFloor); }
        84 => { EV_DoFloor(line as *mut LightsLine, lowerAndChange); }
        86 => { EV_DoDoor(line as *mut LightsLine, vld_open); }
        87 => { EV_DoPlat(line as *mut LightsLine, perpetualRaise, 0); }
        88 => { EV_DoPlat(line as *mut LightsLine, downWaitUpStay, 0); }
        89 => { EV_StopPlat(line as *mut LightsLine); }
        90 => { EV_DoDoor(line as *mut LightsLine, vld_normal); }
        91 => { EV_DoFloor(line as *mut LightsLine, raiseFloor); }
        92 => { EV_DoFloor(line as *mut LightsLine, raiseFloor24); }
        93 => { EV_DoFloor(line as *mut LightsLine, raiseFloor24AndChange); }
        94 => { EV_DoFloor(line as *mut LightsLine, raiseFloorCrush); }
        95 => { EV_DoPlat(line as *mut LightsLine, raiseToNearestAndChange, 0); }
        96 => { EV_DoFloor(line as *mut LightsLine, raiseToTexture); }
        97 => { EV_Teleport(line as *mut TeleptLine, side, thing as *mut TeleptMobj); }
        98 => { EV_DoFloor(line as *mut LightsLine, turboLower); }
        105 => { EV_DoDoor(line as *mut LightsLine, vld_blazeRaise); }
        106 => { EV_DoDoor(line as *mut LightsLine, vld_blazeOpen); }
        107 => { EV_DoDoor(line as *mut LightsLine, vld_blazeClose); }
        120 => { EV_DoPlat(line as *mut LightsLine, blazeDWUS, 0); }
        126 if (*thing).player.is_null() => { EV_Teleport(line as *mut TeleptLine, side, thing as *mut TeleptMobj); }
        128 => { EV_DoFloor(line as *mut LightsLine, raiseFloorToNearest); }
        129 => { EV_DoFloor(line as *mut LightsLine, raiseFloorTurbo); }
        _ => {}
    }
}

/// Processes a linedef special triggered by a projectile or hitscan impact.
///
/// Mirrors `P_ShootSpecialLine` in `p_spec.c`; called from
/// `ptr_shoot_traverse` (p_map).
///
/// ## Technical Details
///
/// Handles the three impact (gun-activated) line specials: 24 (raise floor,
/// one-shot switch), 46 (open door, re-triggerable), 47 (raise platform to
/// nearest floor, one-shot). Non-player things can only activate special
/// 46 -- the gate reads before the dispatch, and each arm runs its `EV_*`
/// handler then `P_ChangeSwitchTexture` in that order (the switch-state
/// write order is demo-visible through later switch reads).
///
/// ## On Calling
///
/// `thing` is the attacking mobj, `line` the hit linedef.
///
/// # Safety
///
/// Both pointers must be valid, non-null, and reference loaded map data.
#[doc(alias = "P_ShootSpecialLine")]
#[export_name = "P_ShootSpecialLine"]
pub unsafe extern "C" fn shoot_special_line(thing: *mut mobj_t, line: *mut line_t)
{
    // jff 02/04/98 (boom p_spec.c:1978-2074): the generalized ladder is
    // the FIRST gate of the gun dispatcher, ahead of the special-46
    // monster gate and the classic dispatch.
    if crate::doom::p_genlin::shoot_generalized(line as *mut LightsLine, thing) { return; }

    if (*thing).player.is_null()
    {
        let mut ok = 0;

        if (*line).special as c_int == 46 { ok = 1 }

        if ok == 0 { return; }
    }

    // jff 2/27/98 (boom p_spec.c:2091): disallow zero tags on the
    // restricted special types.
    if !check_tag(line) { return; }

    match (*line).special as c_int
    {
        24 =>
        {
            EV_DoFloor(line as *mut LightsLine, raiseFloor);
            P_ChangeSwitchTexture(line as *mut LightsLine, 0);
        }
        46 =>
        {
            EV_DoDoor(line as *mut LightsLine, vld_open);
            P_ChangeSwitchTexture(line as *mut LightsLine, 1);
        }
        47 =>
        {
            EV_DoPlat(line as *mut LightsLine, raiseToNearestAndChange, 0);
            P_ChangeSwitchTexture(line as *mut LightsLine, 0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests
{
    use super::check_tag;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};

    use crate::doom::c_ffi::line_t;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// boom p_spec.c:964-1023 at the branch level: vanilla lets every
    /// zero-tag line dispatch (the whole `P_CheckTag` gate is bypassed);
    /// the Boom tier refuses tag-0 lines whose special is off the
    /// zero-tag-allowed list and admits the listed ones; the
    /// compatibility byte restores the vanilla arm.
    #[test]
    fn zero_tag_gate_follows_the_reference_lists()
    {
        let _g                     = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut restricted: line_t = unsafe { std::mem::zeroed() };

        restricted.tag =     0;
        restricted.special = 2; // W1 open door: NOT on the zero-tag list

        let mut allowed: line_t = unsafe { std::mem::zeroed() };

        allowed.tag =     0;
        allowed.special = 11; // S1 exit: on the list

        let mut tagged: line_t = unsafe { std::mem::zeroed() };

        tagged.tag =     7;
        tagged.special = 2;

        unsafe 
        {
            // Vanilla: no gate at all.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            assert!(check_tag(&restricted));
            assert!(check_tag(&allowed));
            assert!(check_tag(&tagged));

            // Boom, byte 0: the list applies.
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            assert!(!check_tag(&restricted), "tag-0 W1 door is refused");
            assert!(check_tag(&allowed), "tag-0 exit is admitted");
            assert!(check_tag(&tagged), "any tagged line is admitted");

            // Boom, byte 1 (vanilla-bug mode): the gate is bypassed again.
            latch_boom_demo_state(true, Default::default());
            assert!(check_tag(&restricted));

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }
}

// dsda `doomstat.h:71`: `demo_compatibility` = compatibility_level <
// boom_compatibility_compatibility -- true only for genuine vanilla
// demos. The jff 02/12/98 W1-clear fix (`dsda p_spec.c:1858-2040`,
// mirrored here) qualifies every walk-over `line->special = 0` with it:
// at the Boom+ tiers a failed EV_ (the sector already at target or the
// mover already active) leaves the special ARMED, so the line keeps
// feeding the spechit push site (`ld->special != 0`) that P_Move's
// fail path reads (`dsda p_enemy.c:470-472`) -- the HR tic-16696
// numspechit 1-vs-0 divergence.
fn demo_compatibility() -> bool { crate::doom::compat::complevel::live_complevel() == crate::doom::compat::complevel::Complevel::Vanilla }
