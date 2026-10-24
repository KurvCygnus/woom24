//! Demo I/O: recording (`record_demo`, `begin_recording`,
//! `write_demo_ticcmd`), playback (`defered_play_demo`, `do_play_demo`,
//! `read_demo_ticcmd`, `check_demo_status`) and benchmarking
//! (`time_demo`), plus the version-code wrapper. The vanilla byte layout
//! matches vanilla Doom exactly (4 bytes per tic non-longtics, 5 bytes
//! longtics) so demos remain bit-compatible with the original DOS engine;
//! the Boom 2.02 layout (F2-M3-T6) is the 109-byte header + the same
//! 4-byte tic stream with Boom's round-half-up turn-byte bias, armed by
//! `-complevel boom -record`; the MBF 2.03 layout (F2-M4-T6) is Boom's
//! 109-byte header with the v203 options extension (the AI knobs +
//! comp[32]) and the same biased tic stream, armed by
//! `-complevel mbf -record`. MBF playback (F2-M4) parses the same layout
//! through the compat codec.
//!
//! All of it is demo-synchronization surface whole-body (F10 wave C3
//! adjudication) -- this file IS the demo stream's reader and writer.
//! The bodies moved verbatim from pre-split `g_game.rs` (the pure read
//! core lives in `dtmc::read_demo_ticcmd_bytes`; `read_demo_ticcmd`
//! keeps its inlined body verbatim); see the module root for the
//! mapping table.

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};

use crate::doom::compat::demo::{
    boom_bug_compat, clear_boom_demo_state, detect_outcome, explicit_format, latch_boom_demo_state,
    latch_mbf_demo_state, parse_boom_header, parse_mbf21_header, parse_mbf_header, strict_demo,
    BoomOptions, DetectOutcome, DetectionPolicy, DemoFormat, Mbf21HeaderError, MbfDemoState,
    BOOM_GAME_OPTION_SIZE, BOOM_PLAYERS_TOTAL, BOOM_SIGNATURE, BOOM_VERSION, MBF21_COMP_TOTAL,
    MBF21_COMP_TRANSLATION, MBF21_GAME_OPTION_SIZE, MBF21_SIGNATURE, MBF21_VERSION, MBF_SIGNATURE,
    MBF_VERSION,
};
use crate::doom::compat::{live_complevel, set_live_complevel, Complevel};
use crate::doom::crt::{c_printf3, c_snprintf1, c_snprintf2};
use crate::doom::d_loop::gametic;
use crate::doom::d_main::{fastparm, nomonsters, respawnparm, D_AdvanceDemo};
use crate::doom::d_player::{TiccmdT, MAXPLAYERS};
use crate::doom::doomstat::gameversion;
use crate::doom::i_system::I_Error;
use crate::doom::i_timer::I_GetTime;
use crate::doom::m_argv::{myargv, M_CheckParm, M_CheckParmWithArgs};
use crate::doom::m_misc::{M_snprintf_clamp, M_WriteFile};
use crate::doom::w_wad::{W_CacheLumpName, W_CheckNumForName, W_LumpLength, W_ReleaseLumpName};
use crate::doom::z_zone::{Z_Free, Z_Malloc, PU_STATIC};
use crate::i_error;

use super::actions::init_new as G_InitNew;
use super::consts::{boolean, byte, ga_nothing, ga_playdemo, skill_t, DEMOMARKER};
use super::state::{
    consoleplayer, deathmatch, defdemoname, demobuffer, demoname, demoend, demo_p, demoplayback,
    demorecording, gameaction, gameepisode, gamemap, gameskill, longtics, lowres_turn,
    mbf_demo_load_basetic, netdemo, netgame, nodrawers, playeringame, players, precache, shorttics,
    singledemo, starttime, timingdemo, usergame, vanilla_demo_limit,
};

use self::{
    check_demo_status as G_CheckDemoStatus, read_demo_ticcmd as G_ReadDemoTiccmd,
    vanilla_version_code as G_VanillaVersionCode,
};

/// Buffer for `DemoVersionDescription` (static local in `G_DoPlayDemo`).
static mut DEMOVERSIONBUF: [c_char; 16] = [0; 16];

// ---------------------------------------------------------------------------
// External function and variable declarations
// ---------------------------------------------------------------------------

extern "C"
{
    /// Engine-wide clean shutdown from `i_system.c` (used by single demos).
    fn I_Quit() -> !;
}

// ---------------------------------------------------------------------------
// G_ReadDemoTiccmd  <- CRITICAL for demo accuracy
// ---------------------------------------------------------------------------

/// Read one tic command from the demo buffer into `cmd`.
///
/// * Non-longtics: 4 bytes (`forwardmove`, `sidemove`, `angleturn-hi`,
///   `buttons`).
/// * Longtics: 5 bytes (`forwardmove`, `sidemove`, `angleturn-lo`,
///   `angleturn-hi`, `buttons`).
///
/// The `angleturn` encoding matches vanilla exactly:
///
/// * Non-longtics: the byte is read as **unsigned**, then shifted left 8 -
///   fits `[-32768, 32512]`.
/// * Longtics: two bytes little-endian, with each byte read unsigned (no
///   sign extension on the individual bytes).
///
/// If the next byte is `DEMOMARKER` (0x80), the read instead calls
/// `G_CheckDemoStatus` to wrap up the demo and returns without touching
/// `cmd`. The parameterised cursor math is pinned in
/// `dtmc::read_demo_ticcmd_bytes`'s baseline vectors.
///
/// # Safety
/// Reads through `demo_p` and writes through `cmd`. Both must be valid.
/// The C symbol is pinned (`G_ReadDemoTiccmd`) so the wasm export set
/// stays byte-identical.
#[doc(alias = "G_ReadDemoTiccmd")]
#[export_name = "G_ReadDemoTiccmd"]
pub unsafe extern "C" fn read_demo_ticcmd(cmd: *mut TiccmdT)
{
    if *demo_p == DEMOMARKER
    {
        G_CheckDemoStatus();
        return;
    }

    let cmd = &mut *cmd;

    // forwardmove: byte reinterpreted as signed char
    cmd.forwardmove = (*demo_p) as i8;
    demo_p = demo_p.add(1);

    // sidemove: byte reinterpreted as signed char
    cmd.sidemove = (*demo_p) as i8;
    demo_p = demo_p.add(1);

    if longtics != 0
    {
        // Little-endian 16-bit value; each byte read as unsigned
        let lo = *demo_p;
        demo_p = demo_p.add(1);
        let hi = *demo_p;
        demo_p = demo_p.add(1);
        // Matches C: angleturn = lo; angleturn |= hi << 8;
        cmd.angleturn = (lo as i16) | ((hi as i16) << 8);
    }
    else
    {
        // Non-longtics: one byte read as UNSIGNED, shifted left 8
        // C: cmd->angleturn = ((unsigned char)*demo_p++) << 8
        let byte = *demo_p;
        demo_p = demo_p.add(1);
        cmd.angleturn = ((byte as u32) << 8) as i16;
    }

    // buttons: unsigned byte
    cmd.buttons = *demo_p;
    demo_p = demo_p.add(1);
}

// ---------------------------------------------------------------------------
// IncreaseDemoBuffer (static)
// ---------------------------------------------------------------------------

/// Double the size of the demo buffer (used only when `vanilla_demo_limit`
/// is off, to allow recording arbitrarily long demos).
///
/// Allocates a new `Z_Malloc` block of twice the current size, copies the
/// existing demo data over, frees the old buffer and rebases `demobuffer`,
/// `demo_p` and `demoend` onto the new allocation.
///
/// # Safety
/// All three demo pointer globals must be in a consistent state pointing
/// into the same allocation before the call.
#[doc(alias = "IncreaseDemoBuffer")]
unsafe fn increase_demo_buffer()
{
    let current_length = demoend.offset_from(demobuffer) as c_int;
    let new_length = current_length * 2;
    let new_demobuffer = Z_Malloc(new_length, PU_STATIC, std::ptr::null_mut()) as *mut byte;
    let new_demop = new_demobuffer.add(demo_p.offset_from(demobuffer) as usize);
    std::ptr::copy_nonoverlapping(demobuffer, new_demobuffer, current_length as usize);
    Z_Free(demobuffer as *mut c_void);
    demobuffer = new_demobuffer;
    demo_p = new_demop;
    demoend = demobuffer.add(new_length as usize);
}

// ---------------------------------------------------------------------------
// G_WriteDemoTiccmd
// ---------------------------------------------------------------------------

/// Append `cmd` to the demo buffer using the same byte layout as
/// [`read_demo_ticcmd`] (4 bytes vanilla, 5 bytes longtics).
///
/// Pressing the `key_demo_quit` ends recording immediately via
/// `G_CheckDemoStatus`. After writing, the demo cursor is rewound and the
/// just-written record is read back through `G_ReadDemoTiccmd` so the
/// recorded value is exactly what playback will see (round-trip
/// consistency).
///
/// If the cursor approaches `demoend - 16`, either `G_CheckDemoStatus` ends
/// recording (vanilla limit on) or `increase_demo_buffer` grows the buffer
/// (vanilla limit off).
///
/// # Safety
/// Writes through `demo_p` and reads back through it; requires the demo
/// buffer to have at least 16 bytes of headroom or `vanilla_demo_limit == 0`.
/// The C symbol is pinned (`G_WriteDemoTiccmd`) so the wasm export set
/// stays byte-identical.
#[doc(alias = "G_WriteDemoTiccmd")]
#[export_name = "G_WriteDemoTiccmd"]
pub unsafe extern "C" fn write_demo_ticcmd(cmd: *mut TiccmdT)
{
    use crate::doom::m_controls::key_demo_quit;

    if super::ticcmd::GAMEKEYDOWN[key_demo_quit as usize] != 0 { G_CheckDemoStatus(); }

    let cmd = &*cmd;
    let demo_start = demo_p;

    *demo_p = cmd.forwardmove as byte;
    demo_p = demo_p.add(1);
    *demo_p = cmd.sidemove as byte;
    demo_p = demo_p.add(1);

    if longtics != 0
    {
        *demo_p = (cmd.angleturn & 0xff) as byte;
        demo_p = demo_p.add(1);
        *demo_p = ((cmd.angleturn >> 8) & 0xff) as byte;
        demo_p = demo_p.add(1);
    }
    else
    {
        //* The turn byte: vanilla truncates (`cmd->angleturn >> 8`, the
        //* writer shape this body moved from); the Boom AND MBF writers
        //* round-half-up (`(cmd->angleturn+128)>>8`, boom g_game.c:1762 /
        //* mbf g_game.c:754). The bytes differ exactly for non-multiples
        //* of 256 (+640: Boom/MBF 3 -> decodes 768, vanilla 2 -> 512) and
        //* agree elsewhere. Keyed on the live tier: a vanilla recording
        //* runs Vanilla here, so the vanilla bytes are untouched; only
        //* the `-complevel boom|mbf -record` sessions (tiers armed by
        //* `record_demo`) land in the biased arm. The read-back below
        //* then feeds the ROUNDED value to the sim -- reference-faithful
        //* for both tiers, no residual carry (neither port has
        //* `lowres_turn` at these tiers).
        if live_complevel() == Complevel::Boom || live_complevel() == Complevel::Mbf
        {
            *demo_p = ((i32::from(cmd.angleturn) + 128) >> 8) as byte;
        }
        else
        {
            *demo_p = (cmd.angleturn >> 8) as byte;
        }
        demo_p = demo_p.add(1);
    }

    *demo_p = cmd.buttons;
    demo_p = demo_p.add(1);

    // Reset demo pointer — write then re-read to validate consistency
    demo_p = demo_start;

    if demo_p > demoend.sub(16)
    {
        if vanilla_demo_limit != 0
        {
            G_CheckDemoStatus();
            return;
        }
        else { increase_demo_buffer(); }
    }

    G_ReadDemoTiccmd(cmd as *const TiccmdT as *mut TiccmdT);
}

// ---------------------------------------------------------------------------
// G_RecordDemo / G_VanillaVersionCode / G_BeginRecording
// ---------------------------------------------------------------------------

/// Start recording a demo to `name.lmp`.
///
/// Allocates the demo buffer (default 128 KiB, overridable via the
/// `-maxdemo <kib>` command-line argument), constructs the output filename
/// by appending `.lmp`, and sets `demorecording = 1`. `usergame` is cleared
/// so save/load menus are disabled during recording.
///
/// F2-M3-T6 arming (disclosed): an explicit `-complevel boom` turns
/// `-record` into a Boom-format recording and arms the Boom tier for the
/// whole session -- the dsda shape, where the complevel selects the
/// recording format (`dsda g_game.c:3429-3446`) and the engine is Boom
/// from process start. The latch runs HERE, before boot's `G_InitNew`, so
/// the recorded session's map-setup RNG draws go through the same per-class
/// generator the playback session will run after detecting the 202 header;
/// latching any later would desync the roundtrip at setup. Plain `-record`
/// (no Boom selection) keeps the Vanilla tier and the byte-identical
/// vanilla writer.
///
/// F2-M4-T6 extends the same arming to `-complevel mbf`: the MBF session
/// state ([`session_mbf_state`], the reference config defaults) and the
/// Boom-prefix options are latched and the `Complevel::Mbf` tier armed
/// before boot's `G_InitNew`, so the 62-class RNG and the AI knobs run
/// the session the playback side reconstructs from the written header.
/// The latch values are exactly the bytes [`begin_recording_mbf`] writes
/// -- the M3-T6 precedent (recorded header options equal the session
/// values) carried to the wider block.
///
/// F3-C C1 extends the same arming to `-complevel mbf21` (dsda's own
/// `-complevel` value, `dsda/settings.c:71-73`): the MBF21 session state
/// ([`session_mbf21_state`], the `default_latest_options` store) and the
/// forced-trio prefix ([`session_boom21_options`]) are latched and the
/// `Complevel::Mbf21` tier armed -- the 221 recording arming.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string. The C symbol is pinned
/// (`G_RecordDemo`) so the wasm export set stays byte-identical.
#[doc(alias = "G_RecordDemo")]
#[export_name = "G_RecordDemo"]
pub unsafe extern "C" fn record_demo(name: *mut c_char)
{
    usergame = 0;

    // The compatibility byte a recording writes is the cfg default
    // (`boom m_misc.c:198-199`, 0 = Boom fixes); the session options are
    // the engine-effective values `session_boom_options` documents.
    if explicit_format() == Some(DemoFormat::Boom)
    {
        latch_boom_demo_state(false, session_boom_options());
        set_live_complevel(Complevel::Boom);
    }
    if explicit_format() == Some(DemoFormat::Mbf)
    {
        latch_boom_demo_state(false, session_boom_options());
        latch_mbf_demo_state(session_mbf_state());
        set_live_complevel(Complevel::Mbf);
    }
    //* F3-C C1: the MBF21 arm extends the same arming shape. The tier is
    //* latched before boot's `G_InitNew` (the M3/M4 boot-order
    //* discipline), the session state is exactly what
    //* [`begin_recording_mbf21`] writes into the 90-byte header, and
    //* `mbf_demo_load_basetic`'s write gate (the RNG-class query) is
    //* live through the Mbf21 profile row.
    if explicit_format() == Some(DemoFormat::Mbf21)
    {
        latch_boom_demo_state(false, session_boom21_options());
        latch_mbf_demo_state(session_mbf21_state());
        set_live_complevel(Complevel::Mbf21);
    }

    let name_len = libc::strlen(name);
    let demoname_size = name_len + 5;
    demoname = Z_Malloc(demoname_size as c_int, PU_STATIC, std::ptr::null_mut()) as *mut c_char;
    M_snprintf_clamp(
        demoname,
        demoname_size,
        c_snprintf1(demoname, demoname_size, c"%s.lmp".as_ptr(), name),
    );
    let mut maxsize: c_int = 0x20000;
    let i = M_CheckParmWithArgs(c"-maxdemo".as_ptr().cast_mut(), 1);
    if i != 0
    {
        maxsize = libc::atoi(*myargv.add(i as usize + 1) as *const c_char);
        maxsize *= 1024;
    }
    demobuffer = Z_Malloc(maxsize, PU_STATIC, std::ptr::null_mut()) as *mut byte;
    demoend = demobuffer.add(maxsize as usize);
    demorecording = 1;
}

/// Return the single-byte demo version code corresponding to the active
/// [`gameversion`] (e.g. 109 for v1.9 and every later vanilla variant).
///
/// Raises `I_Error` for v1.2, which never had a demo version code. Thin
/// wrapper over the pure table in [`super::dtmc::vanilla_version_code_for`].
///
/// # Safety
/// Reads the `gameversion` global. The C symbol is pinned
/// (`G_VanillaVersionCode`) so the wasm export set stays byte-identical.
#[doc(alias = "G_VanillaVersionCode")]
#[export_name = "G_VanillaVersionCode"]
pub unsafe extern "C" fn vanilla_version_code() -> c_int { super::dtmc::vanilla_version_code_for(gameversion) }

/// Write the demo file header (version byte, skill, episode, map,
/// deathmatch / respawn / fast / nomonsters flags, console player and
/// per-slot playeringame bytes) at the start of the demo buffer.
///
/// Honours the `-longtics` command-line flag: when set, writes the special
/// `DOOM_191_VERSION` marker and disables [`lowres_turn`], so each tic
/// stores `angleturn` in 2 bytes instead of 1.
///
/// F2-M3-T6: keyed on the Boom tier being LIVE at recording start
/// (`record_demo` armed it from the explicit `-complevel boom`), the
/// 109-byte Boom-format header is written instead ([`begin_recording_boom`]
/// -- which also clears `longtics`, since Boom demos never run longtics).
/// F2-M4-T6 adds the mirror MBF dispatch: the live `Complevel::Mbf` tier
/// selects [`begin_recording_mbf`] (203 + signature + the v203 options
/// extension). Plain `-record` sees the Vanilla tier and takes the
/// vanilla path below, byte-identical to the pre-M3 writer.
///
/// # Safety
/// Mutates `longtics`, `lowres_turn`, the demo cursor and the demo buffer.
/// The C symbol is pinned (`G_BeginRecording`) so the wasm export set
/// stays byte-identical.
#[doc(alias = "G_BeginRecording")]
#[export_name = "G_BeginRecording"]
pub unsafe extern "C" fn begin_recording()
{
    use crate::doom::c_ffi::DOOM_191_VERSION;

    if live_complevel() == Complevel::Boom
    {
        begin_recording_boom();
        return;
    }
    if live_complevel() == Complevel::Mbf
    {
        begin_recording_mbf();
        return;
    }
    if live_complevel() == Complevel::Mbf21
    {
        begin_recording_mbf21();
        return;
    }

    longtics = (M_CheckParm(c"-longtics".as_ptr().cast_mut()) != 0) as boolean;
    lowres_turn = (longtics == 0) as boolean;

    demo_p = demobuffer;

    if longtics != 0 { *demo_p = DOOM_191_VERSION as byte; }
    else { *demo_p = G_VanillaVersionCode() as byte; }
    demo_p = demo_p.add(1);

    *demo_p = gameskill as byte;
    demo_p = demo_p.add(1);
    *demo_p = gameepisode as byte;
    demo_p = demo_p.add(1);
    *demo_p = gamemap as byte;
    demo_p = demo_p.add(1);
    *demo_p = deathmatch as byte;
    demo_p = demo_p.add(1);
    *demo_p = respawnparm as byte;
    demo_p = demo_p.add(1);
    *demo_p = fastparm as byte;
    demo_p = demo_p.add(1);
    *demo_p = nomonsters as byte;
    demo_p = demo_p.add(1);
    *demo_p = consoleplayer as byte;
    demo_p = demo_p.add(1);

    for i in 0..MAXPLAYERS
    {
        *demo_p = playeringame[i] as byte;
        demo_p = demo_p.add(1);
    }
}

/// The Boom-format recording-session options block (the writer half of
/// `G_WriteOptions`, `boom g_game.c:1803-1842`): the values the recorded
/// session actually runs with -- the engine's effective behavior is the
/// truth a recorded header must carry, not Boom's cfg defaults. Our Boom
/// tier keeps vanilla-exact answers for every option this engine does not
/// implement, so those bytes are 0: `monsters_remember` (targets drop on
/// death, the vanilla AI), `variable_friction` (fixed `ORIG_FRICTION`, the
/// T_Friction deferment window), `weapon_recoil` / `allow_pushers` (no
/// port at any tier). `demo_insurance` is the latched setting (0): Boom's
/// insurance-on-for-recording cfg semantics (`d_main.c:1633`, cfg default
/// 2) are the annex §6 OUT list, and writing the value the session actually
/// reseeded with keeps record and playback symmetric (the boot-order note
/// on [`record_demo`]). `player_bobbing` is 1 (the engine bobs, the same
/// answer `P_CalcHeight`'s `None` arm gives); `respawnparm` /
/// `fastparm` / `nomonsters` are the live session latches; `rngseed` is
/// the engine seed every reseed ran with.
///
/// # Safety
/// Reads the `d_main` session latches (`respawnparm` / `fastparm` /
/// `nomonsters`); both callers run inside the boot-driven record path,
/// after the parm pass initialized them.
unsafe fn session_boom_options() -> BoomOptions
{
    BoomOptions
    {
        monsters_remember: 0,
        variable_friction: 0,
        weapon_recoil: 0,
        allow_pushers: 0,
        player_bobbing: 1,
        respawnparm: respawnparm as u8,
        fastparm: fastparm as u8,
        nomonsters: nomonsters as u8,
        demo_insurance: 0,
        rngseed: crate::doom::m_random::boom::default_rng_seed(),
    }
}

/// Write the Boom-format demo header at the start of the demo buffer
/// (F2-M3-T6, the writer mirror of [`read_boom_header_fields`] /
/// `G_BeginRecording`, `boom g_game.c:1886-1924`): version 202, the
/// 6-byte signature, the compatibility byte (the session's
/// `boom_bug_compat`, cfg default 0), the five gameplay bytes, the
/// 64-byte options block ([`session_boom_options`]), the four
/// playeringame bytes and the 28-byte `MIN_MAXPLAYERS` pad -- 109 bytes,
/// then the continuous 4-byte tic stream ([`write_demo_ticcmd`] with the
/// Boom turn-byte bias) ending in the single `DEMOMARKER`.
///
/// Boom demos never run longtics and never build-time quantize turns:
/// `longtics` is cleared unconditionally (a stray `-longtics` parm is
/// ignored -- `dsda g_game.c:3365`) and `lowres_turn` is cleared -- full
/// 16-bit turns are built, and the writer's round-half-up bias IS the
/// quantization (`boom g_game.c:1762`).
///
/// # Safety
/// Mutates `longtics`, `lowres_turn`, the demo cursor and the demo
/// buffer; the caller guarantees the recording buffer (>= 109 bytes).
unsafe fn begin_recording_boom()
{
    longtics = 0;
    lowres_turn = 0;

    demo_p = demobuffer;

    *demo_p = BOOM_VERSION as byte;
    demo_p = demo_p.add(1);
    for b in BOOM_SIGNATURE
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }
    *demo_p = boom_bug_compat() as byte;
    demo_p = demo_p.add(1);
    *demo_p = gameskill as byte;
    demo_p = demo_p.add(1);
    *demo_p = gameepisode as byte;
    demo_p = demo_p.add(1);
    *demo_p = gamemap as byte;
    demo_p = demo_p.add(1);
    *demo_p = deathmatch as byte;
    demo_p = demo_p.add(1);
    *demo_p = consoleplayer as byte;
    demo_p = demo_p.add(1);

    // The 64-byte options block (offsets 13..77): the fixed flag order,
    // the reserved zero at offset 4 both sides skip, the big-endian
    // rngseed, zero padding (`boom g_game.c:1835-1836`).
    let options = session_boom_options();
    let mut block = [0u8; BOOM_GAME_OPTION_SIZE];
    block[0] = options.monsters_remember;
    block[1] = options.variable_friction;
    block[2] = options.weapon_recoil;
    block[3] = options.allow_pushers;
    block[4] = 0;
    block[5] = options.player_bobbing;
    block[6] = options.respawnparm;
    block[7] = options.fastparm;
    block[8] = options.nomonsters;
    block[9] = options.demo_insurance;
    block[10..14].copy_from_slice(&options.rngseed.to_be_bytes());
    for b in block
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }

    for i in 0..MAXPLAYERS
    {
        *demo_p = playeringame[i] as byte;
        demo_p = demo_p.add(1);
    }
    for _ in MAXPLAYERS..BOOM_PLAYERS_TOTAL
    {
        *demo_p = 0;
        demo_p = demo_p.add(1);
    }
}

/// The MBF recording-session AI state (F2-M4-T6, the [`session_boom_options`]
/// precedent carried to the v203 options extension): the values the recorded
/// session actually runs with -- [`record_demo`] latches exactly this state
/// before boot's `G_InitNew`, and [`begin_recording_mbf`] writes exactly
/// these bytes -- never MBF's cfg-file tables (this engine has none).
///
/// F3-B item 7 rewires the SOURCE from hard-coded literals to the
/// cfg-plumbed engine-effective row: `compat::options`' parm-pass latch
/// (boot's `-record` arm, the boom d_main.c:1633 shape) installs the
/// m_misc.c defaults + the `-dog(s)` argv overlay before this read, so a
/// non-default cfg value reaches the recorded header AND the session sim
/// identically (the boot-order roundtrip proof pins it). At a stock boot
/// the row IS the m_misc.c defaults table, so the recorded bytes are
/// unchanged from the T6 literals (the goldens stay unmoved):
///
/// * the eight knobs are the `m_misc.c` defaults-table rows:
///   `monster_infighting` 1 (`:239-243`), `player_helpers` 0 (`:283-287`),
///   `friend_distance` 128 (`:289-293`), `monster_backing` 0 (`:246-249`),
///   `monster_avoid_hazards` 1 (`:253-256`), `monster_friction` 1
///   (`:267-270`), `help_friends` 1 (`:274-277`), `dog_jumping` 1
///   (`:296-300`), `monkeys` 0 (`:260-263`) -- with `dogs` narrowed by
///   the parm-pass latch's `dogs = netgame ? 0 : G_GetHelpers()` overlay
///   (mbf g_game.c:1847; this session is single-player with no `-dogs`
///   parm, so the `player_helpers` 0 stands).
/// * `distfriend` is the plain config int 128 (`doomstat.c:96`,
///   `G_ReloadDefaults` copies it verbatim, mbf g_game.c:1851): the
///   `<< FRACBITS` happens at the CONSUMER (`distfriend << FRACBITS >
///   dist`, mbf p_enemy.c:672), not before the demo write -- the writer
///   stores the raw int's low 16 bits big-endian (`:2091-2092`), so the
///   wire pair is `00 80`, read back as 128.
/// * the comp vector is the all-zero `default_comp` row (`doomstat.c:50`,
///   zero-initialized storage; `G_ReloadDefaults` `memcpy`, mbf
///   g_game.c:1889) -- MBF's own default comp row, report §3.2. The
///   reference's per-flag comp cfg rows (`comp_zombie` etc., m_misc.c
///   :421+) are deliberately NOT plumbed: the all-zero row is the landed
///   dsda level-11 adjudication (report §3.2) and the goldens pin it.
///
/// # Safety
/// Reads the same session globals as [`session_boom_options`] (via the
/// shared Boom-prefix block) plus the compat cfg row; both callers run
/// inside the boot-driven record path, after the parm pass initialized
/// them.
unsafe fn session_mbf_state() -> MbfDemoState
{
    MbfDemoState
    {
        knobs: crate::doom::compat::options::cfg_knobs(),
        comp: [0; 32],
    }
}

/// Write the MBF-format demo header at the start of the demo buffer
/// (F2-M4-T6, the writer mirror of [`read_mbf_header_fields`] /
/// `G_BeginRecording`, `mbf g_game.c:2249-2287`): version 203, the 6-byte
/// MBF signature, the obsolete compatibility byte, the five gameplay
/// bytes, the 64-byte options block (the Boom-identical prefix from
/// [`session_boom_options`] + the v203 extension from [`session_mbf_state`],
/// `mbf g_game.c:2044-2126` -- comp bytes written `!= 0`, `:2110-2114`,
/// pad zero to 64), the four playeringame bytes and the 28-byte
/// `MIN_MAXPLAYERS` pad -- Boom's exact 109 bytes, then the continuous
/// 4-byte tic stream ending in the single `DEMOMARKER`.
///
/// MBF demos never run longtics (`no longtics exists anywhere in
/// reference/mbf/src`, report §1.4): `longtics` is cleared unconditionally
/// (a stray `-longtics` parm is ignored, the Boom-tier shape) and
/// `lowres_turn` is cleared -- the writer's round-half-up bias IS the
/// quantization (`(cmd->angleturn+128)>>8`, mbf g_game.c:754).
///
/// # Safety
/// Mutates `longtics`, `lowres_turn`, the demo cursor and the demo
/// buffer; the caller guarantees the recording buffer (>= 109 bytes).
unsafe fn begin_recording_mbf()
{
    longtics = 0;
    lowres_turn = 0;

    demo_p = demobuffer;

    *demo_p = MBF_VERSION as byte;
    demo_p = demo_p.add(1);
    for b in MBF_SIGNATURE
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }
    // The obsolete compatibility byte: written for wire shape only -- every
    // reader skips its value at 203 (`mbf g_game.c:2266` writes the cfg
    // `compatibility` flag, which `G_ReloadDefaults` forced false, mbf
    // g_game.c:1888; dsda: "has no meaning in mbf+", dsda g_game.c:3402-3405).
    *demo_p = 0;
    demo_p = demo_p.add(1);
    *demo_p = gameskill as byte;
    demo_p = demo_p.add(1);
    *demo_p = gameepisode as byte;
    demo_p = demo_p.add(1);
    *demo_p = gamemap as byte;
    demo_p = demo_p.add(1);
    *demo_p = deathmatch as byte;
    demo_p = demo_p.add(1);
    *demo_p = consoleplayer as byte;
    demo_p = demo_p.add(1);

    // The 64-byte options block (offsets 13..77): the Boom-identical 14-byte
    // prefix, then the v203 extension at [14..58] (the writer order of mbf
    // g_game.c:2075-2114: knobs, distfriend big-endian, comp[32] as 0/1),
    // zero pad to 64.
    let options = session_boom_options();
    let state = session_mbf_state();
    let mut block = [0u8; BOOM_GAME_OPTION_SIZE];
    block[0] = options.monsters_remember;
    block[1] = options.variable_friction;
    block[2] = options.weapon_recoil;
    block[3] = options.allow_pushers;
    block[4] = 0;
    block[5] = options.player_bobbing;
    block[6] = options.respawnparm;
    block[7] = options.fastparm;
    block[8] = options.nomonsters;
    block[9] = options.demo_insurance;
    block[10..14].copy_from_slice(&options.rngseed.to_be_bytes());
    block[14] = state.knobs.monster_infighting;
    block[15] = state.knobs.dogs;
    block[16] = 0;
    block[17] = 0;
    block[18] = (state.knobs.distfriend >> 8) as u8;
    block[19] = (state.knobs.distfriend & 0xff) as u8;
    block[20] = state.knobs.monster_backing;
    block[21] = state.knobs.monster_avoid_hazards;
    block[22] = state.knobs.monster_friction;
    block[23] = state.knobs.help_friends;
    block[24] = state.knobs.dog_jumping;
    block[25] = state.knobs.monkeys;
    for (i, b) in block[26..58].iter_mut().enumerate()
    {
        *b = u8::from(state.comp[i] != 0);
    }
    for b in block
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }

    for i in 0..MAXPLAYERS
    {
        *demo_p = playeringame[i] as byte;
        demo_p = demo_p.add(1);
    }
    for _ in MAXPLAYERS..BOOM_PLAYERS_TOTAL
    {
        *demo_p = 0;
        demo_p = demo_p.add(1);
    }
}

/// The MBF21 recording-session options prefix (F3-C C1, the
/// [`session_boom_options`] precedent carried to the 221 wire): the
/// values the recorded session actually runs with, plus the reference's
/// forced trio -- `variable_friction = 1`, `allow_pushers = 1`,
/// `demo_insurance = 0` ("not configurable in mbf21", `dsda
/// options.c:415-417`): the values are NOT on the 221 wire, but the
/// latched latch ([`latch_boom_demo_state`]) feeds the friction
/// engine's runtime gate and the demo-insurance reads, so the latch
/// must carry what the reference forces. The wire-carried flags follow
/// the engine-effective constants (`monsters_remember` /
/// `weapon_recoil` 0 -- no port at any tier; `player_bobbing` 1) and
/// the live session latches; `rngseed` is the engine seed.
///
/// # Safety
/// Reads the `d_main` session latches; both callers run inside the
/// boot-driven record path, after the parm pass initialized them.
unsafe fn session_boom21_options() -> BoomOptions
{
    BoomOptions
    {
        monsters_remember: 0,
        variable_friction: 1,
        weapon_recoil: 0,
        allow_pushers: 1,
        player_bobbing: 1,
        respawnparm: respawnparm as u8,
        fastparm: fastparm as u8,
        nomonsters: nomonsters as u8,
        demo_insurance: 0,
        rngseed: crate::doom::m_random::boom::default_rng_seed(),
    }
}

/// The MBF21 recording-session state (F3-C C1, the
/// [`session_mbf_state`] precedent carried to the 221 wire): the knobs
/// and comp row the recorded session actually runs with --
/// [`crate::doom::compat::options::mbf21_cfg_state`], the dsda
/// `default_latest_options` store (dsda options.c:105-151) overlaid by
/// the OPTIONS-lump rows parsed at boot and the parm-pass argv overlay
/// (`init_from_cfg_and_argv`, the G_ReloadDefaults `dogs` derivation,
/// dsda g_game.c:2792). The comp row's five flipped flags (pursuit/
/// zombie/ledgeblock/friendlyspawn/reservedlineflag = 1) are the mbf21
/// defaults (`mbf21/docs/options.md:44-86`); R7 discipline: the writer
/// needs these defaults NOW, before any C3 consumer lands, or
/// self-recorded demos disagree with the reference on replay.
///
/// # Safety
/// Reads the compat cfg store; both callers run inside the boot-driven
/// record path, after the parm-pass latch initialized it.
unsafe fn session_mbf21_state() -> MbfDemoState { crate::doom::compat::options::mbf21_cfg_state() }

/// Write the MBF21-format demo header at the start of the demo buffer
/// (F3-C C1, the writer mirror of [`read_mbf21_header_fields`] /
/// `G_BeginRecording`'s mbf21 case, dsda g_game.c:3384-3424): version
/// 221, the 6-byte MBF signature, NO compatibility byte (dropped at
/// 221, `:3402-3405`), the five gameplay bytes, the 46-byte options
/// block (`dsda_WriteOptions21`, dsda options.c:371-411 -- the 21-byte
/// prefix, the count byte 25, the comp bytes written `!= 0` through
/// [`MBF21_COMP_TRANSLATION`]), the four playeringame bytes and the
/// 28-byte `FUTURE_MAXPLAYERS` pad -- 90 bytes, then the continuous
/// 5-byte tic stream (the existing longtics writer branch --
/// `longtics` is FORCED 1 here, dsda g_game.c:3386) ending in the
/// single `DEMOMARKER`.
///
/// The record-side input quantization (`shorttics`, dsda g_game.c:3387):
/// `shorttics = !(-longtics)` -- without the parm, [`super::ticcmd`]'s
/// builder rounds the built turn to 8-bit precision inside the 5-byte
/// envelope; with it, full 16-bit turns. `lowres_turn` is cleared
/// (the 4-byte-writer bias has no 221 role).
///
/// # Safety
/// Mutates `longtics`, `lowres_turn`, `shorttics`, the demo cursor and
/// the demo buffer; the caller guarantees the recording buffer
/// (>= 90 bytes).
unsafe fn begin_recording_mbf21()
{
    longtics = 1;
    lowres_turn = 0;
    shorttics = (M_CheckParm(c"-longtics".as_ptr().cast_mut()) == 0) as boolean;

    demo_p = demobuffer;

    *demo_p = MBF21_VERSION as byte;
    demo_p = demo_p.add(1);
    for b in MBF21_SIGNATURE
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }
    *demo_p = gameskill as byte;
    demo_p = demo_p.add(1);
    *demo_p = gameepisode as byte;
    demo_p = demo_p.add(1);
    *demo_p = gamemap as byte;
    demo_p = demo_p.add(1);
    *demo_p = deathmatch as byte;
    demo_p = demo_p.add(1);
    *demo_p = consoleplayer as byte;
    demo_p = demo_p.add(1);

    // The 46-byte options block (offsets 12..58): the 21-byte prefix in
    // the `dsda_WriteOptions21` order, the count byte, the comp bytes
    // through the translation table written `!= 0` (dsda
    // options.c:376-404).
    let options = session_boom21_options();
    let state = session_mbf21_state();
    let mut block = [0u8; MBF21_GAME_OPTION_SIZE];
    block[0] = options.monsters_remember;
    block[1] = options.weapon_recoil;
    block[2] = options.player_bobbing;
    block[3] = options.respawnparm;
    block[4] = options.fastparm;
    block[5] = options.nomonsters;
    block[6..10].copy_from_slice(&options.rngseed.to_be_bytes());
    block[10] = state.knobs.monster_infighting;
    block[11] = state.knobs.dogs;
    block[12] = (state.knobs.distfriend >> 8) as u8;
    block[13] = (state.knobs.distfriend & 0xff) as u8;
    block[14] = state.knobs.monster_backing;
    block[15] = state.knobs.monster_avoid_hazards;
    block[16] = state.knobs.monster_friction;
    block[17] = state.knobs.help_friends;
    block[18] = state.knobs.dog_jumping;
    block[19] = state.knobs.monkeys;
    block[20] = MBF21_COMP_TOTAL as u8;
    for (i, slot) in MBF21_COMP_TRANSLATION.iter().enumerate()
    {
        block[21 + i] = u8::from(state.comp[*slot] != 0);
    }
    for b in block
    {
        *demo_p = b as byte;
        demo_p = demo_p.add(1);
    }

    for i in 0..MAXPLAYERS
    {
        *demo_p = playeringame[i] as byte;
        demo_p = demo_p.add(1);
    }
    for _ in MAXPLAYERS..BOOM_PLAYERS_TOTAL
    {
        *demo_p = 0;
        demo_p = demo_p.add(1);
    }
}

// ---------------------------------------------------------------------------
// G_DeferedPlayDemo / DemoVersionDescription / G_DoPlayDemo
// ---------------------------------------------------------------------------

/// Defer demo playback for `name`: latch `defdemoname` and queue
/// `ga_playdemo` for the next `G_Ticker` pass.
///
/// # Safety
/// `name` must point to a NUL-terminated C string that outlives the whole
/// playback -- not just `G_DoPlayDemo` (which copies nothing and keeps the
/// pointer), but also the demo-END release (`G_CheckDemoStatus` ->
/// `W_ReleaseLumpName(defdemoname)`) at the marker tic, after the boot
/// frame that passed it has long returned. The `-playdemo` boot passes
/// `d_main`'s boot-owned `demolumpname` static for exactly this reason.
/// The C symbol is pinned (`G_DeferedPlayDemo`) so the wasm export set
/// stays byte-identical.
#[doc(alias = "G_DeferedPlayDemo")]
#[export_name = "G_DeferedPlayDemo"]
pub unsafe extern "C" fn defered_play_demo(name: *const c_char)
{
    defdemoname = name as *mut c_char;
    gameaction = ga_playdemo;
}

/// Map a demo version byte to a human-readable engine identifier
/// (`"v1.9"`, `"v1.6/v1.666"`, etc.).
///
/// Unknown values in the range 0..=4 are treated as pre-v1.4 IWAD demos and
/// labelled `"v1.0/v1.1/v1.2"`. Anything else is formatted into the
/// `DEMOVERSIONBUF` static as `"major.minor (unknown)"` and a pointer into
/// that buffer is returned (mirroring the C function's use of a static
/// `resultbuf`).
///
/// # Safety
/// Writes the `DEMOVERSIONBUF` static; the returned pointer is invalidated
/// by the next call.
unsafe fn demo_version_description(version: c_int) -> *const c_char
{
    match version
    {
        104 => c"v1.4".as_ptr(),
        105 => c"v1.5".as_ptr(),
        106 => c"v1.6/v1.666".as_ptr(),
        107 => c"v1.7/v1.7a".as_ptr(),
        108 => c"v1.8".as_ptr(),
        109 => c"v1.9".as_ptr(),
        _ =>
        {
            if (0..=4).contains(&version) { c"v1.0/v1.1/v1.2".as_ptr() }
            else
            {
                M_snprintf_clamp(
                    std::ptr::addr_of_mut!(DEMOVERSIONBUF[0]),
                    16,
                    c_snprintf2(
                        std::ptr::addr_of_mut!(DEMOVERSIONBUF[0]),
                        16,
                        c"%i.%i (unknown)".as_ptr(),
                        version / 100,
                        version % 100,
                    ),
                );
                std::ptr::addr_of!(DEMOVERSIONBUF[0])
            }
        }
    }
}

/// The vanilla-shaped header read shared by the Vanilla / Longtics /
/// Unknown detection arms (verbatim move of the pre-M3 inline block):
/// the seven gameplay bytes, the consoleplayer range guard and the four
/// playeringame bytes.
///
/// # Safety
/// Reads and advances `demo_p`; the caller guarantees the 13-byte
/// vanilla header is in bounds (it just read the version byte from the
/// same buffer).
unsafe fn read_vanilla_header_fields() -> (skill_t, c_int, c_int)
{
    let skill = *demo_p as skill_t;
    demo_p = demo_p.add(1);
    let episode = *demo_p as c_int;
    demo_p = demo_p.add(1);
    let map = *demo_p as c_int;
    demo_p = demo_p.add(1);
    deathmatch = *demo_p as c_int;
    demo_p = demo_p.add(1);
    respawnparm = *demo_p as c_int;
    demo_p = demo_p.add(1);
    fastparm = *demo_p as c_int;
    demo_p = demo_p.add(1);
    nomonsters = *demo_p as c_int;
    demo_p = demo_p.add(1);
    consoleplayer = *demo_p as c_int;
    demo_p = demo_p.add(1);
    if consoleplayer < 0 || consoleplayer >= MAXPLAYERS as c_int { I_Error(c"G_DoPlayDemo: consoleplayer %d out of range\n".as_ptr()); }

    for i in 0..MAXPLAYERS
    {
        playeringame[i] = *demo_p as boolean;
        demo_p = demo_p.add(1);
    }

    (skill, episode, map)
}

/// The Boom-format header decode (the `G_DoPlayDemo` new-versions
/// branch, `boom g_game.c:1989-2017`): parse via
/// `compat::demo::parse_boom_header`, latch the demo-scoped Boom state
/// (bug-compat byte + options block) and the `Complevel::Boom` tier,
/// apply the gameplay fields the engine owns today, and advance
/// `demo_p` onto the first tic (the tics themselves decode through the
/// unchanged vanilla 4-byte read loop -- one continuous stream, no
/// per-level blocks).
///
/// The options-block flags the engine does not consume yet stay in the
/// latched `BoomOptions`: `rngseed` feeds the Boom RNG (F2-M3-T2), the
/// behavior flags the F2-M3-T3 capability queries. `G_ReadOptions`
/// itself reloads respawnparm / fastparm / nomonsters
/// (`boom g_game.c:1866-1868`) -- those exist today and are applied
/// here. Boom's `players[i].cheats = 0` tail applies at Boom
/// (`boom g_game.c:2039-2040`; Boom-format arm only in this port -- the
/// vanilla path stays byte-identical).
///
/// A truncated header aborts through `I_Error` (corrupt demo, the same
/// policy as the consoleplayer guard).
///
/// # Safety
/// Reads and advances `demo_p` and mutates the demo-start globals;
/// `demo` must alias the cached demo lump (guaranteed for the
/// detection-routed 200-202 case; the explicitly forced case is the
/// user's command, and a too-short buffer aborts).
unsafe fn read_boom_header_fields(demo: &[u8]) -> (skill_t, c_int, c_int)
{
    let header = match parse_boom_header(demo)
    {
        Some(h) => h,
        None => I_Error(c"G_DoPlayDemo: Boom demo header truncated".as_ptr()),
    };
    latch_boom_demo_state(header.compat_byte != 0, header.options);
    set_live_complevel(Complevel::Boom);
    deathmatch = header.deathmatch as c_int;
    respawnparm = header.options.respawnparm as c_int;
    fastparm = header.options.fastparm as c_int;
    nomonsters = header.options.nomonsters as c_int;
    consoleplayer = header.consoleplayer as c_int;
    if consoleplayer < 0 || consoleplayer >= MAXPLAYERS as c_int { I_Error(c"G_DoPlayDemo: consoleplayer %d out of range\n".as_ptr()); }

    for i in 0..MAXPLAYERS
    {
        playeringame[i] = header.playeringame[i] as boolean;
    }
    // The version byte is already consumed; land on the first tic.
    demo_p = demo_p.add(header.header_len - 1);

    for i in 0..MAXPLAYERS
    {
        players[i].cheats = 0;
    }

    (header.skill as skill_t, header.episode as c_int, header.map as c_int)
}

/// The MBF-format header decode (the `G_DoPlayDemo` new-versions branch
/// at `demover >= 203`, `mbf g_game.c:1015-1034`): parse via
/// `compat::demo::parse_mbf_header`, latch the demo-scoped MBF state
/// (the v203 options extension: the 8 AI knobs + distfriend + comp[32])
/// and the `Complevel::Mbf` tier, apply the gameplay fields the engine
/// owns today, and advance `demo_p` onto the first tic (the tics
/// themselves decode through the unchanged vanilla 4-byte read loop --
/// MBF has no longtics anywhere; one continuous stream, no per-level
/// blocks, report §1.4).
///
/// The header byte 7 compatibility flag is read-and-ignored (OBSOLETE at
/// 203; dsda skips its value, `dsda g_game.c:3782`) -- the Boom latch
/// receives `false` (the fixes arm), not the byte. The Boom-prefix
/// options (block [0..14], byte-identical to Boom's) are latched like
/// the Boom codec latches its options: the Boom RNG reads
/// `boom_options().rngseed` during MBF playback too, and `demo_insurance`
/// must not silently read 0 (review round F3 -- without the latch a
/// custom-seed MBF demo desyncs at 1993). `respawnparm` / `fastparm` /
/// `nomonsters` reload into their globals as at Boom. The v203
/// extension bytes the engine does not consume yet stay in the latched
/// `MbfDemoState` for the F2-M4-T3 gate-C queries. MBF's second
/// `G_ReadOptions(option_p)` after `G_InitNew` (`mbf g_game.c:1063-1068`)
/// exists for OPTIONS-lump support, which this port does not have --
/// the re-read is a documented deferment (report R6).
///
/// A truncated header aborts through `I_Error` (corrupt demo, the same
/// policy as the Boom codec's and the consoleplayer guard).
///
/// # Safety
/// Reads and advances `demo_p` and mutates the demo-start globals;
/// `demo` must alias the cached demo lump (guaranteed for the
/// detection-routed 203-'M' case; the explicitly forced case is the
/// user's command, and a too-short buffer aborts).
unsafe fn read_mbf_header_fields(demo: &[u8]) -> (skill_t, c_int, c_int)
{
    let header = match parse_mbf_header(demo)
    {
        Some(h) => h,
        None => I_Error(c"G_DoPlayDemo: MBF demo header truncated".as_ptr()),
    };
    // The Boom-prefix options are latched exactly like the Boom codec
    // latches its options (review round F3): `boom_options().rngseed`
    // feeds the Boom RNG and `demo_insurance` reads it during MBF
    // playback too. The obsolete compat byte latches `false` (the
    // fixes arm) -- the gate-B queries then answer the Boom byte-0
    // arms at this tier, which is what MBF comp-0 reproduces.
    latch_boom_demo_state(false, header.options);
    latch_mbf_demo_state(header.extension);
    set_live_complevel(Complevel::Mbf);
    deathmatch = header.deathmatch as c_int;
    respawnparm = header.options.respawnparm as c_int;
    fastparm = header.options.fastparm as c_int;
    nomonsters = header.options.nomonsters as c_int;
    consoleplayer = header.consoleplayer as c_int;
    if consoleplayer < 0 || consoleplayer >= MAXPLAYERS as c_int { I_Error(c"G_DoPlayDemo: consoleplayer %d out of range\n".as_ptr()); }

    for i in 0..MAXPLAYERS
    {
        playeringame[i] = header.playeringame[i] as boolean;
    }
    // The version byte is already consumed; land on the first tic.
    demo_p = demo_p.add(header.header_len - 1);

    for i in 0..MAXPLAYERS
    {
        players[i].cheats = 0;
    }

    (header.skill as skill_t, header.episode as c_int, header.map as c_int)
}

/// The MBF21-format header decode (the `G_DoPlayDemo` new-versions
/// branch's 221 case, dsda g_game.c:3807-3870, with
/// `dsda_ReadOptions21`): parse via `compat::demo::parse_mbf21_header`,
/// latch the demo-scoped state (the forced Boom-options trio + the
/// 21-byte prefix flags; the translated knobs + comp[32] in the SAME
/// `MbfDemoState` store the MBF codec latches) and the
/// `Complevel::Mbf21` tier, apply the gameplay fields the engine owns
/// today, and advance `demo_p` onto the first tic of the always-5-byte
/// stream (the caller sets `longtics` -- dsda forces it at this route,
/// g_game.c:3808-3809).
///
/// Error mapping (the reference's two hard aborts at this format): the
/// comp-list count byte over 25 raises the exact
/// `I_Error("Encountered unknown mbf21 compatibility options!")`
/// (`dsda options.c:448-452` -- the forward-compat armor, never a
/// guess), a truncated header the codec's truncated-header `I_Error`
/// (the Boom/MBF policy). The gameplay fields reload
/// respawnparm / fastparm / nomonsters as at Boom/MBF; `playeringame`
/// reads 4 slots + skips the 28-byte `FUTURE_MAXPLAYERS` pad
/// (`:3856-3870`). The MBF re-read of the options after `G_InitNew`
/// exists for the OPTIONS lump's live re-apply -- this port applies the
/// lump rows at boot into the cfg store (compat::options), the
/// documented shape for C1.
///
/// # Safety
/// Reads and advances `demo_p` and mutates the demo-start globals;
/// `demo` must alias the cached demo lump (guaranteed for the
/// detection-routed 221 case; the explicitly forced case is the user's
/// command, and a too-short buffer aborts).
unsafe fn read_mbf21_header_fields(demo: &[u8]) -> (skill_t, c_int, c_int)
{
    let header = match parse_mbf21_header(demo)
    {
        Ok(h) => h,
        Err(Mbf21HeaderError::UnknownCompOptions) =>
        {
            I_Error(c"Encountered unknown mbf21 compatibility options!".as_ptr());
        }
        Err(Mbf21HeaderError::Truncated) =>
        {
            I_Error(c"G_DoPlayDemo: MBF21 demo header truncated".as_ptr());
        }
    };
    // The Boom-side latch carries the 221 prefix flags + the forced
    // values (`variable_friction = 1`, `allow_pushers = 1`,
    // `demo_insurance = 0`, dsda options.c:415-417): the Boom RNG reads
    // `boom_options().rngseed` during MBF21 playback too, and the
    // friction engine's runtime gate reads the forced byte. No bug-compat
    // byte exists at 221 -- the latch receives `false` (the fixes arm).
    latch_boom_demo_state(false, header.options);
    latch_mbf_demo_state(header.extension);
    set_live_complevel(Complevel::Mbf21);
    deathmatch = header.deathmatch as c_int;
    respawnparm = header.options.respawnparm as c_int;
    fastparm = header.options.fastparm as c_int;
    nomonsters = header.options.nomonsters as c_int;
    consoleplayer = header.consoleplayer as c_int;
    if consoleplayer < 0 || consoleplayer >= MAXPLAYERS as c_int { I_Error(c"G_DoPlayDemo: consoleplayer %d out of range\n".as_ptr()); }

    for i in 0..MAXPLAYERS
    {
        playeringame[i] = header.playeringame[i] as boolean;
    }
    // The version byte is already consumed; land on the first tic.
    demo_p = demo_p.add(header.header_len - 1);

    for i in 0..MAXPLAYERS
    {
        players[i].cheats = 0;
    }

    (header.skill as skill_t, header.episode as c_int, header.map as c_int)
}

/// Execute the deferred `ga_playdemo` action: cache the demo lump, parse
/// its header, configure netgame / netdemo / game parameters, then call
/// `G_InitNew` and flip `demoplayback = 1`.
///
/// The tic-width decision is delegated to the compat detection policy
/// (`compat::demo::detect_outcome`, explicit > header byte > heuristic):
///
/// * Vanilla format: clears `longtics`.
/// * Longtics format: sets `longtics`.
/// * Boom format (F2-M3): clears `longtics`, decodes the 109-byte
///   header through `read_boom_header_fields` (which latches the
///   demo-scoped Boom state and writes the `Complevel::Boom` tier),
///   then feeds the SAME vanilla 4-byte tic loop.
/// * MBF format (F2-M4): clears `longtics`, decodes Boom's 109-byte
///   layout plus the v203 options extension through
///   `read_mbf_header_fields` (which latches the demo-scoped MBF state
///   and writes the `Complevel::Mbf` tier), then feeds the SAME vanilla
///   4-byte tic loop.
/// * MBF21 format (F3-C): sets `longtics` (the forced 5-byte tic shape,
///   dsda g_game.c:3808-3809), decodes the 90-byte header through
///   `read_mbf21_header_fields` (which latches the demo-scoped state and
///   writes the `Complevel::Mbf21` tier), then feeds the SAME vanilla
///   5-byte longtics tic loop -- no button extensions exist at 221.
/// * Unrecognized header: with `-strict-demo` the same message the C
///   source printed is raised through `I_Error`; otherwise the message is
///   printed via `printf` (not `I_Error`) and playback continues as
///   vanilla -- this matches the C source, which deliberately allowed
///   wrong-version demos to attempt playback rather than aborting.
///
/// `precache` is temporarily cleared around `G_InitNew` so map loading
/// during timing demos does not skew the fps measurement.
///
/// # Safety
/// Mutates global engine state extensively. The C symbol is pinned
/// (`G_DoPlayDemo`) so the wasm export set stays byte-identical.
#[doc(alias = "G_DoPlayDemo")]
#[export_name = "G_DoPlayDemo"]
pub unsafe extern "C" fn do_play_demo()
{
    gameaction = ga_nothing;
    demobuffer = W_CacheLumpName(defdemoname, PU_STATIC) as *mut byte;
    demo_p = demobuffer;

    let demoversion = *demo_p as c_int;
    demo_p = demo_p.add(1);

    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
    // Probe window: the whole demo lump. A failed name lookup (cannot
    // happen -- the cache above already resolved it -- but the API returns
    // -1 for absent) yields an empty slice, so the heuristic just declines
    // and the Unknown path behaves as today.
    let lumpnum = W_CheckNumForName(defdemoname);
    let lump_len = if lumpnum < 0 { 0 } else { W_LumpLength(lumpnum as c_uint).max(0) as usize };
    let consumed = demo_p.offset_from(demobuffer) as usize;
    let demo = std::slice::from_raw_parts(demobuffer as *const u8, lump_len.max(consumed));
    let outcome = detect_outcome(demo, demoversion, policy, G_VanillaVersionCode());

    //* The per-format header decode: each arm consumes its format's
    //* header fields (the version byte is already consumed above) and
    //* yields the (skill, episode, map) start parameters the common tail
    //* below boots the game with. The Boom arm additionally latches the
    //* demo-scoped Boom state and the `Complevel::Boom` tier; the MBF
    //* arm the demo-scoped MBF extension and the `Complevel::Mbf` tier.
    let (skill, episode, map) = match outcome
    {
        DetectOutcome::Format(DemoFormat::Longtics) =>
        {
            longtics = 1;
            read_vanilla_header_fields()
        }
        DetectOutcome::Format(DemoFormat::Vanilla) =>
        {
            longtics = 0;
            read_vanilla_header_fields()
        }
        DetectOutcome::Format(DemoFormat::Boom) =>
        {
            longtics = 0;
            read_boom_header_fields(demo)
        }
        DetectOutcome::Format(DemoFormat::Mbf) =>
        {
            longtics = 0;
            let fields = read_mbf_header_fields(demo);
            //* MBF (`mbf g_game.c:947`) writes the demo-load anchor at
            //* `G_DoPlayDemo` entry; here it runs after the header decode
            //* because the `MbfRngClasses` gate only turns live inside the
            //* latch above. Within one `G_Ticker` drain `gametic` is
            //* constant, so the value equals the entry-time write. The
            //* reference's `gameaction != ga_loadgame` guard (killough
            //* 12/98, the savegame-during-playback byte at `:1363`) is
            //* vacuous in this drain: only `ga_playdemo` reaches
            //* `do_play_demo`.
            mbf_demo_load_basetic();
            fields
        }
        DetectOutcome::Format(DemoFormat::Mbf21) =>
        {
            //* dsda forces `longtics = 1` at the 221 route (dsda
            //* g_game.c:3808-3809): the tic stream is the longtics
            //* 5-byte shape, no button extensions (the EXcmd surface is
            //* dsda-format-only and disabled for classic playback,
            //* `:3606`). The basetic anchor rides the same latch-order
            //* reasoning as the MBF arm: the `MbfRngClasses` gate turns
            //* live inside the header decode's latch.
            longtics = 1;
            let fields = read_mbf21_header_fields(demo);
            mbf_demo_load_basetic();
            fields
        }
        DetectOutcome::Unknown { demoversion } =>
        {
            let message = b"Demo is from a different game version!\n\
                (read %i, should be %i)\n\n\
                *** You may need to upgrade your version of Doom to v1.9. ***\n\
                See: https://www.doomworld.com/classicdoom/info/patches.php\n\
                This appears to be %s.\0";
            if policy.strict
            {
                // ! Strict mode turns the version warning fatal. I_Error
                // takes a pre-formatted string in this port, so the %i/%i/%s
                // values are filled here instead of by the C formatter.
                i_error!("Demo is from a different game version!\n\
                    (read {}, should be {})\n\n\
                    *** You may need to upgrade your version of Doom to v1.9. ***\n\
                    See: https://www.doomworld.com/classicdoom/info/patches.php\n\
                    This appears to be {}.",
                    demoversion,
                    G_VanillaVersionCode(),
                    CStr::from_ptr(demo_version_description(demoversion)).to_string_lossy());
            }
            // C code uses printf (not I_Error) here so demo playback continues
            c_printf3(
                message.as_ptr() as *const c_char,
                demoversion,
                G_VanillaVersionCode(),
                demo_version_description(demoversion),
            );
            longtics = 0;
            read_vanilla_header_fields()
        }
    };

    if playeringame[1] != 0 ||
        M_CheckParm(c"-solo-net".as_ptr().cast_mut()) > 0 ||
        M_CheckParm(c"-netdemo".as_ptr().cast_mut()) > 0
        {
            netgame = 1;
            netdemo = 1;
        }

    precache = 0;
    G_InitNew(skill, episode, map);
    precache = 1;
    starttime = I_GetTime();

    usergame = 0;
    demoplayback = 1;
}

// ---------------------------------------------------------------------------
// G_TimeDemo
// ---------------------------------------------------------------------------

/// Start a benchmark playback of demo `name`.
///
/// Honours `-nodraw` to suppress rendering, sets `singletics` so the engine
/// runs every tic immediately (no `I_GetTime`-pacing), then defers playback
/// the usual way through `ga_playdemo`. On demo end, `G_CheckDemoStatus`
/// prints the result via `I_Error("timed ... fps")`.
///
/// # Safety
/// Mutates `nodrawers`, `timingdemo`, `singletics`, `defdemoname`, `gameaction`.
/// The C symbol is pinned (`G_TimeDemo`) so the wasm export set stays
/// byte-identical.
#[doc(alias = "G_TimeDemo")]
#[export_name = "G_TimeDemo"]
pub unsafe extern "C" fn time_demo(name: *mut c_char)
{
    nodrawers = M_CheckParm(c"-nodraw".as_ptr().cast_mut());
    timingdemo = 1;
    use crate::doom::d_loop::singletics;
    singletics = 1;
    defdemoname = name;
    gameaction = ga_playdemo;
}

// ---------------------------------------------------------------------------
// G_CheckDemoStatus
// ---------------------------------------------------------------------------

/// End-of-demo cleanup; called by both reader and writer paths.
///
/// Three mutually-exclusive paths:
///
/// * **Timing demo**: compute fps, clear the timing/playback flags and
///   raise `I_Error("timed ... fps")` (which prints and exits).
/// * **Playback**: release the demo lump, clear demo / netgame / dm flags
///   and either `I_Quit()` (singledemo) or `D_AdvanceDemo()` (loop). Returns
///   `1`.
/// * **Recording**: append `DEMOMARKER`, flush the buffer to `demoname` via
///   `M_WriteFile`, free the buffer and raise `I_Error("Demo %s recorded")`.
///
/// Returns `0` when the call was a no-op (none of the conditions matched).
///
/// # Safety
/// Mutates demo / playback globals and performs file I/O. The C symbol is
/// pinned (`G_CheckDemoStatus`) so the wasm export set stays byte-identical.
#[doc(alias = "G_CheckDemoStatus")]
#[export_name = "G_CheckDemoStatus"]
pub unsafe extern "C" fn check_demo_status() -> boolean
{
    if timingdemo != 0
    {
        timingdemo = 0;
        demoplayback = 0;
        // ! I_Error is non-variadic in this port, so the raw Vanilla format
        // ! string would print literally and drop the benchmark numbers.
        let gametic_now = gametic;
        let realtics = (I_GetTime() - starttime).max(1);
        let fps = gametic_now as f64 * 35.0 / realtics as f64;
        i_error!("timed {} gametics in {} realtics ({:.6} fps)", gametic_now, realtics, fps);
    }

    if demoplayback != 0
    {
        W_ReleaseLumpName(defdemoname);
        demoplayback = 0;
        netdemo = 0;
        netgame = 0;
        deathmatch = 0;
        playeringame[1] = 0;
        playeringame[2] = 0;
        playeringame[3] = 0;
        respawnparm = 0;
        fastparm = 0;
        nomonsters = 0;
        consoleplayer = 0;

        // Demo-scoped Boom/MBF state + tier clear (F2-M3/F2-M4): playback
        // end returns the session to Vanilla, the same lifecycle every
        // demo-scoped flag in this branch already follows (report §7 R8).
        clear_boom_demo_state();
        set_live_complevel(Complevel::Vanilla);

        if singledemo != 0 { I_Quit(); }
        else { D_AdvanceDemo(); }
        return 1;
    }

    if demorecording != 0
    {
        *demo_p = DEMOMARKER;
        demo_p = demo_p.add(1);
        M_WriteFile(
            demoname,
            demobuffer as *mut c_void,
            demo_p.offset_from(demobuffer) as c_int,
        );
        Z_Free(demobuffer as *mut c_void);
        demorecording = 0;
        I_Error(c"Demo %s recorded".as_ptr());
    }

    0
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests
{
    use std::ffi::c_char;
    use std::ptr;

    use super::{
        check_demo_status, consoleplayer, deathmatch, defdemoname, defered_play_demo, demoplayback,
        demorecording, fastparm, netdemo, netgame, nomonsters, playeringame, respawnparm,
        session_mbf_state, singledemo, timingdemo,
    };
    use crate::doom::compat::demo::{
        boom_bug_compat, boom_options, clear_boom_demo_state, latch_boom_demo_state,
        latch_mbf_demo_state, mbf_demo_state, MbfDemoState,
    };
    use crate::doom::compat::{live_complevel, set_live_complevel, Complevel};
    use crate::doom::d_main::demolumpname;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use crate::doom::w_wad::test_support::{make_lump, mapped_wad, WadTestScope, WAD_LOCK};

    /// The F3-B item 7 writer-source pin: `session_mbf_state` (the
    /// recording writer's session read) must carry the CFG-PLUMBED
    /// engine-effective knobs -- a non-default value written through the
    /// cfg seam (`compat::options::set_config_option`, then the parm-pass
    /// overlay) reaches the session state that `record_demo` latches and
    /// `begin_recording_mbf` writes -- while the comp row stays the
    /// all-zero `default_comp` adjudication (the comp cfg rows are
    /// deliberately not plumbed). Leave-no-trace: the cfg row is saved
    /// and restored around the drive.
    #[test]
    fn session_mbf_state_reads_the_cfg_plumbed_knobs()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            // Leave-no-trace saves: the cfg row AND both demo-scoped
            // states (the same restore shape the demo-END test below
            // uses).
            let saved_cfg = crate::doom::compat::options::cfg_knobs();
            let saved_bug = boom_bug_compat();
            let saved_boom = boom_options();
            let saved_mbf = mbf_demo_state();

            // A non-default cfg value + the parm-pass overlay (the boot
            // shape: the cfg parse writes, the -record arm overlays argv
            // and installs the engine-effective row).
            assert!(crate::doom::compat::options::set_config_option(c"friend_distance".as_ptr(), 200));
            assert!(crate::doom::compat::options::set_config_option(c"monkeys".as_ptr(), 1));
            crate::doom::compat::options::init_from_cfg_and_argv(false);

            let state = session_mbf_state();
            assert_eq!(state.knobs.distfriend, 200, "the cfg value reaches the session");
            assert_eq!(state.knobs.monkeys, 1, "the cfg value reaches the session");
            assert_eq!(state.comp, [0; 32], "the comp row stays the all-zero adjudication");

            // The demo-carried latch is a DIFFERENT store: latching a
            // demo state never touches the cfg row, and the cfg row
            // never leaks into the latch (the demo bytes always win at
            // demo load).
            latch_mbf_demo_state(MbfDemoState::default());
            assert_eq!(mbf_demo_state().map(|s| s.knobs.distfriend), Some(0), "the latch carries demo bytes");
            assert_eq!(crate::doom::compat::options::cfg_knobs().distfriend, 200, "the cfg row is untouched");

            // Restore.
            crate::doom::compat::options::write_cfg_knobs(saved_cfg);
            clear_boom_demo_state();
            if let Some(options) = saved_boom
            {
                latch_boom_demo_state(saved_bug, options);
            }
            if let Some(state) = saved_mbf
            {
                latch_mbf_demo_state(state);
            }
        }
    }

    /// The demo-END release regression (the `-playdemo` use-after-scope
    /// fix): the deferred `-playdemo` boot latches `defdemoname` BY
    /// POINTER out of `d_main`'s boot-owned `demolumpname` static, and
    /// `check_demo_status`'s playback arm must re-resolve that pointer's
    /// name against the WAD directory at the marker tic -- long after the
    /// boot frame that filled the buffer returned (upstream keeps the
    /// array frame-local, alive only because its `D_DoomLoop` never
    /// returns; boom replaced the release with `Z_ChangeTag` +
    /// `exit(0)`, `reference/boom/src/g_game.c:2095-2107`). IWAD-free:
    /// the demo lump comes from the shared `w_wad::test_support`
    /// fixtures. The end-to-end counterpart (a real boot, then the
    /// release) is `tests/demo_roundtrip.rs`'s longtics playback child.
    #[test]
    fn check_demo_status_release_resolves_the_boot_owned_name()
    {
        let _engine = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Lock order: engine statics first, WAD globals second (the only
        // dual window in the tree; no reverse order exists to cycle with).
        let _wad = WAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut wad = mapped_wad();
        let mut lumps = [make_lump(b"RTRIP", &mut wad)];
        let _scope = unsafe { WadTestScope::install(lumps.as_mut_ptr(), 1) };

        unsafe
        {
            // Leave-no-trace saves: the playback arm clears this whole set.
            let saved_defdemoname = defdemoname;
            let saved_playback = demoplayback;
            let saved_singledemo = singledemo;
            let saved_tier = live_complevel();
            let saved_bug_compat = boom_bug_compat();
            let saved_boom = boom_options();
            let saved_mbf = mbf_demo_state();
            let (saved_netdemo, saved_netgame, saved_deathmatch) = (netdemo, netgame, deathmatch);
            let saved_playeringame = playeringame;
            let (saved_respawn, saved_fast, saved_nomons, saved_console) =
                (respawnparm, fastparm, nomonsters, consoleplayer);
            let saved_name = demolumpname;

            // The boot-shaped write (boot.rs's `-playdemo` arm): the lump
            // name lands in the boot-owned static, then the latch aliases
            // it by pointer -- the exact pointer the release re-reads.
            for (i, &b) in b"RTRIP".iter().enumerate()
            {
                demolumpname[i] = b as c_char;
            }
            demolumpname[5] = 0;
            defered_play_demo(ptr::addr_of!(demolumpname[0]));
            assert!(
                ptr::eq(defdemoname, ptr::addr_of!(demolumpname[0])),
                "the latch must alias the boot-owned buffer"
            );

            // The routing contract: this must land in the playback arm.
            //* Statics are read by value through `addr_of!`: an
            //* `assert_eq!` operand would create a shared reference to a
            //* mutable static (the ticcmd.rs test precedent).
            let (td, rec) = (ptr::addr_of!(timingdemo).read(), ptr::addr_of!(demorecording).read());
            assert_eq!(td, 0);
            assert_eq!(rec, 0);
            demoplayback = 1;
            set_live_complevel(Complevel::Boom);
            //* singledemo stays 0 here: the `I_Quit()` arm is declared
            //* `-> !`, so the compiler plants a trap after the call site --
            //* in a real process the exit-func walk (D_Endoom -> exit(0))
            //* terminates first, but this harness would return into the
            //* trap. The `singledemo` end path is exercised end-to-end by
            //* `tests/demo_roundtrip.rs`'s longtics playback child instead
            //* (a real boot, the release, then the I_Quit exit).
            let saved_advancedemo = ptr::addr_of!(crate::doom::d_main::advancedemo).read();

            let released = check_demo_status();

            assert_eq!(released, 1, "the playback arm must claim the call");
            assert_eq!(ptr::addr_of!(demoplayback).read(), 0, "the playback arm must clear the flag");
            assert_eq!(
                live_complevel(),
                Complevel::Vanilla,
                "the demo-END must return the session to Vanilla"
            );
            assert_eq!(
                ptr::addr_of!(crate::doom::d_main::advancedemo).read(),
                1,
                "the loop arm must latch the attract advance"
            );

            // Restore.
            defdemoname = saved_defdemoname;
            demoplayback = saved_playback;
            singledemo = saved_singledemo;
            crate::doom::d_main::advancedemo = saved_advancedemo;
            set_live_complevel(saved_tier);
            netdemo = saved_netdemo;
            netgame = saved_netgame;
            deathmatch = saved_deathmatch;
            playeringame = saved_playeringame;
            respawnparm = saved_respawn;
            fastparm = saved_fast;
            nomonsters = saved_nomons;
            consoleplayer = saved_console;
            demolumpname = saved_name;
            if let Some(options) = saved_boom
            {
                latch_boom_demo_state(saved_bug_compat, options);
            }
            if let Some(state) = saved_mbf
            {
                latch_mbf_demo_state(state);
            }
        }
    }
}
