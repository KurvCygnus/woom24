//! `P_CreateBlockMap` -- killough's internal blockmap builder, replacing
//! the wad BLOCKMAP lump when it is missing, tiny (`count < 8`) or over
//! the 16-bit expansion limit (`count >= 0x10000`). The reference body is
//! dsda 0.29.4's `p_setup.c:2643-2905` (killough 3/1/98 + jff 10/6/98
//! blockcount/blockdone speedups + jff 10/12/98 `+1` row/col fix), ported
//! statement-for-statement; the rebuilt lump is deterministic from the
//! loaded linedefs, so a rebuilt map replays bit-exactly against the
//! instrumented reference.
//!
//! ## Original Fn Name Mapping
//!
//! | Original (C) | New location | Notes |
//! |--------------|--------------|-------|
//! | `P_CreateBlockMap` | [`create_blockmap`] | whole-body; the `AddBlockLine` helper and the `linelist_t` node stay local |
//! | `AddBlockLine` | [`add_block_line`] | prepend + done-flag dedup, verbatim |
//! | `blkshift`/`blkmask`/`blkmargin` | local consts | `p_setup.c:2578-2580` |
//!
//! ## Arithmetic note
//!
//! The column/row intersection products (`dy * (x - x1)` and
//! `dx * (y - y1)`) run on map-unit coordinates that WAD vertices bound
//! to `+-2^15`, so a product reaches `+-2^31` and overflows the int on
//! extreme-coordinate maps; the reference's gcc build wraps, so the
//! wrapping is explicit (WAD input must not panic).

#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::{c_int, c_void};
use std::ptr;

use crate::doom::m_fixed::FRACBITS;
use crate::doom::z_zone::{PU_LEVEL, Z_Free, Z_Malloc};

use super::globals::{bmapheight, bmaporgx, bmaporgy, bmapwidth, blockmaplump, lines, numlines,
                     numvertexes, vertexes};

/// `blkshift` (`p_setup.c:2578`): cells are 128 map units.
const BLKSHIFT: c_int = 7;
/// `blkmask` (`p_setup.c:2579`): the within-cell position mask.
const BLKMASK: c_int = (1 << BLKSHIFT) - 1;
/// `blkmargin` (`p_setup.c:2580`): the guardband around the map.
const BLKMARGIN: c_int = 0;

/// `linelist_t` (`p_setup.c:2584-2588`): a blocklist node; the list grows
/// backwards (`next` points at the previously added node).
struct linelist_t
{
    num: c_int,
    next: *mut linelist_t,
}

/// `AddBlockLine` (`p_setup.c:2595-2616`): prepend `lineno` to block
/// `blockno`'s list unless the per-line done flag already recorded it.
///
/// # Safety
///
/// `lists`/`count`/`done` must be `NBlocks`-sized live allocations and
/// `blockno` in range; called only from [`create_blockmap`].
unsafe fn add_block_line(lists: *mut *mut linelist_t, count: *mut c_int, done: *mut c_int,
                         blockno: c_int, lineno: c_int)
{
    if *done.add(blockno as usize) != 0
    {
        return;
    }

    let l = Z_Malloc(std::mem::size_of::<linelist_t>() as c_int, PU_LEVEL, ptr::null_mut())
        as *mut linelist_t;
    (*l).num = lineno;
    (*l).next = *lists.add(blockno as usize);
    *lists.add(blockno as usize) = l;
    *count.add(blockno as usize) += 1;
    *done.add(blockno as usize) = 1;
}

/// Zero-initialized `Z_Malloc` (the reference's `Z_Calloc`, `p_setup.c:2689`):
/// the engine's zone allocator has no calloc entry point, so the two
/// blocklist/count arrays are zeroed explicitly -- their contents are
/// behavioral (a list head must start null), unlike the scratch node
/// allocations.
unsafe fn z_calloc(nbytes: c_int) -> *mut c_void
{
    let p = Z_Malloc(nbytes, PU_LEVEL, ptr::null_mut());

    libc::memset(p, 0, nbytes as usize);

    p
}

/// Build the blockmap from the loaded linedefs (`p_setup.c:2643-2905`).
/// Sets `blockmaplump`/`bmaporgx`/`bmaporgy`/`bmapwidth`/`bmapheight` and
/// frees every temporary; the lump layout matches the wad format the
/// iterator consumes (header, per-cell offsets, -1-terminated lists).
///
/// # Safety
///
/// Engine setup state: `vertexes`/`numvertexes`/`lines`/`numlines` must be
/// the freshly loaded map data; called from `load_blockmap` before any
/// blockmap consumer runs.
#[doc(alias = "P_CreateBlockMap")]
#[export_name = "P_CreateBlockMap"]
pub unsafe extern "C" fn create_blockmap()
{

    let mut map_minx = c_int::MAX;
    let mut map_miny = c_int::MAX;
    let mut map_maxx = c_int::MIN;
    let mut map_maxy = c_int::MIN;

    // scan for map limits, which the blockmap must enclose; the 0th-vertex
    // init fixes MBF's limit scan (`p_setup.c:2661-2667`).
    if numvertexes != 0
    {
        map_minx = (*vertexes).x;
        map_maxx = (*vertexes).x;
        map_miny = (*vertexes).y;
        map_maxy = (*vertexes).y;
    }

    for i in 0..numvertexes
    {
        let t = (*vertexes.offset(i as isize)).x;

        // The reference's else-if ladder (`p_setup.c:2671-2678`): a value
        // below `map_minx` cannot also be the max on the same step.
        if t < map_minx
        {
            map_minx = t;
        }
        else if t > map_maxx
        {
            map_maxx = t;
        }

        let t = (*vertexes.offset(i as isize)).y;

        if t < map_miny
        {
            map_miny = t;
        }
        else if t > map_maxy
        {
            map_maxy = t;
        }
    }

    // work in map coords, not fixed_t
    map_minx >>= FRACBITS;
    map_maxx >>= FRACBITS;
    map_miny >>= FRACBITS;
    map_maxy >>= FRACBITS;

    // set up blockmap area to enclose level plus margin; the `+1` is
    // jff 10/12/98's fix for maps exactly one cell wide (`p_setup.c:2685`).
    let xorg = map_minx - BLKMARGIN;
    let yorg = map_miny - BLKMARGIN;
    let ncols = (map_maxx + BLKMARGIN - xorg + 1 + BLKMASK) >> BLKSHIFT;
    let nrows = (map_maxy + BLKMARGIN - yorg + 1 + BLKMASK) >> BLKSHIFT;
    let nblocks = ncols * nrows;

    // the per-cell lists, their counts, and the per-line done flags
    let blocklists = z_calloc(
        (nblocks as usize).checked_mul(std::mem::size_of::<*mut linelist_t>()).unwrap()
            as c_int,
    ) as *mut *mut linelist_t;
    let blockcount = z_calloc((nblocks as usize).checked_mul(std::mem::size_of::<c_int>()).unwrap()
        as c_int) as *mut c_int;
    let blockdone = Z_Malloc(
        (nblocks as usize).checked_mul(std::mem::size_of::<c_int>()).unwrap() as c_int,
        PU_LEVEL,
        ptr::null_mut(),
    ) as *mut c_int;

    // initialize each blocklist, entering the trailing -1 in all blocklists
    for i in 0..nblocks
    {
        let node = Z_Malloc(std::mem::size_of::<linelist_t>() as c_int, PU_LEVEL, ptr::null_mut())
            as *mut linelist_t;

        (*node).num = -1;
        (*node).next = ptr::null_mut();
        *blocklists.add(i as usize) = node;
        *blockcount.add(i as usize) += 1;
    }

    // For each linedef, determine all blockmap blocks it touches and add
    // the linedef number to those blocklists.
    for i in 0..numlines
    {
        let line = lines.offset(i as isize);
        let x1 = (*(*line).v1).x >> FRACBITS;
        let y1 = (*(*line).v1).y >> FRACBITS;
        let x2 = (*(*line).v2).x >> FRACBITS;
        let y2 = (*(*line).v2).y >> FRACBITS;
        let dx = x2 - x1;
        let dy = y2 - y1;
        let vert = (dx == 0) as c_int;
        let horiz = (dy == 0) as c_int;
        let spos = ((dx ^ dy) > 0) as c_int;
        let sneg = ((dx ^ dy) < 0) as c_int;
        let minx = if x1 > x2 { x2 } else { x1 };
        let maxx = if x1 > x2 { x1 } else { x2 };
        let miny = if y1 > y2 { y2 } else { y1 };
        let maxy = if y1 > y2 { y1 } else { y2 };

        // no blocks done for this linedef yet
        libc::memset(blockdone as *mut c_void, 0, nblocks as usize * std::mem::size_of::<c_int>());

        // The line always belongs to the blocks containing its endpoints.
        let mut bx = (x1 - xorg) >> BLKSHIFT;
        let mut by = (y1 - yorg) >> BLKSHIFT;
        add_block_line(blocklists, blockcount, blockdone, by * ncols + bx, i);
        bx = (x2 - xorg) >> BLKSHIFT;
        by = (y2 - yorg) >> BLKSHIFT;
        add_block_line(blocklists, blockcount, blockdone, by * ncols + bx, i);

        // For each column, see where the line along its left edge, which it
        // contains, intersects the linedef; add i to each blocklist hit.
        if vert == 0
        {
            for j in 0..ncols
            {
                // intersection of the linedef with x = xorg+(j<<blkshift):
                // y = dy*(x-x1)/dx + y1
                let x = xorg + (j << BLKSHIFT);
                let y = (dy.wrapping_mul(x - x1)) / dx + y1;
                let yb = (y - yorg) >> BLKSHIFT;
                let yp = (y - yorg) & BLKMASK;

                if yb < 0 || yb > nrows - 1
                {
                    continue;
                }

                if x < minx || x > maxx
                {
                    continue;
                }

                // The cell containing the intersection point is always added.
                add_block_line(blocklists, blockcount, blockdone, ncols * yb + j, i);

                // If the intersection is at a corner it depends on the slope
                // (and whether the line extends past the intersection) which
                // blocks are hit.
                if yp == 0
                {
                    if sneg != 0
                    {
                        //   \ - blocks x,y-, x-,y
                        if yb > 0 && miny < y
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * (yb - 1) + j, i);
                        }
                        if j > 0 && minx < x
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * yb + j - 1, i);
                        }
                    }
                    else if spos != 0
                    {
                        //   / - block x-,y-
                        if yb > 0 && j > 0 && minx < x
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * (yb - 1) + j - 1, i);
                        }
                    }
                    else if horiz != 0
                    {
                        //   - - block x-,y
                        if j > 0 && minx < x
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * yb + j - 1, i);
                        }
                    }
                }
                else if j > 0 && minx < x
                {
                    // not at a corner: x-,y
                    add_block_line(blocklists, blockcount, blockdone, ncols * yb + j - 1, i);
                }
            }
        }

        // For each row, see where the line along its bottom edge, which it
        // contains, intersects the linedef; add i to all the blocklists hit.
        if horiz == 0
        {
            for j in 0..nrows
            {
                // intersection of the linedef with y = yorg+(j<<blkshift):
                // x = dx*(y-y1)/dy + x1
                let y = yorg + (j << BLKSHIFT);
                let x = (dx.wrapping_mul(y - y1)) / dy + x1;
                let xb = (x - xorg) >> BLKSHIFT;
                let xp = (x - xorg) & BLKMASK;

                if xb < 0 || xb > ncols - 1
                {
                    continue;
                }

                if y < miny || y > maxy
                {
                    continue;
                }

                // The cell containing the intersection point is always added.
                add_block_line(blocklists, blockcount, blockdone, ncols * j + xb, i);

                if xp == 0
                {
                    if sneg != 0
                    {
                        //   \ - blocks x,y-, x-,y
                        if j > 0 && miny < y
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * (j - 1) + xb, i);
                        }
                        if xb > 0 && minx < x
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * j + xb - 1, i);
                        }
                    }
                    else if vert != 0
                    {
                        //   | - block x,y-
                        if j > 0 && miny < y
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * (j - 1) + xb, i);
                        }
                    }
                    else if spos != 0
                    {
                        //   / - block x-,y-
                        if xb > 0 && j > 0 && miny < y
                        {
                            add_block_line(blocklists, blockcount, blockdone, ncols * (j - 1) + xb - 1, i);
                        }
                    }
                }
                else if j > 0 && miny < y
                {
                    // not on a corner: x,y-
                    add_block_line(blocklists, blockcount, blockdone, ncols * (j - 1) + xb, i);
                }
            }
        }
    }

    // Add the initial 0 to all blocklists (killough's linedef-0 delimiter)
    // and count the total lump length.
    libc::memset(blockdone as *mut c_void, 0, nblocks as usize * std::mem::size_of::<c_int>());
    let mut linetotal: c_int = 0;
    for i in 0..nblocks
    {
        add_block_line(blocklists, blockcount, blockdone, i, 0);
        linetotal += *blockcount.add(i as usize);
    }

    // Create the blockmap lump: header, then offsets and lists.
    blockmaplump = Z_Malloc(
        (4 + nblocks + linetotal).checked_mul(std::mem::size_of::<c_int>() as c_int).unwrap(),
        PU_LEVEL,
        ptr::null_mut(),
    ) as *mut c_int;

    *blockmaplump.add(0) = xorg << FRACBITS;
    bmaporgx = *blockmaplump.add(0);
    *blockmaplump.add(1) = yorg << FRACBITS;
    bmaporgy = *blockmaplump.add(1);
    *blockmaplump.add(2) = ncols;
    bmapwidth = ncols;
    *blockmaplump.add(3) = nrows;
    bmapheight = nrows;

    // offsets to lists and block lists; each block's offset continues from
    // the previous block's (`p_setup.c:2880-2898`).
    for i in 0..nblocks
    {
        let mut bl = *blocklists.add(i as usize);
        let offs: c_int = if i != 0
        {
            *blockmaplump.add(4 + i as usize - 1) + *blockcount.add(i as usize - 1)
        }
        else
        {
            4 + nblocks
        };
        *blockmaplump.add(4 + i as usize) = offs;

        // add the lines in the block's list to the lump, deleting each node
        let mut offs = offs;
        while !bl.is_null()
        {
            let tmp = (*bl).next;

            *blockmaplump.add(offs as usize) = (*bl).num;
            offs += 1;
            Z_Free(bl as *mut c_void);
            bl = tmp;
        }
    }

    // free all temporary storage
    Z_Free(blocklists as *mut c_void);
    Z_Free(blockcount as *mut c_void);
    Z_Free(blockdone as *mut c_void);
}
