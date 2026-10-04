//! The Boom stair-chain lock (jff 2/26/98, `boom p_floor.c:797-849` /
//! `boom p_genlin.c:728-795`): the `sector_t` `stairlock`/`prevsec`/
//! `nextsec` triple that locks a staircase's sectors against
//! retriggering while the build is still running and releases them
//! from `T_MoveFloor` on completion. `sector_t` stays at its pinned
//! vanilla layout here (the `BoomSectorActive` structural window),
//! so the triple lives in a per-level side-car keyed by sector index
//! (the `p_spec/friction.rs` F3-B item-8 pattern); only generalized
//! stairs ever write it in this tree -- the vanilla `EV_BuildStairs`
//! port predates the lock and stays vanilla-exact.

#![allow(non_snake_case)]

use std::ffi::c_int;
use std::vec::Vec;

//* Lock values are the C's: -2 = the step's thinker is still running,
//* -1 = the step finished (the promoted lock), 0 = unlocked
//* (`boom p_floor.c:796-818`). `prevsec`/`nextsec` are sector indices
//* or -1 at the chain ends (`boom p_genlin.c:729-771`).
#[derive(Clone, Copy)]
struct StairChain
{
    stairlock: c_int,
    prevsec: c_int,
    nextsec: c_int,
}

/// The per-level side-car: sector index -> chain state. Only sectors a
/// generalized stair touched ever get entries; an absent entry IS the
/// C's zeroed `stairlock == 0` / `-1`-free sector. Reset per level from
/// `P_SpawnSpecials` (the friction side-car's reset site).
static mut STAIR_CHAIN: Option<Vec<(usize, StairChain)>> = None;

/// By-value accessor over the `static mut Option<..>` (the friction
/// side-car's pattern): lazily creates the empty table.
fn chain_map() -> &'static mut Vec<(usize, StairChain)>
{
    let slot = unsafe { &mut *std::ptr::addr_of_mut!(STAIR_CHAIN) };
    if slot.is_none() { *slot = Some(Vec::new()); }
    slot.as_mut().unwrap()
}

/// Wipe the chain table (level teardown/spawn: stale sector indices
/// must never leak into the next map's busy gates).
pub fn reset()
{
    unsafe { *std::ptr::addr_of_mut!(STAIR_CHAIN) = None; }
}

/// `sec->stairlock` (`boom p_floor.c:797`): absent means 0 (unlocked).
pub fn stairlock_of(sector_index: usize) -> c_int
{
    chain_map().iter().find(|(i, _)| *i == sector_index).map(|(_, c)| c.stairlock).unwrap_or(0)
}

/// `sec->prevsec` / `sec->nextsec` (`boom p_genlin.c:729-730`): absent
/// means -1 (no chain links).
fn links_of(sector_index: usize) -> (c_int, c_int)
{
    chain_map()
        .iter()
        .find(|(i, _)| *i == sector_index)
        .map(|(_, c)| (c.prevsec, c.nextsec))
        .unwrap_or((-1, -1))
}

/// Lock `sector_index` at -2 with no chain links yet -- the start
/// sector's `sec->stairlock = -2; sec->nextsec = -1; sec->prevsec = -1`
/// (`boom p_genlin.c:728-730`).
pub fn lock_start(sector_index: usize)
{
    upsert(sector_index, StairChain { stairlock: -2, prevsec: -1, nextsec: -1 });
}

/// Link the next step into the chain and lock it -- `sec->nextsec =
/// newsecnum; tsec->prevsec = secnum; tsec->nextsec = -1;
/// tsec->stairlock = -2` (`boom p_genlin.c:769-772`).
pub fn link_step(prev_index: usize, next_index: usize)
{
    let entry = chain_map().iter_mut().find(|(i, _)| *i == prev_index);
    if let Some((_, c)) = entry { c.nextsec = next_index as c_int; }
    upsert(next_index, StairChain { stairlock: -2, prevsec: prev_index as c_int, nextsec: -1 });
}

/// `tsec->stairlock` as the chain walk's busy gate reads it
/// (`boom p_genlin.c:760`).
pub fn step_locked(sector_index: usize) -> bool { stairlock_of(sector_index) != 0 }

fn upsert(sector_index: usize, chain: StairChain)
{
    let map = chain_map();
    match map.iter_mut().find(|(i, _)| *i == sector_index)
    {
        Some((_, c)) => { *c = chain; }
        None => map.push((sector_index, chain)),
    }
}

/// The `T_MoveFloor` completion release walk (`boom p_floor.c:796-818`):
/// promote the finished step's lock to -1, then -- when every step of
/// the chain is done -- clear the whole chain's locks. Runs only for a
/// sector whose lock is -2 (a generalized stair step); vanilla movers
/// never touch the side-car.
///
/// # Safety
///
/// `sector_index` must be a live sector of the current level.
pub unsafe fn release_on_completion(sector_index: usize)
{
    if stairlock_of(sector_index) != -2 { return; }

    let entry = chain_map().iter_mut().find(|(i, _)| *i == sector_index);
    let (mut prev, mut next) = match entry
    {
        Some((_, c)) => { c.stairlock = -1; (c.prevsec, c.nextsec) }
        None => (-1, -1),
    };

    // Search back for a step whose thinker is still running; all done
    // behind means search forward; all done in both directions clears
    // every lock in the chain (`boom p_floor.c:801-816`).
    while prev != -1 && stairlock_of(prev as usize) != -2
    {
        (prev, _) = links_of(prev as usize);
    }
    if prev == -1
    {
        let mut cur = sector_index as c_int;
        while next != -1 && stairlock_of(next as usize) != -2
        {
            cur = next;
            (_, next) = links_of(cur as usize);
        }
        if next == -1
        {
            loop
            {
                set_stairlock(cur as usize, 0);
                let (p, _) = links_of(cur as usize);
                if p == -1 { break; }
                cur = p;
            }
        }
    }
}

fn set_stairlock(sector_index: usize, value: c_int)
{
    // The C walks `sectors[prevsec]` structs; a link pointing at a
    // sector with no side-car entry has stairlock 0 and nothing to
    // clear. Unreachable for chains this module built.
    if let Some((_, c)) = chain_map().iter_mut().find(|(i, _)| *i == sector_index)
    {
        c.stairlock = value;
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    /// The side-car's state machine, pinned against the C's lock values
    /// (`boom p_floor.c:796-818` + `boom p_genlin.c:728-772`): a fresh
    /// table answers unlocked; `lock_start` sets -2 with no links;
    /// `link_step` chains both directions and locks the new step; the
    /// release walk promotes the finished step to -1 and clears the
    /// whole chain only when every step is done.
    #[test]
    fn chain_lock_lifecycle_follows_the_reference_values()
    {
        reset();

        // Fresh: unlocked, no links.
        assert_eq!(stairlock_of(0), 0);
        assert!(!step_locked(0));

        // The start sector locks at -2.
        lock_start(0);
        assert_eq!(stairlock_of(0), -2);
        assert!(step_locked(0));

        // Linking s1 behind s0: both directions wired, s1 locked.
        link_step(0, 1);
        assert_eq!(stairlock_of(1), -2);
        assert_eq!(links_of(0), (-1, 1));
        assert_eq!(links_of(1), (0, -1));

        // s0 finishes while s1 still runs: the lock promotes but the
        // chain stays up.
        unsafe { release_on_completion(0) };
        assert_eq!(stairlock_of(0), -1, "the finished step promotes to -1");
        assert_eq!(stairlock_of(1), -2, "the running step stays locked");

        // s1 finishes: the whole chain clears.
        unsafe { release_on_completion(1) };
        assert_eq!(stairlock_of(0), 0);
        assert_eq!(stairlock_of(1), 0);
        assert!(!step_locked(0) && !step_locked(1));

        reset();
    }
}
