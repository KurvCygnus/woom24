//! F3-B item 1c: the end-to-end generalized-line test -- a synthetic WAD
//! whose MAP01 carries a generalized line special, driven through the REAL
//! boot / demo / playback / detection / dispatch path.
//!
//! The item-1b intake note: no corpus demo fires a generalized line, so the
//! live oracle for the 1b dispatch was the conformance suite
//! (`p_genlin/conformance.rs`, in-process synthetic maps). This test closes
//! the gap end to end: the generalized number rides in the LINEDEFS of a
//! built WAD file, the demo is recorded in-engine (the F2-M1/M3 record
//! pattern), and playback consumes the recorded bytes through the real
//! detection route (`-playdemo`, no `-complevel`).
//!
//! ## The tier requirement (disclosed)
//!
//! `Feature::GeneralizedSpecials` is live at Boom/Mbf only -- a VANILLA-tier
//! demo hitting a generalized line is the documented pre-1b fall-through
//! (the walk ladder is gated off, the classic dispatch matches nothing, the
//! line stays armed). The main pair therefore records with `-complevel boom`
//! (the M3-T6 arming pattern: the explicit complevel arms BOTH the writer
//! and the session tier) and plays back with NO complevel, so the 202 header
//! alone must route the Boom codec, tier and RNG. A third child drives the
//! identical script at `-complevel vanilla`: the no-capability control,
//! pinning that the SAME map + drive does not fire the line at the Vanilla
//! tier.
//!
//! ## The synthetic WAD (built in-test, per run)
//!
//! A minimal one-sector MAP01 on top of the free commercial IWAD
//! (`freedoom2.wad`, vendored in-tree; the shareware `doom1.wad` rejects
//! `-file` at boot, and a map-only file cannot stand alone because R_Init
//! needs the IWAD's texture/flat/sprite tables). Geometry: a 512x384 room,
//! floor 0 / ceiling 128, sector tag 7; the special line L6 runs across the
//! corridor at x=256, two-sided and passable (one-sided lines always block,
//! `pit_check_line`), carrying the canonical generalized special built
//! through the 1a codec's `encode`:
//!
//! ```text
//! W1 + floor + By24 + Down + Normal  ->  0x6000 | 6<<7 | 1<<3 = 0x6308
//! ```
//!
//! The player (thing type 1, spawned at (64,192) facing east) holds forward
//! and walks into the line; `PIT_CheckLine` stores it on the spechit walk,
//! `P_TryMove` sees the side flip and calls `P_CrossSpecialLine`, the walk
//! ladder decodes and dispatches `EV_DoGenFloor`, and the floor lowers by
//! exactly the encoded 24 units (0 -> -24<<16) at FLOORSPEED*2. The once
//! (W1) clear then zeroes the line special. All lumps are emitted
//! (`THINGS/LINEDEFS/SIDEDEFS/VERTEXES/SEGS/SSECTORS/NODES/SECTORS/REJECT/
//! BLOCKMAP`): BLOCKMAP is hand-built with every line in every block (the
//! loader reads it raw -- an empty one would mean no line collision and no
//! crossing at all), REJECT is the 1-sector zero byte, and SEGS/SSECTORS/
//! NODES are a hand-split two-subsector BSP (only ever parsed here; the
//! children run `-nodraw`, keeping the proof surface on the sim).
//!
//! ## The three child roles (the demo_roundtrip self-exec pattern)
//!
//! 1. **record** (`-complevel boom -record genlin -warp 1`): holds
//!    `key_up` for tics 1..=150, neutral to 200, flushes through the
//!    engine's own `G_CheckDemoStatus` (writes `genlin.lmp`, then the
//!    recording arm's `I_Error` exits -- no exit-status contract).
//! 2. **playback** (`-file genlin.wad -playdemo genlin`, no complevel):
//!    header-driven detection must route the Boom tier, and the demo
//!    header's skill/episode/map must land the session on the PWAD's MAP01.
//!    Stops before the DEMOMARKER tic (the Boom children's harness choice;
//!    the demo-END path is adjudication #1's territory, not this test's).
//! 3. **control** (`-complevel vanilla -warp 1`): the identical drive, no
//!    recording; the line must never fire and never clear.
//!
//! Every child samples per tic: the F9 state hash, the sector-0 floor
//! height and the raw L6 special. The parent asserts the Boom pair both
//! reach the exact encoded destination with the W1 clear, compares the two
//! per-tic hash series (two-run determinism through the real path), pins
//! the recorded file's Boom layout, and pins the control's untouched
//! sector. The mandated shared fixture (`w_wad::test_support`) does not fit
//! here -- it fakes the in-process lump globals under `cfg(test)` and is
//! invisible to an integration test that boots real engine processes from
//! real WAD files; this file is therefore its own fixture home, disclosed
//! per the intake note.

#![allow(non_snake_case, non_upper_case_globals)]

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uint, CString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Harness constants
// ---------------------------------------------------------------------------

/// Tics driven in every role (1-based tic numbers; tic 1 is the boot tic
/// each role runs inside `doomgeneric_Create`).
const TOTAL_TICS: usize = 200;

/// `key_up` is held for tics 1..=FORWARD_TICS, neutral afterwards. The walk
/// crosses x=256 well inside the window (terminal walk speed is reached in
/// a few tics; the spawn sits 192 units west of the line).
const FORWARD_TICS: usize = 150;

/// File stem of the demo (6 chars: safe under the 8-char lump-name base).
const DEMO_STEM: &str = "genlin";

/// Boom 2.02 demo header byte (`VERSION`, boom version.h:33).
const BOOM_VERSION: u8 = 202;

/// Boom-format header length (boom g_game.c:1886-1924, the roundtrip
/// suite's pin).
const BOOM_HEADER_LEN: usize = 109;

/// The engine seed a fresh Boom-tier session runs with (and the recorded
/// header's rngseed; boom m_random.c:71).
const BOOM_RNG_SEED: u32 = 1993;

/// Vanilla demo end marker.
const DEMOMARKER: u8 = 0x80;

/// The `-file` argument every child passes: the WAD file the parent writes
/// into the per-run temp directory (the children run with that CWD, so the
/// relative name resolves to the parent's artifact).
const GENLIN_WAD_ARGV: &str = "genlin.wad";

/// The encoded generalized line (the 1a codec's canonical form, pinned by
/// the parent against the raw hex): W1 + floor + By24 + Down + Normal.
const SPECIAL: i16 = 0x6308;

/// The final floor height the encoded mover must produce: start 0, By24
/// DOWN, in fixed point.
const FINAL_FLOOR: i32 = -24 << 16;

/// Wall-clock cap on one child process; a child that outlives it is killed
/// and the test fails (never retry, never raise: the protocol).
const CHILD_TIMEOUT: Duration = Duration::from_secs(180);

/// Stdout line tag the parent parses (the engine also prints boot logs to
/// stdout, so the samples must be machine-extractable).
const SAMPLE_TAG: &str = "GENLIN_TIC";

/// Stdout tag marking the playback child's final step (diagnostics; the
/// parent's real assertions are the sample series and the recorded bytes).
const PLAYBACK_END_TAG: &str = "GENLIN_PLAYBACK_STOP_BEFORE_MARKER";

// ---------------------------------------------------------------------------
// Engine statics (extern "C": these resolve to the Rust statics' C symbols,
// the demo_roundtrip pattern)
// ---------------------------------------------------------------------------

extern "C" {
    static mut longtics: c_uint;
    static mut demorecording: c_uint;
    static mut demoplayback: c_uint;
}

// ---------------------------------------------------------------------------
// Fake clock + scripted key queue + DG_* stubs (this binary's platform layer)
// ---------------------------------------------------------------------------

/// Monotone fake timeline in ms, advanced +`TICK_MS` by every engine read
/// (`DG_GetTicksMs`) -- the `scenario_harness` advance-by-read pattern. The
/// sim never reads the clock under singletics, so cross-role consumption
/// asymmetry cannot reach the samples.
static CLOCK_MS: AtomicU32 = AtomicU32::new(0);

/// 1000/35 truncated -- one simulated tic period in ms.
const TICK_MS: u32 = 1000 / 35;

/// Scripted key queue: the record/control roles push `(pressed, doom_key)`
/// events at scripted drive positions; the engine's per-tic `I_GetEvent`
/// poll pops them via [`DG_GetKey`] (`scenario_harness::push_key` pattern).
static KEY_QUEUE: Mutex<VecDeque<(bool, u8)>> = Mutex::new(VecDeque::new());

fn push_key(pressed: bool, doom_key: u8)
{
    KEY_QUEUE.
        lock().
        unwrap_or_else(|e| e.into_inner()).
        push_back((pressed, doom_key));
}

fn pop_key() -> Option<(bool, u8)>
{
    KEY_QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

#[no_mangle]
pub extern "C" fn DG_Init() {}

#[no_mangle]
pub extern "C" fn DG_DrawFrame() {}

#[no_mangle]
pub extern "C" fn DG_SleepMs(_ms: u32) {}

#[no_mangle]
pub extern "C" fn DG_GetTicksMs() -> u32 { CLOCK_MS.fetch_add(TICK_MS, Ordering::SeqCst) }

/// # Safety
/// pressed/doom_key must be valid writable pointers (doomgeneric's calling
/// convention). One queued event per call, 0 when empty -- and the engine's
/// pump stops at the first keyup either way.
#[no_mangle]
pub unsafe extern "C" fn DG_GetKey(pressed: *mut i32, doom_key: *mut u8) -> i32
{
    match pop_key()
    {
        Some((is_pressed, key)) =>
        {
            // SAFETY: the caller guarantees valid pointers.
            unsafe
            {
                *pressed = i32::from(is_pressed);
                *doom_key = key;
            }
            1
        }
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DG_SetWindowTitle(_title: *const c_char) {}

// ---------------------------------------------------------------------------
// Shared child machinery
// ---------------------------------------------------------------------------

/// The child role guard: children only act when re-executed with their own
/// role env (the parent sets it alongside `--exact`); in a plain
/// `cargo test --test genlin_end_to_end` pass all children are deliberate
/// no-ops so the harness pass stays green.
fn role_matches(expected: &str) -> bool
{
    std::env::var("ROOM_GENLIN_ROLE").as_deref() == Ok(expected)
}

/// The free commercial IWAD, resolved like the roundtrip suite's `find_wad`
/// (`../freedoom2.wad` next to the room crate; compile-time absolute path,
/// so it is CWD-independent for the temp-dir children). The shareware
/// `doom1.wad` cannot serve: boot rejects `-file` in shareware mode.
fn find_iwad() -> PathBuf
{
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.
        join("../freedoom2.wad").
        canonicalize().
        unwrap_or_else(|_| manifest.parent().unwrap_or(&manifest).join("freedoom2.wad"))
}

/// Build the child argv (leaked for the process lifetime -- the
/// `scenario_harness::boot_engine` ownership contract; the engine keeps
/// `myargv` alive past this call, e.g. I_Error's `-nogui` scan).
fn boot_argv(iwad: &str, extra: &[&str]) -> (c_int, *mut *mut c_char)
{
    let mut tokens: Vec<String> = vec![
        "room".to_string(),
        "-iwad".to_string(),
        iwad.to_string(),
        "-nomusic".to_string(),
        "-nosound".to_string(),
        "-nomouse".to_string(),
        "-nojoy".to_string(),
        "-nograbmouse".to_string(),
        "-nogui".to_string(),
        "-nodraw".to_string(),
    ];
    tokens.extend(extra.iter().map(|s| s.to_string()));
    let cstrs: Vec<CString> = tokens.
        iter().
        map(|t| CString::new(t.as_str()).expect("argv token contains NUL")).
        collect();
    let cstrs: &'static mut [CString] = Vec::leak(cstrs);
    let mut array: Vec<*mut c_char> = cstrs.iter().map(|s| s.as_ptr() as *mut c_char).collect();
    array.push(std::ptr::null_mut());
    let array: &'static mut [*mut c_char] = Box::leak(array.into_boxed_slice());
    ((array.len() - 1) as c_int, array.as_mut_ptr())
}

/// Arm singletics and boot the engine (once per process -- this binary's
/// child roles are the only boots).
fn boot_engine(iwad: &str, extra: &[&str])
{
    let (argc, argv) = boot_argv(iwad, extra);
    unsafe
    {
        room::doom::d_loop::singletics = 1;
        // SAFETY: argv points at argc NUL-terminated C strings (argv[argc]
        // is NULL) leaked for the process lifetime; called exactly once per
        // child process.
        room::doom::doomgeneric::doomgeneric_Create(argc, argv);
    }
}

/// The per-tic observable: the F9 state hash plus the two generalized-line
/// witnesses, the sector-0 floor height and the raw L6 special, read
/// through `addr_of!` (no shared references to mutable statics).
fn level_witnesses() -> (i32, i16)
{
    let secs = unsafe { std::ptr::addr_of!(room::doom::p_setup::sectors).read() };
    let lns = unsafe { std::ptr::addr_of!(room::doom::p_setup::lines).read() };
    // SAFETY: sectors/lines point at the loaded MAP01's tables (one sector,
    // seven lines -- L6 is the special line the builder emitted).
    unsafe { ((*secs).floorheight, (*lns.add(6)).special) }
}

/// Drive one `doomgeneric_Tick` (one singletics tic) and print the sample
/// for the tic that just ran.
fn tick_and_sample(tic: usize)
{
    room::doom::d_main::doomgeneric_Tick();
    let (floor, special) = level_witnesses();
    println!("{SAMPLE_TAG} {tic} {:016x} {floor} {special}", room::doom::harness_hash::state_hash());
}

/// Print the sample for a tic that ran elsewhere (tic 1 ran inside the
/// boot; the roundtrip children print its hash the same way).
fn print_sample(tic: usize)
{
    let (floor, special) = level_witnesses();
    println!("{SAMPLE_TAG} {tic} {:016x} {floor} {special}", room::doom::harness_hash::state_hash());
}

/// The shared drive script: `key_up` held for tics 1..=FORWARD_TICS (the
/// boot tic's input pump pops the first push before the first cmd build,
/// so it is re-pushed after boot like the roundtrip children's hold), then
/// neutral to [`TOTAL_TICS`], sampling every tic.
fn drive_and_sample()
{
    let key_up = room::doom::doomkeys::KEY_UPARROW;
    push_key(true, key_up);
    print_sample(1);
    for tic in 2..=TOTAL_TICS
    {
        if tic == FORWARD_TICS + 1 { push_key(false, key_up); }
        tick_and_sample(tic);
    }
}

// ---------------------------------------------------------------------------
// The synthetic WAD builder
// ---------------------------------------------------------------------------

fn le_i16(buf: &mut Vec<u8>, v: i16) { buf.extend_from_slice(&v.to_le_bytes()); }

fn le_u16(buf: &mut Vec<u8>, v: u16) { buf.extend_from_slice(&v.to_le_bytes()); }

fn le_i32(buf: &mut Vec<u8>, v: i32) { buf.extend_from_slice(&v.to_le_bytes()); }

/// BAM >> 16 constants for the axis-aligned seg directions (the SEGS lump
/// stores the truncated top half; the loader shifts back up).
const SEG_NORTH: u16 = 0x4000;
const SEG_WEST: u16 = 0x8000;
const SEG_SOUTH: u16 = 0xC000;

/// A WAD lump under construction: name plus payload.
struct Lump
{
    name: &'static str,
    data: Vec<u8>,
}

/// The canonical generalized line the map carries, built through the 1a
/// codec (the dispatch's own decode is the inverse of this call).
fn generalized_special() -> i16
{
    use room::doom::compat::genlin::{
        encode, Direction, FloorSpec, FloorTarget, GenKind, GenLine, Speed, Trigger,
    };
    encode(&GenLine
    {
        trigger: Trigger::WalkOnce,
        kind: GenKind::Floor(FloorSpec
        {
            crush: false,
            change: room::doom::compat::genlin::FloorChange::None,
            model: room::doom::compat::genlin::Model::Trigger,
            target: FloorTarget::By24,
            direction: Direction::Down,
            speed: Speed::Normal,
        })
    })
}

/// The one THINGS entry: the player-1 start, west of the line, facing east,
/// present at every skill, single-player only.
fn things_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    le_i16(&mut buf, 64); // x
    le_i16(&mut buf, 192); // y
    le_i16(&mut buf, 0); // angle: east, into the special line
    le_i16(&mut buf, 1); // type: player 1 start
    le_i16(&mut buf, 7); // options: easy|medium|hard, not multiplayer
    buf
}

/// The seven linedefs: the room boundary (fronts wound to face the
/// interior) plus the two-sided special line L6 at x=256.
fn linedefs_lump(special: i16) -> Vec<u8>
{
    let mut buf = Vec::new();
    // (v1, v2, flags, special, tag, front, back); 0xFFFF = no back side.
    let lines: [(u16, u16, u16, u16, u16, u16, u16); 7] = [
        (4, 0, 0, 0, 0, 0, 0xFFFF), // L0 west wall
        (4, 5, 0, 0, 0, 1, 0xFFFF), // L1 north wall, west half
        (5, 3, 0, 0, 0, 2, 0xFFFF), // L2 north wall, east half
        (3, 2, 0, 0, 0, 3, 0xFFFF), // L3 east wall
        (2, 1, 0, 0, 0, 4, 0xFFFF), // L4 south wall, east half
        (1, 0, 0, 0, 0, 5, 0xFFFF), // L5 south wall, west half
        (1, 5, 0x4, special as u16, 7, 6, 7), // L6 THE SPECIAL LINE (two-sided)
    ];
    for (v1, v2, flags, sp, tag, front, back) in lines
    {
        le_u16(&mut buf, v1);
        le_u16(&mut buf, v2);
        le_u16(&mut buf, flags);
        le_u16(&mut buf, sp);
        le_u16(&mut buf, tag);
        le_u16(&mut buf, front);
        le_u16(&mut buf, back);
    }
    buf
}

/// The eight sidedefs: SD0..SD5 the wall fronts, SD6/SD7 the special
/// line's front/back; every side faces sector 0 and carries no textures
/// (the "-" name = none; the children run `-nodraw`, nothing renders).
fn sidedefs_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    for _ in 0..8
    {
        le_i16(&mut buf, 0); // x offset
        le_i16(&mut buf, 0); // y offset
        buf.extend_from_slice(b"-\0\0\0\0\0\0\0"); // upper
        buf.extend_from_slice(b"-\0\0\0\0\0\0\0"); // lower
        buf.extend_from_slice(b"-\0\0\0\0\0\0\0"); // middle
        le_u16(&mut buf, 0); // sector
    }
    buf
}

/// The six vertexes: the room corners plus the special line's endpoints
/// shared with the wall midpoints.
fn vertexes_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    let pts: [(i16, i16); 6] =
        [(0, 0), (256, 0), (512, 0), (512, 384), (0, 384), (256, 384)];
    for (x, y) in pts
    {
        le_i16(&mut buf, x);
        le_i16(&mut buf, y);
    }
    buf
}

/// The eight segs: each linedef's front seg in the subsector its front
/// faces (west = SS0, east = SS1) plus L6's back seg in SS0.
fn segs_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    // (v1, v2, angle, linedef, direction); SS0 = segs 0..4, SS1 = segs 4..8.
    let segs: [(u16, u16, u16, u16, u16); 8] = [
        (4, 0, SEG_SOUTH, 0, 0), // L0 front (faces east -> west half)
        (4, 5, 0, 1, 0), // L1 front (faces south -> west half)
        (1, 0, SEG_WEST, 5, 0), // L5 front (faces north -> west half)
        (5, 1, SEG_SOUTH, 6, 1), // L6 back seg (west side)
        (5, 3, 0, 2, 0), // L2 front (faces south -> east half)
        (3, 2, SEG_SOUTH, 3, 0), // L3 front (faces west -> east half)
        (2, 1, SEG_WEST, 4, 0), // L4 front (faces north -> east half)
        (1, 5, SEG_NORTH, 6, 0), // L6 front seg (east side)
    ];
    for (v1, v2, angle, linedef, direction) in segs
    {
        le_u16(&mut buf, v1);
        le_u16(&mut buf, v2);
        le_u16(&mut buf, angle);
        le_u16(&mut buf, linedef);
        le_u16(&mut buf, direction);
        le_i16(&mut buf, 0); // offset
    }
    buf
}

/// The two subsectors: SS0 = the four west-facing segs, SS1 = the four
/// east-facing ones.
fn ssectors_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    for (numsegs, firstseg) in [(4u16, 0u16), (4, 4)]
    {
        le_u16(&mut buf, numsegs);
        le_u16(&mut buf, firstseg);
    }
    buf
}

/// The root node: the partition along x=256 pointing north, child 0 (the
/// right side) = east = SS1, child 1 = west = SS0. Only ever parsed -- the
/// children run `-nodraw`, nothing walks the tree.
fn nodes_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    le_i16(&mut buf, 256); // partition x
    le_i16(&mut buf, 0); // partition y
    le_i16(&mut buf, 0); // dx
    le_i16(&mut buf, 384); // dy
    // Bounding boxes, [top, bottom, left, right]: child 0 (east), child 1.
    for (top, bottom, left, right) in [(384i16, 0i16, 256i16, 512i16), (384, 0, 0, 256)]
    {
        le_i16(&mut buf, top);
        le_i16(&mut buf, bottom);
        le_i16(&mut buf, left);
        le_i16(&mut buf, right);
    }
    le_u16(&mut buf, 0x8001); // children[0] = SS1
    le_u16(&mut buf, 0x8000); // children[1] = SS0
    buf
}

/// The one sector: floor 0 / ceiling 128, both flats from the IWAD's doom2
/// set, fullbright, tag 7 (the walk ladder requires a nonzero tag and the
/// spawner resolves targets through it).
fn sectors_lump() -> Vec<u8>
{
    let mut buf = Vec::new();
    le_i16(&mut buf, 0); // floor height
    le_i16(&mut buf, 128); // ceiling height
    buf.extend_from_slice(b"FLOOR4_8"); // floor flat (the field is exactly 8 bytes)
    buf.extend_from_slice(b"MFLR8_1\0"); // ceiling flat
    le_i16(&mut buf, 255); // light level
    le_i16(&mut buf, 0); // sector special
    le_i16(&mut buf, 7); // tag = the line's tag
    buf
}

/// The 1-sector REJECT: one zero byte (the loader's minimum, nothing
/// rejected).
fn reject_lump() -> Vec<u8> { vec![0] }

/// The BLOCKMAP: 128-unit cells over the room (4 columns x 3 rows), every
/// linedef listed in every block. The loader reads the lump raw -- an
/// empty one would zero the collision grid and the crossing would never
/// even reach `PIT_CheckLine`.
fn blockmap_lump() -> Vec<u8>
{
    let (cols, rows) = (4u16, 3u16);
    let blocks = cols * rows;
    let list_len = 8u16; // 7 linedefs + the 0xFFFF terminator
    let mut out = Vec::new();
    let mut shorts: Vec<u16> = vec![0, 0, cols, rows];
    let header_len = 4u16 + blocks;
    for b in 0..blocks { shorts.push(header_len + b * list_len); }
    for _ in 0..blocks
    {
        for line in 0..7u16 { shorts.push(line); }
        shorts.push(0xFFFF);
    }
    for s in &shorts { le_u16(&mut out, *s); }
    out
}

/// Assemble the PWAD: header, lump payloads, then the lump info table.
fn build_genlin_wad() -> Vec<u8>
{
    let special = generalized_special();
    let lumps: Vec<Lump> = vec![
        Lump { name: "MAP01", data: Vec::new() },
        Lump { name: "THINGS", data: things_lump() },
        Lump { name: "LINEDEFS", data: linedefs_lump(special) },
        Lump { name: "SIDEDEFS", data: sidedefs_lump() },
        Lump { name: "VERTEXES", data: vertexes_lump() },
        Lump { name: "SEGS", data: segs_lump() },
        Lump { name: "SSECTORS", data: ssectors_lump() },
        Lump { name: "NODES", data: nodes_lump() },
        Lump { name: "SECTORS", data: sectors_lump() },
        Lump { name: "REJECT", data: reject_lump() },
        Lump { name: "BLOCKMAP", data: blockmap_lump() },
    ];

    let mut out = Vec::new();
    out.extend_from_slice(b"PWAD");
    le_i32(&mut out, lumps.len() as i32);
    le_i32(&mut out, 0); // info table offset, patched below
    let mut entries: Vec<(i32, i32, &str)> = Vec::new();
    for lump in &lumps
    {
        entries.push((out.len() as i32, lump.data.len() as i32, lump.name));
        out.extend_from_slice(&lump.data);
    }
    let info_ofs = out.len() as i32;
    out[8..12].copy_from_slice(&info_ofs.to_le_bytes());
    for (pos, size, name) in entries
    {
        le_i32(&mut out, pos);
        le_i32(&mut out, size);
        let mut name_buf = [0u8; 8];
        name_buf[..name.len()].copy_from_slice(name.as_bytes());
        out.extend_from_slice(&name_buf);
    }
    out
}

// ---------------------------------------------------------------------------
// Child role 1: boom record
// ---------------------------------------------------------------------------

/// Record `genlin.lmp` in the Boom format on the synthetic map: the
/// explicit `-complevel boom` arms BOTH the writer and the session tier
/// (the M3-T6 arming decision -- the tier is latched by `G_RecordDemo`
/// before boot's `G_InitNew`, so the recorded session runs the live
/// generalized dispatch the playback session will run after detecting the
/// 202 header). `-warp 1` lands the boot on the PWAD's MAP01 (commercial
/// mode takes the map number directly). The drive holds `key_up`, the
/// player crosses L6, `EV_DoGenFloor` lowers the sector floor 24 units and
/// the W1 clear zeroes the special -- all inside the recorded tics. The
/// flush runs through the engine's own `G_CheckDemoStatus` (writes the
/// file, then the recording arm's `I_Error` exits -- no exit-status
/// contract; the file plus the sample stream are the proof).
#[test]
fn genlin_record_child()
{
    if !role_matches("genlin_record_child") { return; }
    let iwad = find_iwad();
    assert!(iwad.exists(), "record child: freedoom2.wad missing at {}", iwad.display());

    boot_engine(
        iwad.to_str().expect("IWAD path UTF-8"),
        &["-file", GENLIN_WAD_ARGV, "-warp", "1", "-complevel", "boom", "-record", DEMO_STEM],
    );

    //* The statics are read by value through `addr_of!`: a direct
    //* `assert_eq!` on an extern `static mut` would create a shared
    //* reference to a mutable static (the ticcmd.rs test precedent).
    let (recording, lt) = unsafe
    {
        (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read())
    };
    assert_eq!(recording, 1, "record child: -record must latch demorecording");
    assert_eq!(lt, 0, "record child: Boom demos never run longtics");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Boom,
        "record child: -complevel boom must arm the session tier before the boot tic"
    );
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        Some(room::doom::compat::demo::DemoFormat::Boom),
        "record child: the explicit -complevel must be the latched format"
    );

    drive_and_sample();

    // Flush: M_WriteFile("genlin.lmp") happens inside, then I_Error exits.
    println!("GENLIN_RECORD_FLUSH");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

// ---------------------------------------------------------------------------
// Child role 2: boom playback
// ---------------------------------------------------------------------------

/// Replay `genlin.lmp` through `-playdemo` with NO `-complevel`: detection
/// must route the 202 header to the Boom codec and latch the Boom tier +
/// the recorded options block, and the header's skill/episode/map must
/// land the session on the PWAD's MAP01 (the generalized map the demo was
/// recorded on). Every tic's state hash plus floor/special witness is
/// sampled; the child then exits cleanly WITHOUT driving the marker tic
/// (the Boom children's harness choice -- the demo-END release path is
/// adjudication #1's territory, not this test's).
#[test]
fn genlin_playback_child()
{
    if !role_matches("genlin_playback_child") { return; }
    let iwad = find_iwad();
    assert!(iwad.exists(), "playback child: freedoom2.wad missing at {}", iwad.display());

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-file", GENLIN_WAD_ARGV, "-playdemo", DEMO_STEM]);

    let (playing, lt) = unsafe
    {
        (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read())
    };
    assert_eq!(playing, 1, "playback child: the demo must be playing");
    assert_eq!(lt, 0, "playback child: the 202 header must not latch longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "playback child: no -complevel, detection must be header-driven"
    );
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Boom,
        "playback child: the 202 header must route the Boom tier -- the generalized \
         dispatch is only live there"
    );
    let options = room::doom::compat::demo::boom_options().expect("playback child: the header options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "playback child: the header's rngseed must reach the RNG");

    drive_and_sample();

    // Stop before the DEMOMARKER tic (see the module doc).
    println!("{PLAYBACK_END_TAG}");
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Child role 3: vanilla control
// ---------------------------------------------------------------------------

/// The no-capability control: the identical map and drive at the Vanilla
/// tier (`-complevel vanilla -warp 1`, no recording -- the live drive IS
/// the observation). `cross_generalized` is gated off (`generalized_
/// specials()` false), the classic dispatch matches nothing, so the floor
/// must hold at 0 and the line special must stay armed for all 200 tics:
/// the documented pre-1b fall-through, pinned end to end.
#[test]
fn genlin_vanilla_control_child()
{
    if !role_matches("genlin_vanilla_control_child") { return; }
    let iwad = find_iwad();
    assert!(iwad.exists(), "control child: freedoom2.wad missing at {}", iwad.display());

    boot_engine(
        iwad.to_str().expect("IWAD path UTF-8"),
        &["-file", GENLIN_WAD_ARGV, "-warp", "1", "-complevel", "vanilla"],
    );

    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Vanilla,
        "control child: -complevel vanilla must arm the Vanilla tier"
    );
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        Some(room::doom::compat::demo::DemoFormat::Vanilla),
        "control child: the explicit -complevel must be the latched format"
    );

    drive_and_sample();

    println!("GENLIN_CONTROL_DONE");
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Parent coordinator
// ---------------------------------------------------------------------------

/// One per-tic sample: the tic number, the F9 state hash, the sector-0
/// floor height, the raw L6 special.
type Sample = (usize, u64, i32, i16);

struct ChildRun
{
    samples: Vec<Sample>,
    stdout: String,
    status_success: bool,
}

/// Spawn this same test binary filtered to `test_name` with the role env,
/// wait bounded, and collect the tagged sample lines (all output is
/// forwarded into this run's output so a failing cargo test shows the
/// bisect material).
fn run_child(test_name: &str, dir: &Path) -> ChildRun
{
    let exe = std::env::current_exe().expect("current_exe of this test binary");
    let mut child = Command::new(&exe).
        arg(test_name).
        arg("--exact").
        arg("--nocapture").
        env("ROOM_GENLIN_ROLE", test_name).
        current_dir(dir).
        stdout(Stdio::piped()).
        stderr(Stdio::piped()).
        spawn().
        unwrap_or_else(|e| panic!("spawn {test_name} child failed: {e}"));
    let mut stdout_pipe = child.stdout.take().expect("child stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("child stderr piped");
    let out_reader = std::thread::spawn(
        move ||
        {
            let mut buf = String::new();
            let _ = stdout_pipe.read_to_string(&mut buf);
            buf
        }
    );
    let err_reader = std::thread::spawn(
        move ||
        {
            let mut buf = String::new();
            let _ = stderr_pipe.read_to_string(&mut buf);
            buf
        }
    );

    let status = wait_bounded(&mut child, test_name);
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    print!("{stdout}");
    eprint!("{stderr}");
    ChildRun { samples: parse_samples(&stdout), stdout, status_success: status.success() }
}

/// Poll `try_wait` under the hard timeout; an overrunning child is killed
/// and the test fails (exit 124 discipline: a stall is a failure).
fn wait_bounded(child: &mut Child, what: &str) -> std::process::ExitStatus
{
    let deadline = Instant::now() + CHILD_TIMEOUT;
    loop
    {
        match child.try_wait().expect("try_wait on the child process")
        {
            Some(status) => return status,
            None =>
            {
                if Instant::now() > deadline
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("{what}: exceeded {CHILD_TIMEOUT:?} (engine stalled?) - killed");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

fn parse_samples(stdout: &str) -> Vec<Sample>
{
    stdout.
        lines().
        filter_map(|line|
        {
            let rest = line.strip_prefix(SAMPLE_TAG)?;
            let mut parts = rest.split_whitespace();
            let tic: usize = parts.next()?.parse().ok()?;
            let hash: u64 = u64::from_str_radix(parts.next()?, 16).ok()?;
            let floor: i32 = parts.next()?.parse().ok()?;
            let special: i16 = parts.next()?.parse().ok()?;
            Some((tic, hash, floor, special))
        }).
        collect()
}

/// The fired outcome both Boom children must show: the full encoded
/// trajectory -- floor 0 while armed, the mover's descent (never below the
/// destination), the exact By24 DOWN destination held to the end, and the
/// W1 clear zeroing the special on the crossing tic.
fn assert_generalized_fired(samples: &[Sample], what: &str)
{
    assert_eq!(
        samples.len(),
        TOTAL_TICS,
        "{what}: must sample all {TOTAL_TICS} tics (got {})",
        samples.len()
    );
    let (_, _, first_floor, first_special) = samples[0];
    assert_eq!(first_floor, 0, "{what}: the sector floor starts at 0");
    assert_eq!(first_special, SPECIAL, "{what}: the line starts armed with the encoded special");

    let mut cleared_at: Option<usize> = None;
    let mut reached_at: Option<usize> = None;
    for (tic, _, floor, special) in samples
    {
        assert!(
            (FINAL_FLOOR..=0).contains(floor),
            "{what}: floor {floor} at tic {tic} leaves the [{}..=0] descent window",
            FINAL_FLOOR
        );
        assert!(
            *special == SPECIAL || *special == 0,
            "{what}: the special must stay {} until the W1 clear (saw {special} at tic {tic})",
            SPECIAL
        );
        if *special == 0 && cleared_at.is_none() { cleared_at = Some(*tic); }
        if *floor == FINAL_FLOOR && reached_at.is_none() { reached_at = Some(*tic); }
    }
    let cleared = cleared_at.expect("{what}: the W1 clear must consume the line special");
    let reached = reached_at.expect("{what}: the floor must reach the By24 DOWN destination");
    assert!(
        reached >= cleared,
        "{what}: the mover ({reached}) must start no earlier than the W1 clear ({cleared})"
    );
    let (_, _, last_floor, last_special) = samples[TOTAL_TICS - 1];
    assert_eq!(last_floor, FINAL_FLOOR, "{what}: the floor must hold the -24 destination");
    assert_eq!(last_special, 0, "{what}: the W1 clear must leave the line disarmed");
    eprintln!(
        "[genlin-e2e] {what}: line fired at tic {cleared}, floor settled at {} by tic {reached}",
        FINAL_FLOOR >> 16
    );
}

/// The control outcome: the identical drive at the Vanilla tier must never
/// fire -- floor 0 and the line armed for every one of the 200 tics (the
/// documented pre-1b fall-through, end to end).
fn assert_never_fired(samples: &[Sample], what: &str)
{
    assert_eq!(
        samples.len(),
        TOTAL_TICS,
        "{what}: must sample all {TOTAL_TICS} tics (got {})",
        samples.len()
    );
    for (tic, _, floor, special) in samples
    {
        assert_eq!(*floor, 0, "{what}: the floor must never move at the Vanilla tier (tic {tic})");
        assert_eq!(*special, SPECIAL, "{what}: the line must stay armed at the Vanilla tier (tic {tic})");
    }
    eprintln!("[genlin-e2e] {what}: no dispatch for all {TOTAL_TICS} tics (fall-through pinned)");
}

/// Structural pins on the recorded file: the Boom 109-byte header shape
/// (the tier proof of the record side's artifact) and the exact length
/// 109 + 4*tics + 1 with the `DEMOMARKER` tail (the byte layout itself is
/// the roundtrip suite's territory).
fn assert_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded demo {}: {e}", path.display()));
    assert_eq!(bytes[0], BOOM_VERSION, "recorded demo must carry the 202 Boom header");
    assert_eq!(&bytes[1..7], &[0x1d, b'B', b'o', b'o', b'm', 0xe6], "the Boom signature must be written");
    let expected_len = BOOM_HEADER_LEN + 4 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be the 109-byte header + {TOTAL_TICS} four-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with DEMOMARKER");
    eprintln!("[genlin-e2e] {DEMO_STEM}.lmp: {} bytes, Boom 202 layout", bytes.len());
}

/// The item-1c parent: build the synthetic WAD, record the generalized-line
/// drive at the Boom tier in one fresh engine process, replay it through
/// header-driven detection in another, run the Vanilla control in a third,
/// and compare. One engine per process, one child at a time; the parent
/// itself never boots the engine.
#[test]
fn genlin_generalized_floor_end_to_end()
{
    // The codec's canonical form is the map's special -- the raw-hex pin
    // documents the bit layout the dispatch will decode back.
    assert_eq!(generalized_special(), SPECIAL, "the codec must encode the canonical W1 By24 floor");

    let iwad = find_iwad();
    if !iwad.exists()
    {
        panic!("freedoom2.wad not found at {}; the test requires the free commercial IWAD", iwad.display());
    }

    let dir = std::env::temp_dir().join(format!("woom24-genlin-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the genlin e2e temp dir");
    let wad_path = dir.join(GENLIN_WAD_ARGV);
    std::fs::write(&wad_path, build_genlin_wad()).
        unwrap_or_else(|e| panic!("write {}: {e}", wad_path.display()));

    let record = run_child("genlin_record_child", &dir);
    assert!(!record.samples.is_empty(), "record child produced no sample lines");
    assert_recorded_file(&dir);

    let playback = run_child("genlin_playback_child", &dir);
    assert!(
        playback.stdout.contains(PLAYBACK_END_TAG),
        "playback child must reach its 200-tic sample set (end tag missing)"
    );

    let control = run_child("genlin_vanilla_control_child", &dir);
    assert!(control.status_success, "control child must exit cleanly after the drive");

    // The generalized line fired end to end in BOTH Boom roles, and the
    // two runs are tic-for-tic identical (record vs playback determinism
    // through the real detection + dispatch path).
    assert_generalized_fired(&record.samples, "record");
    assert_generalized_fired(&playback.samples, "playback");
    for ((rtic, rhash, rfloor, rspecial), (ptic, phash, pfloor, pspecial)) in
        record.samples.iter().zip(playback.samples.iter())
    {
        assert_eq!(rtic, ptic, "tic series must align");
        assert_eq!(rhash, phash, "state hashes must match at tic {rtic}");
        assert_eq!(rfloor, pfloor, "floor witnesses must match at tic {rtic}");
        assert_eq!(rspecial, pspecial, "special witnesses must match at tic {rtic}");
    }
    eprintln!("[genlin-e2e] all {TOTAL_TICS} per-tic samples match across the record/playback pair");

    // The control: the same map, the same drive, the Vanilla tier -- the
    // documented fall-through, never firing.
    assert_never_fired(&control.samples, "control");

    let _ = std::fs::remove_dir_all(&dir);
}
