//! The variable-friction engine (F3-B item 8): the line-223
//! friction/movefactor computation, the `T_Friction` thinker lifecycle
//! (`boom p_spec.c:2779-2899`), MBF's sector-value model
//! (`P_SpawnFriction`/`P_GetFriction`/`P_GetMoveFactor`, `mbf
//! p_spec.c:2739-2796`, `mbf p_map.c:134-200`) and the thing-friction
//! cache the Boom tier reads. Behavioral port of both references, tier-
//! dispatched exactly as dsda's matured form dispatches them: the Boom
//! tier runs the thinkers (`use_thinker = !demo_compatibility &&
//! !mbf_features`, dsda p_spec.c:4245-4247), the sector VALUES are set
//! at both tiers (`P_ApplySectorFriction` always writes
//! `sectors[].friction/movefactor`, dsda p_spec.c:4264-4265), and the
//! MBF tier consumes `P_GetFriction` on demand.
//!
//! ## The layout verdict (why a side-car)
//!
//! The reference fields do not share one layout: BOOM carries
//! `mobj_t.friction`/`movefactor` (`boom p_mobj.h:318-319`) while MBF
//! REMOVED them -- "friction properties part of sectors, not objects"
//! (`mbf p_mobj.h:365-366`) -- and keeps the values on `sector_t`
//! instead. The faithful growth for this tree would therefore be
//! `mobj_t` 224 -> 248 (friction + movefactor + the msecnode
//! `touching_sectorlist`) AND `sector_t` 128 -> 152
//! (`touching_thinglist` + friction + movefactor) AND the msecnode
//! maintenance surgery through `P_UnsetThingPosition`/`P_SetThingPosition`/
//! `P_TryMove` -- the msecnode infrastructure is its own deferred
//! window (`Feature::BoomSectorCheck`, `P_IsUnderDamage`), and pulling
//! it in doubles this item. Following the F2-M4-T4 verdict
//! (`p_enemy/friends.rs`), the thing fields live in a pointer-keyed
//! side-car ([`THING_FRICTION`]) and the sector fields in per-level
//! parallel vectors indexed by sector number -- zero layout change, so
//! the LP64 pins (`c_tests/struct_layouts.rs`), the c_ffi mirrors and
//! the web-shell div-probe stay untouched.
//!
//! The side-car is written ONLY by the `T_Friction` thinkers (players
//! standing in friction sectors; friction maps only) and read at the
//! Boom consumption sites -- one pointer-keyed probe per decelerating
//! ground thing per tic, the same cost class the friends side-car
//! accepted for every thinking killable. Entries are removed at mobj
//! removal (the [`friction_detach_mobj`] hook) and wiped per level, so
//! a reused address never inherits a dead thing's friction. A present
//! entry with the sentinel values is semantically identical to an
//! absent one (the reference uses the sentinel VALUES as its
//! "unassigned" markers, `boom p_mobj.c:293`), so the cache mirrors the
//! reference fields field-for-field without an Option dance.
//!
//! ## The enumeration oracle (why a stateless sweep)
//!
//! `T_Friction` walks `sector_t.touching_thinglist` and `P_GetFriction`
//! walks `mobj_t.touching_sectorlist` -- the msecnode lists this tree
//! does not maintain. Both lists are pure functions of the thing's
//! current position: `P_CreateSecNodeList` (boom p_map.c:1858-1924)
//! rebuilds them at every position set from the blockmap line sweep
//! (`PIT_GetSectors`, `:1806-1848`) plus the point sector, and nothing
//! mutates a thing's position without rebuilding them. This module
//! therefore recomputes the SAME predicate statelessly at read time --
//! [`sweep_touches_sector`] for the sector->thing direction (with the
//! candidate blockmap pre-filter over the sector block box expanded by
//! the player radius, exact because only players qualify, `boom
//! p_spec.c:2841`) and [`sweep_visit_sectors`] for the thing->sector
//! direction. Both keep the reference's membership oracle to the line:
//! the same blockmap cell lists, the same bbox reject + `P_BoxOnLineSide`
//! crossing test, the same front+back sector collection, the same
//! point-sector member, and a fresh `validcount` pass (saved, bumped
//! and restored -- a dedup pass must not leak marks into the caller's
//! next traversal).
//!
//! What the sweep deliberately does NOT reproduce is list ORDER, which
//! is unobservable here: both consumers fold a MINIMUM over the
//! candidates (muddy precedence, `boom p_spec.c:2844-2845`, `mbf
//! p_map.c:152-155`), and a min is order-insensitive. The Boom tier's
//! reset-consume cycle (`boom p_mobj.c:293`, `boom p_map.c:147,166`)
//! is what makes the thinkers' per-tic re-assignment visible; the
//! thinker run POSITION in the tic sequence is preserved by spawning
//! them from `P_SpawnSpecials` exactly where the reference does.
//!
//! ## Windows (compat/mod.rs keeps the ledger)
//!
//! * The `heightsec` swimmable-water arm of `P_GetFriction` (`mbf
//!   p_map.c:157-160`) is carried statically false: `sector_t.heightsec`
//!   does not exist in this tree (Boom's water window family), so
//!   `sec->heightsec != -1` never holds.
//! * `MF_BOUNCES` in the MBF wall-bounce gate is the DEH-only window
//!   (report §3.7) -- no stock info-table thing carries the bit.
//! * The MBF bobbing rewrite (killough 10/98: `P_Bob`, the
//!   `player->momx/momy` bob-momentum fields, the `bobfactor` split)
//!   is NOT ported: `player_t` has no momentum fields here and the
//!   rewrite's outputs (`player->bob`, `viewz`) are render-side state
//!   the simulation never reads. The thrust half (`movefactor`) IS
//!   ported.
//! * Fresh non-demo sessions have no options latch, so
//!   [`variable_friction`] answers false there -- the engine is
//!   demo-scoped exactly like the rest of the option-byte surface
//!   (the F2-M3 latch architecture).

#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::{c_int, c_uint};
use std::ptr;

use crate::doom::c_ffi::{line_t, MAPBLOCKSHIFT};
use crate::doom::compat::demo::boom_bug_compat;
use crate::doom::compat::demo::boom_options;
use crate::doom::compat::queries::{friction_thinkers, mbf_engine_fixes};
use crate::doom::info::{MF_BOUNCES, MF_MISSILE, MF_NOCLIP, MF_NOGRAVITY};
use crate::doom::m_fixed::{fixed_t, FRACBITS, FRACUNIT};
use crate::doom::p_maputl::{P_AproxDistance, P_BlockLinesIterator, P_BlockThingsIterator, P_BoxOnLineSide};
use crate::doom::p_setup::{bmaporgx, bmaporgy, lines, numlines, numsectors, sectors};
use crate::doom::p_telept::{mobj_t, subsector_t};
use crate::doom::p_tick::{thinker_t, P_AddThinker};
use crate::doom::r_main::validcount;
use crate::doom::z_zone::{Z_Malloc, PU_LEVSPEC};

/// The c_ffi sector mirror (`sector_t`).
type SectorT = crate::doom::c_ffi::sector_t;

/// `ORIG_FRICTION` (`boom doomdef.h:277`): the vanilla friction value;
/// "normal floor" and the cache's unassigned sentinel.
pub(crate) const ORIG_FRICTION: c_int = 0xE800;
/// `ORIG_FRICTION_FACTOR` (`boom doomdef.h:278`): the vanilla thrust
/// multiplier and the movefactor cache's unassigned sentinel.
pub(crate) const ORIG_FRICTION_FACTOR: c_int = 2048;
/// `MORE_FRICTION_MOMENTUM` (`boom doomdef.h:276`): the mud-ladder
/// momentum rungs are this value shifted 1-3 times.
const MORE_FRICTION_MOMENTUM: c_int = 15000;
/// `FRICTION_MASK` (`boom p_spec.h:80`): the sector-special bit that
/// arms a sector's friction values.
const FRICTION_MASK: c_int = 0x100;
/// `PLAYERRADIUS` (`boom p_mobj.h`): only player things qualify for
/// `T_Friction` assignment (`boom p_spec.c:2841`), so this is the exact
/// bbox expansion the candidate blockmap sweep needs.
const PLAYERRADIUS: fixed_t = 16 * FRACUNIT;

/// BBox slot indexes (`m_bbox` order: top, bottom, left, right).
const BOXTOP: usize = 0;
const BOXBOTTOM: usize = 1;
const BOXLEFT: usize = 2;
const BOXRIGHT: usize = 3;

// ---------------------------------------------------------------------------
// The demo-carried runtime gate
// ---------------------------------------------------------------------------

/// The Boom options block's `variable_friction` byte ("ice & mud", the
/// block's second byte, `boom g_game.c:1872`) -- the master switch of
/// the whole engine (`boom p_spec.c:2830`, `mbf p_map.c:150`). Vanilla
/// sessions have no options block, so the engine is data-dead there.
pub(crate) fn variable_friction() -> bool
{
    boom_options().map(|o| o.variable_friction != 0).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Sector friction values (the MBF model's storage; set at both tiers)
// ---------------------------------------------------------------------------

// ! Parallel per-level arrays, NOT `sector_t` fields: growing
// ! `sector_t` breaks the 128-byte LP64 pin and its five layout mirrors
// ! (the same layout verdict as the thing side-car above). Indexed by
// ! SECTOR NUMBER; allocated from the engine's own PU_LEVEL zone by
// ! [`spawn_friction`] (the `p_setup` arrays' home -- `Z_FreeTags`
// ! reclaims them with the level) and nulled by [`friction_init_level`].
// ! No sim path iterates them by anything but index.
static mut SECTOR_FRICTION: *mut c_int = ptr::null_mut();
static mut SECTOR_MOVEFACTOR: *mut c_int = ptr::null_mut();

/// A map loaded with no line 223 can never produce friction values or
/// thinkers (both spawn only from that line, `boom p_spec.c:2881`,
/// `mbf p_spec.c:2751`), so the per-thing sweeps fast-out on it -- a
/// pure cost guard, unobservable by construction (a masked sector with
/// the ORIG defaults folds the same minimum as no sector at all).
static mut MAP_HAS_FRICTION: bool = false;

/// The sector's array index: every sector pointer in the engine points
/// into the `p_setup`-allocated `sectors` array (front/back sector refs
/// and the point-sector ref alike), so the offset IS the number.
unsafe fn sector_index(sec: *mut SectorT) -> usize
{
    sec.offset_from(sectors as *mut SectorT) as usize
}

/// The sector's friction value (`sector_t.friction` in the references);
/// the ORIG default until a line 223 assigns (or before level load).
fn sector_friction(sec: *mut SectorT) -> c_int
{
    unsafe
    {
        let idx = sector_index(sec);
        let arr = SECTOR_FRICTION;
        if arr.is_null() { ORIG_FRICTION } else { *arr.add(idx) }
    }
}

/// The sector's movefactor (`sector_t.movefactor`).
fn sector_movefactor(sec: *mut SectorT) -> c_int
{
    unsafe
    {
        let idx = sector_index(sec);
        let arr = SECTOR_MOVEFACTOR;
        if arr.is_null() { ORIG_FRICTION_FACTOR } else { *arr.add(idx) }
    }
}

// ---------------------------------------------------------------------------
// The thing friction cache (the Boom model's `mobj_t.friction/movefactor`)
// ---------------------------------------------------------------------------

/// The Boom `mobj_t.friction`/`movefactor` pair (`boom p_mobj.h:318-319`)
/// as a side-car record keyed by the mobj address. The sentinels ARE the
/// reference's unassigned markers (`boom p_mobj.c:293` resets `friction`
/// to [`ORIG_FRICTION`]; `boom p_map.c:147`/`:166` reset `movefactor` to
/// [`ORIG_FRICTION_FACTOR`]), so a record with sentinel values is
/// indistinguishable from the reference's reset fields.
#[derive(Clone, Copy)]
struct ThingFriction
{
    friction: c_int,
    movefactor: c_int,
}

static mut THING_FRICTION: Option<HashMap<usize, ThingFriction>> = None;

/// The cache map, created on first use (the friends.rs `records()`
/// pattern: a `static mut Option<HashMap>` behind a by-value accessor).
fn thing_map() -> &'static mut HashMap<usize, ThingFriction>
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        if (*slot).is_none()
        {
            *slot = Some(HashMap::new());
        }
        (*slot).as_mut().unwrap()
    }
}

/// The thing's cached friction (`mo->friction`): [`ORIG_FRICTION`] when
/// no thinker assigned one this cycle.
pub(crate) fn thing_friction(mo: *mut mobj_t) -> c_int
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        match (*slot).as_ref().and_then(|m| m.get(&(mo as usize)))
        {
            Some(rec) => rec.friction,
            None => ORIG_FRICTION,
        }
    }
}

/// The thing's cached movefactor (`mo->movefactor`).
fn thing_movefactor(mo: *mut mobj_t) -> c_int
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        match (*slot).as_ref().and_then(|m| m.get(&(mo as usize)))
        {
            Some(rec) => rec.movefactor,
            None => ORIG_FRICTION_FACTOR,
        }
    }
}

/// Write both cache fields (`T_Friction`'s assignment pair).
fn assign_thing_friction(mo: *mut mobj_t, friction: c_int, movefactor: c_int)
{
    thing_map().insert(mo as usize, ThingFriction { friction, movefactor });
}

/// Reset the friction field to the unassigned sentinel (`boom
/// p_mobj.c:293` -- the XY arm consumes and resets; `movefactor` stays).
pub(crate) fn reset_thing_friction(mo: *mut mobj_t)
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        if let Some(map) = (*slot).as_mut()
        {
            if let Some(rec) = map.get_mut(&(mo as usize))
            {
                rec.friction = ORIG_FRICTION;
            }
        }
    }
}

/// Reset the movefactor field to the unassigned sentinel (`boom
/// p_map.c:147`/`:166` -- `P_GetMoveFactor`'s consume-reset; `friction`
/// stays).
fn reset_thing_movefactor(mo: *mut mobj_t)
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        if let Some(map) = (*slot).as_mut()
        {
            if let Some(rec) = map.get_mut(&(mo as usize))
            {
                rec.movefactor = ORIG_FRICTION_FACTOR;
            }
        }
    }
}

/// Drop a removed mobj's cache entry. Called from `P_RemoveMobj` next to
/// the friends detach: without it a respawned thing reusing the address
/// would inherit the dead thing's last assignment.
pub fn friction_detach_mobj(mobj: *mut mobj_t)
{
    unsafe
    {
        let slot = &raw mut THING_FRICTION;
        if let Some(map) = (*slot).as_mut()
        {
            map.remove(&(mobj as usize));
        }
    }
}

/// Wipe the level-scoped friction state (sector arrays + cache + the
/// has-friction flag). Called from the level-init wipe next to
/// `mbf_init_thinkers`: no sector value, cache entry, or flag survives
/// a level or tier change (the report R2 leak rule). The PU_LEVEL
/// arrays were just reclaimed by `Z_FreeTags` (level.rs frees the zone
/// before the thinker re-init), so this drops the dangling pointers.
pub fn friction_init_level()
{
    unsafe
    {
        SECTOR_FRICTION = ptr::null_mut();
        SECTOR_MOVEFACTOR = ptr::null_mut();
        let slot = &raw mut THING_FRICTION;
        if let Some(map) = (*slot).as_mut()
        {
            map.clear();
        }
        MAP_HAS_FRICTION = false;
    }
}

// ---------------------------------------------------------------------------
// Level load: the values + the thinkers
// ---------------------------------------------------------------------------

/// `P_SpawnFriction` (`boom p_spec.c:2873-2899`, `mbf p_spec.c:2739-2796`):
/// scan the linedefs for type 223, derive the friction/movefactor pair
/// from the line length, and apply it to every sector of the line's tag.
/// Both tiers store the sector values (dsda's matured form always writes
/// `sectors[].friction/movefactor`, p_spec.c:4264-4265); the per-sector
/// thinkers spawn at the Boom tier only ([`friction_thinkers`]).
///
/// Called from `P_SpawnSpecials` at the reference's slot (after the
/// scrollers, before the line-special switch, `boom p_spec.c:2490`).
///
/// # Safety
///
/// Requires the loaded map arrays (`lines`, `sectors`, counts).
pub unsafe fn spawn_friction()
{
    // killough 8/28/98 (mbf p_spec.c:2744-2748): initialize all sectors
    // to normal friction first. The arrays live in the PU_LEVEL zone
    // (reclaimed with the level by `Z_FreeTags`).
    SECTOR_FRICTION = Z_Malloc(
        (numsectors as usize * std::mem::size_of::<c_int>()) as c_int,
        crate::doom::z_zone::PU_LEVEL,
        ptr::null_mut()
    ) as *mut c_int;
    SECTOR_MOVEFACTOR = Z_Malloc(
        (numsectors as usize * std::mem::size_of::<c_int>()) as c_int,
        crate::doom::z_zone::PU_LEVEL,
        ptr::null_mut()
    ) as *mut c_int;
    for i in 0..numsectors as usize
    {
        *SECTOR_FRICTION.add(i) = ORIG_FRICTION;
        *SECTOR_MOVEFACTOR.add(i) = ORIG_FRICTION_FACTOR;
    }
    MAP_HAS_FRICTION = false;

    for i in 0..numlines
    {
        let l = lines.offset(i as isize);
        if (*l).special as c_int != 223 { continue; }
        MAP_HAS_FRICTION = true;

        let length = P_AproxDistance((*l).dx, (*l).dy) >> FRACBITS;
        let mut friction: c_int = (0x1EB8 * length) / 0x80 + 0xD000;
        let mut movefactor: c_int;

        // The following check might seem odd. At the time of movement,
        // the move distance is multiplied by 'friction/0x10000', so a
        // higher friction value actually means 'less friction'.
        // (`boom p_spec.c:2889-2895`, `mbf p_spec.c:2762-2766`.)
        if friction > ORIG_FRICTION
        {
            // ice
            movefactor = ((0x10092 - friction) * (0x70)) / 0x158;
        }
        else
        {
            // mud
            movefactor = ((friction - 0xDB34) * (0xA)) / 0x80;
        }

        if mbf_engine_fixes()
        {
            // killough 8/28/98 (mbf p_spec.c:2768-2775): prevent odd
            // situations -- version-gated at 203, so the Boom tier keeps
            // the raw (possibly out-of-range) values.
            #[allow(clippy::manual_clamp)] // ! The reference arms are two independent ifs; a `.clamp` rewrite would fold them where the 203 gate pins the exact sequence.
            {
                if friction > FRACUNIT { friction = FRACUNIT; }
                if friction < 0 { friction = 0; }
                if movefactor < 32 { movefactor = 32; }
            }
        }

        let mut s: c_int = -1;
        loop
        {
            s = super::geometry::sector_from_line_tag(l, s);
            if s < 0 { break; }
            let sec = sectors.offset(s as isize);

            // killough 8/28/98: instead of spawning thinkers, which are
            // slow and expensive, modify the sector's own friction values
            // (dsda restores the thinker for the Boom demos next to the
            // sector write, p_spec.c:4262-4265).
            {
                let idx = sector_index(sec);
                *SECTOR_FRICTION.add(idx) = friction;
                *SECTOR_MOVEFACTOR.add(idx) = movefactor;
            }

            if friction_thinkers()
            {
                add_friction(friction, movefactor, s);
            }
        }
    }
}

/// `friction_t` (`boom p_spec.h:711-716`): the per-sector friction
/// thinker -- the embedded thinker plus the computed pair and the
/// affected sector number.
#[repr(C)]
pub struct friction_t
{
    /// The embedded thinker structure.
    pub thinker: thinker_t,
    /// The friction value (E800 = normal).
    pub friction: c_int,
    /// The inertia factor when adding to momentum.
    pub movefactor: c_int,
    /// Number of the affected sector.
    pub affectee: c_int
}

/// `Add_Friction` (`boom p_spec.c:2805-2814`): add a friction thinker to
/// the thinker list. Spawn order is demo-relevant (thinkers run in
/// insertion order, and the mobj thinkers run BEFORE these -- the map
/// things spawn first); `P_SpawnSpecials`' call slot preserves it.
unsafe fn add_friction(friction: c_int, movefactor: c_int, affectee: c_int)
{
    let f = Z_Malloc(
        std::mem::size_of::<friction_t>() as c_int,
        PU_LEVSPEC,
        ptr::null_mut(),
    ) as *mut friction_t;

    P_AddThinker(&mut (*f).thinker);

    (*f).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut friction_t),
        unsafe extern "C" fn(*mut std::ffi::c_void),
    >(t_friction));
    (*f).friction = friction;
    (*f).movefactor = movefactor;
    (*f).affectee = affectee;
}

/// `T_Friction` (`boom p_spec.c:2823-2845`): assign this thinker's
/// friction/movefactor to the players standing on the sector's floor.
/// Runs per tic at the thinker's list position; the assignment is the
/// muddy-precedence minimum over the tic's thinkers, and the XY
/// deceleration arm consumes + resets it before the next tic's run.
///
/// # Safety
///
/// Called through the thinker dispatch only (the `acp1` transmute in
/// [`add_friction`]); the map must be live.
unsafe extern "C" fn t_friction(f: *mut friction_t)
{
    // Reference gate (`boom p_spec.c:2830`): demo-compat byte or the
    // option byte off -- bail. At the Boom tier `boom_bug_compat()` IS
    // the demo header's compatibility byte.
    if boom_bug_compat() || !variable_friction() { return; }

    let sec: *mut SectorT = sectors.offset((*f).affectee as isize);

    // Be sure the special sector type is still turned on. If so, proceed.
    // Else, bail out; the sector type has been changed on us. (`:2837`.)
    if (*sec).special as c_int & FRICTION_MASK == 0 { return; }

    // Candidate sweep: every player thing whose bbox can reach the
    // sector. A thing's center sits within its radius of its bbox edge,
    // so expanding the sector's block box by the player radius (in
    // whole blocks -- PLAYERRADIUS 16 fits one 128-unit cell) covers
    // every qualifying center block exactly; the exact membership test
    // below filters the candidates.
    let expand = (PLAYERRADIUS + crate::doom::c_ffi::MAPBLOCKSIZE - 1) / crate::doom::c_ffi::MAPBLOCKSIZE;

    // Scratch for the PIT callback (single-threaded sim only).
    FRICTION_TARGET_SECTOR = sec;
    FRICTION_PENDING = (*f).friction;
    FRICTION_PENDING_FACTOR = (*f).movefactor;

    let mut bx = (*sec).blockbox[BOXLEFT] - expand;
    while bx <= (*sec).blockbox[BOXRIGHT] + expand
    {
        let mut by = (*sec).blockbox[BOXBOTTOM] - expand;
        while by <= (*sec).blockbox[BOXTOP] + expand
        {
            P_BlockThingsIterator(bx, by, Some(pit_friction_thing_c));
            by += 1;
        }
        bx += 1;
    }
}

/// The c_ffi->p_telept mirror bridge for the blockmap callback (the two
/// `mobj_t` mirrors are `#[repr(C)]`-identical; the friends.rs
/// `block_things` transmute precedent, cast instead of transmuted).
unsafe extern "C" fn pit_friction_thing_c(m: *mut crate::doom::c_ffi::mobj_t) -> c_uint
{
    pit_friction_thing(m as *mut mobj_t)
}

// T_Friction scratch: the thinker's sector and pending values, read by
// [`pit_friction_thing`]. File-private; single-threaded sim only.
static mut FRICTION_TARGET_SECTOR: *mut SectorT = ptr::null_mut();
static mut FRICTION_PENDING: c_int = 0;
static mut FRICTION_PENDING_FACTOR: c_int = 0;

/// The candidate callback of [`t_friction`]'s blockmap sweep: apply the
/// reference qualification (`boom p_spec.c:2841-2843`) and the muddy-
/// precedence assignment (`:2844-2849`) through the stateless
/// membership oracle.
unsafe extern "C" fn pit_friction_thing(thing: *mut mobj_t) -> c_uint
{
    let sec = FRICTION_TARGET_SECTOR;

    // "Assign the friction value to players on the floor, non-floating,
    // and clipped" (`:2841-2843`).
    if (*thing).player.is_null()
        || (*thing).flags & (MF_NOGRAVITY | MF_NOCLIP) != 0
        || (*thing).z > (*sec).floorheight
    {
        return 1;
    }

    if !sweep_touches_sector(thing, (*thing).x, (*thing).y, sec) { return 1; }

    // When the object is straddling sectors with the same floorheight
    // that have different frictions, use the lowest friction value
    // (muddy has precedence over icy) (`:2844-2845`). The side-car's
    // absent state IS the reference's `friction == ORIG_FRICTION` arm.
    let current = thing_friction(thing);
    if current == ORIG_FRICTION || FRICTION_PENDING < current
    {
        assign_thing_friction(thing, FRICTION_PENDING, FRICTION_PENDING_FACTOR);
    }
    1
}

// ---------------------------------------------------------------------------
// The stateless membership oracle (the msecnode lists' stand-in)
// ---------------------------------------------------------------------------

// Sweep scratch (single-threaded sim only): the bbox under test, the
// membership target, the found flag, and the `P_GetFriction` fold state
// (accumulator + the mobj whose z tests each candidate).
static mut SWEEP_BBOX: [c_int; 4] = [0; 4];
static mut SWEEP_TARGET_SECTOR: *mut SectorT = ptr::null_mut();
static mut SWEEP_FOUND: bool = false;
static mut SWEEP_ACC_FRICTION: c_int = ORIG_FRICTION;
static mut SWEEP_ACC_FACTOR: c_int = ORIG_FRICTION_FACTOR;
static mut SWEEP_MO: *mut mobj_t = ptr::null_mut();

/// Run the per-sector visitor over every sector the bbox of `(x, y)`
/// with `radius` touches: the blockmap line sweep (`PIT_GetSectors`,
/// boom p_map.c:1806-1848) over the bbox cells, one fresh `validcount`
/// pass (saved, bumped, restored).
unsafe fn sweep_visit_sectors(x: c_int, y: c_int, radius: c_int)
{
    SWEEP_BBOX[BOXTOP] = y + radius;
    SWEEP_BBOX[BOXBOTTOM] = y - radius;
    SWEEP_BBOX[BOXRIGHT] = x + radius;
    SWEEP_BBOX[BOXLEFT] = x - radius;

    // validcount++ (boom p_map.c:1891) "used to make sure we only
    // process a line once". Saved/restored so the dedup pass never
    // leaks marks into the caller's next traversal.
    let vc_before = validcount;
    validcount = validcount.wrapping_add(1);

    let xl = (SWEEP_BBOX[BOXLEFT] - bmaporgx) >> MAPBLOCKSHIFT;
    let xh = (SWEEP_BBOX[BOXRIGHT] - bmaporgx) >> MAPBLOCKSHIFT;
    let yl = (SWEEP_BBOX[BOXBOTTOM] - bmaporgy) >> MAPBLOCKSHIFT;
    let yh = (SWEEP_BBOX[BOXTOP] - bmaporgy) >> MAPBLOCKSHIFT;

    let mut bx = xl;
    while bx <= xh
    {
        let mut by = yl;
        while by <= yh
        {
            P_BlockLinesIterator(bx, by, Some(pit_get_sectors));
            by += 1;
        }
        bx += 1;
    }

    validcount = vc_before;
}

/// The sweep bbox as the `*mut c_int` the `P_BoxOnLineSide` contract
/// takes (the `addr_of_mut!` idiom -- never a `&mut` into the static).
unsafe fn sweep_bbox_ptr() -> *mut c_int { std::ptr::addr_of_mut!(SWEEP_BBOX) as *mut c_int }

/// `PIT_GetSectors` (`boom p_map.c:1806-1848`): the blockmap line
/// callback that visits the sectors crossed by the sweep bbox --
/// the bbox reject, the `P_BoxOnLineSide` crossing test, then the
/// front sector and (when present) the back sector.
unsafe extern "C" fn pit_get_sectors(ld: *mut line_t) -> c_uint
{
    let ldr = &*ld;
    if SWEEP_BBOX[BOXRIGHT] <= ldr.bbox[BOXLEFT]
        || SWEEP_BBOX[BOXLEFT] >= ldr.bbox[BOXRIGHT]
        || SWEEP_BBOX[BOXTOP] <= ldr.bbox[BOXBOTTOM]
        || SWEEP_BBOX[BOXBOTTOM] >= ldr.bbox[BOXTOP]
    {
        return 1;
    }

    if P_BoxOnLineSide(sweep_bbox_ptr(), ld) != -1
    {
        return 1;
    }

    // This line crosses through the object: visit the sector(s) from
    // the line (`:1836-1848`). The killough sidedef-based two-sidedness
    // test is the backsector null check itself.
    sweep_dispatch(ldr.frontsector as *mut SectorT);
    if !ldr.backsector.is_null()
    {
        sweep_dispatch(ldr.backsector as *mut SectorT);
    }
    1
}

/// The sweep's per-sector dispatch -- the mode-select between the
/// membership probe and the `P_GetFriction` fold.
unsafe fn sweep_dispatch(sec: *mut SectorT)
{
    if !SWEEP_TARGET_SECTOR.is_null()
    {
        // Membership probe mode: mark when the visited sector is the target.
        if sec == SWEEP_TARGET_SECTOR { SWEEP_FOUND = true; }
        return;
    }
    // Fold mode: the `P_GetFriction` qualification + min fold.
    friction_visit(sec);
}

/// Membership probe: does the thing at `(x, y)` touch `target`? The
/// point sector plus the crossing-line set, exactly
/// `P_CreateSecNodeList`'s membership (boom p_map.c:1858-1924).
unsafe fn sweep_touches_sector(thing: *mut mobj_t, x: c_int, y: c_int, target: *mut SectorT) -> bool
{
    // Add the sector of the (x,y) point to the list (`:1902-1904`).
    let point_sec = (*(*thing).subsector.cast::<subsector_t>()).sector as *mut SectorT;
    if point_sec == target { return true; }

    SWEEP_TARGET_SECTOR = target;
    SWEEP_FOUND = false;
    sweep_visit_sectors(x, y, (*thing).radius);
    SWEEP_TARGET_SECTOR = ptr::null_mut();
    SWEEP_FOUND
}

/// The `P_GetFriction` qualification + min fold for one candidate sector
/// (`mbf p_map.c:151-160`): the special mask, the muddy-precedence min
/// condition, and the floor test. The `heightsec` arm (`:157-159`) is
/// carried statically false -- `sector_t.heightsec` does not exist in
/// this tree (Boom's water window family).
unsafe fn friction_visit(sec: *mut SectorT)
{
    if (*sec).special as c_int & FRICTION_MASK == 0 { return; }

    let f = sector_friction(sec);
    let mf = sector_movefactor(sec);
    let mo = SWEEP_MO;

    if (f < SWEEP_ACC_FRICTION || SWEEP_ACC_FRICTION == ORIG_FRICTION)
        && (*mo).z <= (*sec).floorheight
    {
        SWEEP_ACC_FRICTION = f;
        SWEEP_ACC_FACTOR = mf;
    }
}

// ---------------------------------------------------------------------------
// The MBF consumption forms
// ---------------------------------------------------------------------------

/// `P_GetFriction` (killough 8/28/98, `mbf p_map.c:134-166`): the friction
/// associated with a particular mobj, computed on demand from the touched
/// friction sectors. The reference walks the msecnode
/// `touching_sectorlist`; this port folds the same qualification over
/// the stateless membership sweep (module doc, "The enumeration oracle").
///
/// The version gate (`:148-149`, `demo_version >= 203 || (mo->player &&
/// !compatibility)`) reduces to the 203 arm in this tree: the function
/// is consumed only at the MBF tier (the Boom sites read the thing
/// cache instead, `boom p_map.c:141`), and at Vanilla no options latch
/// exists. The `MF_NOCLIP|MF_NOGRAVITY` and `variable_friction` tests
/// are the reference's own; the no-friction-map fast-out is the cost
/// guard documented on [`MAP_HAS_FRICTION`].
pub(crate) unsafe fn get_friction(mo: *mut mobj_t, frictionfactor: *mut c_int) -> c_int
{
    let mut friction = ORIG_FRICTION;
    let mut movefactor = ORIG_FRICTION_FACTOR;

    if (*mo).flags & (MF_NOCLIP | MF_NOGRAVITY) == 0
        && mbf_engine_fixes()
        && variable_friction()
        && MAP_HAS_FRICTION
    {
        // ! The reference walks the thing's msecnode
        // ! `touching_sectorlist` (dsda `p_map.c:212-229`) -- the list is
        // ! STALE between real moves: it still names the sectors of the
        // ! LAST linked position. The stateless membership sweep this
        // ! site once used folds the qualification over the CURRENT
        // ! coordinates instead -- and after the ice-momentum arm's
        // ! coordinate-only undo (dsda `p_enemy.c:395-400`: the thing
        // ! stays linked at the try target while its fields sit at the
        // ! origin) the two enumerations disagree: the reference keeps
        // ! sampling the TRY TARGET's sectors, the sweep re-samples the
        // ! origin's (HR tic 16696: a demon straddling a friction
        // ! boundary walked off its ledge in one engine and not the
        // ! other). The msecnode IS the enumeration oracle.
        SWEEP_MO = mo;
        let mut node = (*mo).touching_sectorlist
            as *mut crate::doom::p_map::secnodes::msecnode_t;
        while !node.is_null()
        {
            friction_visit((*node).m_sector as *mut SectorT);
            node = (*node).m_tnext;
        }

        friction = SWEEP_ACC_FRICTION;
        movefactor = SWEEP_ACC_FACTOR;
    }

    if !frictionfactor.is_null()
    {
        *frictionfactor = movefactor;
    }
    friction
}

/// `P_GetMoveFactor` (killough 8/28/98 rewritten, `mbf p_map.c:173-200`):
/// the MBF form -- the move factor by which x,y movements are multiplied
/// to add to player movement, with the muddy start-off-slowly ladder.
/// Returns `(friction, movefactor)`; the friction out-value feeds
/// `P_Move`'s sludge/ice arms (`mbf p_enemy.c:335-373`). The Boom form
/// ([`get_move_factor_boom`]) reads the thing cache instead.
pub(crate) unsafe fn get_move_factor_mbf(mo: *mut mobj_t) -> (c_int, c_int)
{
    let mut movefactor: c_int = 0;
    let friction = get_friction(mo, &mut movefactor);

    if friction < ORIG_FRICTION
    {
        // phares 3/11/98: you start off slowly, then increase as you
        // get better footing (`:188-197`).
        let momentum = P_AproxDistance((*mo).momx, (*mo).momy);

        if momentum > MORE_FRICTION_MOMENTUM << 2
        {
            movefactor <<= 3;
        }
        else if momentum > MORE_FRICTION_MOMENTUM << 1
        {
            movefactor <<= 2;
        }
        else if momentum > MORE_FRICTION_MOMENTUM
        {
            movefactor <<= 1;
        }
    }

    (friction, movefactor)
}

/// `P_GetMoveFactor` (phares 3/19/98, `boom p_map.c:128-170`): the Boom
/// form -- reads the thing cache assigned by the `T_Friction` thinkers
/// (ice: the stored movefactor; mud: the momentum ladder), with the
/// consume-reset of `movefactor` (`:147`/`:166`). The reference gate is
/// `!compatibility && variable_friction && !(NOGRAVITY|NOCLIP)`
/// (`:138-140`); `boom_bug_compat()` IS the demo header's compatibility
/// byte at this tier.
pub(crate) unsafe fn get_move_factor_boom(mo: *mut mobj_t) -> c_int
{
    let mut movefactor = ORIG_FRICTION_FACTOR;

    if !boom_bug_compat()
        && variable_friction()
        && (*mo).flags & (MF_NOGRAVITY | MF_NOCLIP) == 0
    {
        let friction = thing_friction(mo);
        if friction == ORIG_FRICTION
        {
            // normal floor
        }
        else if friction > ORIG_FRICTION
        {
            // ice
            movefactor = thing_movefactor(mo);
            reset_thing_movefactor(mo);
        }
        else
        {
            // sludge: phares 3/11/98 -- you start off slowly, then
            // increase as you get better footing.
            let momentum = P_AproxDistance((*mo).momx, (*mo).momy);
            movefactor = thing_movefactor(mo);
            if momentum > MORE_FRICTION_MOMENTUM << 2
            {
                movefactor <<= 3;
            }
            else if momentum > MORE_FRICTION_MOMENTUM << 1
            {
                movefactor <<= 2;
            }
            else if momentum > MORE_FRICTION_MOMENTUM
            {
                movefactor <<= 1;
            }
            reset_thing_movefactor(mo);
        }
    }

    movefactor
}

/// The MBF wall-bounce gate of `P_XYMovement`'s blocked-move arm (killough
/// 10/98, `mbf p_mobj.c:203-209`): `!MF_MISSILE && demo_version >= 203 &&
/// (MF_BOUNCES || (!player && blockline && variable_friction && mo->z <=
/// mo->floorz && P_GetFriction(mo, NULL) > ORIG_FRICTION))`.
/// `MF_BOUNCES` is the DEH-only window (no stock thing carries the bit);
/// `blockline` is the caller's (null there only when the blockmap never
/// recorded a blocker).
pub(crate) unsafe fn mbf_ice_wall_bounce(mo: *mut mobj_t, blockline: *mut line_t) -> bool
{
    (*mo).flags & MF_MISSILE == 0
        && mbf_engine_fixes()
        && ((*mo).flags & MF_BOUNCES != 0
            || ((*mo).player.is_null()
                && !blockline.is_null()
                && variable_friction()
                && (*mo).z <= (*mo).floorz
                && get_friction(mo, ptr::null_mut()) > ORIG_FRICTION))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};
    use crate::doom::c_ffi::{vertex_t, MAPBLOCKSIZE};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The line-223 value table (`boom p_spec.c:2888-2895`): the length
    /// -> (friction, movefactor) mapping for the ice and mud arms,
    /// including the boundary behavior around `ORIG_FRICTION`.
    #[test]
    fn line223_friction_value_table()
    {
        let pair = |length: c_int|
        {
            let friction = (0x1EB8 * length) / 0x80 + 0xD000;
            let movefactor = if friction > ORIG_FRICTION
            {
                ((0x10092 - friction) * (0x70)) / 0x158
            }
            else
            {
                ((friction - 0xDB34) * (0xA)) / 0x80
            };
            (friction, movefactor)
        };

        // Reference-checked vectors (the formulae evaluated by hand).
        // length 100: friction 0xE7FF -- just BELOW orig (mud).
        assert_eq!(pair(100), (59391, 255), "length 100 is the mud boundary");
        // length 101: friction 0xEA36 -- above orig (ice).
        assert_eq!(pair(101), (59453, 2028), "length 101 is ice");
        // Deep mud shrinks movement hard; deep ice slides far.
        assert!(pair(50).0 < pair(100).0 && pair(50).1 < pair(100).1, "deeper mud, smaller factor");
        assert!(pair(200).0 > pair(101).0 && pair(200).1 < pair(101).1, "deeper ice, higher friction value");
    }

    /// The tier dispatch pins: the thinkers run at the Boom tier only
    /// (the MBF model removed them, `mbf p_mobj.h:365-366`), the 203
    /// clamps live behind `mbf_engine_fixes`, and Vanilla has no engine.
    #[test]
    fn tier_dispatch_thinkers_vs_sector_model()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, BoomOptions::default());
        assert!(!boom_bug_compat());
        assert!(friction_thinkers(), "the thinkers run at the Boom tier");
        assert!(!mbf_engine_fixes(), "no 203 clamps at Boom");

        set_live_complevel(Complevel::Mbf);
        clear_boom_demo_state();
        assert!(mbf_engine_fixes(), "clamps at Mbf");
        assert!(!friction_thinkers(), "the MBF model removed the thinkers");
        assert!(!variable_friction(), "no options latch in a bare test session");

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(!crate::doom::compat::queries::boom_friction(), "no friction engine at Vanilla");
        assert!(!friction_thinkers(), "no thinkers at Vanilla");
    }

    /// The thing-cache sentinel cycle: absent answers ORIG, an
    /// assignment is visible field-wise, and the two consume-resets are
    /// independent (the reference resets `friction` in the XY arm and
    /// `movefactor` in `P_GetMoveFactor` -- boom p_mobj.c:293 vs boom
    /// p_map.c:147).
    #[test]
    fn thing_cache_sentinel_cycle()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        friction_init_level();

        let mut mo: mobj_t = unsafe { std::mem::zeroed() };
        let p = &mut mo as *mut mobj_t;

        assert_eq!(thing_friction(p), ORIG_FRICTION, "absent = ORIG");
        assert_eq!(thing_movefactor(p), ORIG_FRICTION_FACTOR, "absent = ORIG_FACTOR");

        assign_thing_friction(p, 0xF000, 1000);
        assert_eq!(thing_friction(p), 0xF000);
        assert_eq!(thing_movefactor(p), 1000);

        reset_thing_friction(p);
        assert_eq!(thing_friction(p), ORIG_FRICTION, "XY arm reset");
        assert_eq!(thing_movefactor(p), 1000, "movefactor survives the friction reset");

        reset_thing_movefactor(p);
        assert_eq!(thing_movefactor(p), ORIG_FRICTION_FACTOR, "GetMoveFactor reset");

        friction_detach_mobj(p);
        assert_eq!(thing_friction(p), ORIG_FRICTION, "detach drops the entry");
        assert_eq!(thing_movefactor(p), ORIG_FRICTION_FACTOR);
    }

    /// The membership oracle against a hand-built blockmap: a thing
    /// whose bbox crosses the tagged sector's boundary line touches it;
    /// a thing wholly in the other half (no crossing, different point
    /// sector) does not. Mirrors the `P_BlockLinesIterator` test's
    /// statics-swap discipline; tier-neutral (the sweep runs below the
    /// query gates).
    #[test]
    fn membership_sweep_crosses_boundary_line()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        friction_init_level();

        unsafe
        {
            // Two sectors; the vertical line x=0 is sector 0's left
            // boundary (front = 0, back = 1); a second wall at x=128
            // belongs to sector 1 alone.
            let mut v: [vertex_t; 4] = std::mem::zeroed();
            v[0] = vertex_t { x: 0, y: -64 * FRACUNIT };
            v[1] = vertex_t { x: 0, y: 64 * FRACUNIT };
            v[2] = vertex_t { x: 128 * FRACUNIT, y: -64 * FRACUNIT };
            v[3] = vertex_t { x: 128 * FRACUNIT, y: 64 * FRACUNIT };

            let mut secs: [SectorT; 2] = std::mem::zeroed();
            secs[0].floorheight = 0;
            secs[1].floorheight = 0;

            let mut lds: [line_t; 2] = [std::mem::zeroed(), std::mem::zeroed()];
            lds[0].v1 = &mut v[0];
            lds[0].v2 = &mut v[1];
            lds[0].dx = 0;
            lds[0].dy = 128 * FRACUNIT;
            lds[0].slopetype = 1; // ST_VERTICAL
            lds[0].bbox = [64 * FRACUNIT, -64 * FRACUNIT, 0, 0];
            lds[0].frontsector = &mut secs[0] as *mut SectorT as *mut _;
            lds[0].backsector = &mut secs[1] as *mut SectorT as *mut _;
            lds[1].v1 = &mut v[2];
            lds[1].v2 = &mut v[3];
            lds[1].dx = 0;
            lds[1].dy = 128 * FRACUNIT;
            lds[1].slopetype = 1; // ST_VERTICAL
            lds[1].bbox = [64 * FRACUNIT, -64 * FRACUNIT, 128 * FRACUNIT, 128 * FRACUNIT];
            lds[1].frontsector = &mut secs[1] as *mut SectorT as *mut _;
            lds[1].backsector = ptr::null_mut();

            // One blockmap cell listing both lines; the leading 0 is
            // read at Vanilla and skipped at Boom (irrelevant here, the
            // sweep runs at either).
            let lump: [std::os::raw::c_int; 4] = [0, 0, 1, -1];

            let lines_before = std::ptr::addr_of!(lines).read();
            let bm_before = std::ptr::addr_of!(crate::doom::p_setup::blockmap).read();
            let bml_before = std::ptr::addr_of!(crate::doom::p_setup::blockmaplump).read();
            let w_before = std::ptr::addr_of!(crate::doom::p_setup::bmapwidth).read();
            let h_before = std::ptr::addr_of!(crate::doom::p_setup::bmapheight).read();
            let orgx_before = std::ptr::addr_of!(bmaporgx).read();
            let orgy_before = std::ptr::addr_of!(bmaporgy).read();
            let ns_before = std::ptr::addr_of!(numsectors).read();
            let secs_before = std::ptr::addr_of!(sectors).read();
            let nl_before = std::ptr::addr_of!(numlines).read();

            lines = lds.as_mut_ptr();
            numlines = 2;
            let bm: [std::os::raw::c_int; 1] = [0];
            crate::doom::p_setup::blockmap = bm.as_ptr() as *mut std::os::raw::c_int;
            crate::doom::p_setup::blockmaplump = lump.as_ptr() as *mut std::os::raw::c_int;
            crate::doom::p_setup::bmapwidth = 1;
            crate::doom::p_setup::bmapheight = 1;
            bmaporgx = -128 * FRACUNIT;
            bmaporgy = -128 * FRACUNIT;
            numsectors = 2;
            sectors = secs.as_mut_ptr();

            // A minimal subsector pointing at sector 1 (the thing's
            // point side).
            let mut ss: subsector_t = std::mem::zeroed();
            ss.sector = &mut secs[1] as *mut SectorT as *mut _;

            let mut mo: mobj_t = std::mem::zeroed();
            let mo = &mut mo as *mut mobj_t;
            // Straddling the x=0 line (radius 16 reaches across it),
            // center on sector 1's side.
            (*mo).x = 8 * FRACUNIT;
            (*mo).y = 0;
            (*mo).radius = 16 * FRACUNIT;
            (*mo).subsector = &mut ss as *mut subsector_t as *mut _;

            let touches0 = sweep_touches_sector(mo, (*mo).x, (*mo).y, &mut secs[0]);
            let touches1 = sweep_touches_sector(mo, (*mo).x, (*mo).y, &mut secs[1]);
            // Same thing parked far right of both lines' reach... x=64
            // still crosses nothing (line 1 at x=128 out of bbox reach),
            // point sector is 1.
            (*mo).x = 64 * FRACUNIT;
            let parked = sweep_touches_sector(mo, (*mo).x, (*mo).y, &mut secs[0]);

            lines = lines_before;
            crate::doom::p_setup::blockmap = bm_before;
            crate::doom::p_setup::blockmaplump = bml_before;
            crate::doom::p_setup::bmapwidth = w_before;
            crate::doom::p_setup::bmapheight = h_before;
            bmaporgx = orgx_before;
            bmaporgy = orgy_before;
            numsectors = ns_before;
            sectors = secs_before;
            numlines = nl_before;

            assert!(touches0, "crossing the boundary line touches sector 0");
            assert!(touches1, "the crossing plus the point sector touch sector 1");
            assert!(!parked, "a parked thing in sector 1 does not touch sector 0");
        }
    }

    /// `MAPBLOCKSIZE` covers `PLAYERRADIUS` in one block, the t_friction
    /// candidate expansion's exactness premise (the expansion constant
    /// collapses to 1 block for a 16-unit player radius).
    #[test]
    fn candidate_expansion_is_one_block()
    {
        assert_eq!((PLAYERRADIUS + MAPBLOCKSIZE - 1) / MAPBLOCKSIZE, 1);
        assert_eq!(MAPBLOCKSIZE, 128 * FRACUNIT, "the cell is 128 map units");
    }

    /// The consumption conformance drive (item 8's required test): the
    /// `T_Friction` thinker assigns the player's cache through the REAL
    /// thinker body over a hand-built blockmap, and the consumption
    /// sites shift with it -- `get_move_factor_boom` returns the sector
    /// movefactor and consume-resets it (boom p_map.c:147), the friction
    /// value survives for the XY/bob readers until the XY arm resets it,
    /// and the MBF form folds the same sector through `P_GetFriction`
    /// with no reset. The icy value 0xE900 is a length-101-style ice
    /// (above ORIG); its movefactor 1000 sits below ORIG_FRICTION_FACTOR.
    #[test]
    fn t_friction_assigns_and_the_consumers_shift()
    {
        use crate::doom::compat::complevel::{set_live_complevel, Complevel};
        use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};
        use crate::doom::c_ffi::vertex_t;
        use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        friction_init_level();

        unsafe
        {
            // -- the friction sector: masked, icy, one blockmap cell --
            let mut sec: SectorT = std::mem::zeroed();
            sec.floorheight = 0;
            sec.special = FRICTION_MASK as i16;
            sec.blockbox = [0, 0, 0, 0]; // blocks (0,0)..(0,0)

            // -- the level's sector/value arrays: the fixture sector is
            // index 1 (affectee), slot 0 is filler --
            let mut secs: [SectorT; 2] = std::mem::zeroed();
            secs[1] = sec;
            let sec_ptr = &mut secs[1] as *mut SectorT;
            let vals = Box::leak(vec![ORIG_FRICTION, 0xE900].into_boxed_slice());
            let facs = Box::leak(vec![ORIG_FRICTION_FACTOR, 1000].into_boxed_slice());
            SECTOR_FRICTION = vals.as_ptr() as *mut c_int;
            SECTOR_MOVEFACTOR = facs.as_ptr() as *mut c_int;
            MAP_HAS_FRICTION = true;

            // -- one line (the sector's boundary) in one blockmap cell --
            let mut v: [vertex_t; 2] = std::mem::zeroed();
            v[0] = vertex_t { x: 0, y: -64 * FRACUNIT };
            v[1] = vertex_t { x: 0, y: 64 * FRACUNIT };
            let mut ld: line_t = std::mem::zeroed();
            ld.v1 = &mut v[0];
            ld.v2 = &mut v[1];
            ld.dx = 0;
            ld.dy = 128 * FRACUNIT;
            ld.slopetype = 1; // ST_VERTICAL
            ld.bbox = [64 * FRACUNIT, -64 * FRACUNIT, 0, 0];
            ld.frontsector = sec_ptr as *mut _;
            ld.backsector = ptr::null_mut();
            let mut lds = [ld];

            let lump: [std::os::raw::c_int; 3] = [0, 0, -1];
            let bm: [std::os::raw::c_int; 1] = [0];

            // -- the player thing straddling the boundary, on the floor --
            let mut ss: subsector_t = std::mem::zeroed();
            ss.sector = sec_ptr as *mut _;
            let mut thing: mobj_t = std::mem::zeroed();
            thing.x = 8 * FRACUNIT;
            thing.y = 0;
            thing.z = 0;
            thing.radius = 16 * FRACUNIT;
            thing.player = std::ptr::NonNull::<u8>::dangling().as_ptr() as *mut _; // non-null: the T_Friction qualification
            thing.subsector = &mut ss as *mut subsector_t as *mut _;

            // -- swap the blockmap statics --
            let lines_before = std::ptr::addr_of!(lines).read();
            let bm_before = std::ptr::addr_of!(crate::doom::p_setup::blockmap).read();
            let bml_before = std::ptr::addr_of!(crate::doom::p_setup::blockmaplump).read();
            let bl_before = std::ptr::addr_of!(crate::doom::p_setup::blocklinks).read();
            let w_before = std::ptr::addr_of!(crate::doom::p_setup::bmapwidth).read();
            let h_before = std::ptr::addr_of!(crate::doom::p_setup::bmapheight).read();
            let orgx_before = std::ptr::addr_of!(bmaporgx).read();
            let orgy_before = std::ptr::addr_of!(bmaporgy).read();
            let ns_before = std::ptr::addr_of!(numsectors).read();
            let secs_arr_before = std::ptr::addr_of!(sectors).read();

            lines = lds.as_mut_ptr();
            numlines = 1;
            crate::doom::p_setup::blockmap = bm.as_ptr() as *mut std::os::raw::c_int;
            crate::doom::p_setup::blockmaplump = lump.as_ptr() as *mut std::os::raw::c_int;
            crate::doom::p_setup::bmapwidth = 1;
            crate::doom::p_setup::bmapheight = 1;
            bmaporgx = -128 * FRACUNIT;
            bmaporgy = -128 * FRACUNIT;
            numsectors = 2;
            sectors = secs.as_mut_ptr();

            let mut links: [*mut std::ffi::c_void; 1] =
                [&mut thing as *mut mobj_t as *mut std::ffi::c_void];
            crate::doom::p_setup::blocklinks = links.as_mut_ptr();

            // -- Boom: the thinker assigns, the consumers read --
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(
                false,
                BoomOptions { variable_friction: 1, ..Default::default() }
            );

            let mut f: friction_t = std::mem::zeroed();
            f.friction = 0xE900;
            f.movefactor = 1000;
            f.affectee = 1;
            t_friction(&mut f);

            let assigned = thing_friction(&mut thing);
            let thrust = get_move_factor_boom(&mut thing);
            let thrust_after_reset = get_move_factor_boom(&mut thing);

            // -- MBF: the same sector through P_GetFriction, no reset --
            // The MBF enumeration walks the thing's msecnode
            // touching_sectorlist (the campaign's tic-16696 ruling), so
            // the test hands the thing a one-node list over sector 1.
            set_live_complevel(Complevel::Mbf);
            latch_boom_demo_state(
                false,
                BoomOptions { variable_friction: 1, ..Default::default() }
            );
            let mut touch_node: crate::doom::p_map::secnodes::msecnode_t =
                std::mem::zeroed();
            touch_node.m_sector = sectors.offset(1) as *mut _;
            let ts_before = thing.touching_sectorlist;
            thing.touching_sectorlist = &mut touch_node as *mut _ as *mut std::ffi::c_void;
            let (fr, mf) = get_move_factor_mbf(&mut thing);
            let friction_after_factor_reset = thing_friction(&mut thing);
            thing.touching_sectorlist = ts_before;

            // -- Vanilla: the frozen arms (no engine, no assignment) --
            // The wipe first: the Boom leg's cache entry lingers by
            // design (thing state, removed only at removal/level-wipe),
            // and the vanilla leg proves no NEW assignment lands.
            friction_init_level();
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let mut f2: friction_t = std::mem::zeroed();
            f2.friction = 0xE900;
            f2.movefactor = 1000;
            f2.affectee = 1;
            t_friction(&mut f2);
            let vanilla_assigned = thing_friction(&mut thing);

            // -- restore the statics before any assert can panic --
            lines = lines_before;
            crate::doom::p_setup::blockmap = bm_before;
            crate::doom::p_setup::blockmaplump = bml_before;
            crate::doom::p_setup::blocklinks = bl_before;
            crate::doom::p_setup::bmapwidth = w_before;
            crate::doom::p_setup::bmapheight = h_before;
            bmaporgx = orgx_before;
            bmaporgy = orgy_before;
            numsectors = ns_before;
            sectors = secs_arr_before;
            SECTOR_FRICTION = ptr::null_mut();
            SECTOR_MOVEFACTOR = ptr::null_mut();

            assert_eq!(assigned, 0xE900, "T_Friction assigned the cache");
            assert_eq!(thrust, 1000, "the thrust multiplier shifted to the sector movefactor");
            assert_eq!(thrust_after_reset, ORIG_FRICTION_FACTOR, "GetMoveFactor consumed + reset the movefactor");
            assert_eq!(friction_after_factor_reset, 0xE900, "friction survives the movefactor reset (XY arm owns it)");
            assert_eq!(fr, 0xE900, "P_GetFriction folds the icy sector at MBF");
            assert_eq!(mf, 1000, "the MBF movefactor matches the sector value");
            assert_eq!(vanilla_assigned, ORIG_FRICTION, "vanilla keeps the frozen arm (no assignment)");
        }
    }
}
