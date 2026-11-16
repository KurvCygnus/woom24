//! The jump six: `A_JumpIfHealthBelow`, `A_JumpIfTargetInSight`,
//! `A_JumpIfTargetCloser`, `A_JumpIfTracerInSight`,
//! `A_JumpIfTracerCloser`, `A_JumpIfFlagsSet` -- dsda's shared jump
//! shape (test a condition, hand `args[0]` to `P_SetMobjState`) with
//! the out-of-table jump-state guard and the shared in-sight arm --
//! split out of the mbf21 campaign module (F10 per-mechanism
//! anatomy).

use std::os::raw::c_int;

use crate::doom::compat::queries::mbf21_codepointers;
use crate::doom::info::NUMSTATES;
use crate::doom::p_maputl::P_AproxDistance;
use crate::doom::p_mobj::P_SetMobjState;
use crate::doom::p_sight::P_CheckSight;
use crate::doom::p_telept::mobj_t;
use super::{fixed_to_angle, state_args};
use super::super::consts::angle_t;
use super::tracer::check_fov;

//* --- Batch 2: the jump six ------------------------------------------------
//* All six share dsda's jump shape: read args, test a condition, and
//* on TRUE hand args[0] to P_SetMobjState (p_enemy.c:3505, :3530,
//* :3551, :3576, :3597, :3621); on FALSE every one simply returns --
//* no A_Chase continuation here (that shape is A_HealChase's alone),
//* the actor falls through when its current state's tics expire. None
//* draws: the jump decision is pure state arithmetic.
/// The jump-state range check (batch-1 guard policy, the A_HealChase
/// precedent): all six references hand `args[0]` straight to
/// `P_SetMobjState` with no range check (p_enemy.c:3505, :3530, :3551,
/// :3576, :3597, :3621 -- an out-of-table index is UB there, while this
/// port's `P_SetMobjState` would panic on the table access). Refusing
/// the jump keeps every in-table value bit-exact; `S_NULL` (state 0)
/// stays in-table, exactly like the reference.
fn jump_state_in_table(state: c_int) -> bool { (0..NUMSTATES as c_int).contains(&state) }

/// The shared in-sight jump arm of `A_JumpIfTargetInSight` /
/// `A_JumpIfTracerInSight` (dsda `p_enemy.c:3526-3530` / `:3572-3576`,
/// the twins differ only in the mark slot): the FOV cone gate first
/// ("Check FOV first since it's faster"), 0 = all directions
/// (spec.md:332/:346), then line of sight, and only then the jump.
/// [`check_fov`] runs `R_PointToAngle2`, the finetangent projection
/// the developer annex mandates for demo-compatible ports
/// (`developer_spec.md:255/:268/:401/:416` name the same approximation
/// for the attack-family args -- never true 3D math).
///
/// # Safety
///
/// `actor` and `mark` must be live `mobj_t`s with valid `subsector`s.
unsafe fn jump_if_in_sight(actor: *mut mobj_t, mark: *mut mobj_t, fov: angle_t, state: c_int)
{
    if fov > 0 && check_fov(actor, mark, fov) == 0 { return; }

    // The guard sits past the sight call so the reference's observable
    // side-effect order (FOV, sight, jump) survives it.
    if P_CheckSight(actor, mark) != 0 && jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfHealthBelow` (dsda `p_enemy.c:3489-3507`): jumps to
/// `args[0]` when the caller's health is STRICTLY below `args[1]`
/// (spec.md:335 -- threshold 69 jumps at 68 or lower, `==` never
/// jumps). No chase continuation on the FALSE arm.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_JumpIfHealthBelow")]
#[export_name = "A_JumpIfHealthBelow"]
pub unsafe extern "C" fn action_jump_if_health_below(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args   = state_args(actor);
    let state  = args[0] as c_int;
    let health = args[1] as c_int;

    if (*actor).health < health && jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfTargetInSight` (dsda `p_enemy.c:3509-3532`): jumps to
/// `args[0]` when the caller's target is in line-of-sight, gated by
/// the `args[1]` FOV cone in fixed-point degrees (0 = all directions).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target` and
/// `state`; a non-null `target` must be a live `mobj_t`.
#[doc(alias = "A_JumpIfTargetInSight")]
#[export_name = "A_JumpIfTargetInSight"]
pub unsafe extern "C" fn action_jump_if_target_in_sight(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args  = state_args(actor);
    let state = args[0] as c_int;
    let fov   = fixed_to_angle(args[1] as c_int);

    jump_if_in_sight(actor, (*actor).target, fov, state);
}

/// `A_JumpIfTargetCloser` (dsda `p_enemy.c:3534-3553`): jumps to
/// `args[0]` when the target's `P_AproxDistance` is STRICTLY below
/// `args[1]` (spec.md:350 -- 69.0 jumps at 68.0 or lower, `==` never
/// jumps; the reference compares the threshold against the approximate
/// xy distance, never a 3D measure).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target` and
/// `state`.
#[doc(alias = "A_JumpIfTargetCloser")]
#[export_name = "A_JumpIfTargetCloser"]
pub unsafe extern "C" fn action_jump_if_target_closer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args     = state_args(actor);
    let state    = args[0] as c_int;
    let distance = args[1] as c_int;

    if distance >
        P_AproxDistance((*actor).x - (*(*actor).target).x, (*actor).y - (*(*actor).target).y) &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfTracerInSight` (dsda `p_enemy.c:3555-3578`): the tracer
/// twin of `A_JumpIfTargetInSight` -- same FOV cone and sight gate
/// against the caller's tracer (seek target).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `tracer` and
/// `state`; a non-null `tracer` must be a live `mobj_t`.
#[doc(alias = "A_JumpIfTracerInSight")]
#[export_name = "A_JumpIfTracerInSight"]
pub unsafe extern "C" fn action_jump_if_tracer_in_sight(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).tracer.is_null() { return; }

    let args  = state_args(actor);
    let state = args[0] as c_int;
    let fov   = fixed_to_angle(args[1] as c_int);

    jump_if_in_sight(actor, (*actor).tracer, fov, state);
}

/// `A_JumpIfTracerCloser` (dsda `p_enemy.c:3580-3599`): the tracer
/// twin of `A_JumpIfTargetCloser` -- STRICTLY below the `args[1]`
/// threshold (spec.md:365), approximate xy distance.
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `tracer` and
/// `state`.
#[doc(alias = "A_JumpIfTracerCloser")]
#[export_name = "A_JumpIfTracerCloser"]
pub unsafe extern "C" fn action_jump_if_tracer_closer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).tracer.is_null() { return; }

    let args     = state_args(actor);
    let state    = args[0] as c_int;
    let distance = args[1] as c_int;

    if distance >
        P_AproxDistance((*actor).x - (*(*actor).tracer).x, (*actor).y - (*(*actor).tracer).y) &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfFlagsSet` (dsda `p_enemy.c:3601-3622`): jumps to `args[0]`
/// when the caller carries ALL of `args[1]` standard flags and ALL of
/// `args[2]` mbf21 flags (spec.md:363 -- AND, never OR; the reference
/// expression is the `(flags & mask) == flags` mask equality,
/// p_enemy.c:3619-3620). The post-pass already translated the two flag
/// args against the engine layouts (dsda `d_deh.c:3469-3473`:
/// args[1] against `deh_mobjflags_standard`, args[2] against
/// `deh_mobjflags_mbf21`; this tree's landed twin
/// `deh/apply.rs` `flag_arg_kind` shape 1). Zero masks are vacuously
/// set (`x & 0 == 0`), so `(state, 0, 0)` is an unconditional jump --
/// the reference's own arithmetic, carried verbatim.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_JumpIfFlagsSet")]
#[export_name = "A_JumpIfFlagsSet"]
pub unsafe extern "C" fn action_jump_if_flags_set(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args   = state_args(actor);
    let state  = args[0] as c_int;
    let flags  = args[1] as u64;
    let flags2 = args[2] as u64;

    // The standard masks read the full 64-bit `flags` word (the
    // migration moved TOUCHY/BOUNCES/FRIEND to dsda's bits 32-34, and
    // the post-pass translation emits those masks verbatim).  The mbf21
    // half reads the PER-THING word (the T3c ruling: dsda
    // `actor->flags2`, `p_mobj.h:394`; the runtime `mobj_t` carries its
    // own `flags2: u64` seeded at spawn -- see `p_telept::mobj_t::flags2`
    // for the ruling and the rejected alternatives).
    if ((*actor).flags as u64 & flags) ==
        flags &&
        ((*actor).flags2 & flags2) ==
        flags2 &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::test_support::{arm_args, mobj, place_subsector, World};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MF_SHOOTABLE, S_VILE_HEAL1, S_VILE_HEAL2, states};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::r_main::validcount;

    //* --- Batch 2: the jump six ------------------------------------------------
    /// A_JumpIfHealthBelow's STRICTLY-below boundary (spec.md:335 --
    /// threshold 69 jumps at 68 or lower): `health == threshold` does
    /// NOT jump and the FALSE arm leaves the armed state untouched
    /// (the reference just returns, p_enemy.c:3504-3505 -- the
    /// fall-through happens when the state's tics expire, caller-side).
    #[test]
    fn jump_if_health_below_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe 
        {
            let mo = mobj();

            // At the threshold: no jump, the actor untouched.
            (*mo).health = 69;
            (*mo).tics =   77;
            arm_args(mo, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 69, 0, 0, 0, 0, 0, 0]);

            let armed = (*mo).state;

            action_jump_if_health_below(mo);

            assert_eq!((*mo).state, armed, "health == threshold does not jump");
            assert_eq!((*mo).tics, 77, "the FALSE arm touches no state field");

            // Strictly below: the jump fires.
            (*mo).health = 68;
            action_jump_if_health_below(mo);
            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "health 68 < 69 jumps"
            );

            // Re-armed, a negative health crosses the same strict test.
            (*mo).state =  armed;
            (*mo).health = -5;
            action_jump_if_health_below(mo);
            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "negative health jumps too"
            );
        }
    }

    /// The shared jump guards: an out-of-table args[0] is reference UB
    /// (every jump hands it straight to P_SetMobjState, p_enemy.c:3505
    /// and friends) and is refused here instead of faulting; below the
    /// tier the body no-ops even on a TRUE condition.
    #[test]
    fn jump_bodies_guard_the_jump_state_and_the_tier()
    {
        let _world = World::install();

        unsafe 
        {
            let mo = mobj();

            (*mo).health = 0;
            arm_args(mo, S_VILE_HEAL2, [999_999, 69, 0, 0, 0, 0, 0, 0]);

            let armed = (*mo).state;

            action_jump_if_health_below(mo);

            assert_eq!((*mo).state, armed, "the out-of-table jump state is refused");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe 
        {
            let mo = mobj();

            (*mo).health = 0;
            arm_args(mo, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 69, 0, 0, 0, 0, 0, 0]);

            action_jump_if_health_below(mo);

            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "below the tier the TRUE condition still does not jump"
            );
        }
    }

    /// A_JumpIfTargetInSight's FOV boundary (spec.md:332): a target
    /// inside the 45-degree cone jumps, one outside it is refused
    /// BEFORE the sight stage (the validcount probe), and FOV 0 lifts
    /// the cone entirely (0 = all directions, so a due-north target
    /// past an east-facing actor still jumps on plain line-of-sight).
    /// The null-target arm no-ops (the reference's own guard,
    /// p_enemy.c:3519).
    #[test]
    fn jump_if_target_in_sight_honors_the_fov_cone_boundaries()
    {
        let mut world = World::install();

        unsafe 
        {
            let actor = mobj();
            let east  = mobj();

            (*actor).angle = 0; // facing east
            (*actor).x =     192 * FRACUNIT;
            (*actor).y =     192 * FRACUNIT;
            (*east).flags =  MF_SHOOTABLE;
            (*east).x =      192 * FRACUNIT + 10 * FRACUNIT; // dead ahead
            (*east).y =      192 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(east, world._subsector_box.as_mut_ptr());
            (*actor).target = east;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            action_jump_if_target_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the in-cone target jumps"
            );

            // Out of the cone: refused before the sight call runs.
            let north = mobj();

            (*north).flags = MF_SHOOTABLE;
            (*north).x =     192 * FRACUNIT;
            (*north).y =     192 * FRACUNIT + 10 * FRACUNIT; // due north: ANG90 away
            place_subsector(north, world._subsector_box.as_mut_ptr());
            (*actor).target = north;
            (*actor).state =  std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;

            let before = validcount;

            action_jump_if_target_in_sight(actor);

            let after = validcount;

            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the out-of-cone target does not jump"
            );
            assert_eq!(after, before, "the FOV gate fires before the sight stage");

            // FOV 0: no cone at all, the due-north target jumps on
            // sight alone.
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_target_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "FOV 0 checks all directions"
            );

            // Null target: the reference's own early return.
            (*actor).target = std::ptr::null_mut();
            (*actor).state =  std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;

            let before = validcount;

            action_jump_if_target_in_sight(actor);

            let after = validcount;

            assert_eq!(after, before, "a null target never reaches the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the null-target arm leaves the state"
            );
        }
    }

    /// A_JumpIfTracerInSight (dsda p_enemy.c:3555-3578): the FOV cone
    /// gates the TRACER mark the same way, FOV 0 lifts it, and a null
    /// tracer no-ops before any sight work.
    #[test]
    fn jump_if_tracer_in_sight_honors_the_fov_cone_and_null_guard()
    {
        let mut world = World::install();

        unsafe 
        {
            let actor = mobj();
            let east  = mobj();

            (*actor).angle = 0;
            (*actor).x =     192 * FRACUNIT;
            (*actor).y =     192 * FRACUNIT;
            (*east).flags =  MF_SHOOTABLE;
            (*east).x =      192 * FRACUNIT + 10 * FRACUNIT;
            (*east).y =      192 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(east, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            // Null tracer: refused before the sight stage.
            let before = validcount;

            action_jump_if_tracer_in_sight(actor);

            let after = validcount;

            assert_eq!(after, before, "a null tracer never reaches the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the null-tracer arm leaves the state"
            );

            // In-cone tracer: jumps.
            (*actor).tracer = east;
            action_jump_if_tracer_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the in-cone tracer jumps"
            );

            // Out of the cone: refused before the sight stage.
            let north = mobj();

            (*north).flags = MF_SHOOTABLE;
            (*north).x =     192 * FRACUNIT;
            (*north).y =     192 * FRACUNIT + 10 * FRACUNIT;
            place_subsector(north, world._subsector_box.as_mut_ptr());
            (*actor).tracer = north;
            (*actor).state =  std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;

            let before = validcount;

            action_jump_if_tracer_in_sight(actor);

            let after = validcount;

            assert_eq!(after, before, "the FOV gate fires before the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the out-of-cone tracer does not jump"
            );

            // FOV 0: all directions.
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_tracer_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "FOV 0 checks all directions"
            );
        }
    }

    /// A_JumpIfTargetCloser's STRICT threshold (spec.md:350 -- 69.0
    /// jumps at 68.0 or lower): the fabricated target sits 128 map
    /// units east, so `P_AproxDistance` reads exactly 128 * FRACUNIT
    /// and the `==` case must NOT jump; the null-target arm no-ops
    /// (p_enemy.c:3543).
    #[test]
    fn jump_if_target_closer_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe 
        {
            let actor  = mobj();
            let target = mobj();

            (*target).x =     128 * FRACUNIT;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 128 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            let armed = (*actor).state;

            // Exactly at the threshold: strictly-below means NO jump.
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "distance == threshold does not jump");

            // One unit past: no jump either.
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 127 * FRACUNIT as i64;
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "distance > threshold does not jump");

            // One unit inside: the jump fires.
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 129 * FRACUNIT as i64;
            action_jump_if_target_closer(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "distance < threshold jumps"
            );

            // Null target: the reference's own early return.
            (*actor).target = std::ptr::null_mut();
            (*actor).state =  armed;
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "the null-target arm leaves the state");
        }
    }

    /// A_JumpIfTracerCloser (dsda p_enemy.c:3580-3599): the STRICT
    /// threshold against the TRACER's approximate distance, plus the
    /// null-tracer early return.
    #[test]
    fn jump_if_tracer_closer_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe 
        {
            let actor  = mobj();
            let tracer = mobj();

            (*tracer).x =     128 * FRACUNIT;
            (*actor).tracer = tracer;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 129 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            let armed = (*actor).state;

            action_jump_if_tracer_closer(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "distance < threshold jumps"
            );

            // Back to the boundary: `==` must NOT jump.
            (*actor).state =                           armed;
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 128 * FRACUNIT as i64;
            action_jump_if_tracer_closer(actor);
            assert_eq!((*actor).state, armed, "distance == threshold does not jump");

            // Null tracer: the reference's own early return.
            (*actor).tracer = std::ptr::null_mut();
            action_jump_if_tracer_closer(actor);
            assert_eq!((*actor).state, armed, "the null-tracer arm leaves the state");
        }
    }

    /// A_JumpIfFlagsSet end to end: a real `[CODEPTR]` patch naming it
    /// with NUMERIC flag args flows parse -> apply -> post-pass
    /// translation into `STATE_EXT` (args[1] against the standard
    /// table -> MF_SHOOTABLE, args[2] against the mbf21 table -> the
    /// positional LOGRAV bit, dsda d_deh.c:3469-3473), and the body
    /// reads the actor's per-thing `flags` and `flags2` words (the T3c
    /// ruling: dsda `actor->flags2`, `p_mobj.h:394` -- the test arms
    /// the word the way the `A_AddFlags` twin would mutate it):
    /// both masks satisfied jumps, each mask missing alone does not
    /// (the AND rule, spec.md:363).
    #[test]
    fn jump_if_flags_set_after_the_full_patch_path()
    {
        // The World binding keeps the engine-statics lock and the
        // snapshot restore alive to the end of the test.
        let _world = World::install();
        let patch  =
            format!(
            "Frame 6\nArgs1 = {}\nArgs2 = 4\nArgs3 = 1\n\n[CODEPTR]\nFRAME 6 = A_JumpIfFlagsSet\n",
            S_VILE_HEAL1
        );
        let doc    = crate::doom::deh::parse_document("flags-e2e", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe 
        {
            // The translations: numeric bit 2 -> the standard table's
            // SHOOTABLE mask, numeric bit 0 -> the mbf21 table's LOGRAV.
            assert_eq!(STATE_EXT[6].args[0], S_VILE_HEAL1 as i64, "the jump state");
            assert_eq!(STATE_EXT[6].args[1], MF_SHOOTABLE as i64, "standard arg translated");
            assert_eq!(STATE_EXT[6].args[2], 0x1, "mbf21 arg translated");

            // Resolution landed the pointer at apply time, tier-blind.
            let row                                  = &crate::doom::deh::mbf21::MBF21_BEXPTRS[15];
            let body: Option<unsafe extern "C" fn()> = std::mem::transmute(row.action);

            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    body.unwrap()
                ),
                "FRAME 6 resolved to the A_JumpIfFlagsSet body"
            );

            let actor = mobj();

            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;

            let armed = (*actor).state;

            // Both masks set: the jump fires.
            (*actor).flags =  MF_SHOOTABLE;
            (*actor).flags2 = 0x1;
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "both masks satisfied jumps"
            );

            // The mbf21 mask missing: no jump.
            (*actor).state =  armed;
            (*actor).flags2 = 0;
            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "the mbf21 mask missing does not jump");

            // The standard mask missing: no jump.
            (*actor).flags =  0;
            (*actor).flags2 = 0x1;
            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "the standard mask missing does not jump");
        }
    }

    /// A_JumpIfFlagsSet's mask equality is per-mask ALL-bits
    /// (`(flags & mask) == flags`, p_enemy.c:3619-3620): a PARTIAL
    /// standard mask does not jump; a zero-mask pair is vacuously
    /// satisfied, making `(state, 0, 0)` an unconditional jump -- the
    /// reference's own arithmetic.
    #[test]
    fn jump_if_flags_set_is_all_bits_per_mask()
    {
        use crate::doom::info::MF_TOUCHY;

        let _world = World::install();

        unsafe 
        {
            let actor = mobj();

            (*actor).flags =  MF_SHOOTABLE;
            (*actor).flags2 = 0x1;
            // Standard mask = SHOOTABLE | TOUCHY (0x10000004), actor
            // carries only SHOOTABLE: the AND falls short.
            arm_args(
                actor,
                S_VILE_HEAL2,
                [S_VILE_HEAL1 as i64, (MF_SHOOTABLE | MF_TOUCHY) as i64, 0x1, 0, 0, 0, 0, 0]
            );

            let armed = (*actor).state;

            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "a partial standard mask does not jump");

            // Both bits: the jump fires.
            (*actor).flags |= MF_TOUCHY;
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the full standard mask jumps"
            );

            // Zero masks: vacuously satisfied -> unconditional jump.
            (*actor).state = armed;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "zero masks jump unconditionally"
            );
        }
    }
}
