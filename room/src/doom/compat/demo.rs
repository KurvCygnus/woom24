//! The demo format layer (F2-M1 detection policy + F2-M3 Boom codec +
//! F2-M4 MBF codec + F3-C MBF21 codec): the playback detection policy and
//! the Boom 2.02 / MBF 2.03 / MBF21 221 header codecs.
//!
//! [`detect_outcome`] decides how a demo buffer parses, in strict
//! priority order: explicit selection (`-complevel`) >
//! header version byte (109 vanilla, 111 longtics, 200-202 Boom,
//! 203+`M`-signature MBF, 221 MBF21) > block-structure heuristic probe.
//! The module is pure data + pure decisions -- no engine simulation
//! state, no WAD access, no message formatting: the caller
//! (`g_game/demo.rs`) reproduces its own exact messages from the
//! [`DetectOutcome`] payload. [`init_from_argv`] latches the policy from
//! the process command line once at boot (`d_main`'s
//! bind-variables-adjacent pass, strictly before any playback
//! detection); until that pass runs, the accessors answer the inert
//! defaults. The Boom-format state (bug-compat byte, options block), the
//! MBF-format state (v203 options extension) and the MBF21 state (the
//! translated comp/knob latch -- the SAME `MbfDemoState` store) are
//! demo-load-scoped like `longtics`: written at demo load, cleared at
//! playback end.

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
    /// MBF 2.03-format: Boom's exact 109-byte header (version byte 203 +
    /// the 6-byte MBF signature) with the v203 options-block extension
    /// (the 8 AI knobs + distfriend + comp[32] at block offsets
    /// [14..58]), then the SAME continuous 4-byte-per-tic stream as
    /// Boom/vanilla. Never runs longtics -- no longtics exists anywhere
    /// in `reference/mbf/src` (report §1.4). Detection routes here only
    /// on the `M` signature byte (dsda g_game.c:3772-3785); the 203-`B`
    /// (LxDoom) and other 203 buffers keep the pre-M4 Unknown-warn
    /// continuation.
    Mbf,
    /// MBF21-format (F3-C, complevel 21): the 90-byte header (version
    /// byte 221 + the same 6-byte MBF signature, UNVERIFIED on read --
    /// the compatibility byte is DROPPED) with the 46-byte options
    /// block (the 21-byte prefix + the comp-list count byte + the
    /// 25 comp bytes translated into MBF's comp[32] index space), then
    /// the continuous **5-byte-per-tic** longtics stream: `longtics = 1`
    /// is forced at both write (`dsda g_game.c:3386`) and read
    /// (`:3808-3809`); the tic body is the longtics shape
    /// (`G_ReadOneTick`, dsda g_game.c:3128-3136) and carries NO button
    /// extensions (the dsda EXcmd surface is dsda's own demo format,
    /// disabled for classic playback, `dsda g_game.c:3606`).
    Mbf21,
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
/// 2.00), 201 (2.01), 202 (2.02, this tier's exact shape). 203 is
/// MBF/LxDoom territory, decided by the signature byte-2 route below;
/// 204+ stays unknown until the F4 tiers land.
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

/// Clear the demo-load-scoped Boom state (playback end). Also the shared
/// playback-end extension point for the MBF and MBF21 latches (F2-M4 /
/// F3-C): the caller (`g_game/demo.rs` `check_demo_status`) clears every
/// demo-scoped format state here, so a Boom demo played after an MBF or
/// MBF21 demo can never inherit its knobs (report R2) -- the MBF21
/// codec latches the SAME `MBF_DEMO_STATE` store, so this one clear
/// covers all three formats.
pub(crate) fn clear_boom_demo_state()
{
    unsafe
    {
        BOOM_BUG_COMPAT = false;
        BOOM_OPTIONS = None;
        MBF_DEMO_STATE = None;
    }
}

//* --- MBF 2.03 header codec (F2-M4) --------------------------------------
//* Byte-exact layout per `G_DoPlayDemo` / `G_BeginRecording`
//* (`reference/mbf/src/g_game.c:938-1079`, `:2249-2287`): Boom's exact
//* 109-byte header -- 1 version byte (203) + the 6-byte MBF signature +
//* 1 compatibility byte + 5 gameplay bytes + the 64-byte options block +
//* 4 playeringame bytes + 28 pad -- then ONE continuous 4-byte tic
//* stream ending in a single `0x80`. The v203 payload lives INSIDE the
//* options block at offsets [14..58] (the extension): the Boom prefix
//* is 14 bytes (the reserved skip at [4], rngseed big-endian at
//* [10..14]), so `monster_infighting` is block[14] (`mbf g_game.c:2170`).
//* The compatibility byte (header byte 7) is read and IGNORED at 203 --
//* OBSOLETE once MBF's comp[] vector replaces it (`mbf g_game.c:1019`;
//* dsda skips its value, `dsda g_game.c:3782`).

/// The version byte an MBF 2.03 recording writes (`VERSION`,
/// `reference/mbf/src/version.h:32`).
pub const MBF_VERSION: u8 = 203;

/// The signature byte detection dispatches on (buffer offset 2, dsda
/// `*(header_p + 2)`, `dsda g_game.c:3775`). ONLY byte 2 is checked:
/// MBF itself skips all 6 signature bytes unverified (`mbf
/// g_game.c:1017`), and a full verify would be stricter than every
/// reference (report §2).
pub const MBF_SIGNATURE_BYTE: u8 = b'M';

/// The signature bytes after the version byte (`G_BeginRecording`, mbf
/// g_game.c:2256-2261). Skipped, never verified on read, but a recording
/// writes the real bytes.
pub const MBF_SIGNATURE: [u8; 6] = [0x1d, b'M', b'B', b'F', 0xe6, 0x00];

/// The MBF-format header length: Boom's exact 109 bytes (report §1.2 --
/// "nothing outside the options block" was added).
pub const MBF_HEADER_LEN: usize = BOOM_HEADER_LEN;

/// The eight MBF AI knobs + distfriend -- the v203 options-block bytes
/// that configure MBF's monster AI (report §1.3 corrected per the
/// review round: block offsets [14..26]; `mbf g_game.c:2170-2206`).
/// Carried as demo DATA, latched at demo load; the semantic gate-C
/// queries are F2-M4-T3.
///
/// The neutral default ([`Default`], written by hand -- the derive would
/// give `monster_infighting = 0`) is dsda's `!mbf_features` forcing --
/// `monster_infighting = 1`, everything else 0 (`dsda g_game.c:2730-2741`),
/// the same set MBF itself defaults for `< 203` demos (`mbf
/// g_game.c:2224-2244`). `distfriend`'s recording-side default (the plain
/// config int 128, `doomstat.c:96` -- written big-endian as the raw int's
/// low 16 bits, `mbf g_game.c:2091-2092`; the `<< FRACBITS` happens at
/// the consumer, `mbf p_enemy.c:672`) is the F2-M4-T6 writer's concern;
/// the neutral latch value is 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MbfKnobs
{
    /// Monsters may retarget each other (comp-independent at MBF).
    pub monster_infighting: u8,
    /// Helper dogs spawn at player starts 2..dogs+1.
    pub dogs: u8,
    /// The friend-keeping distance, 16-bit big-endian on the wire.
    pub distfriend: u16,
    /// Monsters back away from armed targets.
    pub monster_backing: u8,
    /// Chase directions avoid damaging floors/crushers.
    pub monster_avoid_hazards: u8,
    /// Monsters respect sector friction.
    pub monster_friction: u8,
    /// Friends call for help.
    pub help_friends: u8,
    /// Dogs jump down ledges onto targets.
    pub dog_jumping: u8,
    /// Dropoff symmetry uses the thing's own floorz/dropoffz.
    pub monkeys: u8,
}

impl Default for MbfKnobs
{
    /// The neutral knob set: dsda's `!mbf_features` forcing (infighting
    /// 1, everything else 0) -- see the struct doc.
    fn default() -> Self
    {
        MbfKnobs
        {
            monster_infighting: 1,
            dogs: 0,
            distfriend: 0,
            monster_backing: 0,
            monster_avoid_hazards: 0,
            monster_friction: 0,
            help_friends: 0,
            dog_jumping: 0,
            monkeys: 0,
        }
    }
}

/// The MBF demo state latched at demo load (report §3.8): the 8 AI
/// knobs plus distfriend and the comp[32] gate-C vector, all carried in
/// the v203 options block. Demo-load-scoped exactly like
/// `boom_bug_compat` -- written by [`latch_mbf_demo_state`], cleared by
/// [`clear_boom_demo_state`] at playback end. Fresh-game/recording
/// defaults are the all-zero comp row (MBF's own default, report §3.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MbfDemoState
{
    /// The AI knobs (block offsets [14..26]).
    pub knobs: MbfKnobs,
    /// The comp vector, one byte per flag (block offsets [26..58]); the
    /// writer stores `comp[i] != 0` so on-the-wire bytes are 0/1 (`mbf
    /// g_game.c:2110-2114`). Block [58] is the pad byte dsda consumes
    /// as "unused forceOldBsp" (`dsda g_game.c:3347-3348`) -- always 0
    /// in MBF-written demos.
    pub comp: [u8; 32],
}

/// The decoded MBF-format demo header: Boom's 109-byte layout (report
/// §1.2) plus the latched v203 options extension. Field order is pinned
/// by the writer (`G_BeginRecording`, mbf g_game.c:2249-2287);
/// [`parse_mbf_header`] is the reader half.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MbfHeader
{
    /// The version byte (203 for a detected MBF demo; a forced parse
    /// reads the bytes it is given and MBF's own `< 203` extension
    /// defaults apply -- see [`parse_mbf_extension`]).
    pub version: u8,
    /// The legacy compatibility byte (header byte 7): read and IGNORED
    /// at 203 (OBSOLETE -- comp[] replaces it); MBF's `< 203` reader
    /// path still seeds comp[i] from it.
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
    /// The Boom-identical options prefix (block offsets [0..14]).
    pub options: BoomOptions,
    /// The v203 options extension (block offsets [14..58]).
    pub extension: MbfDemoState,
    /// The four playeringame slots (offsets `header_len - 32`..).
    pub playeringame: [u8; 4],
    /// Total bytes the header occupies (109): the caller advances its
    /// cursor by this many bytes to reach the tic stream (the version
    /// byte is already consumed there).
    pub header_len: usize,
}

/// Parse the MBF-format demo header from the front of `demo` (the
/// reader half of MBF's `G_DoPlayDemo` new-versions branch, mbf
/// g_game.c:1015-1034, with `G_ReadOptions`'s v203 gate `:2168`). The
/// 109-byte layout is Boom's; the version byte is read but not
/// validated -- routing is detection's ([`detect_outcome`]) job, so an
/// explicitly forced parse (`-complevel mbf` on a foreign buffer) reads
/// the bytes it is given, and a version below 203 takes MBF's reference
/// extension defaults (see [`parse_mbf_extension`]). The 6-byte
/// signature is skipped, NOT verified (`mbf g_game.c:1017`). Returns
/// `None` when `demo` is shorter than the header -- input-reachable
/// code reports, never panics.
pub fn parse_mbf_header(demo: &[u8]) -> Option<MbfHeader>
{
    if demo.len() < 13 { return None; }
    let version = demo[0];
    if demo.len() < MBF_HEADER_LEN { return None; }
    let players_at = MBF_HEADER_LEN - BOOM_PLAYERS_TOTAL;
    Some(MbfHeader
    {
        version,
        compat_byte: demo[7],
        skill: demo[8],
        episode: demo[9],
        map: demo[10],
        deathmatch: demo[11],
        consoleplayer: demo[12],
        options: parse_boom_options(&demo[13..13 + BOOM_GAME_OPTION_SIZE]),
        extension: parse_mbf_extension(version, demo[7], &demo[13..13 + BOOM_GAME_OPTION_SIZE]),
        playeringame: [demo[players_at], demo[players_at + 1], demo[players_at + 2], demo[players_at + 3]],
        header_len: MBF_HEADER_LEN,
    })
}

/// Decode the v203 options-block extension (block offsets [14..58]):
/// `G_ReadOptions`'s `demo_version >= 203` branch (`mbf
/// g_game.c:2168-2212`, every offset verified against the writer
/// `:2075`). Block offsets [0..14] are Boom's
/// ([`parse_boom_options`]); the extension reads are block[14]
/// monster_infighting (`:2170`), [15] dogs (`:2173`), [16]/[17]
/// classic_bfg/beta_emulation -- written 0 in release builds and skipped
/// by the reader (`mbf g_game.c:2083-2089`; dsda g_game.c:3324),
/// [18..20] distfriend big-endian (`:2189-2190`), [20] monster_backing
/// (`:2192`), [21] monster_avoid_hazards (`:2194`), [22]
/// monster_friction (`:2196`), [23] help_friends (`:2198`), [24]
/// dog_jumping (`:2201`), [25] monkeys (`:2206`), [26..58] comp[32]
/// (`:2208-2212`). Block [58] is the pad byte dsda consumes as "unused
/// forceOldBsp" (`dsda g_game.c:3347-3348`) and [59..64] the remaining
/// zero pad -- both sides skip them. A version below 203 (reachable
/// only through an explicitly forced parse) takes MBF's reference
/// `< 203` defaults instead: comp[i] = the header's compatibility byte,
/// knobs neutral (`mbf g_game.c:2218-2244`). `block` is exactly
/// [`BOOM_GAME_OPTION_SIZE`] bytes (the caller slices it).
fn parse_mbf_extension(version: u8, compat_byte: u8, block: &[u8]) -> MbfDemoState
{
    if version < MBF_VERSION
    {
        return MbfDemoState { knobs: MbfKnobs::default(), comp: [compat_byte; 32] };
    }
    let mut comp = [0u8; 32];
    comp.copy_from_slice(&block[26..58]);
    MbfDemoState
    {
        knobs: MbfKnobs
        {
            monster_infighting: block[14],
            dogs: block[15],
            distfriend: u16::from_be_bytes([block[18], block[19]]),
            monster_backing: block[20],
            monster_avoid_hazards: block[21],
            monster_friction: block[22],
            help_friends: block[23],
            dog_jumping: block[24],
            monkeys: block[25],
        },
        comp,
    }
}

/// The v203 options extension of the MBF demo in play; `None` outside
/// one. Same lifecycle as [`BOOM_BUG_COMPAT`] (demo-load-scoped,
/// cleared at playback end).
static mut MBF_DEMO_STATE: Option<MbfDemoState> = None;

/// The MBF demo state latched at demo load (`None` outside one): the 8
/// AI knobs + distfriend and the comp[32] vector the F2-M4-T3 gate-C
/// queries read.
pub fn mbf_demo_state() -> Option<MbfDemoState> { unsafe { MBF_DEMO_STATE } }

/// The demo-carried comp flag `i` (options block offsets [26..58]):
/// `true` when the MBF demo in play carries a nonzero byte (`mbf
/// g_game.c:2208-2212`). `false` outside an MBF demo -- MBF's own
/// default comp row is all zero (report §3.2), and out-of-range
/// indexes answer `false` rather than panicking. The gate-C semantic
/// queries are F2-M4-T3; this is the latched data they read.
pub fn mbf_comp(i: usize) -> bool
{
    match unsafe { MBF_DEMO_STATE }
    {
        Some(s) => s.comp.get(i).copied().unwrap_or(0) != 0,
        None => false,
    }
}

/// The 8 AI knob bytes + distfriend of the MBF demo in play; the
/// neutral default ([`MbfKnobs`] `Default`, dsda's `!mbf_features`
/// forcing) outside one. The gate-C semantic queries are F2-M4-T3;
/// this is the latched data they read.
pub fn mbf_knobs() -> MbfKnobs { unsafe { MBF_DEMO_STATE }.map(|s| s.knobs).unwrap_or_default() }

/// Latch the demo-load-scoped MBF state (demo-synchronization surface):
/// written by the g_game caller exactly once per MBF demo load, cleared
/// by [`clear_boom_demo_state`] when playback ends -- the `longtics`
/// lifecycle (never a silent mid-session tier/state change).
pub(crate) fn latch_mbf_demo_state(state: MbfDemoState)
{
    unsafe { MBF_DEMO_STATE = Some(state); }
}

//* --- MBF21 221 header codec (F3-C C1) ------------------------------------
//* Byte-exact layout per `G_BeginRecording` / `G_DoPlayDemo`'s
//* new-versions branch (`reference/dsda-doom/prboom2/src/g_game.c:3384-3424`
//* write, `:3807-3870` read; `mbf21/docs/developer_spec.md:516-578`):
//* 1 version byte (221) + the 6-byte MBF signature (written, SKIPPED
//* unverified on read, `dsda g_game.c:3608`) + 5 gameplay bytes -- the
//* Boom/MBF compatibility byte is DROPPED ("has no meaning in mbf+",
//* `dsda g_game.c:3402-3405`) -- + the 46-byte options block
//* (`MBF21_GAME_OPTION_SIZE = 21 + MBF21_COMP_TOTAL`, `dsda
//* options.c:365`) + 4 playeringame bytes + 28 pad (`FUTURE_MAXPLAYERS`
//* 32 minus g_maxplayers 4, `dsda g_game.c:3423-3424`,
//* `doomdef.h:139`) = 90 bytes, then ONE continuous 5-byte-per-tic
//* longtics stream ending in a single `0x80`. The comp wire bytes are
//* NOT MBF's comp[32] order: the 25-byte list rides
//* [`MBF21_COMP_TRANSLATION`] into MBF's comp[32] index space, so every
//* gate-C query (`mbf_comp(i)`) reads one index space at both tiers.

/// The version byte an MBF21 recording writes (demo version 221,
/// `mbf21/docs/developer_spec.md:516-517`; dsda `G_BeginRecording`,
/// g_game.c:3387-3388).
pub const MBF21_VERSION: u8 = 221;

/// The signature bytes after the version byte -- MBF's own
/// (`G_BeginRecording`, dsda g_game.c:3390-3396). Skipped, never
/// verified on read (`:3608` advances 6 bytes blindly).
pub const MBF21_SIGNATURE: [u8; 6] = [0x1d, b'M', b'B', b'F', 0xe6, 0x00];

/// `MBF21_COMP_TOTAL` (`dsda options.c:320`): the comp-list length the
/// count byte carries and the writer writes.
pub const MBF21_COMP_TOTAL: usize = 25;

/// `MBF21_GAME_OPTION_SIZE` = 21 + [`MBF21_COMP_TOTAL`] (`dsda
/// options.c:365`): the 21-byte gameplay prefix + the count byte + the
/// 25 comp bytes.
pub const MBF21_GAME_OPTION_SIZE: usize = 21 + MBF21_COMP_TOTAL;

/// The MBF21-format header length: 1 version byte + 6 signature + 5
/// gameplay + [`MBF21_GAME_OPTION_SIZE`] + 4 playeringame + 28 pad
/// (dsda g_game.c:3384-3424 write / :3807-3870 read).
pub const MBF21_HEADER_LEN: usize = 12 + MBF21_GAME_OPTION_SIZE + BOOM_PLAYERS_TOTAL;

/// The comp wire-byte -> MBF comp[32] index translation
/// (`mbf21_comp_translation`, `dsda options.c:335-363`). The wire order
/// is NOT the enum order: wire[19]/[20] are comp_respawn(20)/
/// comp_soul(23), and comp_moveblock(19)/comp_sound(21)/comp_666(22)/
/// comp_maskedanim(24)/comp_ouchface(25)/comp_maxhealth(26)/
/// comp_translucency(27) have NO wire byte at all -- they are
/// deoptionalized at 21 (forced 0, `dsda g_game.c:2716-2726`), which a
/// fresh zeroed comp array reproduces by construction. Public: the
/// recording writer walks the same table in reverse.
pub const MBF21_COMP_TRANSLATION: [usize; MBF21_COMP_TOTAL] =
[
    0, // comp_telefrag
    1, // comp_dropoff
    2, // comp_vile
    3, // comp_pain
    4, // comp_skull
    5, // comp_blazing
    6, // comp_doorlight
    7, // comp_model
    8, // comp_god
    9, // comp_falloff
    10, // comp_floors
    11, // comp_skymap
    12, // comp_pursuit
    13, // comp_doorstuck
    14, // comp_staylift
    15, // comp_zombie
    16, // comp_stairs
    17, // comp_infcheat
    18, // comp_zerotags
    20, // comp_respawn
    23, // comp_soul
    28, // comp_ledgeblock
    29, // comp_friendlyspawn
    30, // comp_voodooscroller
    31, // comp_reservedlineflag
];

/// Why a [`parse_mbf21_header`] call declined to produce a header.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mbf21HeaderError
{
    /// The buffer is shorter than [`MBF21_HEADER_LEN`] -- the caller
    /// raises its truncated-header `I_Error` (the Boom/MBF codec
    /// `None` shape, typed so the count gate stays distinguishable).
    Truncated,
    /// The options block's comp-list count byte exceeds
    /// [`MBF21_COMP_TOTAL`] -- the reference aborts unconditionally
    /// (`I_Error("Encountered unknown mbf21 compatibility options!")`,
    /// `dsda options.c:448-452`, `mbf21/docs/developer_spec.md:528`):
    /// the count byte is forward-compat armor, never a guess prompt.
    UnknownCompOptions,
}

/// The decoded MBF21-format demo header: the 90-byte fixed prefix of a
/// 221 demo. Field order is pinned by the writer (`G_BeginRecording`,
/// dsda g_game.c:3384-3424); [`parse_mbf21_header`] is the reader half.
/// The gameplay fields sit one byte EARLIER than Boom/MBF (the
/// compatibility byte is dropped at 221).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mbf21Header
{
    /// The version byte (221 for a detected MBF21 demo; a forced parse
    /// reads the bytes it is given -- routing is detection's job).
    pub version: u8,
    /// Gameskill the demo starts on (offset 7).
    pub skill: u8,
    /// Episode the demo starts on.
    pub episode: u8,
    /// Map the demo starts on.
    pub map: u8,
    /// Deathmatch latch carried in the demo.
    pub deathmatch: u8,
    /// Viewing player.
    pub consoleplayer: u8,
    /// The decoded prefix options latched Boom-side ([`boom_options`]):
    /// the 221-wire flags plus the reference's forced values --
    /// `variable_friction = 1`, `allow_pushers = 1`,
    /// `demo_insurance = 0` ("not configurable in mbf21", `dsda
    /// options.c:415-417`). `rngseed` feeds the Boom RNG exactly as at
    /// Boom/MBF.
    pub options: BoomOptions,
    /// The demo-carried MBF configuration: the AI knobs + distfriend
    /// from the 21-byte prefix and the comp[32] vector translated from
    /// the 25-byte wire list (the SAME store shape the MBF codec
    /// latches, so the gate-C queries are format-blind).
    pub extension: MbfDemoState,
    /// The four playeringame slots (offsets 58..62).
    pub playeringame: [u8; 4],
    /// Total bytes the header occupies ([`MBF21_HEADER_LEN`], 90): the
    /// caller advances its cursor by this many bytes to reach the
    /// always-5-byte tic stream (the version byte is already consumed
    /// there).
    pub header_len: usize,
}

/// Parse the MBF21-format demo header from the front of `demo` (the
/// reader half of `G_DoPlayDemo`'s 221 route, dsda g_game.c:3807-3870,
/// with `dsda_ReadOptions21`, `dsda options.c:413-466`). The version
/// byte is read but not validated -- routing is detection's
/// ([`detect_outcome`]) job. The 6-byte signature is skipped, NOT
/// verified (`dsda g_game.c:3608`; 221 is exclusively MBF21's byte, so
/// unlike the 203 route no signature look exists in the reference).
///
/// Reader semantics reproduced byte-for-byte (`dsda_ReadOptions21`):
///
/// * the forced values `variable_friction = 1`, `allow_pushers = 1`,
///   `demo_insurance = 0` before anything else (`options.c:415-417`);
/// * the count byte (block offset 20) gates the comp list: `count >
///   [`MBF21_COMP_TOTAL`]` declines with
///   [`Mbf21HeaderError::UnknownCompOptions`] -- the caller raises the
///   reference's `I_Error` (`options.c:448-452`);
/// * the 25 comp bytes translate through [`MBF21_COMP_TRANSLATION`]
///   into a fresh zeroed comp[32] (the deoptionalized flags not on the
///   wire stay 0, `dsda g_game.c:2716-2726`);
/// * the old-demo backfills: `count < 24` forces comp_voodooscroller 1
///   and `count < 25` forces comp_reservedlineflag 0
///   (`options.c:457-464`).
///
/// Returns [`Mbf21HeaderError::Truncated`] when `demo` is shorter than
/// the 90-byte header -- input-reachable code reports, never panics.
pub fn parse_mbf21_header(demo: &[u8]) -> Result<Mbf21Header, Mbf21HeaderError>
{
    if demo.len() < MBF21_HEADER_LEN
    {
        return Err(Mbf21HeaderError::Truncated);
    }
    let players_at = MBF21_HEADER_LEN - BOOM_PLAYERS_TOTAL;
    let (options, extension) = parse_mbf21_options(&demo[12..12 + MBF21_GAME_OPTION_SIZE])?;
    Ok(Mbf21Header
    {
        version: demo[0],
        skill: demo[7],
        episode: demo[8],
        map: demo[9],
        deathmatch: demo[10],
        consoleplayer: demo[11],
        options,
        extension,
        playeringame: [
            demo[players_at],
            demo[players_at + 1],
            demo[players_at + 2],
            demo[players_at + 3]
        ],
        header_len: MBF21_HEADER_LEN,
    })
}

/// Decode the 46-byte MBF21 options block (demo offsets 12..58): the
/// `dsda_ReadOptions21` byte order (`dsda options.c:413-466`), every
/// offset mirrored against the writer `dsda_WriteOptions21`
/// (`:371-411`). `block` is exactly [`MBF21_GAME_OPTION_SIZE`] bytes
/// (the caller slices it). The prefix flags are [0]
/// monsters_remember, [1] weapon_recoil, [2] player_bobbing, [3]
/// respawnparm, [4] fastparm, [5] nomonsters, [6..10] rngseed
/// big-endian, [10] monster_infighting, [11] dogs, [12..14] distfriend
/// big-endian, [14] monster_backing, [15] monster_avoid_hazards, [16]
/// monster_friction, [17] help_friends, [18] dog_jumping, [19]
/// monkeys; [20] is the comp-list count byte and [21..46] the
/// translated comp bytes.
fn parse_mbf21_options(block: &[u8]) -> Result<(BoomOptions, MbfDemoState), Mbf21HeaderError>
{
    // Not configurable in mbf21 (dsda options.c:415-417).
    let options = BoomOptions
    {
        monsters_remember: block[0],
        weapon_recoil: block[1],
        player_bobbing: block[2],
        respawnparm: block[3],
        fastparm: block[4],
        nomonsters: block[5],
        rngseed: u32::from_be_bytes([block[6], block[7], block[8], block[9]]),
        variable_friction: 1,
        allow_pushers: 1,
        demo_insurance: 0,
    };
    let count = block[20] as usize;
    if count > MBF21_COMP_TOTAL
    {
        return Err(Mbf21HeaderError::UnknownCompOptions);
    }
    let mut comp = [0u8; 32];
    for (i, slot) in MBF21_COMP_TRANSLATION.iter().enumerate().take(count)
    {
        comp[*slot] = block[21 + i];
    }
    // Old-demo backfills (dsda options.c:457-464): a v1.0-1.2-era demo
    // predates the voodooscroller fix (its behavior WAS the bug), a
    // v1.3-era demo predates the reserved-line flag.
    if count < 24
    {
        comp[MBF21_COMP_TRANSLATION[23]] = 1;
    }
    if count < 25
    {
        comp[MBF21_COMP_TRANSLATION[24]] = 0;
    }
    Ok((
        options,
        MbfDemoState
        {
            knobs: MbfKnobs
            {
                monster_infighting: block[10],
                dogs: block[11],
                distfriend: u16::from_be_bytes([block[12], block[13]]),
                monster_backing: block[14],
                monster_avoid_hazards: block[15],
                monster_friction: block[16],
                help_friends: block[17],
                dog_jumping: block[18],
                monkeys: block[19],
            },
            comp,
        }
    ))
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
/// / `boom` / `mbf` / `mbf21` (the same `strcasecmp` contract the
/// parm-name scan uses). `None` is an unrecognized value --
/// [`init_from_argv`] raises it as the `I_Error`; the parse stays a
/// pure, testable decision because the abort itself exits the process.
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
    if crate::doom::crt::strcasecmp(value, c"mbf".as_ptr()) == 0
    {
        return Some(DemoFormat::Mbf);
    }
    if crate::doom::crt::strcasecmp(value, c"mbf21".as_ptr()) == 0
    {
        return Some(DemoFormat::Mbf21);
    }
    None
}

/// Read the compat entry points from the process command line, once:
///
/// * `-complevel vanilla|longtics|boom|mbf|mbf21` (case-insensitive)
///   latches the explicit demo-format override. The selection means
///   BOTH the codec and the tier: `boom` forces the Boom codec + the
///   `Complevel::Boom` tier at demo load, `mbf` the MBF codec + the
///   `Complevel::Mbf` tier, `mbf21` the MBF21 codec + the
///   `Complevel::Mbf21` tier (the g_game caller writes the tier), even
///   on a foreign-header buffer (dsda's forced-level shape).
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
                    crate::i_error!("Unknown -complevel value \"{}\". Supported values: vanilla, longtics, boom, mbf, mbf21.", shown);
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
    //* only header gate, like dsda's bound check). 109 routed to Vanilla
    //* above -- the golden suite is the proof that never moved.
    if BOOM_VERSION_RANGE.contains(&demoversion) { return DetectOutcome::Format(DemoFormat::Boom); }
    //* MBF-format route (F2-M4; dsda g_game.c:3772-3785): demover 203 is
    //* MBF or LxDoom, decided by signature byte 2 ALONE -- `M` routes to
    //* the MBF codec, everything else (LxDoom `B`, garbage) keeps the
    //* pre-M4 continuation (probe then Unknown-warn), exactly like
    //* 204-214 today. The 111 -> Longtics mapping above is untouched:
    //* no reference gives 111 any MBF meaning (report §1.1 -- the two
    //* routes are disjoint by construction). Buffers shorter than 3
    //* bytes cannot carry a signature and fall through; input-reachable
    //* code never panics.
    if demoversion == MBF_VERSION as c_int && demo.len() > 2 && demo[2] == MBF_SIGNATURE_BYTE
    {
        return DetectOutcome::Format(DemoFormat::Mbf);
    }
    //* MBF21-format route (F3-C C1; dsda g_game.c:3807-3810): demover
    //* 221 routes UNCONDITIONALLY -- 221 is exclusively MBF21's byte and
    //* the reference performs no signature look here (unlike its own
    //* 203 case at :3772-3785). The slot sits AFTER the 203 route and
    //* BEFORE the strict/probe continuation: a 221 body is a 5-byte-tic
    //* stream, so a fall-through to the probe would self-resolve it as
    //* Longtics and play with a vanilla 13-byte-header parse -- exactly
    //* the misroute the header gate exists to prevent (spec §1.1).
    //* dsda's unknown-format bound check admits 221 explicitly
    //* (`demover == 221`, `:3636-3643`); 215-220 and 222+ stay fatal.
    if demoversion == MBF21_VERSION as c_int
    {
        return DetectOutcome::Format(DemoFormat::Mbf21);
    }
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

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::queries::{
        avoid_hazards, controlled_dropoffs, dog_jumping, dogs_allowed, friend_distance,
        help_friends, infighting_style, monster_pursuit, monkeys, monsters_back_out,
        monsters_obey_friction, monsters_stay_on_lifts, telefrag_bosses, things_fall_off_ledges,
        InfightStyle,
    };
    use crate::doom::m_argv::{myargc, myargv};

    use super::{
        boom_bug_compat, boom_options, clear_boom_demo_state, detect_outcome, explicit_format,
        init_from_argv, latch_boom_demo_state, latch_mbf_demo_state, mbf_comp, mbf_demo_state,
        mbf_knobs, parse_boom_header, parse_complevel_value, parse_mbf21_header, parse_mbf_header,
        probe_longtics, strict_demo, BoomOptions, DetectOutcome, DetectionPolicy, DemoFormat,
        Mbf21HeaderError, MbfDemoState, MbfKnobs, EXPLICIT, STRICT,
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

    //* --- MBF-format fixtures (F2-M4-T1): construction follows the
    //* G_BeginRecording writer layout (mbf g_game.c:2249-2287) so the
    //* reader-under-test sees writer-shaped bytes.

    /// Builds a synthetic MBF-format demo: `version` byte, the 6-byte
    /// signature with `sig_byte2` at offset 2 (detection's dispatch
    /// byte), `compat_byte`, fixed gameplay fields, a 64-byte options
    /// block whose Boom prefix matches `boom_header_demo`'s values plus
    /// the v203 extension with distinctive values -- field-by-field per
    /// the reference writer `G_WriteOptions` (`mbf g_game.c:2044-2126`;
    /// the Boom prefix is 14 bytes, the extension starts at block[14]),
    /// the playeringame block + 28-byte pad, two neutral 4-byte tics
    /// and the end marker.
    fn mbf_header_demo(version: u8, sig_byte2: u8, compat_byte: u8) -> Vec<u8>
    {
        let mut v = vec![version];
        v.extend([0x1d, sig_byte2, b'B', b'F', 0xe6, 0x00]);
        v.push(compat_byte);
        v.extend([3u8, 2, 7, 1, 2]); // skill, episode, map, deathmatch, consoleplayer
        let mut options = [0u8; 64];
        options[0] = 1; // monsters_remember
        options[1] = 1; // variable_friction
        options[2] = 0; // weapon_recoil
        options[3] = 1; // allow_pushers
        options[5] = 1; // player_bobbing
        options[9] = 2; // demo_insurance
        options[10..14].copy_from_slice(&0xDEAD_BEEFu32.to_be_bytes()); // rngseed, big-endian
        //* v203 extension (block offsets [14..58], mbf g_game.c:2075-2114):
        options[14] = 1; // monster_infighting
        options[15] = 2; // dogs
        options[16] = 0; // classic_bfg (release-built 0, reader skips)
        options[17] = 0; // beta_emulation (release-built 0, reader skips)
        options[18..20].copy_from_slice(&0x0080u16.to_be_bytes()); // distfriend, big-endian
        options[20] = 1; // monster_backing
        options[21] = 1; // monster_avoid_hazards
        options[22] = 0; // monster_friction
        options[23] = 1; // help_friends
        options[24] = 1; // dog_jumping
        options[25] = 1; // monkeys
        for (i, b) in options[26..58].iter_mut().enumerate() { *b = (i % 2) as u8; } // comp[0..32]
        // options[58..64] stay 0: block[58] is the forceOldBsp pad slot
        // (dsda g_game.c:3347-3348), [59..64] MBF's writer zero pad --
        // a nonzero byte here is an impossible wire state.
        v.extend(options);
        v.extend([1u8, 0, 0, 0]); // playeringame
        v.extend(std::iter::repeat_n(0u8, 28)); // MIN_MAXPLAYERS pad
        v.extend(std::iter::repeat_n(1u8, 8)); // 2 neutral 4-byte tics
        v.push(0x80); // DEMOMARKER
        v
    }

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

    //* --- MBF codec + detection (F2-M4-T1). The byte-exact format is
    //* the M4 report §1; dsda's 203 signature dispatch
    //* (g_game.c:3772-3785) is the detection reference. 109 / 111 /
    //* 200-202 detection is pinned by the tests above plus the whole
    //* golden suite -- those routes are evaluated BEFORE any 203 look
    //* and must never move.

    /// A 203 header with the `M` signature byte (buffer offset 2)
    /// detects MBF under the default policy. Only byte 2 is checked
    /// (dsda g_game.c:3775); the other signature bytes are skipped
    /// unverified, exactly like Boom's.
    #[test]
    fn mbf_header_203_detects_mbf()
    {
        let demo = mbf_header_demo(203, b'M', 0);
        let outcome = detect_outcome(&demo, 203, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf));
    }

    /// A 203 header with the LxDoom `B` signature byte does NOT route
    /// MBF (report R1): with a body the heuristic probe cannot resolve,
    /// it keeps the pre-M4 continuation -- Unknown, the caller's
    /// warn-and-continue-as-vanilla instruction. LxDoom compat-mode
    /// support is dropped upstream (dsda g_game.c:3776-3778) and stays
    /// out of M4.
    #[test]
    fn mbf_header_203_lxdoom_byte2_stays_unknown()
    {
        let mut demo = mbf_header_demo(203, b'B', 0);
        demo.truncate(16); // 3 body bytes, no marker: neither tic width walks
        let outcome = detect_outcome(&demo, 203, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 203 });
    }

    /// A 203 header with a garbage signature byte keeps the same
    /// pre-M4 continuation -- the route is strictly narrower than what
    /// MBF itself accepts (`demover >= 200`, mbf g_game.c:1015).
    #[test]
    fn mbf_header_203_garbage_byte2_stays_unknown()
    {
        let mut demo = mbf_header_demo(203, 0x00, 0);
        demo.truncate(16);
        let outcome = detect_outcome(&demo, 203, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 203 });
    }

    /// The signature byte-2 look fires only at demover 203: a 202
    /// header whose byte 2 happens to be `M` (the signature is
    /// unverified, so this is a legal-but-odd buffer) still routes Boom
    /// -- the version byte gates first (report R1).
    #[test]
    fn boom_header_202_with_m_byte2_still_routes_boom()
    {
        let mut demo = boom_header_demo(202, 0);
        demo[2] = b'M';
        let outcome = detect_outcome(&demo, 202, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Boom));
    }

    /// The codec decodes every MBF header field: the Boom-identical
    /// prefix (byte 7 compat byte, gameplay bytes, options [0..14] incl.
    /// the big-endian rngseed) and the v203 extension at the reference
    /// writer's offsets (`mbf g_game.c:2075-2114`) -- knobs at block
    /// [14..26] (with [16]/[17] skipped), distfriend big-endian at
    /// [18..20], comp[32] at block [26..58].
    #[test]
    fn parse_mbf_header_decodes_all_fields()
    {
        let demo = mbf_header_demo(203, b'M', 0);
        let h = parse_mbf_header(&demo).expect("a full 203 demo parses");
        assert_eq!(h.version, 203);
        assert_eq!(h.compat_byte, 0);
        assert_eq!(h.skill, 3);
        assert_eq!(h.episode, 2);
        assert_eq!(h.map, 7);
        assert_eq!(h.deathmatch, 1);
        assert_eq!(h.consoleplayer, 2);
        assert_eq!(h.options.monsters_remember, 1);
        assert_eq!(h.options.variable_friction, 1);
        assert_eq!(h.options.allow_pushers, 1);
        assert_eq!(h.options.player_bobbing, 1);
        assert_eq!(h.options.demo_insurance, 2);
        assert_eq!(h.options.rngseed, 0xDEAD_BEEF);
        assert_eq!(h.extension.knobs.monster_infighting, 1);
        assert_eq!(h.extension.knobs.dogs, 2);
        assert_eq!(h.extension.knobs.distfriend, 0x0080);
        assert_eq!(h.extension.knobs.monster_backing, 1);
        assert_eq!(h.extension.knobs.monster_avoid_hazards, 1);
        assert_eq!(h.extension.knobs.monster_friction, 0);
        assert_eq!(h.extension.knobs.help_friends, 1);
        assert_eq!(h.extension.knobs.dog_jumping, 1);
        assert_eq!(h.extension.knobs.monkeys, 1);
        for (i, b) in h.extension.comp.iter().enumerate()
        {
            assert_eq!(*b, (i % 2) as u8, "comp[{i}] at its reported offset");
        }
        // The pad behind comp -- block [58..64], including dsda's
        // forceOldBsp slot -- is zero on the wire; the fixture must
        // never model a nonzero byte there (review round F4c).
        assert!(demo[13 + 58..13 + 64].iter().all(|b| *b == 0), "pad bytes behind comp stay zero");
        assert_eq!(h.playeringame, [1, 0, 0, 0]);
        assert_eq!(h.header_len, 109);
    }

    /// A buffer shorter than the 109-byte header -- or empty -- parses
    /// to `None`: input-reachable code reports, never panics. The
    /// `None` is what the g_game caller raises as its truncated-header
    /// `I_Error`.
    #[test]
    fn parse_mbf_header_rejects_truncated_buffers()
    {
        let full = mbf_header_demo(203, b'M', 0);
        assert_eq!(parse_mbf_header(&full[..108]), None);
        assert_eq!(parse_mbf_header(&full[..13]), None);
        assert_eq!(parse_mbf_header(&full[..2]), None);
        assert_eq!(parse_mbf_header(&[]), None);
    }

    /// `mbf` parses as the explicit MBF selection (case-insensitive,
    /// the same `strcasecmp` contract as the other values).
    #[test]
    fn complevel_value_parse_accepts_mbf()
    {
        let value = CString::new("MbF").unwrap();
        assert_eq!(parse_complevel_value(value.as_ptr()), Some(DemoFormat::Mbf));
    }

    /// The demo-load-scoped MBF state: `latch_mbf_demo_state` writes
    /// the options extension, the accessor stubs answer it
    /// (`mbf_comp` / `mbf_knobs`), and `clear_boom_demo_state` -- the
    /// shared playback-end extension point -- restores the inert
    /// defaults. Outside an MBF demo the comp vector answers false
    /// (MBF's own all-zero default row) and the knobs answer dsda's
    /// `!mbf_features` forcing (infighting 1, rest 0).
    #[test]
    fn mbf_demo_state_latches_and_clears()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(mbf_demo_state(), None);
        assert!(!mbf_comp(0));
        assert_eq!(mbf_knobs(), MbfKnobs::default());
        let mut comp = [0u8; 32];
        comp[5] = 1;
        comp[31] = 1;
        latch_mbf_demo_state(MbfDemoState
        {
            knobs: MbfKnobs { dogs: 3, ..Default::default() },
            comp,
        });
        assert_eq!(mbf_demo_state().map(|s| s.knobs.dogs), Some(3));
        assert!(mbf_comp(5));
        assert!(mbf_comp(31));
        assert!(!mbf_comp(4));
        assert_eq!(mbf_knobs().dogs, 3);
        clear_boom_demo_state();
        assert_eq!(mbf_demo_state(), None);
        assert!(!mbf_comp(5));
        assert_eq!(mbf_knobs().dogs, 0);
    }

    /// The full options-block -> latch -> gate-C query roundtrip
    /// (F2-M4-T3): the fixture demo's v203 extension parses into the
    /// latch, the tier goes Mbf, and every knob/comp query answers from
    /// the block bytes (`dogs` = 2 on, `monster_friction` = 0 off,
    /// infighting knob 1 = the vanilla style, distfriend = 0x0080) and
    /// the alternating comp bytes split the comp-bit queries exactly
    /// (comp[0]/[12]/[14] even = 0 -> the MBF arms, comp[1]/[9] odd = 1
    /// -> the vanilla arms). The playback-end clear restores the inert
    /// defaults, leaving no trace for a following demo.
    #[test]
    fn mbf_options_block_drives_gate_c_queries()
    {
        let demo = mbf_header_demo(203, b'M', 0);
        let h = parse_mbf_header(&demo).expect("a full 203 demo parses");
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_live_complevel(Complevel::Mbf);
        latch_mbf_demo_state(h.extension);

        assert_eq!(infighting_style(), InfightStyle::Vanilla, "block[14] = 1");
        assert!(dogs_allowed(), "block[15] = 2");
        assert!(dog_jumping(), "block[24] = 1");
        assert!(monsters_back_out(), "block[20] = 1");
        assert!(avoid_hazards(), "block[21] = 1");
        assert!(!monsters_obey_friction(), "block[22] = 0");
        assert!(help_friends(), "block[23] = 1");
        assert!(monkeys(), "block[25] = 1");
        assert_eq!(friend_distance(), 0x0080, "block[18..20] big-endian");
        assert!(telefrag_bosses(), "comp[0] = 0 is the MBF arm");
        assert!(!controlled_dropoffs(), "comp[1] = 1 restores the vanilla arm");
        assert!(!things_fall_off_ledges(), "comp[9] = 1 restores the vanilla arm");
        assert!(monster_pursuit(), "comp[12] = 0 is the MBF arm");
        assert!(monsters_stay_on_lifts(), "comp[14] = 0 is the MBF arm");

        clear_boom_demo_state();
        set_live_complevel(Complevel::Vanilla);
        assert_eq!(mbf_demo_state(), None);
        assert_eq!(infighting_style(), InfightStyle::Vanilla);
        assert!(!dogs_allowed());
        assert_eq!(friend_distance(), 0);
        assert!(!telefrag_bosses());
    }

    //* --- MBF21 codec + detection (F3-C C1). The byte-exact format is
    //* the F3-C spec §1 (cites: dsda g_game.c:3384-3424 write,
    //* :3807-3870 read, dsda options.c:371-466 codec); the detection
    //* slot sits between the 203 route and the strict/probe
    //* continuation. The tests above pin 109 / 111 / 200-202 / 203
    //* detection -- those routes are evaluated BEFORE the 221 look and
    //* must never move.

    /// Builds a synthetic MBF21-format demo: `version` byte, the 6-byte
    /// MBF signature, fixed gameplay fields at offsets 7..12 (one byte
    /// earlier than Boom/MBF -- the compatibility byte is dropped), a
    /// 46-byte options block with distinctive prefix values, `count` at
    /// block offset 20 and `comp_wire` as the 25 translated comp bytes,
    /// the playeringame block + 28-byte pad, two neutral 5-byte
    /// (longtics) tics and the end marker. Construction follows the
    /// dsda writer layout (`G_BeginRecording` dsda g_game.c:3384-3424 +
    /// `dsda_WriteOptions21` options.c:371-411) so the reader-under-test
    /// sees writer-shaped bytes.
    fn mbf21_header_demo(version: u8, count: u8, comp_wire: &[u8]) -> Vec<u8>
    {
        let mut v = vec![version];
        v.extend([0x1d, b'M', b'B', b'F', 0xe6, 0x00]);
        v.extend([3u8, 2, 7, 1, 2]); // skill, episode, map, deathmatch, consoleplayer
        let mut block = [0u8; 46];
        block[0] = 1; // monsters_remember
        block[1] = 0; // weapon_recoil
        block[2] = 1; // player_bobbing
        block[3] = 0; // respawnparm
        block[4] = 1; // fastparm
        block[5] = 0; // nomonsters
        block[6..10].copy_from_slice(&0xDEAD_BEEFu32.to_be_bytes()); // rngseed, big-endian
        block[10] = 1; // monster_infighting
        block[11] = 2; // dogs
        block[12..14].copy_from_slice(&0x0080u16.to_be_bytes()); // distfriend, big-endian
        block[14] = 1; // monster_backing
        block[15] = 1; // monster_avoid_hazards
        block[16] = 0; // monster_friction
        block[17] = 1; // help_friends
        block[18] = 1; // dog_jumping
        block[19] = 1; // monkeys
        block[20] = count; // the comp-list count byte
        block[21..46].copy_from_slice(comp_wire);
        v.extend(block);
        v.extend([1u8, 0, 0, 0]); // playeringame
        v.extend(std::iter::repeat_n(0u8, 28)); // FUTURE_MAXPLAYERS pad
        v.extend(std::iter::repeat_n(1u8, 10)); // 2 neutral 5-byte tics
        v.push(0x80); // DEMOMARKER
        v
    }

    /// A 221 header detects MBF21 under the default policy,
    /// unconditionally: 221 is exclusively MBF21's byte and the
    /// reference performs no signature look at this route (dsda
    /// g_game.c:3807-3810) -- the fixture deliberately carries a
    /// corrupted signature byte 2 to pin the no-look shape.
    #[test]
    fn mbf21_header_221_detects_mbf21()
    {
        let mut demo = mbf21_header_demo(221, 25, &[0u8; 25]);
        demo[2] = 0x00; // corrupted signature: the route must not care
        let outcome = detect_outcome(&demo, 221, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf21));
    }

    /// The 221 slot beats BOTH the strict continuation and the
    /// structural probe: a 221 body is a 5-byte-tic stream that the
    /// probe would self-resolve as Longtics, and `-strict-demo` must
    /// never see it (dsda admits 221 in its unknown-format bound check,
    /// g_game.c:3636-3643).
    #[test]
    fn mbf21_header_221_beats_strict_and_probe()
    {
        let demo = mbf21_header_demo(221, 25, &[0u8; 25]);
        let strict = DetectionPolicy { explicit: None, strict: true };
        let outcome = detect_outcome(&demo, 221, strict, 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf21));
        // The mirror: with a body that walks under 5-byte tics, the
        // non-strict probe path is equally unreachable.
        let outcome = detect_outcome(&demo, 221, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf21));
    }

    /// The routes evaluated BEFORE the 221 look are unchanged by the
    /// insertion: a 203 + `M` header still routes MBF (version gates
    /// first), a 202 header with an `M` signature byte still routes
    /// Boom, and 215/220 (prboom-era, out of scope) still fall through
    /// to the heuristic -- exactly the pre-C1 policy order.
    #[test]
    fn detection_order_unchanged_around_the_221_slot()
    {
        let mbf = mbf_header_demo(203, b'M', 0);
        let outcome = detect_outcome(&mbf, 203, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf));
        let mut boom = boom_header_demo(202, 0);
        boom[2] = b'M';
        let outcome = detect_outcome(&boom, 202, default_policy(), 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Boom));
        for version in [215u8, 220]
        {
            let mut demo = longtics_header_demo();
            demo[0] = version;
            let outcome = detect_outcome(&demo, version as c_int, default_policy(), 109);
            assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics), "version {version}");
        }
    }

    /// The codec decodes every MBF21 header field: the gameplay bytes at
    /// offsets 7..12, the 21-byte prefix (with the forced
    /// friction/pushers/insurance values), the knobs at block
    /// [10..20], the big-endian rngseed/distfriend, and the 25 comp
    /// wire bytes translated into MBF's comp[32] index space -- the
    /// deoptionalized flags (comp_moveblock 19, comp_sound 21,
    /// comp_666 22, comp_maskedanim 24, comp_ouchface 25,
    /// comp_maxhealth 26, comp_translucency 27) have NO wire byte and
    /// stay 0 (`dsda g_game.c:2716-2726`).
    #[test]
    fn parse_mbf21_header_decodes_all_fields()
    {
        let wire: Vec<u8> = (0..25u32).map(|i| (i % 3 + 1) as u8).collect();
        let demo = mbf21_header_demo(221, 25, &wire);
        let h = parse_mbf21_header(&demo).expect("a full 221 demo parses");
        assert_eq!(h.version, 221);
        assert_eq!(h.skill, 3);
        assert_eq!(h.episode, 2);
        assert_eq!(h.map, 7);
        assert_eq!(h.deathmatch, 1);
        assert_eq!(h.consoleplayer, 2);
        assert_eq!(h.options.monsters_remember, 1);
        assert_eq!(h.options.weapon_recoil, 0);
        assert_eq!(h.options.player_bobbing, 1);
        assert_eq!(h.options.respawnparm, 0);
        assert_eq!(h.options.fastparm, 1);
        assert_eq!(h.options.nomonsters, 0);
        assert_eq!(h.options.rngseed, 0xDEAD_BEEF);
        // The forced values (dsda options.c:415-417) -- there are no
        // wire bytes for them at 221.
        assert_eq!(h.options.variable_friction, 1);
        assert_eq!(h.options.allow_pushers, 1);
        assert_eq!(h.options.demo_insurance, 0);
        assert_eq!(h.extension.knobs.monster_infighting, 1);
        assert_eq!(h.extension.knobs.dogs, 2);
        assert_eq!(h.extension.knobs.distfriend, 0x0080);
        assert_eq!(h.extension.knobs.monster_backing, 1);
        assert_eq!(h.extension.knobs.monster_avoid_hazards, 1);
        assert_eq!(h.extension.knobs.monster_friction, 0);
        assert_eq!(h.extension.knobs.help_friends, 1);
        assert_eq!(h.extension.knobs.dog_jumping, 1);
        assert_eq!(h.extension.knobs.monkeys, 1);
        // The translation: every wire byte lands at its comp[32] slot
        // (`mbf21_comp_translation`, dsda options.c:335-363); the
        // deoptionalized indexes stay 0.
        const TRANSLATION: [usize; 25] =
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 23, 28, 29, 30, 31];
        for (wire_i, comp_i) in TRANSLATION.iter().enumerate()
        {
            assert_eq!(h.extension.comp[*comp_i], wire[wire_i], "wire[{wire_i}] -> comp[{comp_i}]");
        }
        for off_wire in [19usize, 21, 22, 24, 25, 26, 27]
        {
            assert_eq!(
                h.extension.comp[off_wire], 0,
                "comp[{off_wire}] is deoptionalized -- no wire byte may reach it"
            );
        }
        assert_eq!(h.playeringame, [1, 0, 0, 0]);
        assert_eq!(h.header_len, 90);
    }

    /// The count-byte backfills (`dsda options.c:457-464`,
    /// `mbf21/docs/developer_spec.md:576-578`): a v1.0-1.2-era demo
    /// (count < 24) predates the voodooscroller fix -- comp_voodooscroller
    /// forces 1; a v1.3-era demo (count < 25) predates the reserved-line
    /// flag -- comp_reservedlineflag forces 0. At count 25 both flags
    /// come from their wire bytes.
    #[test]
    fn parse_mbf21_header_backfills_short_comp_lists()
    {
        // count 23: voodooscroller = 1 (not on the wire), and the
        // reservedlineflag wire byte is IGNORED (past the count).
        let demo = mbf21_header_demo(221, 23, &[1u8; 25]);
        let h = parse_mbf21_header(&demo).expect("count 23 parses");
        assert_eq!(h.extension.comp[30], 1, "comp_voodooscroller backfills 1 at count < 24");
        assert_eq!(h.extension.comp[31], 0, "comp_reservedlineflag backfills 0 at count < 25");
        // count 24: the wire voodooscroller byte stands, the
        // reservedlineflag forces 0.
        let mut wire = [0u8; 25];
        wire[23] = 1;
        let demo = mbf21_header_demo(221, 24, &wire);
        let h = parse_mbf21_header(&demo).expect("count 24 parses");
        assert_eq!(h.extension.comp[30], 1, "the wire voodooscroller byte stands at count 24");
        assert_eq!(h.extension.comp[31], 0, "comp_reservedlineflag still backfills 0 at count 24");
        // count 25: both flags come from the wire.
        let mut wire = [0u8; 25];
        wire[23] = 1;
        wire[24] = 1;
        let demo = mbf21_header_demo(221, 25, &wire);
        let h = parse_mbf21_header(&demo).expect("count 25 parses");
        assert_eq!(h.extension.comp[30], 1);
        assert_eq!(h.extension.comp[31], 1);
        // And a count-25 wire 0 keeps both off.
        let demo = mbf21_header_demo(221, 25, &[0u8; 25]);
        let h = parse_mbf21_header(&demo).expect("count 25 parses");
        assert_eq!(h.extension.comp[30], 0);
        assert_eq!(h.extension.comp[31], 0);
    }

    /// The count byte is forward-compat armor: `count > 25` declines
    /// with [`Mbf21HeaderError::UnknownCompOptions`] -- the caller
    /// raises the reference's unconditional
    /// `I_Error("Encountered unknown mbf21 compatibility options!")`
    /// (`dsda options.c:448-452`). A future complevel-21 extension with
    /// more comp bytes must abort here, not guess.
    #[test]
    fn parse_mbf21_header_count_over_25_declines_unknown_options()
    {
        let demo = mbf21_header_demo(221, 26, &[0u8; 25]);
        assert_eq!(parse_mbf21_header(&demo), Err(Mbf21HeaderError::UnknownCompOptions));
        let demo = mbf21_header_demo(221, 255, &[0u8; 25]);
        assert_eq!(parse_mbf21_header(&demo), Err(Mbf21HeaderError::UnknownCompOptions));
    }

    /// A buffer shorter than the 90-byte header -- or empty -- declines
    /// with [`Mbf21HeaderError::Truncated`]: input-reachable code
    /// reports, never panics. The caller raises its truncated-header
    /// `I_Error` on it.
    #[test]
    fn parse_mbf21_header_rejects_truncated_buffers()
    {
        let full = mbf21_header_demo(221, 25, &[0u8; 25]);
        assert_eq!(parse_mbf21_header(&full[..89]), Err(Mbf21HeaderError::Truncated));
        assert_eq!(parse_mbf21_header(&full[..13]), Err(Mbf21HeaderError::Truncated));
        assert_eq!(parse_mbf21_header(&[]), Err(Mbf21HeaderError::Truncated));
    }

    /// The 221 options block drives the gate-C queries at the Mbf21
    /// tier through the SAME `MbfDemoState` latch the MBF codec uses:
    /// a wire byte at [9] (comp_falloff) reads `mbf_comp(9)`, the knob
    /// bytes read the knob queries, and the playback-end clear restores
    /// the inert defaults (the shared lifecycle, no separate mbf21
    /// static).
    #[test]
    fn mbf21_options_block_drives_gate_c_queries()
    {
        let mut wire = [0u8; 25];
        wire[9] = 1; // comp_falloff
        let demo = mbf21_header_demo(221, 25, &wire);
        let h = parse_mbf21_header(&demo).expect("a full 221 demo parses");
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_live_complevel(Complevel::Mbf21);
        latch_boom_demo_state(false, h.options);
        latch_mbf_demo_state(h.extension);

        assert!(crate::doom::compat::queries::dogs_allowed(), "block[11] = 2");
        assert_eq!(crate::doom::compat::queries::friend_distance(), 0x0080);
        // comp_falloff set restores the vanilla arm: things DON'T fall
        // off ledges (the query is the MBF arm `!comp[comp_falloff]`,
        // mbf p_mobj.c:626-640).
        assert!(!crate::doom::compat::queries::things_fall_off_ledges(), "wire[9] = 1 is comp_falloff on");
        assert_eq!(boom_options().map(|o| o.variable_friction), Some(1), "the forced friction value latches");
        assert_eq!(boom_options().map(|o| o.demo_insurance), Some(0), "the forced insurance value latches");

        clear_boom_demo_state();
        set_live_complevel(Complevel::Vanilla);
        assert_eq!(mbf_demo_state(), None);
        assert!(!crate::doom::compat::queries::things_fall_off_ledges(), "outside a demo the gate answers false");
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
    /// with a non-`M` signature byte (LxDoom/garbage -- this fixture's
    /// byte 2 is 0) stays outside the F2-M4 MBF route and keeps this
    /// exact continuation.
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
            stderr.contains("vanilla") && stderr.contains("longtics") && stderr.contains("mbf"),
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

    /// `-complevel mbf` latches the explicit MBF override.
    #[test]
    fn init_from_argv_latches_complevel_mbf()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-COMPLEVEL", "MBF"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Mbf));
                }
            );
        }
    }

    /// `-complevel mbf` forces the MBF codec even on a vanilla 109-header
    /// buffer (dsda's forced-level shape): the explicit selection wins
    /// over the header byte and over strict mode.
    #[test]
    fn argv_complevel_mbf_forces_mbf_on_vanilla_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "mbf"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&vanilla_header_demo(), 109, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf));
                }
            );
        }
    }

    /// `mbf21` parses as the explicit MBF21 selection (case-insensitive,
    /// the same `strcasecmp` contract as the other values; the name is
    /// dsda's own `-complevel` value, `dsda/settings.c:71-73`).
    #[test]
    fn complevel_value_parse_accepts_mbf21()
    {
        let value = CString::new("Mbf21").unwrap();
        assert_eq!(parse_complevel_value(value.as_ptr()), Some(DemoFormat::Mbf21));
    }

    /// `-complevel mbf21` latches the explicit MBF21 override.
    #[test]
    fn init_from_argv_latches_complevel_mbf21()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-COMPLEVEL", "mbf21"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Mbf21));
                }
            );
        }
    }

    /// `-complevel mbf21` forces the MBF21 codec even on a vanilla
    /// 109-header buffer (dsda's forced-level shape): the explicit
    /// selection wins over the header byte and over strict mode.
    #[test]
    fn argv_complevel_mbf21_forces_mbf21_on_vanilla_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "mbf21"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&vanilla_header_demo(), 109, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Mbf21));
                }
            );
        }
    }
}
