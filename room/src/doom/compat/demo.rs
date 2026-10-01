//! The demo format layer (F2-M1 detection policy + F2-M3 Boom codec):
//! the playback detection policy and the Boom 2.02 header codec.
//!
//! [`detect_outcome`] decides how a demo buffer parses, in strict
//! priority order: explicit selection (`-complevel`) >
//! header version byte (109 vanilla, 111 longtics, 200-202 Boom) >
//! block-structure heuristic probe. The module is pure data + pure
//! decisions -- no engine simulation state, no WAD access, no message
//! formatting: the caller (`g_game/demo.rs`) reproduces its own exact
//! messages from the [`DetectOutcome`] payload. [`init_from_argv`]
//! latches the policy from the process command line once at boot
//! (`d_main`'s bind-variables-adjacent pass, strictly before any
//! playback detection); until that pass runs, the accessors answer the
//! inert defaults. The Boom-format state (bug-compat byte, options
//! block) is demo-load-scoped like `longtics`: written at Boom demo
//! load, cleared at playback end.

use std::ffi::{c_char, c_int, CStr};

/// The demo byte format a recording writes / a playback parses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DemoFormat
{
    /// Vanilla: 4 bytes per tic.
    Vanilla,
    /// Longtics ("v1.91", cph's hack): 5 bytes per tic, 16-bit turn.
    Longtics,
    /// Boom 2.02-format: a 109-byte header (version byte 200-202 + a
    /// 6-byte signature + compatibility byte + gameplay fields + a
    /// 64-byte options block + playeringame/pad), then ONE continuous
    /// 4-byte-per-tic stream, decode-identical to vanilla. Never runs
    /// longtics (`dsda g_game.c:3365`).
    Boom,
}

const DEMOMARKER: u8 = 0x80;
const FINE_FREE_TIC: usize = 4;
const LONGTICS_TIC: usize = 5;

//* --- Boom 2.02 header codec (F2-M3) ------------------------------------
//* Byte-exact layout per `G_DoPlayDemo` / `G_BeginRecording`
//* (`reference/boom/src/g_game.c:1938-2041`, `:1886-1924`): 1 version
//* byte + 6-byte signature + 1 compatibility byte + 5 gameplay bytes +
//* 64-byte options block + 4 playeringame bytes + 28 pad = 109 bytes,
//* then ONE continuous 4-byte tic stream ending in a single `0x80`.
//* There are no per-level blocks: the codec consumes the header and the
//* existing vanilla read loop feeds from there unchanged.

/// The version byte a Boom 2.02 recording writes (`VERSION`,
/// `reference/boom/src/version.h:33`). 200/201 headers parse through the
/// same codec on read; only 202 is ever produced here.
pub const BOOM_VERSION: u8 = 202;

/// The signature bytes after the version byte (`G_BeginRecording`,
/// `boom g_game.c:1895-1900`). Skipped, never verified on read
/// (`boom g_game.c:1992`), but a recording writes the real bytes.
pub const BOOM_SIGNATURE: [u8; 6] = [0x1d, b'B', b'o', b'o', b'm', 0xe6];

/// The Boom-format header length (see the section comment above).
pub const BOOM_HEADER_LEN: usize = 109;

/// v2.00 header length: Boom 2.02 skips another `128 - GAME_OPTION_SIZE`
/// bytes after the options block for a v2.00 demo's wider block
/// (`boom g_game.c:2002-2003`).
pub const BOOM_V200_HEADER_LEN: usize = BOOM_HEADER_LEN + 64;

/// The header version bytes that route to the Boom codec: 200 (Boom
/// 2.00), 201 (2.01), 202 (2.02, this tier's exact shape). 203+ stays
/// unknown until the F4 tiers land.
const BOOM_VERSION_RANGE: std::ops::RangeInclusive<c_int> = 200..=202;

/// The playeringame block + zero pad the header always carries: 4 slots
/// read (`MAXPLAYERS`), 32 total stored (`MIN_MAXPLAYERS`,
/// `boom g_game.c:2015-2017`).
pub const BOOM_PLAYERS_TOTAL: usize = 32;

/// The Boom options block (`GAME_OPTION_SIZE`, `boom g_game.h:39`):
/// the gameplay options a Boom-format demo carries for the session
/// (writer `G_WriteOptions` `boom g_game.c:1803-1842`, reader
/// `G_ReadOptions` `:1846-1884`). Byte offsets are fixed: the flags at
/// 0-9 (offset 4 is the reserved zero both sides skip), the big-endian
/// rngseed at 10-13, zero padding to 64. Parsed at Boom demo load and
/// stored compat-side ([`boom_options`]): `rngseed` feeds the Boom RNG
/// (F2-M3-T2), the behavior flags back the F2-M3-T3 capability queries.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BoomOptions
{
    /// Monsters wander after losing sight of their target.
    pub monsters_remember: u8,
    /// Ice & mud sector friction.
    pub variable_friction: u8,
    /// Weapon recoil thrust.
    pub weapon_recoil: u8,
    /// MT_PUSH / MT_PULL things.
    pub allow_pushers: u8,
    /// View bobbing.
    pub player_bobbing: u8,
    /// `-respawn` latch carried in the demo.
    pub respawnparm: u8,
    /// `-fast` latch carried in the demo.
    pub fastparm: u8,
    /// `-nomonsters` latch carried in the demo.
    pub nomonsters: u8,
    /// RNG demo insurance (0 collapses the classes; nonzero adds the
    /// `(gametic - levelstarttic) * 7` shuffle; `boom m_random.c:95-114`).
    pub demo_insurance: u8,
    /// The seeded RNG start value, big-endian (F2-M3-T2 consumes it).
    pub rngseed: u32,
}

/// The decoded Boom-format demo header: the fixed prefix of a
/// Boom-format demo (109 bytes; 173 for v2.00). Field order and offsets
/// are pinned by the writer (`G_BeginRecording`, `boom g_game.c:1886-1924`);
/// [`parse_boom_header`] is the reader half.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BoomHeader
{
    /// The version byte (200 / 201 / 202).
    pub version: u8,
    /// The vanilla-bug compatibility byte (0 = Boom fixes, 1 = Boom's
    /// vanilla-compat mode); latched as the [`boom_bug_compat`] query.
    pub compat_byte: u8,
    /// Gameskill the demo starts on.
    pub skill: u8,
    /// Episode the demo starts on.
    pub episode: u8,
    /// Map the demo starts on.
    pub map: u8,
    /// Deathmatch latch carried in the demo.
    pub deathmatch: u8,
    /// Viewing player.
    pub consoleplayer: u8,
    /// The 64-byte options block (offsets 13..77).
    pub options: BoomOptions,
    /// The four playeringame slots (offsets `header_len - 32`..).
    pub playeringame: [u8; 4],
    /// Total bytes the header occupies (109; 173 for v2.00): the caller
    /// advances its cursor by this many bytes to reach the tic stream
    /// (the version byte is already consumed there).
    pub header_len: usize,
}

/// Parse the Boom-format demo header from the front of `demo` (the
/// reader half of `G_DoPlayDemo`'s new-versions branch, `boom
/// g_game.c:1989-2017`). The version byte is read but not validated:
/// the 200-202 range check is detection's ([`detect_outcome`]) job, so
/// an explicitly forced parse (`-complevel boom` on a foreign buffer)
/// reads the bytes it is given. The 6-byte signature is skipped, NOT
/// verified (`boom g_game.c:1992`). Returns `None` when `demo` is
/// shorter than the format's header -- input-reachable code reports,
/// never panics.
pub fn parse_boom_header(demo: &[u8]) -> Option<BoomHeader>
{
    if demo.len() < 13 { return None; }
    let version = demo[0];
    let v200_extra = if version == 200 { BOOM_V200_HEADER_LEN - BOOM_HEADER_LEN } else { 0 };
    let header_len = BOOM_HEADER_LEN + v200_extra;
    if demo.len() < header_len { return None; }
    let players_at = header_len - BOOM_PLAYERS_TOTAL;
    Some(BoomHeader
    {
        version,
        compat_byte: demo[7],
        skill: demo[8],
        episode: demo[9],
        map: demo[10],
        deathmatch: demo[11],
        consoleplayer: demo[12],
        options: parse_boom_options(&demo[13..13 + BOOM_GAME_OPTION_SIZE]),
        playeringame: [demo[players_at], demo[players_at + 1], demo[players_at + 2], demo[players_at + 3]],
        header_len,
    })
}

/// `GAME_OPTION_SIZE` (`boom g_game.h:39`).
pub const BOOM_GAME_OPTION_SIZE: usize = 64;

/// Decode the 64-byte options block (offsets 13..77 of the demo):
/// `G_ReadOptions`'s fixed byte order (`boom g_game.c:1846-1884`).
/// `block` is exactly [`BOOM_GAME_OPTION_SIZE`] bytes (the caller slices
/// it); offset 4 is the reserved byte both sides skip.
fn parse_boom_options(block: &[u8]) -> BoomOptions
{
    BoomOptions
    {
        monsters_remember: block[0],
        variable_friction: block[1],
        weapon_recoil: block[2],
        allow_pushers: block[3],
        player_bobbing: block[5],
        respawnparm: block[6],
        fastparm: block[7],
        nomonsters: block[8],
        demo_insurance: block[9],
        rngseed: u32::from_be_bytes([block[10], block[11], block[12], block[13]]),
    }
}

/// The Boom-format "compatibility" byte (header byte 7) of the demo in
/// play, latched by [`latch_boom_demo_state`] and cleared by
/// [`clear_boom_demo_state`]. `false` = Boom fixes (dsda's boom_202
/// complevel), `true` = Boom's vanilla-bug mode (dsda's boom-compat);
/// the F2-M3-T3 gate-B behavior queries read it alongside the tier.
/// Default `false` -- the value Boom records with (cfg default,
/// `boom m_misc.c:198-199`) and the mode a fresh session runs in
/// (report §4.3).
static mut BOOM_BUG_COMPAT: bool = false;

/// The options block of the Boom demo in play; `None` outside one.
/// Same lifecycle as [`BOOM_BUG_COMPAT`].
static mut BOOM_OPTIONS: Option<BoomOptions> = None;

/// The latched compatibility byte of the Boom demo in play (`false`
/// outside one): the value M3's gate-B queries read alongside the tier
/// (report §4.3 -- one `Complevel::Boom`, the byte stays data).
pub fn boom_bug_compat() -> bool { unsafe { BOOM_BUG_COMPAT } }

/// The options block latched at Boom demo load (`None` outside one):
/// `rngseed` feeds the Boom RNG (F2-M3-T2), the behavior flags back the
/// F2-M3-T3 capability queries.
pub fn boom_options() -> Option<BoomOptions> { unsafe { BOOM_OPTIONS } }

/// Latch the demo-load-scoped Boom state (demo-synchronization surface):
/// written by the g_game caller exactly once per Boom demo load, cleared
/// by [`clear_boom_demo_state`] when playback ends -- the `longtics`
/// lifecycle (never a silent mid-session tier/state change).
pub(crate) fn latch_boom_demo_state(bug_compat: bool, options: BoomOptions)
{
    unsafe
    {
        BOOM_BUG_COMPAT = bug_compat;
        BOOM_OPTIONS = Some(options);
    }
}

/// Clear the demo-load-scoped Boom state (playback end).
pub(crate) fn clear_boom_demo_state()
{
    unsafe
    {
        BOOM_BUG_COMPAT = false;
        BOOM_OPTIONS = None;
    }
}

/// The explicit demo-format selection latched from `-complevel` by
/// [`init_from_argv`] (the only writer, at boot). `None` = no explicit
/// selection.
static mut EXPLICIT: Option<DemoFormat> = None;

/// The `-strict-demo` flag latched by [`init_from_argv`] (the only
/// writer, at boot).
static mut STRICT: bool = false;

/// The explicit selection from `-complevel` (latched at boot by
/// [`init_from_argv`]).
pub fn explicit_format() -> Option<DemoFormat> { unsafe { EXPLICIT } }

/// The strict flag from `-strict-demo` (latched at boot by
/// [`init_from_argv`]).
pub fn strict_demo() -> bool { unsafe { STRICT } }

/// Parse one `-complevel` value: case-insensitive `vanilla` / `longtics`
/// / `boom` (the same `strcasecmp` contract the parm-name scan uses).
/// `None` is an unrecognized value -- [`init_from_argv`] raises it as the
/// `I_Error`; the parse stays a pure, testable decision because the
/// abort itself exits the process.
fn parse_complevel_value(value: *const c_char) -> Option<DemoFormat>
{
    if crate::doom::crt::strcasecmp(value, c"vanilla".as_ptr()) == 0
    {
        return Some(DemoFormat::Vanilla);
    }
    if crate::doom::crt::strcasecmp(value, c"longtics".as_ptr()) == 0
    {
        return Some(DemoFormat::Longtics);
    }
    if crate::doom::crt::strcasecmp(value, c"boom".as_ptr()) == 0
    {
        return Some(DemoFormat::Boom);
    }
    None
}

/// Read the compat entry points from the process command line, once:
///
/// * `-complevel vanilla|longtics|boom` (case-insensitive) latches the
///   explicit demo-format override. The selection means BOTH the codec
///   and the tier: `boom` forces the Boom codec + the `Complevel::Boom`
///   tier at demo load (the g_game caller writes the tier), even on a
///   foreign-header buffer (dsda's forced-level shape).
/// * `-strict-demo` latches the strict flag.
///
/// An unrecognized `-complevel` value aborts through `I_Error`, listing
/// the supported set. An absent parm -- including a bare trailing
/// `-complevel`, which the one-follower scan window cannot match --
/// keeps the inert defaults. `-longtics` is deliberately NOT read
/// here: it is the record-side modifier and stays in g_game's settings
/// chain.
///
/// Called once from the boot path (`d_main`'s bind-variables-adjacent
/// pass, strictly before any playback detection); afterwards the
/// accessors answer from these statics and argv is never re-scanned.
pub fn init_from_argv()
{
    unsafe
    {
        // The one-follower window (`num_args = 1`) guarantees the value
        // read below stays inside argv.
        let p = crate::doom::m_argv::lookup::check_parm_with_args(c"-complevel".as_ptr(), 1);
        if p > 0
        {
            // SAFETY: myargv points at myargc NUL-terminated strings (the
            // m_argv contract); `num_args = 1` pins p + 1 < myargc.
            let value = *crate::doom::m_argv::myargv.add((p + 1) as usize);
            match parse_complevel_value(value)
            {
                Some(f) => { EXPLICIT = Some(f); }
                None =>
                {
                    let shown = CStr::from_ptr(value).to_string_lossy();
                    crate::i_error!("Unknown -complevel value \"{}\". Supported values: vanilla, longtics, boom.", shown);
                }
            }
        }
        if crate::doom::m_argv::lookup::check_parm(c"-strict-demo".as_ptr()) > 0 { STRICT = true; }
    }
}

/// The detection outcome handed back to the caller. `Unknown` carries the
/// header byte so g_game can reproduce its exact `c_printf3` context --
/// compat never formats engine messages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetectOutcome
{
    /// The demo parses under a known tic width.
    Format(DemoFormat),
    /// No policy could decide; `demoversion` is the unrecognized header
    /// byte for the caller's message.
    Unknown { demoversion: c_int },
}

/// The detection policy: the explicit selection (latched from
/// `-complevel` by [`init_from_argv`]) and the strict flag (from
/// `-strict-demo`). Pure data -- the argv parse lives in
/// [`init_from_argv`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DetectionPolicy
{
    /// Explicit `-complevel` format; wins over every detection step.
    pub explicit: Option<DemoFormat>,
    /// `-strict-demo`: unknown headers become fatal instead of warning.
    pub strict: bool,
}

/// Walk a demo's level-block structure under one tic width (dsda
/// g_game.c probe shape): the 13-byte header, then per level: tics until a
/// `0x80` marker at a tic boundary, one marker byte, then the 7-byte level
/// header, repeat. Accepts only if the walk consumes the buffer exactly.
// ! Guard order is load-bearing: the marker byte is inspected whenever any
// ! byte remains, and only non-marker positions require a full tic -- a
// ! demo legitimately ends with the marker at a tic boundary, with no room
// ! for one more tic (the reader checks the marker before each tic read).
fn walk(demo: &[u8], tic: usize) -> bool
{
    let mut pos = 13usize;
    loop
    {
        if pos == demo.len() { return true; }
        if pos > demo.len() { return false; }
        if demo[pos] == DEMOMARKER
        {
            pos += 1;
            if pos == demo.len() { return true; }
            if pos + 7 > demo.len() { return false; }
            pos += 7;
        }
        else
        {
            if pos + tic > demo.len() { return false; }
            pos += tic;
        }
    }
}

/// The unknown-header heuristic: self-consistent under exactly one tic
/// width. Returns `None` for garbage (both/neither walk).
pub fn probe_longtics(demo: &[u8]) -> Option<DemoFormat>
{
    match (walk(demo, FINE_FREE_TIC), walk(demo, LONGTICS_TIC))
    {
        (false, true) => Some(DemoFormat::Longtics),
        (true, false) => Some(DemoFormat::Vanilla),
        _ => None,
    }
}

/// The policy order: explicit > header byte > heuristic. `Unknown` is the
/// caller's continuation instruction (reproduce the exact current
/// `c_printf3` + continue-as-vanilla); `strict` turns it into `I_Error`
/// at the caller -- the I_Error call itself stays in g_game, which owns
/// the message bytes.
pub fn detect_outcome(demo: &[u8], demoversion: c_int, policy: DetectionPolicy, vanilla_version: c_int) -> DetectOutcome
{
    if let Some(f) = policy.explicit { return DetectOutcome::Format(f); }
    if demoversion == vanilla_version { return DetectOutcome::Format(DemoFormat::Vanilla); }
    if demoversion == crate::doom::c_ffi::DOOM_191_VERSION
    {
        return DetectOutcome::Format(DemoFormat::Longtics);
    }
    //* Boom-format range (report §2; dsda g_game.c:3751-3771): 200-202 is
    //* ONE codec and ONE tier -- the header's compatibility byte (byte 7)
    //* selects "Boom fixes" vs vanilla-bug mode and is carried as the
    //* `boom_bug_compat()` query value, not as a second variant. Boom
    //* never reaches the heuristic probe (the range mapping above is the
    //* only header gate, like dsda's bound check); 203+ keeps the exact
    //* pre-M3 continuation until the F4 tiers land. 109 routed to Vanilla
    //* above -- the golden suite is the proof that never moved.
    if BOOM_VERSION_RANGE.contains(&demoversion) { return DetectOutcome::Format(DemoFormat::Boom); }
    if policy.strict { return DetectOutcome::Unknown { demoversion }; }
    match probe_longtics(demo)
    {
        Some(f) => DetectOutcome::Format(f),
        None => DetectOutcome::Unknown { demoversion },
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::{c_char, c_int, CString};

    use crate::doom::m_argv::{myargc, myargv};

    use super::{
        boom_bug_compat, boom_options, clear_boom_demo_state, detect_outcome, explicit_format,
        init_from_argv, latch_boom_demo_state, parse_boom_header, parse_complevel_value,
        probe_longtics, strict_demo, BoomOptions, DetectOutcome, DetectionPolicy, DemoFormat,
        EXPLICIT, STRICT,
    };

    fn vanilla_header_demo() -> Vec<u8>
    {
        let mut v = vec![109u8]; // 109 = G_VanillaVersionCode for v1.9 (g_game/dtmc.rs)
        v.extend(std::iter::repeat_n(0u8, 12)); // rest of the 13-byte header
        v.extend(std::iter::repeat_n(1u8, 8)); // 2 neutral vanilla tics
        v.push(0x80); // DEMOMARKER
        v
    }

    fn longtics_header_demo() -> Vec<u8>
    {
        let mut v = vec![111u8]; // DOOM_191_VERSION
        v.extend(std::iter::repeat_n(0u8, 12));
        v.extend(std::iter::repeat_n(1u8, 10)); // 2 longtics tics
        v.push(0x80);
        v
    }

    //* --- Boom-format fixtures (F2-M3-T1): construction follows the
    //* G_BeginRecording writer layout (boom g_game.c:1886-1924) so the
    //* reader-under-test sees writer-shaped bytes.

    /// The signature Boom writes after the version byte. Unverified on
    /// read (boom g_game.c:1992 skips it), but the fixtures carry the
    /// real bytes anyway.
    const BOOM_SIGNATURE: [u8; 6] = [0x1d, b'B', b'o', b'o', b'm', 0xe6];

    /// Builds a synthetic Boom-format demo: `version` byte, signature,
    /// `compat_byte`, fixed gameplay fields, a 64-byte options block with
    /// distinctive values, (v2.00's extra 64-byte skip), the
    /// playeringame block + 28-byte pad, two neutral 4-byte tics and the
    /// end marker.
    fn boom_header_demo(version: u8, compat_byte: u8) -> Vec<u8>
    {
        let mut v = vec![version];
        v.extend(BOOM_SIGNATURE);
        v.push(compat_byte);
        v.extend([3u8, 2, 7, 1, 2]); // skill, episode, map, deathmatch, consoleplayer
        let mut options = [0u8; 64];
        options[0] = 1; // monsters_remember
        options[1] = 1; // variable_friction
        options[2] = 0; // weapon_recoil
        options[3] = 1; // allow_pushers
        options[5] = 1; // player_bobbing
        options[6] = 0; // respawnparm
        options[7] = 1; // fastparm
        options[8] = 0; // nomonsters
        options[9] = 2; // demo_insurance
        options[10..14].copy_from_slice(&0xDEAD_BEEFu32.to_be_bytes()); // rngseed, big-endian
        v.extend(options);
        if version == 200 { v.extend(std::iter::repeat_n(0u8, 64)); } // v2.00 extra skip
        v.extend([1u8, 0, 0, 0]); // playeringame
        v.extend(std::iter::repeat_n(0u8, 28)); // MIN_MAXPLAYERS pad
        v.extend(std::iter::repeat_n(1u8, 8)); // 2 neutral 4-byte tics
        v.push(0x80); // DEMOMARKER
        v
    }

    /// The default detection policy: no explicit selection, not strict.
    fn default_policy() -> DetectionPolicy { DetectionPolicy { explicit: None, strict: false } }

    /// A header byte matching the engine's vanilla version code detects
    /// Vanilla under the default (non-strict, no explicit selection) policy.
    #[test]
    fn header_vanilla_detects_vanilla()
    {
        let demo = vanilla_header_demo();
        let outcome = detect_outcome(&demo, 109, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
    }

    /// The `DOOM_191_VERSION` (111) header byte detects Longtics.
    #[test]
    fn header_111_detects_longtics()
    {
        let demo = longtics_header_demo();
        let outcome = detect_outcome(&demo, 111, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
    }

    //* --- Boom codec + detection (F2-M3-T1). The byte-exact format is
    //* the investigation report §1; dsda's read-side mapping
    //* (g_game.c:3751-3771) is the maturity reference. 109 detection is
    //* pinned by `header_vanilla_detects_vanilla` plus the whole golden
    //* suite -- the Boom mapping must never misroute it.

    /// A 202 header detects Boom under the default policy. Boom demos
    /// never reach the heuristic probe (dsda's bound check is the only
    /// header gate for the 200-range).
    #[test]
    fn boom_header_202_detects_boom()
    {
        let demo = boom_header_demo(202, 0);
        let outcome = detect_outcome(&demo, 202, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Boom));
    }

    /// The whole 200-202 range routes to Boom: 2.00 / 2.01 / 2.02 share
    /// the codec (dsda g_game.c:3751-3771), one tier, one format.
    #[test]
    fn boom_header_range_200_201_detects_boom()
    {
        for version in [200u8, 201]
        {
            let demo = boom_header_demo(version, 0);
            let outcome = detect_outcome(&demo, version as c_int, default_policy(), 109);
            assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Boom));
        }
    }

    /// The codec decodes every 202 header field, including the
    /// big-endian rngseed and the playeringame block at offset 77
    /// (report §1.2 / §1.3 layout).
    #[test]
    fn parse_boom_header_decodes_all_fields()
    {
        let demo = boom_header_demo(202, 1);
        let h = parse_boom_header(&demo).expect("a full 202 demo parses");
        assert_eq!(h.version, 202);
        assert_eq!(h.compat_byte, 1);
        assert_eq!(h.skill, 3);
        assert_eq!(h.episode, 2);
        assert_eq!(h.map, 7);
        assert_eq!(h.deathmatch, 1);
        assert_eq!(h.consoleplayer, 2);
        assert_eq!(h.options.monsters_remember, 1);
        assert_eq!(h.options.variable_friction, 1);
        assert_eq!(h.options.weapon_recoil, 0);
        assert_eq!(h.options.allow_pushers, 1);
        assert_eq!(h.options.player_bobbing, 1);
        assert_eq!(h.options.respawnparm, 0);
        assert_eq!(h.options.fastparm, 1);
        assert_eq!(h.options.nomonsters, 0);
        assert_eq!(h.options.demo_insurance, 2);
        assert_eq!(h.options.rngseed, 0xDEAD_BEEF);
        assert_eq!(h.playeringame, [1, 0, 0, 0]);
        assert_eq!(h.header_len, 109);
    }

    /// The compatibility byte 0 (the default Boom-fixes flavor) decodes
    /// and latches as `boom_bug_compat() == false` (T1 review NIT 2: the
    /// `compat_byte != 0` seam driven exactly as the g_game caller drives
    /// it, `g_game/demo.rs` `read_boom_header_fields`).
    #[test]
    fn parse_boom_header_compat_byte_0_latches_false()
    {
        let demo = boom_header_demo(202, 0);
        let h = parse_boom_header(&demo).expect("a full 202 demo parses");
        assert_eq!(h.compat_byte, 0);
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        latch_boom_demo_state(h.compat_byte != 0, h.options);
        assert!(!boom_bug_compat());
        clear_boom_demo_state();
        assert!(!boom_bug_compat());
    }

    /// A v2.00 demo (byte 0 = 200) reads the same options block but the
    /// playeringame block sits 64 bytes further out (Boom 2.02 drops
    /// `128 - GAME_OPTION_SIZE` extra bytes for v2.00's wider block,
    /// boom g_game.c:2002-2003): the header spans 173 bytes.
    #[test]
    fn parse_boom_header_v200_skips_extra_options_bytes()
    {
        let demo = boom_header_demo(200, 0);
        let h = parse_boom_header(&demo).expect("a full v200 demo parses");
        assert_eq!(h.version, 200);
        assert_eq!(h.header_len, 173);
        assert_eq!(h.skill, 3);
        assert_eq!(h.options.rngseed, 0xDEAD_BEEF);
        assert_eq!(h.playeringame, [1, 0, 0, 0]);
    }

    /// A buffer shorter than its format's header (109; 173 for v2.00) --
    /// or empty -- parses to `None`: input-reachable code reports, never
    /// panics.
    #[test]
    fn parse_boom_header_rejects_truncated_buffers()
    {
        let full = boom_header_demo(202, 0);
        assert_eq!(parse_boom_header(&full[..108]), None);
        assert_eq!(parse_boom_header(&full[..13]), None);
        assert_eq!(parse_boom_header(&[]), None);
        let v200 = boom_header_demo(200, 0);
        assert_eq!(parse_boom_header(&v200[..172]), None);
    }

    /// `boom` parses as the explicit Boom selection (case-insensitive,
    /// the same `strcasecmp` contract as the other values).
    #[test]
    fn complevel_value_parse_accepts_boom()
    {
        let value = CString::new("bOoM").unwrap();
        assert_eq!(parse_complevel_value(value.as_ptr()), Some(DemoFormat::Boom));
    }

    /// The demo-load-scoped Boom state: `latch_boom_demo_state` writes
    /// the bug-compat byte and the options block, the accessors answer
    /// them, `clear_boom_demo_state` restores the inert defaults -- the
    /// g_game caller's lifecycle (written at Boom demo load, cleared at
    /// playback end, like `longtics`).
    #[test]
    fn boom_demo_state_latches_and_clears()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!boom_bug_compat());
        assert_eq!(boom_options(), None);
        latch_boom_demo_state(true, BoomOptions { monsters_remember: 1, ..Default::default() });
        assert!(boom_bug_compat());
        assert_eq!(boom_options().map(|o| o.monsters_remember), Some(1));
        clear_boom_demo_state();
        assert!(!boom_bug_compat());
        assert_eq!(boom_options(), None);
    }


    /// An unrecognized header byte (outside the mapped ranges; 213 is
    /// prboom-era, unmapped until F4) falls through to the heuristic: a
    /// body self-consistent only under 5-byte tics detects Longtics.
    #[test]
    fn unknown_header_heuristic_probe_detects_longtics()
    {
        let mut demo = longtics_header_demo();
        demo[0] = 213;
        let outcome = detect_outcome(&demo, 213, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
    }

    /// When neither tic width walks the buffer, the outcome is Unknown --
    /// the caller's instruction to reproduce today's exact version warning
    /// and continue playback as vanilla (longtics = 0). The 203 header
    /// (LxDoom/MBF territory, F4) is outside M3's Boom mapping and keeps
    /// this exact continuation.
    #[test]
    fn unknown_header_heuristic_failure_continues_vanilla()
    {
        let mut demo = vanilla_header_demo();
        demo[0] = 203;
        demo.truncate(16); // 3 body bytes, no marker: neither tic width walks
        let outcome = detect_outcome(&demo, 203, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 203 });
    }

    /// Strict mode skips the heuristic entirely: even a body the probe
    /// would resolve stays Unknown, which the caller raises as I_Error
    /// instead of the printf-and-continue path.
    #[test]
    fn strict_unknown_header_errors()
    {
        let mut demo = longtics_header_demo();
        demo[0] = 203;
        let outcome = detect_outcome(&demo, 203, DetectionPolicy { explicit: None, strict: true }, 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 203 });
    }

    /// An explicit selection wins over the header byte and strict mode,
    /// in both directions.
    #[test]
    fn explicit_beats_header()
    {
        let outcome = detect_outcome(
            &vanilla_header_demo(),
            109,
            DetectionPolicy { explicit: Some(DemoFormat::Longtics), strict: false },
            109,
        );
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
        let outcome = detect_outcome(
            &longtics_header_demo(),
            111,
            DetectionPolicy { explicit: Some(DemoFormat::Vanilla), strict: true },
            109,
        );
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
    }

    /// Garbage (neither walk succeeds -- including empty input) probes to
    /// None rather than a guessed format.
    #[test]
    fn probe_rejects_garbage()
    {
        assert_eq!(probe_longtics(&[0xFF, 0x00]), None);
        assert_eq!(probe_longtics(&[]), None);
    }

    /// Task 3's argv pass is the accessors' only writer; in a fresh (or
    /// leave-no-trace-restored) process they answer the inert defaults.
    #[test]
    fn policy_accessors_default_inert()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(explicit_format(), None);
        assert!(!strict_demo());
    }

    //* --- argv-shaped entry-point tests (F2-M1 Task 3). The fixture is
    //* m_argv's own myargv pattern; the argv pair and the EXPLICIT /
    //* STRICT statics are process-global, so every test runs under the
    //* shared engine-statics lock and restores everything it touches.

    //* Installs `args` as the process argv (m_argv's fixture pattern: the
    //* storage leaks for the process lifetime -- test-scale allocations)
    //* and returns the previous argv pair for the leave-no-trace restore.
    unsafe fn install_argv(args: &[&str]) -> (*mut *mut c_char, c_int)
    {
        let old = (myargv, myargc);
        let ptrs: Vec<*mut c_char> = args.
            iter().
            map(|s| CString::new(*s).unwrap().into_raw()).
            collect();
        myargv = Vec::leak(ptrs).as_mut_ptr();
        myargc = args.len() as c_int;
        old
    }

    unsafe fn restore_argv(old: (*mut *mut c_char, c_int))
    {
        myargv = old.0;
        myargc = old.1;
    }

    //* Runs `run` with `args` installed and the policy statics
    //* snapshotted; argv and both statics are restored on return.
    unsafe fn with_argv(args: &[&str], run: impl FnOnce())
    {
        let old_policy = (explicit_format(), strict_demo());
        let old_argv = install_argv(args);
        run();
        restore_argv(old_argv);
        EXPLICIT = old_policy.0;
        STRICT = old_policy.1;
    }

    /// `-complevel longtics` latches the explicit Longtics override (the
    /// parm name itself is matched case-insensitively by m_argv).
    #[test]
    fn init_from_argv_latches_complevel_longtics()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-COMPLEVEL", "longtics"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Longtics));
                    assert!(!strict_demo(), "-strict-demo is a separate flag");
                }
            );
        }
    }

    /// The value parse is case-insensitive: `-complevel VaNiLLa` latches
    /// the explicit Vanilla override.
    #[test]
    fn init_from_argv_latches_complevel_vanilla_case_insensitively()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "VaNiLLa"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Vanilla));
                }
            );
        }
    }

    /// `-strict-demo` alone latches the strict flag, leaving the explicit
    /// selection untouched.
    #[test]
    fn init_from_argv_latches_strict_demo()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-strict-demo"],
                | |
                {
                    init_from_argv();
                    assert!(strict_demo());
                    assert_eq!(explicit_format(), None);
                }
            );
        }
    }

    /// Both flags latch in a single argv pass.
    #[test]
    fn init_from_argv_latches_both_flags()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "Longtics", "-strict-demo"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Longtics));
                    assert!(strict_demo());
                }
            );
        }
    }

    /// No compat parms: the inert defaults survive the pass. This is the
    /// demo_playthrough precondition (no argv in the test env): explicit
    /// `None`, strict `false` -- the goldens' byte-identical shape.
    #[test]
    fn init_from_argv_without_parms_keeps_defaults()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), None);
                    assert!(!strict_demo());
                }
            );
        }
    }

    /// A bare trailing `-complevel` (no value follower) scans as absent
    /// under the one-follower window and keeps the defaults -- the value
    /// read can never step past argv.
    #[test]
    fn init_from_argv_without_value_keeps_defaults()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), None);
                    assert!(!strict_demo());
                }
            );
        }
    }

    /// An unrecognized value parses to `None` -- the decision
    /// `init_from_argv` raises as the `I_Error` (exercised end to end by
    /// `unknown_complevel_value_errors_via_i_error` below).
    #[test]
    fn complevel_value_parse_rejects_unknown()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let old_policy = (explicit_format(), strict_demo());
            let old_argv = install_argv(&["woom", "-complevel", "doom1_9"]);
            let value = *myargv.add(2);
            assert_eq!(parse_complevel_value(value), None);
            restore_argv(old_argv);
            EXPLICIT = old_policy.0;
            STRICT = old_policy.1;
        }
    }

    /// The unknown-value abort, end to end. `I_Error` terminates the
    /// process, so the abort runs in a child copy of this same test
    /// binary (the scenario_twin pattern): the env-var branch is the
    /// child (install the argv, run the pass -- it must never return);
    /// the plain branch spawns the child filtered to this test name and
    /// asserts the non-zero exit plus the message naming the value and
    /// listing the supported set.
    #[test]
    fn unknown_complevel_value_errors_via_i_error()
    {
        if std::env::var("WOOM_COMPAT_UNKNOWN_COMPLEVEL_CHILD").is_ok()
        {
            // Child run: the filtered child process executes only this
            // test, so the argv fixture needs neither lock nor restore.
            unsafe
            {
                install_argv(&["woom", "-complevel", "doom1_9"]);
                init_from_argv();
            }
            return; // unreached: the I_Error above exits the process
        }
        let exe = std::env::current_exe().expect("current_exe of this test binary");
        let out = std::process::Command::new(&exe).
            arg("unknown_complevel_value_errors_via_i_error").
            arg("--nocapture").
            env("WOOM_COMPAT_UNKNOWN_COMPLEVEL_CHILD", "1").
            output().
            expect("spawn the self child");
        assert!(!out.status.success(), "an unknown -complevel value must abort the process");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Unknown -complevel value"), "the abort names the bad value: {stderr}");
        assert!(
            stderr.contains("vanilla") && stderr.contains("longtics"),
            "the abort lists the supported set: {stderr}"
        );
    }

    /// The full argv chain: `-complevel longtics` forces Longtics even on
    /// a vanilla-header buffer -- the latched override reaches
    /// `detect_outcome` as the policy's explicit selection.
    #[test]
    fn argv_complevel_longtics_forces_longtics_on_vanilla_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "longtics"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&vanilla_header_demo(), 109, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
                }
            );
        }
    }

    /// The mirror: `-complevel vanilla` forces Vanilla on a 111-header
    /// buffer.
    #[test]
    fn argv_complevel_vanilla_forces_vanilla_on_111_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "vanilla"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&longtics_header_demo(), 111, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
                }
            );
        }
    }

    /// `-complevel boom` latches the explicit Boom override.
    #[test]
    fn init_from_argv_latches_complevel_boom()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "BOOM"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Boom));
                }
            );
        }
    }

    /// `-complevel boom` forces the Boom codec even on a vanilla 109-header
    /// buffer (dsda's forced-level shape, dsda g_game.c:2751-2758):
    /// explicit selection wins over the header byte in every direction.
    #[test]
    fn argv_complevel_boom_forces_boom_on_vanilla_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "boom"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&vanilla_header_demo(), 109, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Boom));
                }
            );
        }
    }
}
