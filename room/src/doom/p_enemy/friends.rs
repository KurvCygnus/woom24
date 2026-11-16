//! MBF friend/enemy infrastructure (F2-M4-T4): the `MF_FRIEND`
//! machinery's state side-car, the friend/enemy class threads of the
//! thinker traversal, and the MBF target search that walks them --
//! behavioral port of `reference/mbf/src/p_enemy.c`'s friendly-monster
//! block (killough 7/18/98 - 12/98) plus `p_tick.c`'s threaded lists.
//!
//! ## The layout verdict (why a side-car)
//!
//! Boom/MBF thread the class lists through `thinker_t` extension fields
//! (`cnext`/`cprev` for the class thread, `references` for the
//! `P_SetTarget` refcounts, `mbf p_tick.h:37-55`), and carry the AI
//! scratch state on `mobj_t` itself (`dropoffz`, `mbf p_mobj.h:265`;
//! `strafecount`/`pursuecount`/`lastenemy` beside it). THIS tree's
//! `thinker_t` is the 24-byte vanilla layout and `mobj_t` the 224-byte
//! vanilla layout, both LP64-pinned against the C differential harness
//! (`c_tests/struct_layouts.rs`, the `p_telept/types.rs` guards) -- the
//! MBF fields cannot be added without breaking the pins. The
//! infrastructure therefore lives in a pointer-keyed side-car:
//!
//! * one `MbfMobjRecord` per spawned mobj (the AI scratch fields), and
//! * two sentinel-headed circular doubly-linked threads (friends /
//!   enemies) over the records of *thinking killables* -- `health > 0`
//!   and (`MF_COUNTKILL` or `MT_SKULL`), classified exactly like MBF's
//!   `P_UpdateThinker` (`mbf p_tick.c:77-98`).
//!
//! The side-car map is keyed by the mobj address for point lookups
//! only; no sim path iterates it (the AI walks the linked threads), so
//! its hashing order never reaches the simulation. Membership ORDER and
//! re-threading are the demo-visible part and they mirror the reference
//! pointer ops statement-for-statement.
//!
//! ## Sub-arm status (compat/mod.rs "MBF structural windows")
//!
//! * `P_SetTarget` refcounts (`mbf p_tick.c:181-187`): NOT ported --
//!   the refcounts belong to MBF's lazy-free design and this tree frees
//!   eagerly. The pointer-write half is ported everywhere (plain
//!   assignments), and removal NULLs the pointee fields (`mbf
//!   p_mobj.c:763-768`), closing the dangling read an eager free would
//!   otherwise open.
//! * `P_IsUnderDamage` (`mbf p_enemy.c:287-297`): windowed stub --
//!   needs the msecnode `touching_sectorlist` (the `BoomSectorCheck`
//!   window). Always answers "not under damage" (0).
//! * `P_IsOnLift`'s active-lift short-circuit (`sec->floordata`,
//!   `mbf p_enemy.c:256-258`): windowed (the `BoomSectorActive`
//!   sector-thinker split); the lift-special tag scan (`:260-272`) is
//!   ported and carries the arm in practice -- an activating lift line
//!   always carries the sector's tag.
//!
//! ## Deterministic Aspects
//!
//! The module owns RNG draws `pr_skiptarget` (#55, `mbf p_enemy.c:742`),
//! `pr_friends` (#53, `:908`) and `pr_helpfriend` (#59, `:966`) -- each
//! at its reference call site in reference short-circuit order (the
//! `pr_skiptarget` draw fires only after the mutual-target pointer
//! checks; the `pr_friends` census draw only when the radial blockmap
//! sweep found nothing; the `pr_helpfriend` draw only while walking
//! healthy friends). The thread mutations (end-move on target
//! selection, front-move on under-50% damage, the census rotation) are
//! the MBF search-order surface. The level-init wipe
//! ([`mbf_init_thinkers`]) runs unconditionally so no record, thread
//! node, or remembered pointer survives a level or tier change (the
//! report R2 leak rule).

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use crate::doom::c_ffi::MAPBLOCKSHIFT;
use crate::doom::compat::queries::{mbf_friends, monsters_remember};
use crate::doom::info::{MF_COUNTKILL, MF_FRIEND, MF_JUSTHIT, MobjInfo, MT_SKULL};
use crate::doom::m_fixed::{fixed_t, FRACUNIT};
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_map::{linetarget, tmbbox, P_AimLineAttack};
use crate::doom::p_maputl::{P_AproxDistance, P_BlockLinesIterator, P_BlockThingsIterator, P_BoxOnLineSide};
use crate::doom::p_setup::{bmaporgx, bmaporgy, lines, numlines};
use crate::doom::p_sight::P_CheckSight;
use crate::doom::p_telept::mobj_t;
use crate::doom::r_main::{validcount, R_PointToAngle2};
use crate::doom::tables::{finecosine, finesine, ANGLETOFINESHIFT, ANG270, ANG90};
use std::collections::HashMap;
use std::os::raw::{c_int, c_uint, c_void};
use std::ptr;
use super::consts::MELEERANGE;

/// Type alias used for cross-module pointer casts where both sides are
/// `#[repr(C)]`-identical `mobj_t` definitions.
type CffiMobj = crate::doom::c_ffi::mobj_t;

type LineT = crate::doom::c_ffi::line_t;

/// BBox slot indexes over [`tmbbox`] (`m_bbox` order: top, bottom,
/// left, right -- the same slots the shared `BBox` enum and the line
/// bbox loader use; the avoid-dropoff pit compares `tmbbox` edges
/// against `line_t.bbox` edges, so these MUST match the loader).
const BOXTOP: usize    = 0;

const BOXBOTTOM: usize = 1;

const BOXLEFT: usize   = 2;

const BOXRIGHT: usize  = 3;

/// The side-car record for one live mobj: the MBF `mobj_t` scratch
/// fields this tree cannot embed (`dropoffz` -- the lowest floor over
/// all contacted sectors, `mbf p_mobj.h:265`; `strafecount` --
/// backing-away strafe tics, `mbf p_enemy.c:649, 685`; `pursuecount` --
/// the chase pursuit countdown, `mbf p_enemy.c:1141-1145`;
/// `lastenemy` -- the remember-last-enemy slot, `mbf p_inter.c:899`;
/// `intflags` -- the MIF_FALLING/MIF_ARMED engine bits, `mbf
/// p_mobj.h:213-215`; `gear` -- the ledge-torque state, `mbf
/// p_mobj.h:366-367`) plus the class-thread links
/// (`thinker.cprev`/`cnext` in the reference, `mbf p_tick.h:37-43`).
pub(super) struct MbfMobjRecord
{
    /// The owning mobj (back-link; the map is keyed by the same
    /// address, so this is a convenience, never a lookup path).
    pub mobj: *mut mobj_t,
    /// `mobj->dropoffz` (killough 11/98).
    pub dropoffz: fixed_t,
    /// `mobj->strafecount`.
    pub strafecount: c_int,
    /// `mobj->pursuecount`.
    pub pursuecount: c_int,
    /// `mobj->lastenemy`.
    pub lastenemy: *mut mobj_t,
    /// `mobj->intflags` (the `MIF_FALLING`/`MIF_ARMED` engine bits).
    pub intflags: c_int,
    /// `mobj->gear` (the ledge-torque decaying-strength state).
    pub gear: c_int,
    /// Class-thread previous link (`thinker.cprev`).
    pub cprev: *mut MbfMobjRecord,
    /// Class-thread next link (`thinker.cnext`).
    pub cnext: *mut MbfMobjRecord
}

/// Sentinel head of one class thread (`thinkerclasscap[class]`, `mbf
/// p_tick.c:54`). The cap IS a full record-shaped node -- exactly the
/// reference's design, where `thinkerclasscap` is an array of
/// `thinker_t` and the cap is dereferenced through the SAME type as the
/// nodes, so the empty-thread append (`th->cprev->cnext = thinker` with
/// `cprev` pointing back at the cap) lands in the cap's own link field.
// ! The T4 shape (a 2-pointer `ThreadCap` header cast to `MbfMobjRecord`
// ! on use) was layout-UNSAFE: header and record disagree on where
// ! `cnext`/`cprev` live, so that first append stored PAST the 16-byte
// ! header (corrupting the adjacent static) and left the field every
// ! walker reads self-pointed -- the threads looked permanently empty.
// ! Surfaced by the T5 front-move conformance test; the alias makes the
// ! layout identity structural, so no cast site can regress it.
pub(super) type ThreadCap = MbfMobjRecord;

/// The pre-init cap state ([`mbf_init_thinkers`] self-points the links
/// before any walker runs).
const fn empty_cap() -> MbfMobjRecord
{
    MbfMobjRecord
    {
        mobj: ptr::null_mut(),
        dropoffz: 0,
        strafecount: 0,
        pursuecount: 0,
        lastenemy: ptr::null_mut(),
        intflags: 0,
        gear: 0,
        cnext: ptr::null_mut(),
        cprev: ptr::null_mut()
    }
}

/// Reset `cap` to the empty self-pointing state (`P_InitThinkers`'
/// class half, `mbf p_tick.c:64-65`).
unsafe fn cap_reset(cap: *mut ThreadCap)
{
    (*cap).cnext = cap;
    (*cap).cprev = cap;
}

//* The two class caps (`th_friends` / `th_enemies` of `mbf p_tick.h:48-53`;
//* `th_misc` needs no cap -- untracked mobjs hold records without thread
//* membership). Rebuilt per level by [`mbf_init_thinkers`]; between
//* levels their pointers dangle, which is harmless because every walker
//* runs only with a live level.
static mut FRIEND_CAP: ThreadCap                               = empty_cap();

static mut ENEMY_CAP: ThreadCap                                = empty_cap();

/// The mobj-address-keyed record index (point lookups only -- never
/// iterated by sim code; see the determinism note).
static mut RECORDS: Option<HashMap<usize, *mut MbfMobjRecord>> = None;

/// The `PIT_FindTarget`/`P_HelpFriend` context statics
/// (`current_actor` / `current_allaround`, `mbf p_enemy.c:727,
/// 884-885, 957-958`).
static mut CURRENT_ACTOR: *mut mobj_t                          = ptr::null_mut();

static mut CURRENT_ALLAROUND: bool                             = false;

/// The record index, initialized on first use.
fn records() -> &'static mut HashMap<usize, *mut MbfMobjRecord>
{
    unsafe 
    {
        let slot = &raw mut RECORDS;

        if (*slot).is_none() { *slot = Some(HashMap::new()); }

        (*slot).as_mut().unwrap_unchecked()
    }
}

/// The side-car record for `mobj`, or `None` when untracked (below the
/// MBF tier nothing is tracked; MBF-gated readers treat absent as the
/// zero value).
fn record_of(mobj: *mut mobj_t) -> Option<*mut MbfMobjRecord> { records().get(&(mobj as usize)).copied() }

/// The thread `mobj` currently belongs to by the `P_UpdateThinker`
/// classification (`mbf p_tick.c:81-86`): thinking killables
/// (`health > 0` and `MF_COUNTKILL` or `MT_SKULL`) split on
/// `MF_FRIEND`; everything else is `th_misc` (null cap here).
unsafe fn thread_of(mobj: *mut mobj_t) -> *mut ThreadCap
{
    let mo = &*mobj;

    if mo.health > 0 && (mo.flags & MF_COUNTKILL != 0 || mo.mobjtype == MT_SKULL)
    {
        if mo.flags & MF_FRIEND != 0
        {
            ptr::addr_of_mut!(FRIEND_CAP)
        }
        else
        {
            ptr::addr_of_mut!(ENEMY_CAP)
        }
    }
    else { ptr::null_mut() }
}

/// Whether `record` is currently linked into a class thread (the links
/// self-point when unthreaded).
unsafe fn thread_linked(record: *mut MbfMobjRecord) -> bool { (*record).cnext != record || (*record).cprev != record }

/// Unlink `record` from its class thread (`mbf p_tick.c:89-90` move
/// half / `p_tick.c:166` removal half). Idempotent for unthreaded
/// records.
unsafe fn thread_unlink(record: *mut MbfMobjRecord)
{
    if thread_linked(record)
    {
        let cnext = (*record).cnext;
        let cprev = (*record).cprev;

        (*cnext).cprev = cprev;
        (*cprev).cnext = cnext;
    }

    (*record).cnext = record;
    (*record).cprev = record;
}

/// Append `record` to the tail of `cap`'s thread (`mbf p_tick.c:93-97`).
unsafe fn thread_append(cap: *mut ThreadCap, record: *mut MbfMobjRecord)
{
    let tail = (*cap).cprev;

    (*tail).cnext =   record;
    (*record).cnext = cap;
    (*record).cprev = tail;
    (*cap).cprev =    record;
}

/// Wipe all side state: the class threads and the record pool. Runs
/// UNCONDITIONALLY at level init (next to `P_InitThinkers`, the
/// reference's `P_InitThinkers` cap reset, `mbf p_tick.c:60-68`) so no
/// record, thread node, or remembered pointer survives a level or tier
/// change (report R2) -- below the MBF tier the pool is already empty,
/// so this is an O(1) guard.
pub fn mbf_init_thinkers()
{
    unsafe 
    {
        let slot = &raw mut RECORDS;

        if let Some(map) = (*slot).as_mut() { for (_, record) in map.drain() { drop(Box::from_raw(record)); } }

        cap_reset(
            ptr::addr_of_mut!(FRIEND_CAP)
        );
        cap_reset(
            ptr::addr_of_mut!(ENEMY_CAP)
        );
    }
}

/// Attach a freshly spawned mobj: create its side-car record and, when
/// it classifies as a thinking killable, thread it (`P_AddThinker` ->
/// `P_UpdateThinker`, `mbf p_tick.c:105-117`). Below the MBF tier this
/// is a no-op (nothing is tracked, nothing walks the threads). Called
/// from `P_SpawnMobj` right after `P_AddThinker`; the caller has
/// already initialized flags/health/mobjtype/floorz, so the
/// classification and the `dropoffz` seed (`mbf p_mobj.c:706-707`)
/// match the reference's attach-time state.
///
/// # Safety
///
/// `mobj` must be a valid, non-null, fully initialized `mobj_t` that is
/// not already tracked.
pub unsafe fn mbf_attach_mobj(mobj: *mut mobj_t)
{
    //* Boom also needs the record: its `P_LookForPlayers` lastenemy
    //* fallback (boom p_enemy.c:456-467) reads `mobj->lastenemy`, and
    //* the damage path stores it. Other record fields remain at their
    //* zero/seed values and every MBF-only reader is tier-gated, so
    //* attaching at Boom changes no other observable behavior.
    if !mbf_friends() && !crate::doom::compat::queries::generalized_specials() { return; }

    let record =
        Box::into_raw(
            Box::new(
                MbfMobjRecord
                {
                    mobj,
                    dropoffz: (*mobj).floorz,
                    strafecount: 0,
                    pursuecount: 0,
                    lastenemy: ptr::null_mut(),
                    intflags: 0,
                    gear: 0,
                    cnext: ptr::null_mut(),
                    cprev: ptr::null_mut()
                }
            )
        );

    records().insert(mobj as usize, record);
    (*record).cnext = record;
    (*record).cprev = record;

    let cap = thread_of(mobj);

    if !cap.is_null() { thread_append(cap, record); }
}

/// Detach a removed mobj: unlink its record and free it
/// (`P_RemoveThinker`'s immediate class-thread unlink, `mbf
/// p_tick.c:165-167`). Safe at any tier (no-op when untracked).
///
/// # Safety
///
/// `mobj` must be a valid pointer whose removal hook runs exactly once.
pub unsafe fn mbf_detach_mobj(mobj: *mut mobj_t)
{
    if let Some(record) = record_of(mobj)
    {
        thread_unlink(record);
        drop(Box::from_raw(record));
        records().remove(&(mobj as usize));
    }
}

/// Re-classify a mobj whose `MF_FRIEND`/health state changed: unlink
/// from the current thread and re-thread by the new classification
/// (`P_UpdateThinker`, `mbf p_tick.c:77-98`). The explicit reference
/// call sites: the `MTF_FRIEND` transfer (`mbf p_mobj.c:1071`), vile
/// resurrection (`mbf p_enemy.c:1640`), Pain Elemental skulls (`:1958`),
/// the boss-brain spawner shot (`:2378`), and the death rethread (`mbf
/// p_inter.c:658`). No-op below the MBF tier or for untracked mobjs.
///
/// # Safety
///
/// `mobj` must be a valid, non-null `mobj_t` (tracked at the MBF tier).
pub unsafe fn mbf_rethread(mobj: *mut mobj_t)
{
    if !mbf_friends() { return; }

    if let Some(record) = record_of(mobj)
    {
        thread_unlink(record);

        let cap = thread_of(mobj);

        if !cap.is_null() { thread_append(cap, record); }
    }
}

// --- side-state accessors (the MBF mobj_t scratch fields) ---------------

/// `mobj->dropoffz` (0 for untracked mobjs -- the readers are
/// MBF-gated and every MBF-tier mobj is tracked at spawn).
pub unsafe fn mbf_dropoffz(mobj: *mut mobj_t) -> fixed_t { record_of(mobj).map(|r| (*r).dropoffz).unwrap_or(0) }

/// Write `mobj->dropoffz` (the `P_TryMove` success write, `mbf
/// p_map.c:775`, and the spawn/teleport mirrors). No-op when untracked.
pub unsafe fn mbf_set_dropoffz(mobj: *mut mobj_t, z: fixed_t) { if let Some(r) = record_of(mobj) { (*r).dropoffz = z; } }

/// `mobj->intflags` (0 when untracked -- below the MBF tier, where the
/// MIF bit readers reduce to "not falling" without touching the map).
pub unsafe fn mbf_intflags(mobj: *mut mobj_t) -> c_int { record_of(mobj).map(|r| (*r).intflags).unwrap_or(0) }

/// Write `mobj->intflags` (the at-rest arm's `MIF_ARMED` set +
/// `MIF_FALLING` clear pair, `mbf p_mobj.c:625, 635`, and the torque
/// engine's falling mark, `mbf p_map.c:905-909`). No-op when untracked.
pub unsafe fn mbf_set_intflags(mobj: *mut mobj_t, value: c_int) { if let Some(r) = record_of(mobj) { (*r).intflags = value; } }

/// `mobj->gear` (0 when untracked).
pub unsafe fn mbf_gear(mobj: *mut mobj_t) -> c_int { record_of(mobj).map(|r| (*r).gear).unwrap_or(0) }

/// Write `mobj->gear` (the torque engine's gear ladder, `mbf
/// p_map.c:869-870, 918-921`, and the height-clip reset, `mbf
/// p_map.c:980-982`). No-op when untracked.
pub unsafe fn mbf_set_gear(mobj: *mut mobj_t, value: c_int) { if let Some(r) = record_of(mobj) { (*r).gear = value; } }

/// `mobj->strafecount` (0 when untracked).
pub unsafe fn mbf_strafecount(mobj: *mut mobj_t) -> c_int { record_of(mobj).map(|r| (*r).strafecount).unwrap_or(0) }

/// Write `mobj->strafecount` (`mbf p_enemy.c:649, 685, 697,
/// 1053-1054, 1170-1171`). No-op when untracked.
pub unsafe fn mbf_set_strafecount(mobj: *mut mobj_t, value: c_int) { if let Some(r) = record_of(mobj) { (*r).strafecount = value; } }

/// `mobj->pursuecount` (0 when untracked).
pub unsafe fn mbf_pursuecount(mobj: *mut mobj_t) -> c_int { record_of(mobj).map(|r| (*r).pursuecount).unwrap_or(0) }

/// Write `mobj->pursuecount` (`mbf p_enemy.c:1001, 1141-1145`). No-op
/// when untracked.
pub unsafe fn mbf_set_pursuecount(mobj: *mut mobj_t, value: c_int) { if let Some(r) = record_of(mobj) { (*r).pursuecount = value; } }

/// `mobj->lastenemy` (null when untracked).
pub unsafe fn mbf_lastenemy(mobj: *mut mobj_t) -> *mut mobj_t { record_of(mobj).map(|r| (*r).lastenemy).unwrap_or(ptr::null_mut()) }

/// Write `mobj->lastenemy` (`P_SetTarget(&target->lastenemy, ...)`,
/// `mbf p_inter.c:899`, `mbf p_enemy.c:751, 866`). No-op when
/// untracked.
pub unsafe fn mbf_set_lastenemy(mobj: *mut mobj_t, value: *mut mobj_t) { if let Some(r) = record_of(mobj) { (*r).lastenemy = value; } }

// --- thread mutations (the demo-visible search-order surface) -----------

/// Move `mo` to the END of its own class thread after target selection
/// ("Move the selected monster to the end of its associated list, so
/// that it gets searched last next time", `mbf p_enemy.c:754-763`).
unsafe fn thread_move_to_end(mo: *mut mobj_t)
{
    if let Some(record) = record_of(mo)
    {
        thread_unlink(record);

        let cap = thread_of(mo);

        if !cap.is_null() { thread_append(cap, record); }
    }
}

/// Move `mo` to the FRONT of the class thread its FRIEND flag selects
/// when its health drops under 50% ("This will slightly increase the
/// chances that enemies will choose to 'finish it off', but its main
/// purpose is to alert friends of danger", `mbf p_inter.c:861-873`).
///
/// # Safety
///
/// `mo` must be a valid, non-null, tracked `mobj_t`.
pub unsafe fn mbf_thread_move_to_front(mo: *mut mobj_t)
{
    if let Some(record) = record_of(mo)
    {
        // ! The cap choice is the FRIEND flag's thread, NOT the
        // ! `P_UpdateThinker` class: the reference splices ANY damaged
        // ! shootable mobj -- the player mo and exploding barrels
        // ! included, `th_misc` classes both -- out of its current
        // ! list and into `target->flags & MF_FRIEND ? th_friends :
        // ! th_enemies` (`mbf p_inter.c:869-872`, no killable gate).
        // ! The mobj then STAYS threaded there until its next
        // ! rethread/removal, so the AI census walks see it (their
        // `--n < 0` rotation point shifts accordingly). Gating the
        // ! choice on `thread_of`'s killable classification (the T4
        // ! shape) silently no-ops the front-move for players and
        // ! barrels -- the T4 review F2.
        let cap = if (*mo).flags & MF_FRIEND != 0
        {
            ptr::addr_of_mut!(FRIEND_CAP)
        }
            else
            {
                ptr::addr_of_mut!(ENEMY_CAP)
            };

        thread_unlink(record);

        // (th->cnext = cap->cnext)->cprev = th;
        // (th->cprev = cap)->cnext = th;      (mbf p_inter.c:871-872)
        let second = (*cap).cnext;

        (*record).cnext = second;
        (*second).cprev = record;
        (*record).cprev = cap;
        (*cap).cnext =    record;
    }
}

// --- visibility + the AI helpers -----------------------------------------

/// `P_IsVisible` (`mbf p_enemy.c:706-717`): the front-semicircle +
/// melee-range gate (unless allaround), then line of sight.
pub(super) unsafe fn is_visible(actor: *mut mobj_t, mo: *mut mobj_t, allaround: bool) -> bool
{
    if !allaround
    {
        let an = R_PointToAngle2((*actor).x, (*actor).y, (*mo).x, (*mo).y).
            wrapping_sub((*actor).angle);

        if an >
            ANG90 &&
            an <
            ANG270 &&
            P_AproxDistance((*mo).x - (*actor).x, (*mo).y - (*actor).y) >
            MELEERANGE { return false; }
    }

    P_CheckSight(actor, mo) != 0
}

/// `PIT_FindTarget` (`mbf p_enemy.c:729-766`): the blockmap/list
/// callback that selects a monster target for `current_actor`. Returns
/// 0 (stop iteration) when `mo` is selected; 1 to keep looking.
///
/// # Safety
///
/// Blockmap callback -- invoked through `P_BlockThingsIterator` by
/// [`look_for_monsters`] and directly by [`help_friend`]'s probe.
/// `CURRENT_ACTOR`/`CURRENT_ALLAROUND` must be set by the driver first.
pub unsafe extern "C" fn pit_find_target(mo: *mut mobj_t) -> c_uint
{
    let actor = CURRENT_ACTOR;

    // Invalid target unless: different friendliness AND alive AND a
    // count-kill monster or lost skull (`mbf p_enemy.c:733-735`).
    if (((*mo).flags ^ (*actor).flags) & MF_FRIEND) ==
        0 ||
        (*mo).health <=
        0 ||
        ((*mo).flags & MF_COUNTKILL == 0 && (*mo).mobjtype != MT_SKULL) { return 1; }

    // If the monster is already engaged in a one-on-one attack with a
    // healthy friend, don't attack around 60% of the time. The
    // `pr_skiptarget` draw sits after the pointer checks, in reference
    // short-circuit order (`mbf p_enemy.c:739-746`).
    let targ = (*mo).target;

    if !targ.is_null() &&
        (*targ).target ==
        mo &&
        P_Random_class(PrClass::SkipTarget) >
        100 &&
        ((*targ).flags ^ (*mo).flags) &
        MF_FRIEND !=
        0 &&
        (*targ).health *
        2 >=
        (*((*targ).info as *mut MobjInfo)).spawnhealth { return 1; }

    if !is_visible(actor, mo, CURRENT_ALLAROUND) { return 1; }

    mbf_set_lastenemy(actor, (*actor).target); // Remember previous target
    (*actor).target = mo; // Found target

    // Move the selected monster to the end of its associated list, so
    // that it gets searched last next time (`mbf p_enemy.c:754-763`).
    thread_move_to_end(mo);

    0
}

/// Drive `P_BlockThingsIterator` over one cell with [`pit_find_target`]
/// (the iterator's C ABI wants the c_ffi mobj mirror; the transmute is
/// the vile.rs precedent for the layout-identical twins).
unsafe fn block_things(x: c_int, y: c_int) -> c_uint
{
    P_BlockThingsIterator(
        x,
        y,
        Some(
            core::mem::transmute::<
                unsafe extern "C" fn(*mut mobj_t) -> c_uint,
                unsafe extern "C" fn(*mut CffiMobj) -> c_uint
            >(pit_find_target)
        )
    )
}

/// `P_LookForMonsters` (`mbf p_enemy.c:855-928`): the monster-vs-monster
/// search -- the `lastenemy` fast path (under `monsters_remember`), the
/// immediate-vicinity + radial blockmap sweep, then the
/// `pr_friends`-capped class-list census. Returns true when a target
/// was acquired.
pub unsafe fn look_for_monsters(actor: *mut mobj_t, allaround: bool) -> bool
{
    // Fast path: remember the last enemy we had (`mbf p_enemy.c:862-868`).
    let lastenemy = mbf_lastenemy(actor);

    if !lastenemy.is_null() &&
        (*lastenemy).health >
        0 &&
        monsters_remember() &&
        ((*lastenemy).flags & (*actor).flags & MF_FRIEND) ==
        0
        // not friends
        {
            (*actor).target = lastenemy;
            mbf_set_lastenemy(actor, ptr::null_mut());
            return true;
        }

    // Search the threaded list corresponding to this object's potential
    // targets (`mbf p_enemy.c:874`): a friend looks for enemies, an
    // enemy looks for friends.
    let cap = if (*actor).flags & MF_FRIEND != 0
    {
        ptr::addr_of_mut!(ENEMY_CAP)
    }
        else
        {
            ptr::addr_of_mut!(FRIEND_CAP)
        };

    // Empty list? bail out early (`mbf p_enemy.c:878`).
    if (*cap).cnext == cap { return false; }

    let x = ((*actor).x - bmaporgx) >> MAPBLOCKSHIFT;
    let y = ((*actor).y - bmaporgy) >> MAPBLOCKSHIFT;

    CURRENT_ACTOR =     actor;
    CURRENT_ALLAROUND = allaround;

    // Search first in the immediate vicinity (`mbf p_enemy.c:889-890`).
    if block_things(x, y) == 0 { return true; }

    // Then the radial sweep, ring by ring, in reference order
    // (`mbf p_enemy.c:892-905`).
    for d in 1..5
    {
        let mut i = 1 - d;

        loop
        {
            if block_things(x + i, y - d) == 0 || block_things(x + i, y + d) == 0 { return true; }

            i += 1;

            if i >= d { break; }
        }

        loop
        {
            if block_things(x - d, y + i) == 0 || block_things(x + d, y + i) == 0 { return true; }

            i -= 1;

            if i + d < 0 { break; }
        }
    }

    // Random number of monsters, to prevent patterns from forming: the
    // census draw happens only when the whole radial sweep came up
    // empty (`mbf p_enemy.c:907-924`).
    let mut n  = (P_Random_class(PrClass::Friends) & 31) + 15;
    let mut th = (*cap).cnext;

    while th != cap
    {
        n -= 1;

        if n < 0
        {
            // Only a subset of the monsters were searched. Move all of
            // the ones which were searched so far, to the end of the
            // list (`mbf p_enemy.c:916-918`): splice [first..th.cprev]
            // off the cap and re-attach it after the old tail, leaving
            // th as the new head.
            let first = (*cap).cnext;
            let last  = (*cap).cprev;

            (*first).cprev = last;
            (*last).cnext =  first;

            let before = (*th).cprev;

            (*cap).cprev =    before;
            (*before).cnext = cap;
            (*th).cprev =     cap;
            (*cap).cnext =    th;
            break;
        }

        if pit_find_target((*th).mobj) == 0
        {
            // If target sighted (`mbf p_enemy.c:922-923`).
            return true;
        }

        th = (*th).cnext;
    }

    false // No monster found
}

/// `P_HelpFriend` (`mbf p_enemy.c:949-981`): if a same-class friend is
/// hurting (under 50% health, JUSTHIT, different target), switch to its
/// attacker and hold the pursuit (`BASETHRESHOLD`).
pub unsafe fn help_friend(actor: *mut mobj_t) -> bool
{
    // If less than 33% health, self-preservation rules (`:954-955`).
    if (*actor).health * 3 < (*((*actor).info as *mut MobjInfo)).spawnhealth { return false; }

    CURRENT_ACTOR =     actor;
    CURRENT_ALLAROUND = true;

    // Possibly help a friend under 50% health: walk the actor's OWN
    // class thread (`mbf p_enemy.c:961`).
    let cap    = if (*actor).flags & MF_FRIEND != 0
    {
        ptr::addr_of_mut!(FRIEND_CAP)
    }
        else
        {
            ptr::addr_of_mut!(ENEMY_CAP)
        };
    let mut th = (*cap).cnext;

    while th != cap
    {
        let m = (*th).mobj;

        if (*m).health * 2 >= (*((*m).info as *mut MobjInfo)).spawnhealth { if P_Random_class(PrClass::HelpFriend) < 180 { break; } }
        else if (*m).flags &
            MF_JUSTHIT !=
            0 &&
            !(*m).target.is_null() &&
            (*m).target !=
            (*actor).target
            // Ignore any attacking monsters, while searching for friend
            // (`:970-978`) -- the direct `PIT_FindTarget` probe.
            && pit_find_target((*m).target) ==
            0
            {
                (*actor).threshold = 100; // BASETHRESHOLD (p_inter.c:33)
                return true;
            }

        th = (*th).cnext;
    }

    false
}

/// `P_IsOnLift` (`mbf p_enemy.c:250-275`): whether `actor` stands in a
/// lift sector. The active-lift short-circuit (`sec->floordata &&
/// T_PlatRaise`, `:256-258`) is the BoomSectorActive window -- this
/// tree's single `specialdata` cannot classify by thinker kind -- so
/// the ported arm is the lift-special tag scan (`:260-272`), which
/// carries the signal in practice (an activating lift line always
/// carries the sector's tag).
pub unsafe fn is_on_lift(actor: *mut mobj_t) -> bool
{
    let sec = (*(*actor).subsector).sector;
    let tag = (*sec).tag as c_int;

    // Check to see if it's in a sector which can be activated as a lift
    // (`mbf p_enemy.c:260-272`): a linear tag scan in reference order
    // (Boom's `P_FindLineFromLineTag` walks `lines[]` ascending).
    if tag != 0
    {
        for l in 0..numlines
        {
            let line = *lines.offset(l as isize);

            if line.tag as c_int ==
                tag &&
                matches!(
                    line.special,
                    10 | 14 | 15 | 20 | 21 | 22 | 47 | 53 | 62 | 66 | 67 | 68 | 87 | 88 | 95
                        | 120 | 121 | 122 | 123 | 143 | 162 | 163 | 181 | 182 | 144 | 148 | 149
                        | 211 | 227 | 228 | 231 | 232 | 235 | 236
                ) { return true; }
        }
    }

    false
}

/// `P_IsUnderDamage` (killough 9/9/98, dsda `p_enemy.c:1410-1427`):
/// walk the actor's `touching_sectorlist` and OR the `direction` of
/// every running `T_MoveCeiling` on each touching sector. The result is
/// 1 (moderate damage), negative (serious) or 0 (none) -- the AI escape
/// arm reads `!= 0` and `< 0`.
///
/// The reference reads `sec->ceilingdata` and requires the pointed
/// thinker to be a `T_MoveCeiling`; this tree's sector_t is the
/// LP64-pinned layout without the jff `ceilingdata` slot, so the
/// running-ceiling fact is answered from the thinker list -- every
/// thinker whose callback is [`T_MoveCeiling`] and whose `sector` is
/// the touched one. A sector with multiple concurrent ceilings OR-s
/// all of them where the reference's single `ceilingdata` slot would
/// only see the last writer; the demos the campaign plays never stack
/// two ceilings on one sector, and the general case is recorded as a
/// deviation in the campaign ledger.
pub(super) unsafe fn is_under_damage(actor: *mut mobj_t) -> c_int
{
    let ceiling_fn: Option<unsafe extern "C" fn(*mut c_void)> =
        core::mem::transmute::<
            Option<unsafe extern "C" fn(*mut crate::doom::p_ceilng::ceiling_t)>,
            Option<unsafe extern "C" fn(*mut c_void)>
        >(Some(crate::doom::p_ceilng::T_MoveCeiling));
    let mut dir: c_int                                        = 0;
    let mut node                                              =
        (*actor).touching_sectorlist as *mut crate::doom::p_map::secnodes::msecnode_t;

    while !node.is_null()
    {
        let sec    = (*node).m_sector;
        let mut th = crate::doom::p_tick::thinkercap.next;

        while th !=
            std::ptr::addr_of_mut!(crate::doom::p_tick::thinkercap)
            {
                if (*th).function.acp1 == ceiling_fn
                {
                    let cl = th as *mut crate::doom::p_ceilng::ceiling_t;

                    // `cl.sector` and the msecnode's `m_sector` are the same
                    // object through two struct aliases; compare addresses.
                    if std::ptr::eq((*cl).sector as *const crate::doom::c_ffi::sector_t, sec as *const crate::doom::c_ffi::sector_t)
                    {
                        dir |= (*cl).direction;
                    }
                }

                th = (*th).next;
            }

        node = (*node).m_tnext;
    }

    dir
}

/// The `P_AvoidDropoff` steering accumulators (`dropoff_deltax` /
/// `dropoff_deltay`, `mbf p_enemy.c:572`).
pub static mut DROPOFF_DELTAX: fixed_t = 0;

pub static mut DROPOFF_DELTAY: fixed_t = 0;

/// The dropoff reference floor the line callback tests against (the
/// reference's file-static `floorz` shadow of `actor->z`, `mbf
/// p_enemy.c:572, 618`).
static mut AVOID_FLOORZ: fixed_t       = 0;

/// `PIT_AvoidDropoff` (`mbf p_enemy.c:574-604`): for every contacted
/// two-sided line whose other side is a tall dropoff (> 24) from the
/// remembered floor, accumulate a steering vector away from it.
///
/// # Safety
///
/// Blockmap callback (`P_BlockLinesIterator`); `tmbbox` and
/// `AVOID_FLOORZ` must be set by [`avoid_dropoff`] first.
unsafe extern "C" fn pit_avoid_dropoff(line: *mut LineT) -> c_uint
{
    let line = &*line;

    // Ignore one-sided linedefs, non-contacted lines (`:576-581`).
    if line.backsector.is_null() ||
        tmbbox[BOXRIGHT] <=
        line.bbox[BOXLEFT] ||
        tmbbox[BOXLEFT] >=
        line.bbox[BOXRIGHT] ||
        tmbbox[BOXTOP] <=
        line.bbox[BOXBOTTOM] ||
        tmbbox[BOXBOTTOM] >=
        line.bbox[BOXTOP] ||
        P_BoxOnLineSide(
            ptr::addr_of_mut!(tmbbox[0]),
            line as *const _ as *mut _
        ) !=
        -1 { return 1; }

    let front = (*(line.frontsector as *mut crate::doom::c_ffi::sector_t)).floorheight;
    let back  = (*(line.backsector as *mut crate::doom::c_ffi::sector_t)).floorheight;

    // The monster must contact one of the two floors, and the other
    // must be a tall dropoff (more than 24) (`:589-596`).
    let angle =
        if back == AVOID_FLOORZ && front < AVOID_FLOORZ - FRACUNIT * 24
        {
            R_PointToAngle2(0, 0, line.dx, line.dy) // front side dropoff
        }
        else if front == AVOID_FLOORZ && back < AVOID_FLOORZ - FRACUNIT * 24
        {
            R_PointToAngle2(line.dx, line.dy, 0, 0) // back side dropoff
        }
        else { return 1; };

    // Move away from dropoff at a standard speed. Multiple contacted
    // linedefs are cumulative (`:599-601`).
    let fine = (angle >> ANGLETOFINESHIFT) as usize;

    DROPOFF_DELTAX -= finesine[fine] * 32;
    DROPOFF_DELTAY += *finecosine.0.add(fine) * 32;
    1
}

// ! Differential-probe only (MBF campaign): env-gated, zero simulation
// ! side effects; removed with the campaign's closing pass.
// ! Differential-probe only (MBF campaign): env-gated, zero simulation
// ! side effects; removed with the campaign's closing pass.
// ! Differential-probe only (MBF campaign): env-gated, zero simulation
// ! side effects; removed with the campaign's closing pass.
/// `P_AvoidDropoff` (`mbf p_enemy.c:610-630`): returns nonzero when a
/// steering vector away from a nearby tall dropoff was accumulated.
/// Reuses the movement-check `tmbbox` scratch exactly like the
/// reference (it runs outside any `P_CheckPosition` window).
pub unsafe fn avoid_dropoff(actor: *mut mobj_t) -> fixed_t
{
    let radius = (*actor).radius;

    tmbbox[BOXTOP] =    (*actor).y + radius;
    tmbbox[BOXBOTTOM] = (*actor).y - radius;
    tmbbox[BOXRIGHT] =  (*actor).x + radius;
    tmbbox[BOXLEFT] =   (*actor).x - radius;

    let yh = (tmbbox[BOXTOP] - bmaporgy) >> MAPBLOCKSHIFT;
    let yl = (tmbbox[BOXBOTTOM] - bmaporgy) >> MAPBLOCKSHIFT;
    let xh = (tmbbox[BOXRIGHT] - bmaporgx) >> MAPBLOCKSHIFT;
    let xl = (tmbbox[BOXLEFT] - bmaporgx) >> MAPBLOCKSHIFT;

    AVOID_FLOORZ = (*actor).z; // remember floor height (`:618`)

    DROPOFF_DELTAX = 0;
    DROPOFF_DELTAY = 0;

    // check lines (`:622-627`)
    validcount = validcount.wrapping_add(1);

    let mut bx = xl;

    while bx <= xh
    {
        let mut by = yl;

        while by <= yh
        {
            P_BlockLinesIterator(bx, by, Some(pit_avoid_dropoff)); // all contacted lines
            by += 1;
        }

        bx += 1;
    }

    DROPOFF_DELTAX | DROPOFF_DELTAY // Non-zero if movement prescribed
}

// ! Differential-probe only (MBF campaign): env-gated, zero simulation
// ! side effects; removed with the campaign's closing pass.
// ! Differential-probe only (MBF campaign): env-gated, zero simulation
// ! side effects; removed with the campaign's closing pass. Called at
// ! `P_NewChaseDir`'s MBF preamble (before the dropoff-arm gates).
/// `P_HitFriend` (`mbf p_enemy.c:153-163`, killough 12/98): tries to
/// prevent shooting at friends -- aims at the target and checks whether
/// the line of fire first contacts a same-friendliness thing instead.
pub unsafe fn hit_friend(actor: *mut mobj_t) -> bool
{
    if (*actor).target.is_null() { return false; }

    let target = (*actor).target;

    P_AimLineAttack(
        actor as *mut CffiMobj,
        R_PointToAngle2((*actor).x, (*actor).y, (*target).x, (*target).y),
        P_AproxDistance((*actor).x - (*target).x, (*actor).y - (*target).y)
    );
    !linetarget.is_null() &&
        (linetarget as *mut mobj_t) !=
        target &&
        (((*(linetarget as *mut mobj_t)).flags ^ (*actor).flags) & MF_FRIEND) ==
        0
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::clear_boom_demo_state;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The T4 review F2 fix: the under-50% front-move splices ANY
    /// damaged shootable mobj into the FRIEND flag's class thread --
    /// the player mo (MF_FRIEND, not a `P_UpdateThinker` killable)
    /// lands at the front of `th_friends`, and a damaged barrel (no
    /// flags at all, also a `th_misc` class) at the front of
    /// `th_enemies` (`mbf p_inter.c:869-873` has no killable gate).
    /// Both stay threaded until their next rethread/removal, so the
    /// `P_LookForMonsters` census and `P_HelpFriend` walks then see
    /// them. The earlier `thread_of`-gated shape no-oped both cases.
    #[test]
    fn front_move_splices_any_damaged_shootable_mobj()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        set_live_complevel(Complevel::Mbf);
        mbf_init_thinkers();

        unsafe 
        {
            // A live enemy killable, so both threads start non-empty.
            let enemy = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

            (*enemy).health =   10;
            (*enemy).flags =    MF_COUNTKILL;
            (*enemy).mobjtype = MT_SKULL;
            mbf_attach_mobj(enemy);

            let enemy_record = record_of(enemy).unwrap();
            let enemy_cap    = ptr::addr_of_mut!(ENEMY_CAP);

            assert!((*enemy_cap).cnext == enemy_record, "killable attaches to th_enemies");

            // The player mo: MF_FRIEND (players are friends at 203)
            // but no MF_COUNTKILL -- a th_misc class the T4 shape
            // refused to thread.
            let player = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

            (*player).health = 40;
            (*player).flags =  MF_FRIEND;
            mbf_attach_mobj(player);
            assert!(
                !thread_linked(record_of(player).unwrap()),
                "non-killable spawns unthreaded (th_misc)"
            );

            // Front-move on under-50% damage: the player mo lands at
            // the FRONT of th_friends.
            mbf_thread_move_to_front(player);

            let friend_cap    = ptr::addr_of_mut!(FRIEND_CAP);
            let player_record = record_of(player).unwrap();

            assert!((*friend_cap).cnext == player_record, "player mo spliced to th_friends front");
            assert!(thread_linked(player_record));

            // A damaged barrel: no FRIEND flag -- th_enemies' front,
            // ahead of the live enemy that was there.
            let barrel = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

            (*barrel).health = 10;
            mbf_attach_mobj(barrel);
            mbf_thread_move_to_front(barrel);

            let barrel_record = record_of(barrel).unwrap();

            assert!((*enemy_cap).cnext == barrel_record, "barrel spliced to th_enemies front");
            assert!((*barrel_record).cnext == enemy_record, "the live enemy moved behind it");

            // Cleanup: the shared init wipe frees every record.
            mbf_detach_mobj(enemy);
            mbf_detach_mobj(player);
            mbf_detach_mobj(barrel);
        }

        mbf_init_thinkers();
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
