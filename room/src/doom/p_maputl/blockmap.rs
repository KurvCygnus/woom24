//! Blockmap cell iteration: `P_BlockLinesIterator` and
//! `P_BlockThingsIterator` -- bit-exact with the blockmap half of
//! `vendor/doomgeneric/p_maputl.c`.

#![allow(non_snake_case)]

use crate::doom::c_ffi::{line_t, mobj_t};
use std::ffi::{c_int, c_uint};

/// Iterate all linedefs in blockmap cell `(x, y)`, calling `func` for each.
///
/// Returns 1 (true) if `func` returned non-zero for every line, 0 (false) if
/// `func` returned 0 for any line (early-out). Lines marked with the current
/// `validcount` are skipped to avoid processing the same line twice when it
/// spans multiple blockmap cells.
///
/// Out-of-bounds cell coordinates return 1 without calling `func`.
///
/// Matches `P_BlockLinesIterator` in `p_maputl.c`.
///
/// # Safety
/// The global blockmap arrays from `p_setup` must be initialised. `func` must
/// be a valid function pointer; it will be called with non-null `line_t`
/// pointers from the loaded map data.
#[no_mangle]
pub extern "C" fn P_BlockLinesIterator(
    x: c_int,
    y: c_int,
    func: Option<unsafe extern "C" fn(*mut line_t) -> c_uint>
) -> c_uint
{
    unsafe 
    {
        if x <
            0 ||
            y <
            0 ||
            x >=
            crate::doom::p_setup::bmapwidth ||
            y >=
            crate::doom::p_setup::bmapheight { return 1; }

        let offset   = (y * crate::doom::p_setup::bmapwidth + x) as isize;
        let offset   = *crate::doom::p_setup::blockmap.offset(offset) as isize;
        let mut list = crate::doom::p_setup::blockmaplump.offset(offset);

        // killough 1/31/98 (boom p_maputl.c:385-390): the Boom tier skips
        // the leading 0 delimiter; vanilla reads it as linedef 0 once per
        // validcount pass. mbf21 (T8a audit row 9; dsda commit c31040e0,
        // p_maputl.c:520: `(!demo_compatibility && !mbf21) || (mbf21 &&
        // skipblstart)`) skips only when P_VerifyBlockMap found every
        // list headed by the delimiter -- on the btsx e2 map 20 shape a
        // leading 0 is linedef 0 and must be iterated. Boom/Mbf keep the
        // unconditional skip, Vanilla the no-skip (the consult reduces
        // to dsda's predicate at every tier).
        let skip =
            if crate::doom::compat::queries::mbf21_blockmap_skipblstart() { crate::doom::p_setup::skip_blstart }
            else { crate::doom::compat::queries::blockmap_skip() };

        if skip { list = list.offset(1); }

        while *list != -1
        {
            let ld = crate::doom::p_setup::lines.offset(*list as isize);

            if (*ld).validcount == crate::doom::r_main::validcount
            {
                list = list.offset(1);
                continue;
            }

            (*ld).validcount = crate::doom::r_main::validcount;

            if func.unwrap()(ld) == 0 { return 0; }

            list = list.offset(1);
        }

        1
    }
}

/// Iterate all map objects in blockmap cell `(x, y)`, calling `func` for each.
///
/// Returns 1 (true) if `func` returned non-zero for every thing, 0 (false)
/// if `func` returned 0 for any thing (early-out). Out-of-bounds cell
/// coordinates return 1 without calling `func`.
///
/// Matches `P_BlockThingsIterator` in `p_maputl.c`.
///
/// # Safety
/// The global `blocklinks` array from `p_setup` must be initialised. `func`
/// must be a valid function pointer; it will be called with non-null `mobj_t`
/// pointers from the live thing-list.
#[no_mangle]
pub extern "C" fn P_BlockThingsIterator(
    x: c_int,
    y: c_int,
    func: Option<unsafe extern "C" fn(*mut mobj_t) -> c_uint>
) -> c_uint
{
    unsafe 
    {
        if x <
            0 ||
            y <
            0 ||
            x >=
            crate::doom::p_setup::bmapwidth ||
            y >=
            crate::doom::p_setup::bmapheight { return 1; }

        let idx      = (y * crate::doom::p_setup::bmapwidth + x) as isize;
        let mut mobj = *crate::doom::p_setup::blocklinks.offset(idx) as *mut mobj_t;

        while !mobj.is_null()
        {
            if func.unwrap()(mobj) == 0 { return 0; }

            mobj = (*mobj).bnext as *mut mobj_t;
        }

        1
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};

    use crate::doom::p_setup::{bmapheight, bmapwidth, blockmap, blockmaplump, lines};

    use crate::doom::r_main::validcount;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use std::ffi::c_int;

    use std::sync::atomic::{AtomicUsize, Ordering};

    /// killough 1/31/98 (boom p_maputl.c:385-390) at the branch level:
    /// a blockmap cell whose lump list is `[0, 1, -1]` -- the leading 0
    /// delimiter, linedef index 1, terminator. Vanilla reads the
    /// delimiter as linedef 0 and walks BOTH entries; the Boom tier
    /// skips it and walks only linedef 1. The callback counts distinct
    /// visits and always continues.
    #[test]
    fn blockmap_lines_iterator_skips_leading_delimiter_at_boom()
    {
        let _g                          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut line_array: [line_t; 2] = [unsafe { std::mem::zeroed() }; 2];
        let lump: [c_int; 3]            = [0, 1, -1];

        unsafe 
        {
            let lines_before = std::ptr::addr_of!(lines).
                read();
            let bm_before    = std::ptr::addr_of!(blockmap).
                read();
            let bml_before   = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before     = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before     = std::ptr::addr_of!(bmapheight).
                read();
            let vc_before    = std::ptr::addr_of!(validcount).
                read();

            lines = line_array.as_mut_ptr();

            // ! The storage must be a named local: binding the temporary
            // ! array's pointer directly (`blockmap = [0].as_mut_ptr()`)
            // ! leaves a dangling static write -- release codegen may reuse
            // ! the dead slot, feeding the iterator a garbage cell offset
            // ! (observed as phantom visits / access violations once the
            // ! probe code shifted stack layout).
            let bm_storage: [c_int; 1] = [0];

            blockmap =     bm_storage.as_ptr() as *mut c_int;
            blockmaplump = lump.as_ptr() as *mut c_int;
            bmapwidth =    1;
            bmapheight =   1;
            validcount += 1;

            let vc                     = validcount;
            static VISITS: AtomicUsize = AtomicUsize::new(0);

            unsafe extern "C" fn count_visits(_ld: *mut line_t) -> c_uint
            {
                VISITS.fetch_add(1, Ordering::SeqCst);
                1
            }

            // Vanilla: delimiter (as linedef 0) + linedef 1 = 2 visits.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            VISITS.store(0, Ordering::SeqCst);
            assert_eq!(P_BlockLinesIterator(0, 0, Some(count_visits)), 1);
            assert_eq!(VISITS.load(Ordering::SeqCst), 2, "vanilla reads the 0 delimiter as linedef 0");

            // The delimiter visit marked linedef 0 as visited; bump again
            // for the Boom pass so the marked flag cannot suppress it.
            validcount = vc + 1;

            // Boom: the delimiter is skipped = 1 visit.
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            VISITS.store(0, Ordering::SeqCst);
            assert_eq!(P_BlockLinesIterator(0, 0, Some(count_visits)), 1);
            assert_eq!(VISITS.load(Ordering::SeqCst), 1, "boom skips the leading 0 delimiter");

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();

            lines =        lines_before;
            blockmap =     bm_before;
            blockmaplump = bml_before;
            bmapwidth =    w_before;
            bmapheight =   h_before;
            validcount =   vc_before;
        }
    }

    /// The mbf21 skipblstart consult (T8a audit row 9; dsda commit
    /// c31040e0, `p_maputl.c:520`: `(!demo_compatibility && !mbf21) ||
    /// (mbf21 && skipblstart)`), over the btsx e2 map 20 list shape: a
    /// cell whose lump list is `[2, -1]` -- the list legitimately begins
    /// with the REAL linedef 2, no leading 0 delimiter. With
    /// `skip_blstart = false` (as `P_VerifyBlockMap` computes for such a
    /// map) the identical input splits by tier: Vanilla and mbf21
    /// iterate linedef 2; Boom/Mbf's unconditional skip EATS it (the
    /// frozen Boom-tier behavior -- the collision divergence the fix
    /// exists for). The complementary shape pins the delimiter case: a
    /// `[0, 2, -1]` list with `skip_blstart = true` skips the 0 at both
    /// Boom and mbf21.
    #[test]
    fn blockmap_lines_iterator_skipblstart_consult_at_mbf21()
    {
        let _g                          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut line_array: [line_t; 3] = [unsafe { std::mem::zeroed() }; 3];
        let map20_lump: [c_int; 2]      = [2, -1];
        let delimited_lump: [c_int; 3]  = [0, 2, -1];

        unsafe 
        {
            let lines_before = std::ptr::addr_of!(lines).
                read();
            let bm_before    = std::ptr::addr_of!(blockmap).
                read();
            let bml_before   = std::ptr::addr_of!(blockmaplump).
                read();
            let w_before     = std::ptr::addr_of!(bmapwidth).
                read();
            let h_before     = std::ptr::addr_of!(bmapheight).
                read();
            let vc_before    = std::ptr::addr_of!(validcount).
                read();
            let sb_before    = std::ptr::addr_of!(crate::doom::p_setup::skip_blstart).
                read();

            lines = line_array.as_mut_ptr();

            // ! Named local for the same dangling-temporary reason as the
            // ! Boom-delimiter test above.
            let bm_storage: [c_int; 1] = [0];

            blockmap =   bm_storage.as_ptr() as *mut c_int;
            bmapwidth =  1;
            bmapheight = 1;

            static VISITS: AtomicUsize = AtomicUsize::new(0);

            unsafe extern "C" fn count_visits(_ld: *mut line_t) -> c_uint
            {
                VISITS.fetch_add(1, Ordering::SeqCst);
                1
            }

            // The body's static-mut access rides the enclosing unsafe
            // block (a nested closure block would be flagged unused).
            let drive =
                |
                    lump: &[c_int],
                    skipblstart: bool
                | 
                {
                    blockmaplump =                       lump.as_ptr() as *mut c_int;
                    crate::doom::p_setup::skip_blstart = skipblstart;
                    validcount += 1;
                    VISITS.store(0, Ordering::SeqCst);
                    P_BlockLinesIterator(0, 0, Some(count_visits));
                    VISITS.load(Ordering::SeqCst)
                };

            // --- The btsx e2 map 20 shape (no leading delimiter) ---
            // Vanilla: every entry is read -> linedef 2 is visited.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            assert_eq!(drive(&map20_lump, false), 1, "vanilla reads the real leading linedef");

            // Boom/Mbf: the unconditional skip eats linedef 2 -- the
            // frozen Boom-bug shape.
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            assert_eq!(drive(&map20_lump, false), 0, "boom's unconditional skip eats linedef 2");
            set_live_complevel(Complevel::Mbf);
            latch_boom_demo_state(false, Default::default());
            assert_eq!(drive(&map20_lump, false), 0, "mbf keeps the unconditional skip");

            // mbf21: the consult reads skip_blstart = false -> linedef 2
            // is iterated (the btsx e2 map 20 fix).
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            assert_eq!(drive(&map20_lump, false), 1, "mbf21 iterates the real leading linedef");

            // --- The all-delimiter shape (skipblstart = true) ---

            // mbf21 skips the 0 delimiter exactly like Boom: linedef 2
            // only, the leading 0 is NOT read as linedef 0.
            set_live_complevel(Complevel::Boom);
            latch_boom_demo_state(false, Default::default());
            assert_eq!(drive(&delimited_lump, true), 1, "boom skips the delimiter");
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            assert_eq!(drive(&delimited_lump, true), 1, "mbf21 skips the verified delimiter");

            lines =                              lines_before;
            blockmap =                           bm_before;
            blockmaplump =                       bml_before;
            bmapwidth =                          w_before;
            bmapheight =                         h_before;
            validcount =                         vc_before;
            crate::doom::p_setup::skip_blstart = sb_before;
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }
}

/// Iterate the blockmap lines of cell `(x, y)` with the `validcount2`
/// dedup mark (`P_BlockLinesIterator2` in `p_maputl.c`). Used by
/// `P_CreateSecNodeList` so the secnode membership scan cannot be starved
/// by earlier `validcount` marks from movement checks in the same tic.
/// Boom-tier `skip_blstart` behavior matches [`P_BlockLinesIterator`].
///
/// # Safety
/// Global `blockmap`/`lines` must be initialised; `func` must be valid.
#[no_mangle]
pub extern "C" fn P_BlockLinesIterator2(
    x: c_int,
    y: c_int,
    func: Option<unsafe extern "C" fn(*mut line_t) -> c_uint>
) -> c_uint
{
    unsafe 
    {
        if x <
            0 ||
            y <
            0 ||
            x >=
            crate::doom::p_setup::bmapwidth ||
            y >=
            crate::doom::p_setup::bmapheight { return 1; }

        let offset   = (y * crate::doom::p_setup::bmapwidth + x) as isize;
        let offset   = *crate::doom::p_setup::blockmap.offset(offset) as isize;
        let mut list = crate::doom::p_setup::blockmaplump.offset(offset);

        if crate::doom::compat::queries::blockmap_skip() { list = list.offset(1); }

        let vc2 = crate::doom::p_map::secnodes::validcount2;

        while *list != -1
        {
            let ld = crate::doom::p_setup::lines.offset(*list as isize);

            if (*ld).validcount2 == vc2
            {
                list = list.offset(1);
                continue;
            }

            (*ld).validcount2 = vc2;

            if func.unwrap()(ld) == 0 { return 0; }

            list = list.offset(1);
        }

        1
    }
}
