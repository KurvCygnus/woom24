//! The lump loaders: read each BSP/geometry lump of the current map from
//! the WAD into the global map tables. One function per lump, called from
//! `level::setup_level` in a fixed order (the order is the behavior).
//! The missed-backside substitution (`null_sector`) and the thing-filter
//! classification (`dtmc`) are hooked in at their upstream positions.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::ffi::{c_char, c_int, c_short, c_uint, c_ushort, c_void};
use std::ptr;

use crate::doom::c_ffi::{
    line_t, node_t, sector_t, seg_t, side_t, subsector_t, vertex_t, LinedefFlag,
};
use crate::doom::doomstat::gamemode;
use crate::doom::d_mode;
use crate::doom::m_bbox::BBox;
use crate::doom::m_fixed::FRACBITS;
use crate::doom::p_mobj::P_SpawnMapThing;
use crate::doom::r_data::{R_FlatNumForName, R_TextureNumForName};
use crate::doom::violations::{self, VanillaViolation};
use crate::doom::w_wad::{W_CacheLumpNum, W_LumpLength, W_ReadLump, W_ReleaseLumpNum};
use crate::doom::z_zone::{PU_LEVEL, PU_STATIC, Z_Free, Z_Malloc};

use super::create_blockmap::create_blockmap;
use super::dtmc::{is_noncommercial_thing, slopetype_of};
use super::globals::{
    bmapheight, bmaporgx, bmaporgy, bmapwidth, blocklinks, blockmap, blockmaplump, lines, nodes,
    numlines, numnodes, numsectors, numsegs, numsides, numsubsectors, numvertexes, sectors, segs,
    sides, skip_blstart, subsectors, vertexes,
};
use super::null_sector::sector_at_null_address;
use super::structs::{
    maplinedef_t, mapnode_t, mapsector_t, mapseg_t, mapsidedef_t, mapsubsector_t, mapthing_t,
    mapvertex_t,
};

/// Convert a little-endian `i16` from a WAD file to host byte order.
/// On little-endian hosts this is a no-op cast; on big-endian it swaps.
/// The C original is the `SHORT` macro from `i_swap.h`.
#[doc(alias = "SHORT")]
#[inline]
fn le_i16(x: i16) -> i16 { i16::from_le(x) }

/// Load the VERTEXES lump and populate the global `vertexes` array.
///
/// Allocates `numvertexes * sizeof(vertex_t)` bytes at `PU_LEVEL`, reads each
/// on-disk `mapvertex_t` (2 × i16 little-endian), and stores the result as
/// fixed-point (16.16) coordinates by shifting left by `FRACBITS`. The raw
/// lump is released after conversion.
///
/// `lump` must be the lump number of the VERTEXES entry for the current map
/// (typically `lumpnum + MapLump::VERTEXES`).
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadVertexes")]
#[export_name = "P_LoadVertexes"]
pub extern "C" fn load_vertexes(lump: c_int)
{
    unsafe
    {
        numvertexes = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapvertex_t>() as c_int;
        vertexes = Z_Malloc(
            numvertexes * std::mem::size_of::<vertex_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut vertex_t;

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut ml = data as *mut mapvertex_t;
        let mut li = vertexes;

        for _ in 0..numvertexes
        {
            (*li).x = (le_i16((*ml).x) as c_int) << FRACBITS;
            (*li).y = (le_i16((*ml).y) as c_int) << FRACBITS;
            li = li.add(1);
            ml = ml.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the SEGS lump and populate the global `segs` array.
///
/// Allocates `numsegs * sizeof(seg_t)` bytes at `PU_LEVEL` (zero-initialized
/// via zone memory) and fills each entry from the corresponding on-disk
/// `mapseg_t`. Key conversions:
/// - Vertex indices are resolved to pointers into `vertexes`.
/// - `angle` is shifted left 16 to become a full BAM (Binary Angle
///   Measurement) u32 value.
/// - `offset` is shifted left by `FRACBITS` to become fixed-point.
/// - `sidedef` and `frontsector` are resolved from the linedef's `sidenum`
///   array using the seg's side (0 = front, 1 = back).
/// - For two-sided linedefs, `backsector` is resolved from the opposite
///   sidenum; if that sidenum is out of range, `GetSectorAtNullAddress` is
///   used (glass-hack compatibility).
///
/// `lump` must be the lump number of the SEGS entry for the current map.
/// Precondition: `vertexes`, `lines`, and `sides` must already be loaded.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadSegs")]
#[export_name = "P_LoadSegs"]
pub extern "C" fn load_segs(lump: c_int)
{
    unsafe
    {
        numsegs = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapseg_t>() as c_int;
        segs = Z_Malloc(
            numsegs * std::mem::size_of::<seg_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut seg_t;
        // Zeroed by Z_Malloc internally

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut ml = data as *mut mapseg_t;
        let mut li = segs;

        for _ in 0..numsegs
        {
            (*li).v1 = vertexes.offset(le_i16((*ml).v1) as isize);
            (*li).v2 = vertexes.offset(le_i16((*ml).v2) as isize);
            (*li).angle = ((le_i16((*ml).angle) as c_int) << 16) as c_uint;
            (*li).offset = (le_i16((*ml).offset) as c_int) << 16;
            let linedef = le_i16((*ml).linedef) as c_int;
            let ldef = lines.offset(linedef as isize);
            (*li).linedef = ldef;
            let side = le_i16((*ml).side) as c_int;
            (*li).sidedef = sides.offset((*ldef).sidenum[side as usize] as isize);
            (*li).frontsector = (*sides.offset((*ldef).sidenum[side as usize] as isize)).sector;

            if (*ldef).flags & LinedefFlag::TWOSIDED as i16 != 0
            {
                let sidenum = (*ldef).sidenum[side as usize ^ 1];
                if sidenum < 0 || sidenum as c_int >= numsides
                {
                    violations::record(VanillaViolation::MissedBackSideOverrun);
                    (*li).backsector = sector_at_null_address();
                }
                else { (*li).backsector = sides.offset(sidenum as isize).as_ref().unwrap().sector; }
            }
            else { (*li).backsector = ptr::null_mut(); }

            li = li.add(1);
            ml = ml.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the SSECTORS lump and populate the global `subsectors` array.
///
/// Allocates `numsubsectors * sizeof(subsector_t)` bytes at `PU_LEVEL`
/// (zero-initialized) and fills each entry from the corresponding on-disk
/// `mapsubsector_t`. The `numlines` and `firstline` fields (confusingly named
/// in the runtime struct - they actually count/index segs) are byte-swapped
/// from little-endian.
///
/// `lump` must be the lump number of the SSECTORS entry for the current map.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadSubsectors")]
#[export_name = "P_LoadSubsectors"]
pub extern "C" fn load_subsectors(lump: c_int)
{
    unsafe
    {
        numsubsectors =
            W_LumpLength(lump as c_uint) / std::mem::size_of::<mapsubsector_t>() as c_int;
        subsectors = Z_Malloc(
            numsubsectors * std::mem::size_of::<subsector_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut subsector_t;
        // Zeroed by Z_Malloc internally

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut ms = data as *mut mapsubsector_t;
        let mut ss = subsectors;

        for _ in 0..numsubsectors
        {
            (*ss).numlines = le_i16((*ms).numsegs);
            (*ss).firstline = le_i16((*ms).firstseg);
            ss = ss.add(1);
            ms = ms.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the SECTORS lump and populate the global `sectors` array.
///
/// Allocates `numsectors * sizeof(sector_t)` bytes at `PU_LEVEL`
/// (zero-initialized) and fills each entry from the corresponding on-disk
/// `mapsector_t`. Floor and ceiling heights are shifted left by `FRACBITS`
/// to become fixed-point. Flat names are resolved to runtime indices via
/// `R_FlatNumForName`. The `thinglist` field is explicitly cleared to null.
///
/// `lump` must be the lump number of the SECTORS entry for the current map.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadSectors")]
#[export_name = "P_LoadSectors"]
pub extern "C" fn load_sectors(lump: c_int)
{
    unsafe
    {
        numsectors = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapsector_t>() as c_int;
        sectors = Z_Malloc(
            numsectors * std::mem::size_of::<sector_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut sector_t;
        // Zeroed by Z_Malloc internally

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut ms = data as *mut mapsector_t;
        let mut ss = sectors;

        for _ in 0..numsectors
        {
            (*ss).floorheight = (le_i16((*ms).floorheight) as c_int) << FRACBITS;
            (*ss).ceilingheight = (le_i16((*ms).ceilingheight) as c_int) << FRACBITS;
            (*ss).floorpic = R_FlatNumForName((*ms).floorpic.as_ptr() as *mut c_char) as c_short;
            (*ss).ceilingpic =
                R_FlatNumForName((*ms).ceilingpic.as_ptr() as *mut c_char) as c_short;
            (*ss).lightlevel = le_i16((*ms).lightlevel);
            (*ss).special = le_i16((*ms).special);
            (*ss).tag = le_i16((*ms).tag);
            (*ss).thinglist = ptr::null_mut();
            ss = ss.add(1);
            ms = ms.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the NODES lump and populate the global `nodes` array.
///
/// Allocates `numnodes * sizeof(node_t)` bytes at `PU_LEVEL` and fills each
/// entry from the corresponding on-disk `mapnode_t`. Partition-line origin
/// (`x`, `y`) and direction (`dx`, `dy`) are shifted left by `FRACBITS` to
/// become fixed-point. Bounding-box values are similarly shifted. Child
/// indices are stored as `u16`; the high bit (0x8000) indicates a subsector
/// leaf rather than an internal node.
///
/// `lump` must be the lump number of the NODES entry for the current map.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadNodes")]
#[export_name = "P_LoadNodes"]
pub extern "C" fn load_nodes(lump: c_int)
{
    unsafe
    {
        numnodes = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapnode_t>() as c_int;
        nodes = Z_Malloc(
            numnodes * std::mem::size_of::<node_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut node_t;

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut mn = data as *mut mapnode_t;
        let mut no = nodes;

        for _ in 0..numnodes
        {
            (*no).x = (le_i16((*mn).x) as c_int) << FRACBITS;
            (*no).y = (le_i16((*mn).y) as c_int) << FRACBITS;
            (*no).dx = (le_i16((*mn).dx) as c_int) << FRACBITS;
            (*no).dy = (le_i16((*mn).dy) as c_int) << FRACBITS;
            for j in 0..2usize
            {
                (*no).children[j] = le_i16((*mn).children[j] as i16) as c_ushort;
                for k in 0..4usize { (*no).bbox[j][k] = (le_i16((*mn).bbox[j][k]) as c_int) << FRACBITS; }
            }
            no = no.add(1);
            mn = mn.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the THINGS lump and spawn all map objects for the current level.
///
/// Iterates over each on-disk `mapthing_t` in the lump. In non-commercial
/// (shareware/registered) game modes, monster types that only appear in Doom
/// II are skipped; when the first such type is encountered the loop
/// **breaks** immediately (not `continue`), so no subsequent things are
/// processed either - this matches vanilla Doom's behavior and preserves
/// demo-compatible RNG sequencing.
///
/// Each surviving thing is byte-swapped and passed to `P_SpawnMapThing`.
/// `P_SpawnMapThing` handles player starts, deathmatch starts, and all
/// game objects.
///
/// `lump` must be the lump number of the THINGS entry for the current map.
/// Preconditions: `vertexes`, `lines`, `sides`, `sectors`, and `blockmap`
/// must already be loaded; `deathmatch_p` must be reset to the base of
/// `deathmatchstarts`.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadThings")]
#[export_name = "P_LoadThings"]
pub extern "C" fn load_things(lump: c_int)
{
    unsafe
    {
        let data = W_CacheLumpNum(lump, PU_STATIC);
        let numthings = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapthing_t>() as c_int;
        let mut mt = data as *mut mapthing_t;

        for _ in 0..numthings
        {
            let mut spawn = true;

            if gamemode != d_mode::commercial
            {
                let thing_type = le_i16((*mt).r#type);
                if is_noncommercial_thing(thing_type) { spawn = false; }
            }

            if !spawn { break; }

            let mut spawnthing = mapthing_t {
                x: le_i16((*mt).x),
                y: le_i16((*mt).y),
                angle: le_i16((*mt).angle),
                r#type: le_i16((*mt).r#type),
                options: le_i16((*mt).options),
            };
            P_SpawnMapThing(&raw mut spawnthing as *mut crate::doom::p_telept::mapthing_t);
            mt = mt.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the LINEDEFS lump and populate the global `lines` array.
///
/// Allocates `numlines * sizeof(line_t)` bytes at `PU_LEVEL`
/// (zero-initialized) and fills each entry from the corresponding on-disk
/// `maplinedef_t`. Notable steps per linedef:
/// - Vertex pointers are resolved from indices into `vertexes`.
/// - `dx` and `dy` are computed from the vertex coordinates (fixed-point).
/// - `slopetype` is set by `dtmc::slopetype_of` (`ST_VERTICAL`,
///   `ST_HORIZONTAL`, `ST_POSITIVE`, or `ST_NEGATIVE`).
/// - The linedef's axis-aligned bounding box (`bbox[4]`) is computed from the
///   two vertex coordinates.
/// - Front and back sector pointers are resolved from `sidenum` indices; -1
///   means no side (one-sided line), resulting in a null sector pointer.
///
/// `lump` must be the lump number of the LINEDEFS entry for the current map.
/// Preconditions: `vertexes` and `sides` must already be loaded.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadLineDefs")]
#[export_name = "P_LoadLineDefs"]
pub extern "C" fn load_linedefs(lump: c_int)
{
    unsafe
    {
        numlines = W_LumpLength(lump as c_uint) / std::mem::size_of::<maplinedef_t>() as c_int;
        lines = Z_Malloc(
            numlines * std::mem::size_of::<line_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut line_t;
        // Zeroed by Z_Malloc internally

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut mld = data as *mut maplinedef_t;
        let mut ld = lines;

        for _ in 0..numlines
        {
            (*ld).flags = le_i16((*mld).flags);
            //* mbf21 reserved-line filter (F3-C C3-T6; dsda
            //* `p_setup.c:1907-1916` `P_TranslateCompatibleLineFlags`, called
            //* per line from `P_LoadLineDefs` at `:2098`): `filter = (*flags
            //* & ML_RESERVED && comp[comp_reservedlineflag]) ? ML_VANILLA :
            //* ML_MBF21; *flags &= filter`. The mbf21 arm is exact here: a
            //* line carrying the 0x0800 reserved bit under a set
            //* comp_reservedlineflag byte (the tier default, the OPTIONS row)
            //* masks its flags to the vanilla set 0x01ff -- E2M7-era maps
            //* carry ~1000 lines with 0xFE00 garbage in the flag word (dsda
            //* `doomdata.h:166-174`) and must not trip the extended-flag
            //* consumers. The reference's non-mbf21 arm (`flags &= 0x03ff`
            //* unconditionally) strips bits no consumer below mbf21 reads,
            //* so the frozen verbatim loader is observably identical there;
            //* the query itself is mbf21-gated (comp byte 31, default 1).
            if crate::doom::compat::queries::reserved_line_flag()
                && ((*ld).flags as c_int) & (LinedefFlag::RESERVED as c_int) != 0
            {
                (*ld).flags &= LinedefFlag::VANILLA as i16;
            }
            (*ld).special = le_i16((*mld).special);
            (*ld).tag = le_i16((*mld).tag);
            let v1 = vertexes.offset(le_i16((*mld).v1) as isize);
            let v2 = vertexes.offset(le_i16((*mld).v2) as isize);
            (*ld).v1 = v1;
            (*ld).v2 = v2;
            (*ld).dx = (*v2).x - (*v1).x;
            (*ld).dy = (*v2).y - (*v1).y;

            (*ld).slopetype = slopetype_of((*ld).dx, (*ld).dy);

            if (*v1).x < (*v2).x
            {
                (*ld).bbox[BBox::LEFT] = (*v1).x;
                (*ld).bbox[BBox::RIGHT] = (*v2).x;
            }
            else
            {
                (*ld).bbox[BBox::LEFT] = (*v2).x;
                (*ld).bbox[BBox::RIGHT] = (*v1).x;
            }

            if (*v1).y < (*v2).y
            {
                (*ld).bbox[BBox::BOTTOM] = (*v1).y;
                (*ld).bbox[BBox::TOP] = (*v2).y;
            }
            else
            {
                (*ld).bbox[BBox::BOTTOM] = (*v2).y;
                (*ld).bbox[BBox::TOP] = (*v1).y;
            }

            (*ld).sidenum[0] = le_i16((*mld).sidenum[0]);
            (*ld).sidenum[1] = le_i16((*mld).sidenum[1]);

            if (*ld).sidenum[0] != -1
            {
                (*ld).frontsector = sides
                    .offset((*ld).sidenum[0] as isize)
                    .as_ref()
                    .unwrap()
                    .sector as *mut c_void;
            }
            else { (*ld).frontsector = ptr::null_mut(); }

            if (*ld).sidenum[1] != -1
            {
                (*ld).backsector = sides
                    .offset((*ld).sidenum[1] as isize)
                    .as_ref()
                    .unwrap()
                    .sector as *mut c_void;
            }
            else { (*ld).backsector = ptr::null_mut(); }

            ld = ld.add(1);
            mld = mld.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Load the SIDEDEFS lump and populate the global `sides` array.
///
/// Allocates `numsides * sizeof(side_t)` bytes at `PU_LEVEL`
/// (zero-initialized) and fills each entry from the corresponding on-disk
/// `mapsidedef_t`. Texture offsets are shifted left by `FRACBITS` to become
/// fixed-point. Texture names (8-byte null-padded ASCII) are resolved to
/// runtime indices via `R_TextureNumForName`. The `sector` pointer is
/// resolved from the on-disk sector index into the `sectors` array.
///
/// `lump` must be the lump number of the SIDEDEFS entry for the current map.
/// Precondition: `sectors` must already be loaded.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadSideDefs")]
#[export_name = "P_LoadSideDefs"]
pub extern "C" fn load_sidedefs(lump: c_int)
{
    unsafe
    {
        numsides = W_LumpLength(lump as c_uint) / std::mem::size_of::<mapsidedef_t>() as c_int;
        sides = Z_Malloc(
            numsides * std::mem::size_of::<side_t>() as c_int,
            PU_LEVEL,
            ptr::null_mut(),
        ) as *mut side_t;
        // Zeroed by Z_Malloc internally

        let data = W_CacheLumpNum(lump, PU_STATIC);
        let mut msd = data as *mut mapsidedef_t;
        let mut sd = sides;

        for _ in 0..numsides
        {
            (*sd).textureoffset = (le_i16((*msd).textureoffset) as c_int) << FRACBITS;
            (*sd).rowoffset = (le_i16((*msd).rowoffset) as c_int) << FRACBITS;
            (*sd).toptexture =
                R_TextureNumForName((*msd).toptexture.as_ptr() as *mut c_char) as c_short;
            (*sd).bottomtexture =
                R_TextureNumForName((*msd).bottomtexture.as_ptr() as *mut c_char) as c_short;
            (*sd).midtexture =
                R_TextureNumForName((*msd).midtexture.as_ptr() as *mut c_char) as c_short;
            (*sd).sector = sectors.offset(le_i16((*msd).sector) as isize);
            sd = sd.add(1);
            msd = msd.add(1);
        }

        W_ReleaseLumpNum(lump);
    }
}

/// Verify the loaded blockmap's structure and compute [`skip_blstart`]
/// (haleyjd 03/04/10; dsda `p_setup.c:2917-2984`, the validator behind
/// the btsx e2 map 20 fix, dsda commit `c31040e0`).
///
/// For every cell the validator bounds-checks the block offset and the
/// list offset, requires a `-1` terminator inside the lump, and rejects
/// out-of-range linedef indices. `skip_blstart` ends true only when
/// EVERY block list begins with a `0` entry: then that 0 is really the
/// leading delimiter and the Boom-tier skip is structure-safe; on maps
/// like btsx e2 map 20 a list legitimately begins with a real line
/// index and skipping would eat a linedef. Validation is
/// behavior-neutral: it computes the flag and reports errors. dsda runs
/// it at EVERY complevel (no tier gate on the validator; only the
/// `skipblstart` consumption is mbf21-shaped), and on failure only logs
/// and keeps the loaded blockmap -- dsda's log suggests its `-blockmap`
/// rebuild switch, which has no counterpart on this tree, so that line
/// is not reproduced.
#[doc(alias = "P_VerifyBlockMap")]
fn verify_blockmap(count: c_int) -> bool
{
    unsafe
    {
        skip_blstart = true;

        for y in 0..bmapheight
        {
            for x in 0..bmapwidth
            {
                let cell = y * bmapwidth + x;

                // check that block offset is in bounds
                if cell + 4 >= count
                {
                    eprintln!("P_VerifyBlockMap: block offset overflow");
                    return false;
                }
                let offset = *blockmaplump.add((cell + 4) as usize);

                // check that list offset is in bounds
                if offset < 4 || offset >= count
                {
                    eprintln!("P_VerifyBlockMap: list offset overflow");
                    return false;
                }

                if *blockmaplump.offset(offset as isize) != 0
                {
                    skip_blstart = false;
                }

                // scan forward for a -1 terminator before the lump end
                let mut t = offset;
                loop
                {
                    if t >= count
                    {
                        eprintln!("P_VerifyBlockMap: open blocklist");
                        return false;
                    }
                    if *blockmaplump.offset(t as isize) == -1
                    {
                        break;
                    }
                    t += 1;
                }

                // scan the list for out-of-range linedef indices
                t = offset;
                while *blockmaplump.offset(t as isize) != -1
                {
                    let idx = *blockmaplump.offset(t as isize) as c_int;
                    if idx < 0 || idx >= numlines
                    {
                        eprintln!("P_VerifyBlockMap: index >= numlines");
                        return false;
                    }
                    t += 1;
                }
            }
        }
        true
    }
}

/// Load the BLOCKMAP lump and initialize the blockmap collision grid.
///
/// The blockmap is a WAD-stored acceleration structure dividing the map into
/// 128-unit cells. Each cell contains a -1-terminated list of linedefs that
/// pass through it, enabling fast broad-phase collision detection.
///
/// Loading steps (dsda `p_setup.c:2981-3071`):
/// 1. A missing, tiny (`count < 8`) or over-limit (`count >= 0x10000`) lump
///    is REBUILT from the loaded linedefs (`P_CreateBlockMap`, killough
///    3/1/98) -- Lunatic's MAP03 (a 135,136-byte lump) takes this arm.
/// 2. Otherwise the wad blockmap is expanded into the internal int lump
///    (killough 3/1/98, dsda `p_setup.c:3004-3012`): the origins stay
///    signed, the width/height read unsigned, and every offset except the
///    -1 terminator is zero-extended, so the full unsigned 16-bit offset
///    range addresses the lump -- the vanilla signed-short read is
///    subsumed for every lump whose offsets it could address. The
///    structure is then verified (haleyjd 03/04/10), which also computes
///    the mbf21 `skip_blstart` consult; on failure the validator only
///    logs and keeps the lump.
/// 3. `blockmap = blockmaplump + 4`; the `blocklinks` thing-chain array is
///    zero-filled (`bmapwidth * bmapheight` pointer-sized entries).
///
/// `lump` must be the lump number of the BLOCKMAP entry for the current map.
/// C callers: `P_SetupLevel` (this file).
#[doc(alias = "P_LoadBlockMap")]
#[export_name = "P_LoadBlockMap"]
/// killough 3/1/98 (dsda `p_setup.c:3004-3012`): expand a wad blockmap
/// into the internal int lump. The header origin stays signed; the
/// dimensions and every cell offset except the -1 delimiter are
/// zero-extended (the offsets are unsigned 16-bit map quantities, and a
/// plain sign extension sends offsets above 32767 negative -- the
/// luall-1917 tic-9766 misaligned-pointer crash).
fn expand_blockmap(wad: &[i16]) -> Vec<c_int>
{
    let count = wad.len();
    let mut lump = vec![0 as c_int; count];

    lump[0] = wad[0] as c_int;
    lump[1] = wad[1] as c_int;
    lump[2] = (wad[2] as c_int) & 0xffff;
    lump[3] = (wad[3] as c_int) & 0xffff;

    for i in 4..count
    {
        let t = wad[i];
        lump[i] = if t == -1 { -1 } else { (t as c_int) & 0xffff };
    }

    lump
}

pub extern "C" fn load_blockmap(lump: c_int)
{
    unsafe
    {
        let lumplen = W_LumpLength(lump as c_uint);
        let count = lumplen / 2;

        // killough 3/1/98 (dsda p_setup.c:2983-2989): a missing, tiny, or
        // over-limit lump is rebuilt from the linedefs instead of loaded.
        // (dsda additionally rebuilds on its `-blockmap` switch, which this
        // tree does not expose.)
        // ! The C form is `count < 8 || count >= 0x10000`; written as the
        // ! equivalent range check to keep clippy silent.
        if !(8..0x10000).contains(&count)
        {
            create_blockmap();
        }
        else
        {
            let wadlump = Z_Malloc(lumplen, PU_LEVEL, ptr::null_mut()) as *mut c_short;
            W_ReadLump(lump as c_uint, wadlump as *mut c_void);

            let wad = std::slice::from_raw_parts(wadlump, count as usize);
            let expanded = expand_blockmap(wad);

            blockmaplump = Z_Malloc(count * std::mem::size_of::<c_int>() as c_int, PU_LEVEL,
                                    ptr::null_mut()) as *mut c_int;
            std::ptr::copy_nonoverlapping(expanded.as_ptr(), blockmaplump, count as usize);

            Z_Free(wadlump as *mut c_void);

            bmaporgx = *blockmaplump.add(0) << FRACBITS;
            bmaporgy = *blockmaplump.add(1) << FRACBITS;
            bmapwidth = *blockmaplump.add(2);
            bmapheight = *blockmaplump.add(3);

            // haleyjd 03/04/10 (dsda p_setup.c:2946-2955): check for blockmap
            // problems and compute `skip_blstart` for the mbf21 blocklist
            // skip (T8a audit row 9). Unconditional, exactly as dsda: the
            // pass only computes the flag and logs; it never rebuilds or
            // rejects the lump.
            if !verify_blockmap(count)
            {
                eprintln!("P_LoadBlockMap: erroneous BLOCKMAP lump may cause crashes.");
            }
        }

        blockmap = blockmaplump.add(4);

        let bcount = std::mem::size_of::<*mut c_void>() * bmapwidth as usize * bmapheight as usize;
        blocklinks = Z_Malloc(bcount as c_int, PU_LEVEL, ptr::null_mut()) as *mut *mut c_void;
        libc::memset(blocklinks as *mut c_void, 0, bcount);
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::c_int;

    use crate::doom::p_setup::dtmc::is_noncommercial_thing;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::{bmapheight, bmapwidth, blockmaplump, numlines, verify_blockmap};

    /// Install a hand-built blockmap lump under the engine-statics lock
    /// and run the verifier, returning `(verdict, skip_blstart)`.
    ///
    /// `lump` is the expanded int array INCLUDING the 4-int header
    /// `[orgx, orgy, width, height]`; `nlines` is the linedef count the
    /// index-range check measures against.
    fn run_verify(lump: &[c_int], nlines: c_int) -> (bool, bool)
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let bml_before = std::ptr::addr_of!(blockmaplump).read();
            let w_before = std::ptr::addr_of!(bmapwidth).read();
            let h_before = std::ptr::addr_of!(bmapheight).read();
            let nl_before = std::ptr::addr_of!(numlines).read();
            // A stale `true` from a previous level would mask the
            // recomputation, so the pre-state is deliberately the
            // opposite of what each case must produce.
            crate::doom::p_setup::skip_blstart = false;

            blockmaplump = lump.as_ptr() as *mut c_int;
            bmapwidth = lump[2] as c_int;
            bmapheight = lump[3] as c_int;
            numlines = nlines;

            let verdict = verify_blockmap(lump.len() as c_int);
            let skipblstart = crate::doom::p_setup::skip_blstart;

            blockmaplump = bml_before;
            bmapwidth = w_before;
            bmapheight = h_before;
            numlines = nl_before;
            crate::doom::p_setup::skip_blstart = true;

            (verdict, skipblstart)
        }
    }

    // -----------------------------------------------------------------------
    // Regression: P_LoadThings break-on-non-commercial-monster
    // -----------------------------------------------------------------------

    /// Simulates the `load_things` thing-filter loop in pure Rust.
    /// Returns the number of things that would actually be spawned.
    ///
    /// In shareware/non-commercial mode the loop must **break** (not continue)
    /// when it hits the first non-commercial monster type.  Using `continue`
    /// instead causes every subsequent thing to also be processed, which
    /// changes the RNG call sequence and breaks demo determinism.
    ///
    /// The type set itself is the extracted `dtmc::is_noncommercial_thing`
    /// (the filter is the real one; the break-at-call-site semantics is what
    /// this mirror pins).
    fn count_spawnable_things(things: &[i16], commercial: bool) -> usize
    {
        let mut count = 0;
        for &thing_type in things
        {
            let mut spawn = true;
            if !commercial { if is_noncommercial_thing(thing_type) { spawn = false; } }
            if !spawn
            {
                break; // MUST break -- was `continue` in the buggy port
            }
            count += 1;
        }
        count
    }

    /// In commercial mode every thing is spawned regardless of type.
    #[test]
    fn p_load_things_commercial_spawns_all()
    {
        // Types: player start, imp, Archvile(64), cacodemon, Revenant(66)
        let things: [i16; 5] = [1, 3001, 64, 3003, 66];
        assert_eq!(count_spawnable_things(&things, true), 5);
    }

    /// In shareware mode the loop stops at the first non-commercial monster.
    /// Things after it must NOT be spawned (regression: was `continue`).
    #[test]
    fn p_load_things_shareware_breaks_at_non_commercial()
    {
        // Types: player start, imp, Archvile(64), cacodemon, Revenant(66)
        // Archvile is non-commercial → loop breaks, only 2 things spawned.
        let things: [i16; 5] = [1, 3001, 64, 3003, 66];
        assert_eq!(count_spawnable_things(&things, false), 2);
    }

    /// Non-commercial monster at the very start → zero things spawned.
    #[test]
    fn p_load_things_shareware_first_thing_non_commercial()
    {
        let things: [i16; 3] = [64, 1, 3001]; // Archvile first
        assert_eq!(count_spawnable_things(&things, false), 0);
    }

    /// No non-commercial monsters → all things spawned in shareware mode.
    #[test]
    fn p_load_things_shareware_no_non_commercial_spawns_all()
    {
        let things: [i16; 4] = [1, 3001, 3003, 3004]; // all shareware types
        assert_eq!(count_spawnable_things(&things, false), 4);
    }

    /// Non-commercial monster at the very end → everything before spawns.
    #[test]
    fn p_load_things_shareware_non_commercial_at_end()
    {
        let things: [i16; 5] = [1, 3001, 3003, 3004, 88]; // Boss Brain last
        assert_eq!(count_spawnable_things(&things, false), 4);
    }

    /// The mbf21 reserved-line filter (F3-C C3-T6; dsda
    /// `p_setup.c:1907-1916`, applied per line from `P_LoadLineDefs` at
    /// `:2098`): a line carrying the 0x0800 reserved bit under a set
    /// comp_reservedlineflag byte has its flags masked to the vanilla set
    /// (`flags &= ML_VANILLA`) -- the E2M7 garbage-flag maps. Drives the
    /// real `load_linedefs` over a synthetic LINEDEFS lump (two lines:
    /// 0x0801 and 0x2801). At mbf21 with the comp byte 1 both masked to
    /// 0x0001; with the byte 0 and below the tier the flags stay verbatim
    /// (the frozen loader; the reference's non-mbf21 `flags &= 0x03ff`
    /// strips bits no consumer below mbf21 reads -- the query doc).
    #[test]
    fn reserved_line_flag_filters_extended_flags_at_setup()
    {
        use std::ffi::c_int;

        use crate::doom::compat::complevel::{set_live_complevel, Complevel};
        use crate::doom::compat::demo::clear_boom_demo_state;
        use crate::doom::compat::demo::{latch_mbf_demo_state, MbfDemoState};
        use crate::doom::c_ffi::LinedefFlag;
        use crate::doom::p_setup::{lines, numlines, vertexes};
        use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
        use crate::doom::w_wad::test_support::{make_lump, mapped_wad, WAD_LOCK, WadTestScope};

        use super::load_linedefs;
        use crate::doom::w_wad::lumpinfo_t;
        use crate::doom::z_zone::Z_Init;

        let _wad = WAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe
        {
            // Two 14-byte little-endian maplinedef_t rows: v1, v2, flags,
            // special, tag, sidenum[2]. Both one-sided (sidenum -1) so the
            // sector resolve stays a null; vertices 0/1 shared.
            let mut lump_data: Vec<u8> = Vec::new();
            let push_line = |data: &mut Vec<u8>, flags: i16|
            {
                data.extend_from_slice(&0u16.to_le_bytes());
                data.extend_from_slice(&1u16.to_le_bytes());
                data.extend_from_slice(&(flags as u16).to_le_bytes());
                data.extend_from_slice(&0u16.to_le_bytes()); // special
                data.extend_from_slice(&0u16.to_le_bytes()); // tag
                data.extend_from_slice(&(-1i16).to_le_bytes());
                data.extend_from_slice(&(-1i16).to_le_bytes());
            };
            push_line(&mut lump_data, 0x0801); // RESERVED | BLOCKING
            push_line(&mut lump_data, 0x2801); // RESERVED | BLOCKPLAYERS | BLOCKING

            // A two-vertex store for the v1/v2 resolves.
            let mut vertex_box: Box<[crate::doom::c_ffi::vertex_t; 2]> =
                Box::new(std::mem::zeroed::<[crate::doom::c_ffi::vertex_t; 2]>());
            vertex_box[1].x = 64 * 65536;
            let vertexes_before = std::ptr::addr_of!(vertexes).read();
            vertexes = vertex_box.as_mut_ptr();

            // The synthetic lump: a mapped wad whose mapped pointer IS the
            // data (position 0), so W_CacheLumpNum reads straight from it.
            let wad = mapped_wad();
            let wad: *mut crate::doom::w_file::wad_file_t =
                Box::into_raw(Box::new(wad));
            (*wad).mapped = lump_data.as_mut_ptr();
            (*wad).length = lump_data.len() as u32;
            let mut lumps: [lumpinfo_t; 1] = [make_lump(b"LINEDEFS", wad)];
            lumps[0].position = 0;
            lumps[0].size = lump_data.len() as c_int;
            let _scope = WadTestScope::install(lumps.as_mut_ptr(), 1);

            Z_Init();
            crate::doom::p_tick::P_InitThinkers();

            let lines_before = std::ptr::addr_of!(lines).read();
            let numlines_before = numlines;

            let run = || -> (i16, i16)
            {
                load_linedefs(0);
                let f0 = (*lines.offset(0)).flags;
                let f1 = (*lines.offset(1)).flags;
                (f0, f1)
            };

            // mbf21, the DEFAULT comp row (reservedlineflag = 1): both
            // masked to the vanilla flag set.
            set_live_complevel(Complevel::Mbf21);
            let mut state = MbfDemoState::default();
            state.comp[31] = 1;
            latch_mbf_demo_state(state);
            let (f0, f1) = run();
            assert_eq!(
                f0,
                ((LinedefFlag::BLOCKING as i16 | LinedefFlag::RESERVED as i16)
                    & LinedefFlag::VANILLA as i16),
                "the 0x0801 line masked to the vanilla set"
            );
            assert_eq!(f0, 0x0001);
            assert_eq!(f1, 0x0001, "the 0x2801 line masked likewise");

            // The comp byte OFF: the flags stay verbatim (0x0800 means
            // nothing -- the developer-spec "When off" row).
            let mut off = MbfDemoState::default();
            off.comp[31] = 0;
            latch_mbf_demo_state(off);
            let (f0, f1) = run();
            assert_eq!(f0, 0x0801, "comp_reservedlineflag = 0 keeps the flags");
            assert_eq!(f1, 0x2801);

            // Freeze pins: below the tier the loader is byte-frozen (the
            // verbatim read -- the reference's unconditional 0x03ff mask
            // strips bits nothing consumes there).
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            let (f0, f1) = run();
            assert_eq!(f0, 0x0801, "vanilla: the loader is verbatim");
            assert_eq!(f1, 0x2801);
            set_live_complevel(Complevel::Mbf);
            clear_boom_demo_state();
            let (f0, _) = run();
            assert_eq!(f0, 0x0801, "mbf: the loader is verbatim");

            lines = lines_before;
            numlines = numlines_before;
            std::ptr::addr_of_mut!(vertexes).write(vertexes_before);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The `P_VerifyBlockMap` port (T8a audit row 9; dsda
    /// `p_setup.c:2917-2984`): the accept/reject matrix and the
    /// `skip_blstart` computation, over hand-built lumps.
    ///
    /// Lump layout: `[orgx, orgy, width, height]` header, then the
    /// per-cell offset(s), then the lists. `numlines` = 2 in every case
    /// (linedefs 0 and 1 exist).
    #[test]
    fn verify_blockmap_matrix()
    {
        // Well-formed, all lists delimiter-headed: list `[0, 1, -1]` at
        // offset 5. Accepts; every list starts with 0 -> skip_blstart
        // true (the mbf21 skip is structure-safe).
        let delimited: [c_int; 8] = [0, 0, 1, 1, 5, 0, 1, -1];
        assert_eq!(run_verify(&delimited, 2), (true, true), "the delimiter-headed map verifies");

        // The btsx e2 map 20 shape: the list legitimately begins with a
        // REAL linedef index (`[1, ...]`, no leading 0). Still ACCEPTS --
        // the structure is valid -- but skip_blstart goes false: mbf21
        // must iterate the leading linedef, Boom's unconditional skip
        // would eat it.
        let map20: [c_int; 7] = [0, 0, 1, 1, 5, 1, -1];
        assert_eq!(
            run_verify(&map20, 2),
            (true, false),
            "the map20 shape verifies but must not skip"
        );

        // Open blocklist: no -1 terminator before the lump end.
        let open_list: [c_int; 6] = [0, 0, 1, 1, 5, 2];
        assert_eq!(run_verify(&open_list, 2), (false, false), "an open list is rejected");

        // List offset overflow: the cell offset points past the lump.
        // (The reject fires before any list-head read, so the flag holds
        // the validator's entry `true` -- dsda's exact entry/reset shape;
        // the flag is only consumed after a full verify.)
        let bad_offset: [c_int; 6] = [0, 0, 1, 1, 99, -1];
        assert_eq!(run_verify(&bad_offset, 2), (false, true), "an OOB list offset is rejected");

        // Out-of-range linedef index in a structurally sane list. (The
        // 0 head read leaves the flag at the validator's entry `true`
        // when the index scan rejects -- the same entry-true shape as
        // the overflow reject above; the flag is only consumed after a
        // full verify.)
        let bad_index: [c_int; 8] = [0, 0, 1, 1, 5, 0, 7, -1];
        assert_eq!(
            run_verify(&bad_index, 2),
            (false, true),
            "a linedef index >= numlines is rejected"
        );

        // A 2x1 grid with distinct per-cell lists, one delimiter-headed
        // and one starting with a real index: still accepts, but
        // skip_blstart stays false (ALL lists must start with 0 for the
        // skip).
        let mixed: [c_int; 11] = [0, 0, 2, 1, 6, 9, 0, 1, -1, 1, -1];
        assert_eq!(
            run_verify(&mixed, 2),
            (true, false),
            "one non-delimiter list head forces skip_blstart false"
        );
    }

    /// The killough 3/1/98 expansion (dsda `p_setup.c:3004-3012`): the
    /// header origin stays signed, the dimensions and cell offsets are
    /// ZERO-extended, only the -1 delimiter survives as negative. The
    /// sign-extension regression is the luall-1917 tic-9766 crash: an
    /// offset of 0xFFFE read through i16 becomes -2, and the negative
    /// blocklist offset sent `P_BlockLinesIterator` through wild memory.
    #[test]
    fn expand_blockmap_zero_extends_offsets()
    {
        use super::expand_blockmap;

        // Header: orgx/orgy signed (the map origin may sit at negative
        // map units); width/height masked to their unsigned 16 bits.
        let wad: [i16; 8] = [-10912, -5696, 258, 199, -2, -1, 7, -1];
        let lump = expand_blockmap(&wad);

        assert_eq!(lump[0], -10912, "the origin x stays signed");
        assert_eq!(lump[1], -5696, "the origin y stays signed");
        assert_eq!(lump[2], 258, "the width is unsigned");
        assert_eq!(lump[3], 199, "the height is unsigned");
        assert_eq!(lump[4], 65534, "0xFFFE is the offset 65534, NOT i16 -2");
        assert_eq!(lump[5], -1, "0xFFFF is the list delimiter");
        assert_eq!(lump[6], 7, "a small offset passes verbatim");
        assert_eq!(lump[7], -1, "a small delimiter passes verbatim");

        // The width/height mask: a 0x8000-topped dimension is a large
        // unsigned count, never a negative one (0x8000 as i16 is -32768).
        let big: [i16; 5] = [0, 0, -32768, 0, -1];
        let lump = expand_blockmap(&big);
        assert_eq!(lump[2], 32768, "0x8000 is the unsigned width 32768");
    }
}
