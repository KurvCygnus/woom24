//! The generalized dispatch ladders: the per-site integration of the
//! `p_genlin` spawners behind `Feature::GeneralizedSpecials` (the
//! reference's `!demo_compatibility` blocks). Three ladders, one per
//! special-line site, each placed at the reference's exact position in
//! its site (behind the site's own filtering, ahead of the classic
//! regular/extended dispatch):
//!
//! * walk (`boom p_spec.c:1114-1198`) -- `cross_generalized`, called
//!   from `P_CrossSpecialLine` after the projectile filter;
//! * gun (`boom p_spec.c:1978-2074`) -- `shoot_generalized`, called
//!   from `P_ShootSpecialLine` ahead of the special-46 monster gate;
//! * use/push (`boom p_switch.c:230-331`) -- `use_generalized`, called
//!   from `P_UseSpecialLine` after the front-side test.
//!
//! Every ladder walks the SAME base-range classification (floor >
//! ceiling > door > locked > lift > stairs > crusher, mirrored by
//! `compat::genlin::decode`) with per-site tag rules and trigger-class
//! restrictions:
//!
//! * **Tag rules.** Walk/gun generalized types all require a nonzero
//!   tag (`boom p_spec.c:1127/1136/1149/1171/1180`, `:1991/2001/2014/
//!   2029/2046/2055`); the use/push ladder exempts the manual (push)
//!   classes -- `!line->tag && ((line->special&6)!=6)` means tag-0 is
//!   admitted only when the trigger bits say push (`p_switch.c:243-244`
//!   and every kind arm). The GUN LIFT is the one no-tag exemption in
//!   the walk/gun ladders: its arm has no tag test at all
//!   (`boom p_spec.c:2034-2040`). The walk ladder has NO crusher arm
//!   below mbf21 -- a walk-triggered generalized crusher falls through
//!   to the classic dispatch, where the number matches nothing
//!   (`p_spec.c:1122-1183` ends at stairs; the cited Boom bug); the use
//!   and gun ladders do have it. mbf21 adds the walk arm (dsda commit
//!   `76776f72`, gated `mbf21 &&` there) -- see
//!   `compat::queries::mbf21_gen_crusher_walkover`. Generalized
//!   lines still resolve their targets through the tag -> sector-number
//!   mapping exactly like regular lines (`P_FindSectorFromLineTag`);
//!   only the push classes act on the line's back sector instead.
//! * **Locked doors.** Walk admits only the W1/WR trigger classes, gun
//!   only G1/GR (the C checks the class BEFORE reporting the key
//!   message, jff 4/1/98, `p_spec.c:1157-1163`/`:2022-2028`); use/push
//!   runs the key check with no trigger restriction (the ladder is only
//!   reachable with switch/push bits anyway). Monsters never unlock
//!   (`!thing->player` refuses). `P_CanUnlockGenDoor` carries the
//!   message/sound side effects.
//! * **`ML_SECRET`.** Monsters cannot activate a secret-flagged
//!   generalized DOOR (`boom p_spec.c:1146-1147`, `:2011-2012`,
//!   `p_switch.c:262-263`); players can.
//! * **Monster gates.** Floor/ceiling: `monsters_may_activate()` (the
//!   code-over-boomref predicate, 1a). Lift/stairs/crusher: the explicit
//!   monster bit (the crusher's checked through the same bit-5 position
//!   at the gun site, `p_spec.c:2053`). Door: `DoorMonster`.
//! * **Retriggerable stairs.** `EV_DoGenStairs` flips the raw special's
//!   `StairDirection` bit per successful activation (the events side);
//!   the ladders' once-trigger clearing runs AFTER that, so a
//!   once-stairs line dies with the flip unread and a retriggerable one
//!   alternates.
//! * **Decode points.** Each ladder decodes the raw special ONCE into
//!   the `GenLine` descriptor and threads it through the per-kind gates
//!   and the trigger switch (the C re-masks the raw bits at every gate;
//!   mask-direct reads of the same bits are equivalent, and the single
//!   decode keeps the descent cheap).

use std::ffi::c_int;

use crate::doom::c_ffi::mobj_t;
use crate::doom::compat::genlin::{self, GenKind, GenLine, Trigger};
use crate::doom::compat::queries::generalized_specials;
use crate::doom::d_player::PlayerT;
use crate::doom::p_switch::P_ChangeSwitchTexture;

use super::events::{
    do_gen_ceiling, do_gen_crusher, do_gen_door, do_gen_floor, do_gen_lift, do_gen_locked_door,
    do_gen_stairs,
};

/// `line_t` as the dispatch sites see it (`c_ffi`); the events take the
/// `p_lights` mirror (identical `#[repr(C)]` layout).
type DispatchLine = crate::doom::p_lights::line_t;

//* --- The walk ladder (boom p_spec.c:1114-1198) ---------------------------

/// The `P_CrossSpecialLine` generalized block. True = the reference
/// RETURNED here (the caller must return immediately); false = the
/// special was not consumed and the classic dispatch continues.
///
/// # Safety
///
/// `line` and `thing` must be valid pointers of the loaded map.
pub unsafe fn cross_generalized(line: *mut DispatchLine, thing: *mut mobj_t) -> bool
{
    // The upstream gate is `!demo_compatibility` (boom p_spec.c:1115) --
    // the capability query, live at Boom/Mbf.
    if !generalized_specials() { return false; }

    let Some(gl) = genlin::decode((*line).special) else { return false; };

    let linefunc: unsafe extern "C" fn(*mut DispatchLine) -> c_int = match gl.kind
    {
        GenKind::Floor(_) =>
        {
            // FloorModel is "Allow Monsters" if FloorChange is 0
            // (boom p_spec.c:1124-1126).
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl) { return true; }
            // All walk generalized types require tag (:1127).
            if (*line).tag == 0 { return true; }
            do_gen_floor
        }
        GenKind::Ceiling(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl) { return true; }
            if (*line).tag == 0 { return true; }
            do_gen_ceiling
        }
        GenKind::Door(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_door(&gl, line) { return true; }
            // jff 3/2/98: moved outside the monster check (:1149).
            if (*line).tag == 0 { return true; }
            do_gen_door
        }
        GenKind::LockedDoor(_) =>
        {
            // Monsters disallowed from unlocking doors (:1156).
            if (*thing).player.is_null() { return true; }
            // jff 4/1/98: check for being a walk type BEFORE reporting
            // the door type (:1157-1163).
            if !matches!(gl.trigger, Trigger::WalkOnce | Trigger::WalkMany) { return true; }
            if !can_unlock((*thing).player as *mut PlayerT, line) { return true; }
            do_gen_locked_door
        }
        GenKind::Lift(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::LIFT_MONSTER)
            {
                return true;
            }
            if (*line).tag == 0 { return true; }
            do_gen_lift
        }
        GenKind::Stairs(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::STAIR_MONSTER)
            {
                return true;
            }
            if (*line).tag == 0 { return true; }
            do_gen_stairs
        }
        // Below mbf21 the walk ladder has NO crusher arm (boom
        // p_spec.c:1122-1183 ends at stairs): a walk-triggered
        // generalized crusher falls through to the classic dispatch,
        // where the number matches nothing. The use and gun ladders do
        // have the arm. mbf21 adds it (T8a audit row 8; dsda commit
        // 76776f72 "Fix gen crusher walkover in mbf21",
        // p_spec.c:1709-1719 -- the arm exists only under `mbf21 &&`,
        // "This was completely forgotten in BOOM, disabling all
        // generalized walk-over crusher types!", haleyjd).
        GenKind::Crusher(_) if crate::doom::compat::queries::mbf21_gen_crusher_walkover() =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::STAIR_MONSTER)
            {
                return true; // monsters disallowed (dsda :1714-1716)
            }
            // All walk generalized types require tag (dsda :1717-1718,
            // jff 2/27/98) -- the same tag rule the stairs arm rides.
            if (*line).tag == 0 { return true; }
            do_gen_crusher
        }
        GenKind::Crusher(_) => return false,
    };

    // The walk trigger switch (boom p_spec.c:1185-1197): only the walk
    // classes act here -- a once-stairs line clears on success, a
    // retriggerable one stays armed, every other class returns.
    match gl.trigger
    {
        Trigger::WalkOnce =>
        {
            if linefunc(line) != 0 { (*line).special = 0; }
        }
        Trigger::WalkMany => { linefunc(line); }
        _ => {}
    }
    true
}

//* --- The gun ladder (boom p_spec.c:1978-2074) ----------------------------

/// The `P_ShootSpecialLine` generalized block. True = the reference
/// RETURNED here.
///
/// # Safety
///
/// `line` and `thing` must be valid pointers of the loaded map.
pub unsafe fn shoot_generalized(line: *mut DispatchLine, thing: *mut mobj_t) -> bool
{
    if !generalized_specials() { return false; }

    let Some(gl) = genlin::decode((*line).special) else { return false; };

    let linefunc: unsafe extern "C" fn(*mut DispatchLine) -> c_int = match gl.kind
    {
        GenKind::Floor(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl) { return true; }
            if (*line).tag == 0 { return true; }
            do_gen_floor
        }
        GenKind::Ceiling(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl) { return true; }
            if (*line).tag == 0 { return true; }
            do_gen_ceiling
        }
        GenKind::Door(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_door(&gl, line) { return true; }
            if (*line).tag == 0 { return true; }
            do_gen_door
        }
        GenKind::LockedDoor(_) =>
        {
            if (*thing).player.is_null() { return true; }
            // jff 4/1/98: gun classes only (:2022-2028) -- and the gun
            // ladder's locked door DOES require the tag (:2029-2030),
            // unlike the use ladder's.
            if !matches!(gl.trigger, Trigger::GunOnce | Trigger::GunMany) { return true; }
            if !can_unlock((*thing).player as *mut PlayerT, line) { return true; }
            if (*line).tag == 0 { return true; }
            do_gen_locked_door
        }
        // ! The gun lift's NO-TAG exemption (boom p_spec.c:2034-2040):
        // ! the arm sets the line function with no tag test at all -- the
        // ! one walk/gun kind that fires on a tag-0 line.
        GenKind::Lift(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::LIFT_MONSTER)
            {
                return true;
            }
            do_gen_lift
        }
        GenKind::Stairs(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::STAIR_MONSTER)
            {
                return true;
            }
            if (*line).tag == 0 { return true; }
            do_gen_stairs
        }
        GenKind::Crusher(_) =>
        {
            // The gun dispatcher checks the crusher's monster bit by the
            // StairMonster name -- the same bit-5 position
            // (boom p_spec.c:2053).
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::STAIR_MONSTER)
            {
                return true;
            }
            if (*line).tag == 0 { return true; }
            do_gen_crusher
        }
    };

    // The gun trigger switch (boom p_spec.c:2060-2073): the switch
    // texture flips only when a mover actually started.
    // ! clippy::collapsible_match wants the linefunc call hoisted into a
    // ! match guard; the C keeps the call inside the arm body
    // ! (`if (linefunc(line)) P_ChangeSwitchTexture(...)`) and the
    // ! reference-verbatim shape is kept.
    #[allow(clippy::collapsible_match)]
    match gl.trigger
    {
        Trigger::GunOnce =>
        {
            if linefunc(line) != 0 { P_ChangeSwitchTexture(line as *mut _, 0); }
        }
        Trigger::GunMany =>
        {
            if linefunc(line) != 0 { P_ChangeSwitchTexture(line as *mut _, 1); }
        }
        _ => {}
    }
    true
}

//* --- The use/push ladder (boom p_switch.c:230-331) -----------------------

/// The `P_UseSpecialLine` generalized block. `Some(b)` = the C's boolean
/// return (the caller consumes it: `PTR_UseTraverse` stops the use-ray
/// on false); `None` = the C's `linefunc == NULL` shape -- the special
/// did not DECODE as a generalized number and the classic dispatch
/// continues. The only fall-through is the decode failure: a decoded
/// generalized line whose trigger class is neither push nor switch is
/// refused here (`p_switch.c:328-330` `default: return false`), never
/// reaching the classic tail.
///
/// # Safety
///
/// `line` and `thing` must be valid pointers of the loaded map; the
/// caller has already run the front-side test.
pub unsafe fn use_generalized(thing: *mut mobj_t, line: *mut DispatchLine) -> Option<bool>
{
    if !generalized_specials() { return None; }

    let gl = genlin::decode((*line).special)?;

    let linefunc: unsafe extern "C" fn(*mut DispatchLine) -> c_int = match gl.kind
    {
        GenKind::Floor(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_floor
        }
        GenKind::Ceiling(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_floor_ceiling(&gl)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_ceiling
        }
        GenKind::Door(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_door(&gl, line)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_door
        }
        GenKind::LockedDoor(_) =>
        {
            // Monsters disallowed from unlocking doors (p_switch.c:271).
            if (*thing).player.is_null() { return Some(false); }
            if !can_unlock((*thing).player as *mut PlayerT, line) { return Some(false); }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_locked_door
        }
        GenKind::Lift(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::LIFT_MONSTER)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_lift
        }
        GenKind::Stairs(_) =>
        {
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::STAIR_MONSTER)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_stairs
        }
        GenKind::Crusher(_) =>
        {
            // The use ladder reads CrusherMonster by its own name
            // (p_switch.c:301) -- the same bit the gun site checks
            // through StairMonster's name.
            if (*thing).player.is_null() && !monsters_allowed_bit(line, genlin::CRUSHER_MONSTER)
            {
                return Some(false);
            }
            if !tag_or_manual(line, gl.trigger) { return Some(false); }
            do_gen_crusher
        }
    };

    // The switch/push trigger switch (p_switch.c:308-330): every push/
    // switch class answers true after acting; the default arm is the
    // C's `default: return false` (:328-330) -- a DECODED generalized
    // line whose trigger class is neither push nor switch (any class's
    // bits can ride a number in these ranges) is refused HERE and never
    // falls through to the classic dispatch; only the decode failure
    // above returns None. The push classes are only reachable with
    // side == 0 (the site's front-side test ran first), which is the
    // C's `if (!side)` guard.
    match gl.trigger
    {
        Trigger::PushOnce =>
        {
            if linefunc(line) != 0 { (*line).special = 0; }
            Some(true)
        }
        Trigger::PushMany =>
        {
            linefunc(line);
            Some(true)
        }
        Trigger::SwitchOnce =>
        {
            if linefunc(line) != 0 { P_ChangeSwitchTexture(line as *mut _, 0); }
            Some(true)
        }
        Trigger::SwitchMany =>
        {
            if linefunc(line) != 0 { P_ChangeSwitchTexture(line as *mut _, 1); }
            Some(true)
        }
        _ => Some(false),
    }
}

//* --- The shared per-kind gates -------------------------------------------

/// The floor/ceiling monster gate: the 1a predicate over the decoded
/// spec (`boom p_spec.c:1124-1126` and its ceiling twin).
fn monsters_allowed_floor_ceiling(gl: &GenLine) -> bool
{
    match gl.kind
    {
        GenKind::Floor(f) => f.monsters_may_activate(),
        GenKind::Ceiling(c) => c.monsters_may_activate(),
        _ => false,
    }
}

/// The door monster gate plus the `ML_SECRET` bar: monsters neither
/// activate a monster-less door nor open a secret one
/// (`boom p_spec.c:1144-1147`).
unsafe fn monsters_allowed_door(gl: &GenLine, line: *mut DispatchLine) -> bool
{
    let GenKind::Door(d) = gl.kind else { return false; };
    if !d.monster { return false; }
    if (*line).flags & crate::doom::c_ffi::LinedefFlag::SECRET as i16 != 0 { return false; }
    true
}

/// The explicit monster-bit gate (lift/stairs/crusher).
unsafe fn monsters_allowed_bit(line: *mut DispatchLine, mask: u16) -> bool
{
    ((*line).special as u16 & mask) != 0
}

/// The use ladder's tag rule (`p_switch.c:243-244`): a zero tag is
/// admitted only for the manual (push) classes -- the C's
/// `!line->tag && ((line->special&6)!=6)` refuse shape.
unsafe fn tag_or_manual(line: *mut DispatchLine, trigger: Trigger) -> bool
{
    if (*line).tag != 0 { return true; }
    matches!(trigger, Trigger::PushOnce | Trigger::PushMany)
}

/// The locked-door key check (`P_CanUnlockGenDoor`).
unsafe fn can_unlock(player: *mut PlayerT, line: *mut DispatchLine) -> bool
{
    super::events::can_unlock_gen_door(line, player)
}
