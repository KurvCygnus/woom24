//! Map-object lifecycle: the per-tic thinker, Nightmare-mode respawn,
//! removal with the deathmatch item-respawn queue (the queue statics
//! live here), and the periodic special-item respawner -- bit-exact
//! with the lifecycle half of `vendor/doomgeneric/p_mobj.c`.

use crate::doom::c_ffi::ITEMQUESIZE;
use crate::doom::g_game::{deathmatch, respawnmonsters};
use crate::doom::i_timer::TICRATE;
use crate::doom::info::{self, *};
use crate::doom::m_fixed::FRACBITS;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_map::P_CheckPosition;
use crate::doom::p_maputl::P_UnsetThingPosition;
use crate::doom::p_telept::{mapthing_t, mobj_t, subsector_t};
use crate::doom::p_tick::{thinker_t, P_RemoveThinker};
use crate::doom::p_tick::leveltime;
use crate::doom::r_main::R_PointInSubsector;
use crate::doom::s_sound::{MobjStub, S_StartSound, S_StopSound};
use crate::doom::sounds::Sfx;
use std::ffi::c_void;
use std::os::raw::c_int;

/// Type alias used for cross-module pointer casts where both sides are
/// `#[repr(C)]`-identical `mobj_t` definitions.
type CffiMobj = crate::doom::c_ffi::mobj_t;

//* Sentinel single source (F10 wave B3a): the freeze-zone duplicate
//* that used to live beside these functions is retired in favor of
//* p_tick's extracted dtmc pair; `is_sentinel` is the only half this
//* module consumes (`sentinel_ac` has no direct caller here).
use crate::doom::p_tick::dtmc::is_sentinel;
use super::consts::{MIF_ARMED, MIF_FALLING, MTF_AMBUSH, ONCEILINGZ, ONFLOORZ};
use super::dtmc::{mapthing_angle_quantize, respawn_queue_step};
use super::movement::{xy_movement, z_movement};
use super::spawn::spawn_mobj;
use super::state::set_mobj_state;

/// Circular queue of map-thing spawn records for items that need to respawn.
///
/// The queue is indexed by `iquehead` (write) and `iquetail` (read), both
/// modulo `ITEMQUESIZE`.
#[no_mangle]
pub static mut itemrespawnque: [mapthing_t; ITEMQUESIZE] = [
    mapthing_t
    {
        x: 0,
        y: 0,
        angle: 0,
        r#type: 0,
        options: 0
    };
    ITEMQUESIZE
];

/// Level-time stamps recording when each item in `itemrespawnque` was removed.
///
/// An item is eligible to respawn once `leveltime - itemrespawntime[iquetail]`
/// exceeds 30 * `TICRATE`.
#[no_mangle]
pub static mut itemrespawntime: [c_int; ITEMQUESIZE]     = [0; ITEMQUESIZE];

/// Write index (head) of the item-respawn circular queue.
#[no_mangle]
pub static mut iquehead: c_int                           = 0;

/// Read index (tail) of the item-respawn circular queue.
#[no_mangle]
pub static mut iquetail: c_int                           = 0;

/// `sentient` (`mbf p_mobj.h:370-371`): whether the thing thinks for
/// itself -- alive and carrying a chase state. The thinker's at-rest arm
/// excludes sentient things from the ledge torque (their movement is the
/// AI's business, not gravity's); `try_move_dropoff`'s bouncer step arm
/// reads it too (dsda `p_map.c:1723`).
pub(crate) fn sentient(mo: &mobj_t) -> bool
{
    // SAFETY: `mo.info` is set to the shared `mobjinfo` table entry at
    // spawn and never reassigned; the reference is always valid.
    mo.health > 0 && unsafe { (*(mo.info as *mut MobjInfo)).seestate != 0 }
}

/// `P_MobjInCompatibleSector`'s mbf21 body (F3-C C3-T6; dsda
/// `p_spec.c:3006-3030`): the KILL_MONSTERS_MASK (0x2000) kill arm.
/// Returns whether the thing was removed by the damage -- the caller's
/// short-circuit. Called only at the mbf21 tier (the query gates the
/// hook, exactly like dsda's `mbf21` guard at `:3008`).
///
/// # Safety
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` linked into a
/// loaded subsector/sector.
unsafe fn mobj_in_kill_monsters_sector(mobj: *mut mobj_t) -> bool
{
    use crate::doom::p_inter::P_DamageMobj;
    use crate::doom::p_spec::consts::KILL_MONSTERS_MASK;

    let sector = (*(*mobj).subsector).sector as *mut crate::doom::c_ffi::sector_t;

    // "grounded, non-float, shootable, non-player" (dsda
    // `p_spec.c:3012-3018`); the mask decode is WAD-authored data.
    if (*sector).special as c_int &
        KILL_MONSTERS_MASK !=
        0 &&
        (*mobj).z ==
        (*mobj).floorz &&
        (*mobj).player.is_null() &&
        (*mobj).flags &
        MF_SHOOTABLE !=
        0 &&
        (*mobj).flags &
        MF_FLOAT ==
        0
        {
            P_DamageMobj(mobj, std::ptr::null_mut(), std::ptr::null_mut(), 10000);

            // "must have been removed" (`:3022`): the death swapped the
            // thinker function away from `P_MobjThinker` -- our sentinel.
            return is_sentinel((*mobj).thinker.function);
        }

    false
}

/// Per-tic thinker for every active map object.
///
/// Runs XY and Z movement, advances the state machine, and initiates
/// Nightmare-mode respawn for eligible dead monsters.  Detects mid-tick
/// removal via the sentinel function pointer.
///
/// ## Technical Details
///
/// The gate ladder is the demo surface: XY movement runs only when
/// momentum or `MF_SKULLFLY` says so, Z movement only when airborne,
/// and after EACH the thinker re-checks `is_sentinel` -- a mid-tic
/// removal (missile explosion, sky hack) must not touch the freed
/// mobj. The state machine decrements `tics` and transitions at zero
/// (zero-tic chains inside [`super::state::set_mobj_state`]); the
/// Nightmare arm runs only for `MF_COUNTKILL` corpses when
/// `respawnmonsters` is set, after `movecount` reaches `12 * TICRATE`,
/// `leveltime & 31 == 0`, and `P_Random() > 4` fails -- draw count and
/// cadence pinned (one draw per eligible corpse-tic, drawn ONLY on
/// tics that pass every earlier gate). The MBF at-rest arm (killough
/// 9/12/98, `mbf p_mobj.c:621-636`, landed F3-B item 2) lives in the
/// Z-movement else: non-sentient things at rest arm and, behind
/// `things_fall_off_ledges()`, take the ledge torque (`P_ApplyTorque`);
/// at every other tier the arm is skipped and the vanilla shape stands.
///
/// ## On Calling
///
/// C ABI thinker callback registered by [`super::spawn::spawn_mobj`]
/// into each mobj's `acp1`; run by `P_RunThinkers`' dispatch. Never
/// call it directly. `mobj` must be a valid, non-null pointer to an
/// `mobj_t` currently linked into the thinker list.
///
/// # Safety
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` that is currently
/// linked into the thinker list.
#[doc(alias = "P_MobjThinker")]
#[export_name = "P_MobjThinker"]
pub unsafe extern "C" fn mobj_thinker(mobj: *mut mobj_t)
{
    {
        let probe = &mut *mobj;

        if probe.mobjtype ==
            77 &&
            probe.x ==
            106478208 &&
            probe.y ==
            -510084480 &&
            crate::doom::d_loop::gametic >=
            800 &&
            crate::doom::d_loop::gametic <=
            804
            {
                eprintln!(
                "ITEMTH g={} z={} floorz={} ceilingz={} mx={} my={} mz={}",
                crate::doom::d_loop::gametic,
                probe.z,
                probe.floorz,
                probe.ceilingz,
                probe.momx,
                probe.momy,
                probe.momz
            );
            }
    }

    let mobj = &mut *mobj;

    if mobj.momx != 0 || mobj.momy != 0 || mobj.flags & MF_SKULLFLY != 0
    {
        xy_movement(mobj as *mut mobj_t);

        if is_sentinel(mobj.thinker.function) { return; }
    }

    if mobj.z != mobj.floorz || mobj.momz != 0
    {
        z_movement(mobj as *mut mobj_t);

        if is_sentinel(mobj.thinker.function) { return; }
    }
    else if crate::doom::compat::queries::things_fall_off_ledges() &&
        mobj.momx ==
        0 &&
        mobj.momy ==
        0 &&
        !sentient(mobj)
        {
            // killough 9/12/98 (mbf p_mobj.c:621-636): non-sentient objects
            // at rest -- arm the thing, then push it off a ledge it hangs
            // over ("slightly push off of ledge if hanging more than halfway
            // off"). The reference folds `!comp[comp_falloff] && demo_version
            // >= 203` into the torque conjunction; the query carries both
            // (gate-C + Mbf tier), so the arm exists only where the query is
            // live and the vanilla thinker shape stands byte-identically
            // everywhere else. At Mbf-with-comp_falloff the reference's else
            // arm only resets torque state that can never be set (comp
            // latches at demo load, so the torque engine is unreachable) and
            // the `MIF_ARMED` write has no stock-MBF consumer (no mines ship;
            // MF_TOUCHY is the DEH window) -- skipping the arm there is
            // observably identical.
            let mobj_ptr = mobj as *mut mobj_t;

            crate::doom::p_enemy::friends::mbf_set_intflags(
                mobj_ptr,
                crate::doom::p_enemy::friends::mbf_intflags(mobj_ptr) | MIF_ARMED
            );

            if mobj.z >
                crate::doom::p_enemy::friends::mbf_dropoffz(mobj_ptr) &&
                mobj.flags &
                MF_NOGRAVITY ==
                0 { crate::doom::p_map::P_ApplyTorque(mobj_ptr as *mut CffiMobj); }
            else
            {
                crate::doom::p_enemy::friends::mbf_set_intflags(
                    mobj_ptr,
                    crate::doom::p_enemy::friends::mbf_intflags(mobj_ptr) & !MIF_FALLING
                );
                crate::doom::p_enemy::friends::mbf_set_gear(mobj_ptr, 0);
            }
        }

    //* mbf21 thing-sector tick (F3-C C3-T6; dsda `p_mobj.c:1426` -- the
    //* `map_format.mobj_in_special_sector` hook sits between the at-rest
    //* torque arm and the state cycle; the doom-format handler is
    //* `P_MobjInCompatibleSector`, `p_spec.c:3006-3030`). A thing standing
    //* on the floor of a sector carrying KILL_MONSTERS_MASK (0x2000) --
    //* grounded (`z == floorz`), non-player, shootable, non-float -- takes
    //* 10000 damage; when that removes it, the thinker returns before the
    //* state cycle (the reference's `return true` short-circuit). Below the
    //* tier the hook is skipped byte-identically (dsda gates the same way).
    if crate::doom::compat::queries::mbf21_sector_specials() &&
        mobj_in_kill_monsters_sector(mobj as *mut mobj_t) { return; }

    if mobj.tics != -1
    {
        mobj.tics -= 1;

        if mobj.tics == 0
        {
            let state_ptr = mobj.state as *mut State;

            set_mobj_state(mobj as *mut mobj_t, (*state_ptr).nextstate);
        }
    }
    else
    {
        if mobj.flags & MF_COUNTKILL == 0 { return; }

        if respawnmonsters == 0 { return; }

        mobj.movecount += 1;

        if mobj.movecount < 12 * TICRATE { return; }

        if leveltime & 31 != 0 { return; }

        if P_Random_class(PrClass::Respawn) > 4 { return; }

        nightmare_respawn(mobj as *mut mobj_t);
    }
}

/// Respawn a Nightmare-mode monster at its original spawn point.
///
/// Checks that the spawn point is unobstructed, spawns teleport fog at the
/// old and new positions, spawns a fresh copy of the monster, and removes the
/// old corpse.
///
/// ## Technical Details
///
/// The spawn order is the demo surface: old-position fog (with its
/// spawn's `lastlook` draw), new-position fog, then the monster copy
/// whose angle is quantized through
/// [`super::dtmc::mapthing_angle_quantize`], `MF_AMBUSH` is re-applied
/// from the spawnpoint options, `reactiontime` is forced to 18, and
/// the old corpse is removed last. The obstructed probe returns
/// WITHOUT spawning anything (retry next gate).
///
/// ## On Calling
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` that has
/// `MF_COUNTKILL` set and whose `spawnpoint` field is valid. Called
/// only from [`mobj_thinker`]'s Nightmare arm.
///
/// # Safety
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` that has
/// `MF_COUNTKILL` set and whose `spawnpoint` field is valid.
#[doc(alias = "P_NightmareRespawn")]
#[export_name = "P_NightmareRespawn"]
pub unsafe extern "C" fn nightmare_respawn(mobj: *mut mobj_t)
{
    let mobj = &mut *mobj;
    let x    = (mobj.spawnpoint.x as c_int) << FRACBITS;
    let y    = (mobj.spawnpoint.y as c_int) << FRACBITS;

    if P_CheckPosition(mobj as *mut _ as *mut CffiMobj, x, y) == 0 { return; }

    let mut mo = spawn_mobj(
        mobj.x,
        mobj.y,
        (*(*mobj.subsector).sector).floorheight,
        MT_TFOG
    );

    S_StartSound(mo as *mut c_void, Sfx::Telept as c_int);

    let ss = R_PointInSubsector(x, y) as *mut subsector_t;

    mo = spawn_mobj(x, y, (*(*ss).sector).floorheight, MT_TFOG);
    S_StartSound(mo as *mut c_void, Sfx::Telept as c_int);

    let mthing = &mobj.spawnpoint;
    let info   = mobj.info as *mut MobjInfo;
    let z      = if (*info).flags & MF_SPAWNCEILING != 0 { ONCEILINGZ }
        else { ONFLOORZ };

    mo =               spawn_mobj(x, y, z, mobj.mobjtype);
    (*mo).spawnpoint = mobj.spawnpoint;
    (*mo).angle =      mapthing_angle_quantize(mthing.angle as u32);

    if mthing.options & MTF_AMBUSH as i16 != 0 { (*mo).flags |= MF_AMBUSH; }

    // killough 11/98 (mbf p_mobj.c:588-589): transfer friendliness from
    // the deceased. MBF-tier only. The reference does NOT rethread here
    // -- the respawned friend stays classified by its spawn-time flags
    // (an MBF quirk: the flag transfer happens after `P_AddThinker`'s
    // `P_UpdateThinker` classification), and the port preserves that.
    if crate::doom::compat::queries::mbf_friends() { (*mo).flags = ((*mo).flags & !MF_FRIEND) | (mobj.flags & MF_FRIEND); }

    (*mo).reactiontime = 18;
    remove_mobj(mobj as *mut mobj_t);
}

/// Unlink `mobj` from the sector/block lists, stop any playing sound, and
/// remove its thinker.
///
/// If the mobj is a collectable special item (not dropped and not an
/// invulnerability sphere / invisibility sphere), its spawn record is pushed
/// onto the item-respawn queue for potential deathmatch respawn.
///
/// ## Technical Details
///
/// The queue push runs FIRST, before the unlink: the spawnpoint copy,
/// the `leveltime` stamp, then the ring step through
/// [`super::dtmc::respawn_queue_step`] -- and when the head catches
/// the tail, the tail is forced forward (the overwrite order). The
/// eligibility gate (`MF_SPECIAL`, not dropped, neither sphere type)
/// decides whether a demo's deathmatch item respawn exists at all.
/// The p_saveg extern declarer links this symbol for the
/// `P_UnArchiveThinkers` first pass (`p_saveg.rs:96`), so the export
/// pin is load-bearing.
///
/// ## On Calling
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` currently
/// linked into the world. Marks the thinker for lazy removal (the
/// sentinel); the caller's subsequent sentinel checks must observe
/// that.
///
/// # Safety
///
/// `mobj` must be a valid, non-null pointer to an `mobj_t` that is currently
/// linked into the world.
#[doc(alias = "P_RemoveMobj")]
#[export_name = "P_RemoveMobj"]
pub unsafe extern "C" fn remove_mobj(mobj: *mut mobj_t)
{
    let mobj = &mut *mobj;

    if mobj.flags &
        MF_SPECIAL !=
        0 &&
        mobj.flags &
        MF_DROPPED ==
        0 &&
        mobj.mobjtype !=
        MT_INV &&
        mobj.mobjtype !=
        MT_INS
        {
            itemrespawnque[iquehead as usize] =  mobj.spawnpoint;
            itemrespawntime[iquehead as usize] = leveltime;
            iquehead =                           respawn_queue_step(iquehead);

            if iquehead == iquetail { iquetail = respawn_queue_step(iquetail); }
        }

    P_UnsetThingPosition(mobj as *mut mobj_t as *mut crate::doom::c_ffi::mobj_t);

    // Delete all nodes on the current sector_list (phares 3/16/98): the
    // removed thing's parked touching list is dead.
    {
        crate::doom::p_map::secnodes::P_DelSeclist(crate::doom::p_map::secnodes::sector_list);
        crate::doom::p_map::secnodes::sector_list = std::ptr::null_mut();
    }

    S_StopSound(mobj as *mut mobj_t as *mut MobjStub);

    // killough 11/98 (mbf p_mobj.c:755-768): remove any references to
    // other mobjs at demo version 203+. The reference routes the writes
    // through `P_SetTarget` (its refcounts defer the free while
    // thinkers still point here); this tree frees eagerly, so the port
    // keeps the NULL writes -- they close the dangling read the eager
    // free would otherwise open. MBF-tier only (old demos leave the
    // fields alone).
    if crate::doom::compat::queries::mbf_friends()
    {
        crate::doom::p_enemy::friends::mbf_set_lastenemy(mobj as *mut mobj_t, std::ptr::null_mut());
        mobj.target = std::ptr::null_mut();
        mobj.tracer = std::ptr::null_mut();
    }

    // F2-M4-T4: the class-thread unlink half of `P_RemoveThinker` (`mbf
    // p_tick.c:165-167`) -- drop the side-car record and leave the
    // friend/enemy threads. Runs before the lazy thinker removal so no
    // walker can reach the dying mobj through its thread.
    crate::doom::p_enemy::friends::mbf_detach_mobj(mobj as *mut mobj_t);

    // F3-B item 8: the friction side-car entry dies with the thing -- a
    // respawned thing reusing the address must not inherit the dead
    // thing's last `T_Friction` assignment.
    crate::doom::p_spec::friction::friction_detach_mobj(mobj as *mut mobj_t);

    P_RemoveThinker(&mut mobj.thinker as *mut thinker_t);
}

/// Respawn the oldest queued special item if deathmatch mode 2 is active and
/// the item has been gone for at least 30 seconds.
///
/// Spawns an item-fog effect at the respawn location, then spawns the item
/// itself and advances the queue tail.
///
/// ## Technical Details
///
/// The gate ladder runs without drawing: `deathmatch == 2`, a
/// non-empty ring, and the `30 * TICRATE` dwell check against the
/// stored stamp. The spawn sequence (item fog, then the item via the
/// doomednum walk) and the tail step through
/// [`super::dtmc::respawn_queue_step`] decide WHICH slot a long
/// deathmatch demo respawns next; the respawned mobj's angle is
/// quantized through [`super::dtmc::mapthing_angle_quantize`].
///
/// ## On Calling
///
/// Must be called only during an active level tick, from the tic
/// dispatcher's pinned slot (`P_UpdateSpecials` ->
/// `P_RespawnSpecials`, p_tick/mod.rs). Draws: the two spawns'
/// `lastlook` draws only.
///
/// # Safety
///
/// Must be called only during an active level tick.
#[doc(alias = "P_RespawnSpecials")]
#[export_name = "P_RespawnSpecials"]
pub unsafe extern "C" fn respawn_specials()
{
    if deathmatch != 2 { return; }

    if iquehead == iquetail { return; }

    if leveltime - itemrespawntime[iquetail as usize] < 30 * TICRATE { return; }

    let mthing = &itemrespawnque[iquetail as usize];
    let x      = (mthing.x as c_int) << FRACBITS;
    let y      = (mthing.y as c_int) << FRACBITS;
    let ss     = R_PointInSubsector(x, y) as *mut subsector_t;
    let mut mo = spawn_mobj(x, y, (*(*ss).sector).floorheight, MT_IFOG);

    S_StartSound(mo as *mut c_void, Sfx::Itmbk as c_int);

    let mut i = 0;

    while i < NUMMOBJTYPES
    {
        if mthing.r#type as c_int == info::mobjinfo[i].doomednum { break; }

        i += 1;
    }

    let z = if info::mobjinfo[i].flags & MF_SPAWNCEILING != 0 { ONCEILINGZ }
        else { ONFLOORZ };

    mo =               spawn_mobj(x, y, z, i as c_int);
    (*mo).spawnpoint = *mthing;
    (*mo).angle =      mapthing_angle_quantize(mthing.angle as u32);

    iquetail = respawn_queue_step(iquetail);
}

#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use crate::doom::c_ffi::ITEMQUESIZE;

    use crate::doom::p_mobj::{itemrespawnque, itemrespawntime, iquehead, iquetail};

    /// Queue statics keep their `#[no_mangle]` data-tier names and
    /// their module-root paths (`p_setup.rs`, `c_tests/p_mobj_c.rs`).
    #[test]
    fn itemrespawntime_length_is_itemquesize()
    {
        unsafe 
        {
            assert_eq!(itemrespawntime.len(), ITEMQUESIZE);
        }
    }

    #[test]
    fn itemrespawnque_length_is_itemquesize()
    {
        unsafe 
        {
            assert_eq!(itemrespawnque.len(), ITEMQUESIZE);
        }
    }

    /// The queue starts empty (head == tail) and the indices are
    /// `c_int`-wide, exactly as the pre-split suite pinned.
    #[test]
    fn itemque_starts_empty()
    {
        unsafe 
        {
            assert_eq!(
                iquehead, iquetail,
                "item queue must be empty (head == tail) at startup"
            );
        }
    }

    #[test]
    fn itemrespawntime_starts_zeroed()
    {
        unsafe 
        {
            for (i, &t) in itemrespawntime.iter().enumerate()
            {
                assert_eq!(t, 0, "itemrespawntime[{i}] should be 0 before level load");
            }
        }
    }

    #[test]
    fn queue_indices_are_c_int_width()
    {
        const _: () = assert!(std::mem::size_of::<c_int>() == 4);

        unsafe 
        {
            let _: c_int = iquehead;
            let _: c_int = iquetail;
        }
    }

    /// The mbf21 KILL_MONSTERS sector tick (F3-C C3-T6; dsda
    /// `p_spec.c:3006-3030`, hooked at `p_mobj.c:1426` between the at-rest
    /// torque arm and the state cycle): a thing standing on the floor of a
    /// sector carrying 0x2000 -- grounded (`z == floorz`), non-player,
    /// shootable, non-float -- takes the 10000 kill tick; floaters,
    /// players, airborne things and 0x1000-only sectors are untouched, and
    /// the hook short-circuits the thinker only when the damage REMOVED
    /// the thing (the sentinel probe). The victim carries 20000 health so
    /// the tick lands without the kill path (the removal's sound stop
    /// needs the audio channel table no test boots). Below the tier the
    /// whole hook is query-gated off (the freeze pin): the vanilla thinker
    /// has no sector hook at all.
    #[test]
    fn kill_monsters_sector_tick_follows_the_tier()
    {
        use crate::doom::c_ffi::{sector_t, subsector_t};

        use crate::doom::compat::complevel::{set_live_complevel, Complevel};
        use crate::doom::compat::demo::clear_boom_demo_state;

        use crate::doom::d_player::PlayerT;

        use crate::doom::info::{MF_FLOAT, MF_SHOOTABLE, MobjInfo};

        use crate::doom::p_telept::mobj_t;

        use super::mobj_in_kill_monsters_sector;

        use super::mobj_thinker;

        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.
            lock().
            unwrap_or_else(|e| e.into_inner());

        set_live_complevel(Complevel::Mbf21);
        clear_boom_demo_state();

        unsafe 
        {
            let mut sec: sector_t    = std::mem::zeroed();
            let mut sub: subsector_t = std::mem::zeroed();

            sub.sector = &mut sec as *mut sector_t as *mut _;

            let mut minfo: MobjInfo     = std::mem::zeroed();
            let mut mo_box: Box<mobj_t> = Box::new(std::mem::zeroed());
            let mo: *mut mobj_t         = &mut *mo_box;

            (*mo).health =                20000;
            (*mo).flags =                 MF_SHOOTABLE;
            (*mo).z =                     0;
            (*mo).floorz =                0;
            (*mo).subsector =             &mut sub as *mut subsector_t as *mut _;
            (*mo).info =                  &mut minfo as *mut MobjInfo as *mut _;
            (*mo).thinker.function.acp1 = 
                Some(
                    core::mem::transmute::<
                        unsafe extern "C" fn(*mut mobj_t),
                        unsafe extern "C" fn(*mut std::ffi::c_void)
                    >(mobj_thinker)
                );

            let mut run              =
                |
                    health: c_int,
                    flags: i64,
                    z: c_int,
                    special: c_int,
                    player: *mut PlayerT
                | -> (c_int, bool) 
                {
                    (*mo).health = health;
                    (*mo).flags =  flags;
                    (*mo).z =      z;
                    (*mo).floorz = 0;
                    sec.special =  special as i16;
                    (*mo).player = player as *mut _;

                    let removed = mobj_in_kill_monsters_sector(mo);

                    ((*mo).health, removed)
                };
            let nobody: *mut PlayerT = std::ptr::null_mut();

            // The qualifying monster: grounded, shootable, non-float.
            let (health, removed) = run(20000, MF_SHOOTABLE, 0, 0x2000, nobody);

            assert_eq!(health, 10000, "the kill tick landed once");
            assert!(!removed, "a surviving thing does not short-circuit the thinker");

            // The exclusions: float, airborne, player-carrying, and a
            // DEATH_MASK-only sector (the kill bit decides, not the tier).
            let (health, _) = run(20000, MF_SHOOTABLE | MF_FLOAT, 0, 0x2000, nobody);

            assert_eq!(health, 20000, "a floater is exempt");

            let (health, _) = run(20000, MF_SHOOTABLE, 16 * 65536, 0x2000, nobody);

            assert_eq!(health, 20000, "an airborne thing is exempt");

            let mut pbox    = std::mem::zeroed::<PlayerT>();
            let (health, _) = run(20000, MF_SHOOTABLE, 0, 0x2000, &mut pbox);

            assert_eq!(health, 20000, "a player thing is exempt");

            let (health, _) = run(20000, MF_SHOOTABLE, 0, 0x1000, nobody);

            assert_eq!(health, 20000, "DEATH_MASK alone does not kill things");

            // The removal short-circuit shape: the reference returns true
            // exactly when the damage swapped the thinker function away --
            // pinned by planting the sentinel behind the tick.
            sec.special = 0x2000;
            debug_assert!(std::ptr::eq((*mo).subsector as *mut subsector_t, &sub));
            debug_assert!(std::ptr::eq(
                (*(*mo).subsector).sector as *mut sector_t,
                &sec
            ));
            (*mo).health = 20000;
            (*mo).flags =  MF_SHOOTABLE;
            (*mo).z =      0;
            (*mo).player = std::ptr::null_mut();
            crate::doom::p_tick::P_RemoveThinker(&mut (*mo).thinker);

            let removed = mobj_in_kill_monsters_sector(mo);

            assert!(removed, "a removed thing short-circuits the thinker");
        }

        // Freeze pin: below the tier the query gate is off -- the vanilla
        // thinker carries no sector hook at all (nothing to drive).
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(!crate::doom::compat::queries::mbf21_sector_specials());
    }
}
