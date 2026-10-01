//! The random-generator wrappers: C-linkage marshalling of the
//! `state.rs` cursors through the `dtmc::random_advance` sequence
//! primitive, the Boom-tier class dispatcher (`P_Random_class`), and the
//! cursor/reset test module.

#![allow(non_snake_case)]

use std::ffi::c_int;

use super::boom::PrClass;
use super::dtmc;
use super::state::{prndindex, rndindex};

/// `int P_Random(void)` -- advance and read the play-simulation
/// random cursor. Returns the next byte from `RNDTABLE` masked to
/// `0..=255`. This is the deterministic generator used by game logic;
/// demos and net-play depend on its exact sequence.
///
/// The VANILLA generator, pinned by the demo goldens: never branch it on
/// the tier -- Boom-class call sites go through [`P_Random_class`], which
/// routes here unchanged while the live tier is Vanilla.
#[no_mangle]
pub extern "C" fn P_Random() -> c_int
{
    let (idx, val) = dtmc::random_advance(unsafe { prndindex });
    unsafe { prndindex = idx; }
    val
}

/// The per-class simulation draw (F2-M3-T2): at the Vanilla tier this IS
/// [`P_Random`] (byte-identical rndtable walk); at the Boom tier the
/// draw comes from the class's killough LCG (`boom::draw`), seeded from
/// the Boom demo's `rngseed` -- the compat query answers the tier, the
/// class enum mirrors `boom m_random.h`'s frozen order. Vanilla keeps the
/// dtmc-pinned path untouched; the whole golden suite is the proof.
pub fn P_Random_class(class: PrClass) -> c_int
{
    if crate::doom::compat::queries::boom_rng()
    {
        super::boom::draw(class)
    }
    else
    {
        P_Random()
    }
}

/// `int M_Random(void)` -- advance and read the game-thinker random
/// cursor. Returns the next byte from `RNDTABLE` masked to `0..=255`.
/// Used for non-simulation effects (e.g. menu animation) so its use
/// does not perturb demo determinism.
///
/// At the Boom tier this is Boom's `M_Random() == P_Random(pr_misc)`
/// mapping (`boom m_random.h:126`): the draw comes from the `pr_misc`
/// LCG and ticks `prndindex` (Boom's index split), not `rndindex`.
#[no_mangle]
pub extern "C" fn M_Random() -> c_int
{
    if crate::doom::compat::queries::boom_rng()
    {
        super::boom::draw(PrClass::Misc)
    }
    else
    {
        let (idx, val) = dtmc::random_advance(unsafe { rndindex });
        unsafe { rndindex = idx; }
        val
    }
}

/// `void M_ClearRandom(void)` -- reset both `rndindex` and
/// `prndindex` to 0 atomically. Called at the start of a new
/// game/demo so the random sequence reproduces.
///
/// The Boom seed chain runs here too (`boom::reseed`,
/// `boom m_random.c:126-133`): Boom's `M_ClearRandom` reseeds every class
/// LCG from `rngseed` on every call, unconditionally -- at the Vanilla
/// tier those seeds are dead state, so the vanilla-observable behavior is
/// exactly the cursor zeroing it always was. The demo-load order
/// guarantees the seed source: `do_play_demo` latches the Boom options
/// (rngseed, demo_insurance) BEFORE `G_InitNew` lands here.
#[no_mangle]
pub extern "C" fn M_ClearRandom()
{
    super::boom::reseed();
    unsafe
    {
        rndindex = 0;
        prndindex = 0;
    }
}

#[cfg(test)]
mod tests
{
    use crate::doom::m_random::{M_ClearRandom, M_Random, P_Random, RNDTABLE, prndindex, rndindex};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use std::ffi::c_int;

    /// Three consecutive `M_Random` calls should return entries 1, 2, 3
    /// of `RNDTABLE` in order (the pre-increment makes index 0 unused).
    #[test]
    fn m_random_walks_the_table()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_ClearRandom();
        assert_eq!(M_Random(), RNDTABLE[1] as c_int);
        assert_eq!(M_Random(), RNDTABLE[2] as c_int);
        assert_eq!(M_Random(), RNDTABLE[3] as c_int);
    }

    /// `M_Random` and `P_Random` each advance their own cursor; the
    /// first call to either after `M_ClearRandom` returns `RNDTABLE[1]`.
    #[test]
    fn p_and_m_independent()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_ClearRandom();
        let a = M_Random();
        let b = P_Random();
        assert_eq!(a, b);
        unsafe
        {
            assert_eq!(rndindex, 1);
            assert_eq!(prndindex, 1);
        }
    }

    /// `M_ClearRandom` must zero `rndindex` even if both cursors have
    /// been advanced by prior calls.
    #[test]
    fn clear_resets_both()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_Random();
        M_Random();
        P_Random();
        M_ClearRandom();
        unsafe { assert_eq!(rndindex, 0); }
    }

    /// Two `P_Random` calls should leave `prndindex` at 2 and return
    /// `RNDTABLE[1]` then `RNDTABLE[2]`.
    #[test]
    fn p_random_increments_prndindex()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_ClearRandom();
        assert_eq!(P_Random(), RNDTABLE[1] as c_int);
        assert_eq!(P_Random(), RNDTABLE[2] as c_int);
        unsafe { assert_eq!(prndindex, 2); }
    }

    /// `M_ClearRandom` must zero `prndindex` (in addition to `rndindex`,
    /// covered by `clear_resets_both`).
    #[test]
    fn clear_also_resets_prndindex()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        P_Random();
        P_Random();
        M_ClearRandom();
        unsafe { assert_eq!(prndindex, 0); }
    }

    /// After exactly 256 calls to M_Random the index wraps back to 0,
    /// so the 257th call returns RNDTABLE[1] -- identical to the first
    /// call.
    #[test]
    fn m_random_wraps_at_256()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_ClearRandom();
        let first = M_Random();
        for _ in 1..256 { M_Random(); }
        // 256 calls done; rndindex = (0 + 256) & 0xFF = 0
        unsafe { assert_eq!(rndindex, 0); }
        // 257th call should match the first (RNDTABLE[1])
        assert_eq!(M_Random(), first);
    }

    /// P_Random and M_Random share the same RNDTABLE but use
    /// independent cursors.
    #[test]
    fn p_and_m_cursors_are_independent()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        M_ClearRandom();
        // advance M five steps
        for _ in 0..5 { M_Random(); }
        // P cursor is still at 0; first P_Random returns RNDTABLE[1]
        assert_eq!(P_Random(), RNDTABLE[1] as c_int);
    }
}
