//! The random-generator wrappers: C-linkage marshalling of the
//! `state.rs` cursors through the `dtmc::random_advance` sequence
//! primitive, the Boom-tier class dispatcher (`P_Random_class`), the
//! dsda codepointer spread formulas (`P_RandomHitscanAngle` /
//! `P_RandomHitscanSlope`, F3-C C3-T3d-A), and the cursor/reset test
//! module.
#![allow(non_snake_case)]

use std::ffi::c_int;

use super::boom::PrClass;

use super::dtmc;

use super::state::{prndindex, rndindex};

use crate::doom::m_fixed::FRACBITS;

use crate::doom::tables::{finetangent, ANG45, ANG90, ANGLETOFINESHIFT};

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
    if crate::doom::compat::queries::boom_rng() { super::boom::draw(class) }
    else { P_Random() }
}

//* --- dsda's codepointer spread formulas (F3-C C3-T3d-A). ---
/// `ANG1` (dsda `tables.h:66`): `ANG45/45`, the fixed-degrees-to-BAM
/// multiplier behind [`fixed_to_angle`].
const ANG1: u32 = ANG45 / 45;

/// `FixedToAngle` (dsda `tables.h:113-117`), the spread helpers' local
/// copy: dsda itself re-implements the tables.h inline helpers inside
/// `m_random.c` (`P_RandomHitscanSlope` is `AngleToSlope` verbatim,
/// `m_random.c:193-199` vs `tables.h:125-133`), so the RNG module
/// carries its own formula pieces rather than reaching into a
/// renderer/enemy module. Same arithmetic as the `p_enemy/mbf21.rs`
/// copy: the multiply wraps in u64 exactly like the reference's
/// `uint64_t` cast, then truncates to the 32-bit `angle_t`.
fn fixed_to_angle(a: c_int) -> u32 { ((a as i64 as u64).wrapping_mul(ANG1 as u64) >> FRACBITS) as u32 }

/// `P_RandomHitscanAngle` (dsda `m_random.c:170-180`; "[XA] Common
/// random formulas used by codepointers"): a random BAM angle in
/// `(-spread, +spread)` from TWO draws of `class` -- the mbf21 attack
/// bodies pass `pr_mbf21` (`p_enemy.c:3345-3347`, `:3383`), whose
/// class lands with this helper's task (F3-C C3-T3d-A). Exact C
/// statement order:
///
/// 1. absolutize the spread (`FixedToAngle` cannot take a negative,
///    `m_random.c:175-177`) -- the reference's `-spread` on `INT_MIN`
///    is C UB there; the wrapping negation keeps every defined input
///    bit-exact (the `p_enemy/mbf21.rs` abs precedent);
/// 2. `spread_bam = FixedToAngle(spread)` in int64 (the u32 BAM
///    zero-extends; a >360-fixed-degree spread wraps in `angle_t`
///    exactly like the reference's cast);
/// 3. `t = P_Random(class)`, THEN the second draw inside the product:
///    `spread_bam * (t - P_Random(class)) / 255` -- int64 arithmetic,
///    C truncation toward zero;
/// 4. cast to `int` -- the `as c_int` truncation is gcc's modulo-2^32
///    cast, so a quotient beyond the int range lands wrapped (pinned
///    by the `boom.rs` crafted-seed test).
///
/// The draws route through [`P_Random_class`]: killough-LCG draws at
/// every Boom-family tier, the vanilla rndtable walk below -- the same
/// tier dispatch every class consumer uses. Nothing in the tree calls
/// this until the C3 spawn/attack pointer batch lands.
pub fn P_RandomHitscanAngle(class: PrClass, spread: c_int) -> c_int
{
    let magnitude = if spread < 0 { spread.wrapping_neg() }
    else { spread };
    let spread_bam = fixed_to_angle(magnitude) as i64;
    let t = P_Random_class(class);

    (spread_bam * (t - P_Random_class(class)) as i64 / 255) as c_int
}

/// `P_RandomHitscanSlope` (dsda `m_random.c:187-200`):
/// [`P_RandomHitscanAngle`]'s output projected through the finetangent
/// table -- the developer annex mandates exactly this approximation for
/// the attack pointers' pitch/spread ("the same approximated slope
/// calculation that Doom's monster aim / autoaim uses (finetangent
/// table) ... rather than calculate true 3D pitch",
/// `developer_spec.md:255/:268/:401/:416`). The clamp arms are dsda's
/// `AngleToSlope` re-inlined (`m_random.c:193-199`, `tables.h:125-133`):
/// above `+ANG90` the first table slot, below `-ANG90` the last,
/// otherwise `finetangent[(ANG90 - angle) >> ANGLETOFINESHIFT]` with
/// the reference's signed-int compares.
pub fn P_RandomHitscanSlope(class: PrClass, spread: c_int) -> c_int
{
    let angle = P_RandomHitscanAngle(class, spread);

    if angle > ANG90 as c_int { finetangent[0] }
    // ! The reference's `-angle` on `INT_MIN` is C UB; the wrapping
    // negation keeps every defined input bit-exact.
    else if angle.wrapping_neg() > ANG90 as c_int { finetangent[4095] }
    else
    {
        // ! LOAD-BEARING: the `-angle == ANG90` boundary IS constructible
        // through [`P_RandomHitscanAngle`] by direct construction -- the
        // BAM wrap of a WAD-authored spread: `fixed_to_angle(754_882_605)`
        // truncates to exactly `0xFF000000` (the staircase point
        // `s*ANG1 = 0x1FFF_0000_0000`), and `0xFF000000 = ANG90*255/64`,
        // so the drawable pair delta `t1 - t2 = -64` yields
        // `angle == -ANG90` exactly (pinned by the `boom.rs` regression
        // test). The index then computes `ANG90 - angle = 2*ANG90`, which
        // overflows the signed int -- dsda's C is UB there (`m_random.c:199`),
        // and under gcc's wrap `INT_MIN >> 19 = -4096` reads ~4096 slots
        // BEFORE the table, not past it. Dehacked spread args are
        // unbounded ints (`developer_spec.md:260/:406`) and WAD input
        // must not panic, so the port saturates to the last slot (the
        // continuity-preserving choice, the C3 guard posture also taken
        // by the `p_enemy/mbf21.rs` `AngleToSlope` port); every in-range
        // index is untouched.
        let index = ((ANG90 as c_int).wrapping_sub(angle) >> ANGLETOFINESHIFT) as usize;

        finetangent[index.min(4095)]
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
    if crate::doom::compat::queries::boom_rng() { super::boom::draw(PrClass::Misc) }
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
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};

    use crate::doom::d_loop::gametic;

    use crate::doom::g_game::{basetic, levelstarttic};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::m_random::boom::reseed;

    use crate::doom::m_random::{
        M_ClearRandom, M_Random, P_Random, P_RandomHitscanAngle, P_RandomHitscanSlope,
        P_Random_class, RNDTABLE, PrClass, prndindex, rndindex,
    };

    use crate::doom::tables::finetangent;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use std::ffi::c_int;

    /// Restores the RNG-adjacent statics the helper tests touch (the
    /// `boom.rs` harness shape): Boom demo latch cleared, live tier
    /// pinned Boom, cursors and the tic triple zeroed -- the insured
    /// shuffle must see a neutral `(gametic - base)` pair. Call under
    /// the engine lock; run `reseed()` after for a known seed state.
    fn reset_rng_state()
    {
        clear_boom_demo_state();
        set_live_complevel(Complevel::Boom);

        unsafe
        {
            prndindex = 0;
            rndindex = 0;
            gametic = 0;
            levelstarttic = 0;
            basetic = 0;
        }
    }

    /// Latches demo options with the given seed / insurance byte.
    fn latch_options(rngseed: u32, demo_insurance: u8)
    {
        latch_boom_demo_state(
            false,
            BoomOptions { rngseed, demo_insurance, ..Default::default() }
        );
    }

    /// Clears the Boom demo latch and restores the Vanilla tier when the
    /// test exits (the `boom.rs` harness's Drop guard).
    struct ClearBoomLatch;

    impl Drop for ClearBoomLatch
    {
        fn drop(&mut self)
        {
            clear_boom_demo_state();
            set_live_complevel(Complevel::Vanilla);
        }
    }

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

    //* --- dsda's codepointer spread formulas (F3-C C3-T3d-A). ---
    /// `P_RandomHitscanAngle` matches dsda's formula
    /// (`m_random.c:170-180`) draw-for-draw and bit-for-bit: the
    /// session runs `pr_mbf21`'s insured stream (seed 1993, neutral
    /// tics), whose first three pairs are hand-computed (205, 71),
    /// (162, 230), (26, 71) -- the `boom.rs` sequence pin's own stream.
    /// 45 fixed degrees absolutize to `spread_bam` = 536870880, so the
    /// three outputs are `536870880*(205-71)/255`, `...(162-230)/255`
    /// and 0 -- including the mirror proof (a NEGATIVE spread takes the
    /// same absolutized `spread_bam`). Every call draws exactly twice
    /// from a non-`pr_misc` class: `rndindex` moves 6, `prndindex` not
    /// at all, even for the zero spread.
    #[test]
    fn hitscan_angle_matches_the_reference_formula()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();
        assert_eq!(P_RandomHitscanAngle(PrClass::Mbf21, 45 * FRACUNIT), 282120384);
        assert_eq!(P_RandomHitscanAngle(PrClass::Mbf21, -45 * FRACUNIT), -143165568);
        assert_eq!(P_RandomHitscanAngle(PrClass::Mbf21, 0), 0);

        let (rnd, prnd) = unsafe { (rndindex, prndindex) };

        assert_eq!(rnd, 6, "two draws per call, six calls' worth");
        assert_eq!(prnd, 0, "non-pr_misc draws never tick prndindex");
    }

    /// The class parameter flows through the tier dispatch: the same
    /// 45-degree spread on `pr_heretic` / `pr_hexen` consumes THOSE
    /// classes' streams (hand-computed pairs (203, 38) and (244, 67)
    /// from the seed-1993 chain) and lands at their own products.
    #[test]
    fn hitscan_angle_draws_the_requested_class()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();
        assert_eq!(P_RandomHitscanAngle(PrClass::Heretic, 45 * FRACUNIT), 347387040);
        assert_eq!(P_RandomHitscanAngle(PrClass::Hexen, 45 * FRACUNIT), 372651552);
    }

    /// `P_RandomHitscanSlope` matches dsda's clamped projection
    /// (`m_random.c:187-200`): the in-range arm indexes
    /// `finetangent[(ANG90 - angle) >> ANGLETOFINESHIFT]` -- the 45
    /// degree pairs land at angles 282120384 / -143165568, indexes
    /// 1509 / 2321; an over-spread positive (spread `1 << 30`, pair
    /// (205, 71), angle 1153552849 > ANG90) clamps to slot 0; an
    /// over-spread negative (spread 350 fixed degrees after two burned
    /// draws, pair (162, 230), angle -1113509973 < -ANG90) clamps to
    /// the last slot.
    #[test]
    fn hitscan_slope_matches_the_reference_clamps()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();
        assert_eq!(P_RandomHitscanSlope(PrClass::Mbf21, 45 * FRACUNIT), finetangent[1509]);
        assert_eq!(P_RandomHitscanSlope(PrClass::Mbf21, -45 * FRACUNIT), finetangent[2321]);

        reset_rng_state();
        latch_options(1993, 2);
        reseed();
        assert_eq!(P_RandomHitscanSlope(PrClass::Mbf21, 1 << 30), finetangent[0]);

        reset_rng_state();
        latch_options(1993, 2);
        reseed();
        P_Random_class(PrClass::Mbf21);
        P_Random_class(PrClass::Mbf21);
        assert_eq!(P_RandomHitscanSlope(PrClass::Mbf21, 350 * FRACUNIT), finetangent[4095]);
    }
}
