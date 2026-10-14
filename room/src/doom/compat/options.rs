//! The MBF cfg-option surface (F3-B item 7): the config-side values of
//! the v203 AI knobs -- the `default_*` variables of `reference/mbf/src`
//! m_misc.c -- plus the parm-pass latch that installs them and the one
//! argv overlay the reference reads. F3-C C1 adds the MBF21 session row
//! (the dsda `default_latest_options` store) and the OPTIONS lump reader
//! (the mbf21 map-author surface, `reference/mbf21/docs/options.md`;
//! parse `dsda/options.c:250-300`).
//!
//! The reference chain this module mirrors (every boot-order position
//! hash-bearing for a recording roundtrip):
//!
//! 1. `M_LoadDefaults` parses the .cfg into the `default_*` variables
//!    (m_misc.c's defaults table is their compiled-in seed). This port's
//!    cfg layer is parse-free (`m_config`'s load half is a documented
//!    no-op), so the compiled-in defaults ARE the cfg values here; the
//!    [`set_config_option`] writer below is the seam a future real parse
//!    binds to, keyed by the exact m_misc.c names.
//! 2. `G_ReloadDefaults` copies `default_*` into the engine variables
//!    (mbf g_game.c:1830-1900) -- including `dogs = netgame ? 0 :
//!    G_GetHelpers()` (`:1847`, the argv overlay beating the cfg value).
//! 3. The parm pass latches the cfg state right before `G_RecordDemo`
//!    (boom d_main.c:1632-1636's `demo_insurance =
//!    default_demo_insurance != 0` shape -- the M3-T6 boot-order
//!    caveat's prescribed position): [`init_from_cfg_and_argv`], called
//!    from boot's `-record` arm.
//! 4. `G_RecordDemo`/`G_WriteOptions` copy the ENGINE-EFFECTIVE values
//!    into the recorded header (mbf g_game.c:2044-2126) -- here,
//!    `g_game::session_mbf_state` reading [`cfg_knobs`].
//! 5. At MBF demo LOAD the demo-carried bytes override the cfg values
//!    (`G_ReadOptions`, mbf g_game.c:2130-2245) -- the landed
//!    `latch_mbf_demo_state` latch, untouched: the demo state stays
//!    demo-scoped and always wins over the config side, never the
//!    reverse.
//!
//! The knobs are the option set with ENGINE-EFFECTIVE consumers in this
//! tree (the landed gate-C queries). Consume-ready (query + branch site
//! live): `monster_infighting`, `dogs`, `distfriend`,
//! `monster_backing`, `monster_avoid_hazards`, `help_friends`,
//! `dog_jumping`, `monkeys`. Reserved (query live, the consuming
//! thinker deferred): `monster_friction` -- the move-factor consumption
//! rides the `T_Friction` window (F3-B item 8); the knob value is
//! cfg-plumbed and recorded NOW so the byte never has to move later.
//! The Boom-prefix option bytes (`monsters_remember` /
//! `variable_friction` / `weapon_recoil` / `allow_pushers` /
//! `player_bobbing` / `demo_insurance`) have NO cfg knobs in this tree
//! -- their recorded values are engine-effective constants (the M3-T6
//! adjudication), so the boot-order note stands satisfied for them by
//! construction.
//!
//! ## The MBF21 session row + the OPTIONS lump (F3-C C1)
//!
//! dsda seeds one options store per tier (`dsda_Options()`,
//! `dsda/options.c:304-313`): at mbf21 the seed is
//! `default_latest_options` (`:105-151`) and `dsda_ParseOptionsLump()`
//! (`:263-301`, called once at boot, d_main.c:2093) overlays the found
//! rows. The MBF21 mirror here is the [`MBF21_CFG`] store (the
//! `default_latest_options` seed: the knob row with `help_friends` 0 --
//! mbf21/docs/options.md:44-86 "MBF21 Defaults" -- plus the comp row
//! with pursuit/zombie/ledgeblock/friendlyspawn/reservedlineflag = 1)
//! and [`parse_options_lump`], the lump's pure decode: line-by-line
//! `key value` rows, `#` comments, values clamped to the reference
//! min/max (`BETWEEN`, `options.c:292`), unknown keys skipped, the
//! scan stopping at a NUL byte (`dsda_ReadOption`'s while condition,
//! `:251`). The g_game MBF21 recording writer reads the store through
//! [`mbf21_cfg_state`]; the same argv overlay (the helper count)
//! applies to both stores in [`init_from_cfg_and_argv`]. Deliberate
//! C1 deviations (disclosed): the lump overlay does not reach the MBF
//! (v203) store -- the M4 R6 deferment persists for MBF, closed for
//! MBF21 -- and the dsda-only `mapcolor_*` config rows are not in the
//! table (they are dsda renderer config, absent from
//! mbf21/docs/options.md's key set). Review-folded C2 additions to the
//! list: the argv `-dogs` overlay onto the MBF21 store is an MBF-parity
//! shape (dsda's mbf21 path reads the store directly, no
//! `G_GetHelpers`, dsda g_game.c:2785), and the lump parse is now
//! dsda-exact on both halves (`strncmp`-exact CASE-SENSITIVE keys,
//! options.c:284; the `%d` digit-prefix value scan that accepts
//! trailing garbage).

use std::ffi::{c_char, c_int};

use super::demo::MbfKnobs;
use super::demo::MbfDemoState;
use crate::doom::crt::strcasecmp;

//* --- The cfg-value store (the m_misc.c defaults row) --------------------
//* One static, pre-initialized to the reference defaults table. The row
//* IS the layering: `MbfKnobs::default()` (compat::demo) is the NEUTRAL
//* demo-latch forcing -- what the gate-C queries answer outside any MBF
//* demo -- while these are the cfg values a fresh recording session
//* runs. The two coincide only where MBF's table says so.

//* | cfg key (exact m_misc.c name) | knob field | default | m_misc.c row |
//* |--------------------------------|------------|---------|--------------|
//* | `monster_infighting`           | monster_infighting | 1 | :239-243 |
//* | `player_helpers`               | dogs       | 0       | :283-287 |
//* | `friend_distance`              | distfriend | 128     | :289-293 |
//* | `monster_backing`              | monster_backing | 0   | :246-249 |
//* | `monster_avoid_hazards`        | monster_avoid_hazards | 1 | :253-256 |
//* | `monster_friction`             | monster_friction | 1   | :267-270 |
//* | `help_friends`                 | help_friends | 1       | :274-277 |
//* | `dog_jumping`                  | dog_jumping | 1        | :296-300 |
//* | `monkeys`                      | monkeys    | 0        | :260-263 |
static mut CFG_KNOBS: MbfKnobs = MbfKnobs
{
    monster_infighting: 1,
    dogs: 0,
    distfriend: 128,
    monster_backing: 0,
    monster_avoid_hazards: 1,
    monster_friction: 1,
    help_friends: 1,
    dog_jumping: 1,
    monkeys: 0
};

/// The config-side knob values (the engine-effective row the recording
/// writer stores): the defaults until a cfg parse / the parm-pass latch
/// writes. Read by value -- a shared reference into a mutable static is
/// never taken.
pub(crate) fn cfg_knobs() -> MbfKnobs { unsafe { std::ptr::addr_of!(CFG_KNOBS).read() } }

//* The single store-writer every mutation funnels through (the parm-pass
//* latch, the g_game writer-source pin, and the tests).
pub(crate) fn write_cfg_knobs(knobs: MbfKnobs) { unsafe { std::ptr::addr_of_mut!(CFG_KNOBS).write(knobs); } }

/// Write the named cfg option (the m_misc.c defaults-table row `key`)
/// to `value` -- the writer a real .cfg parse (or a future console)
/// binds to, keyed by the EXACT reference names (case-insensitive, the
/// same `strcasecmp` contract every parm scan here uses). Unknown keys
/// answer `false` for the caller to report; the knobs clamp by wire
/// width only (the reference stores raw ints -- the demo writer masks
/// to the on-the-wire byte pair, mbf g_game.c:2075-2114).
pub fn set_config_option(key: *const c_char, value: c_int) -> bool
{
    let mut knobs = cfg_knobs();
    let matched =
    {
        if strcasecmp(key, c"monster_infighting".as_ptr()) == 0
        {
            knobs.monster_infighting = value as u8;
            true
        }
        else if strcasecmp(key, c"player_helpers".as_ptr()) == 0
        {
            knobs.dogs = value as u8;
            true
        }
        else if strcasecmp(key, c"friend_distance".as_ptr()) == 0
        {
            knobs.distfriend = value as u16;
            true
        }
        else if strcasecmp(key, c"monster_backing".as_ptr()) == 0
        {
            knobs.monster_backing = value as u8;
            true
        }
        else if strcasecmp(key, c"monster_avoid_hazards".as_ptr()) == 0
        {
            knobs.monster_avoid_hazards = value as u8;
            true
        }
        else if strcasecmp(key, c"monster_friction".as_ptr()) == 0
        {
            knobs.monster_friction = value as u8;
            true
        }
        else if strcasecmp(key, c"help_friends".as_ptr()) == 0
        {
            knobs.help_friends = value as u8;
            true
        }
        else if strcasecmp(key, c"dog_jumping".as_ptr()) == 0
        {
            knobs.dog_jumping = value as u8;
            true
        }
        else if strcasecmp(key, c"monkeys".as_ptr()) == 0
        {
            knobs.monkeys = value as u8;
            true
        }
        else { false }
    };
    if matched
    {
        write_cfg_knobs(knobs);
    }
    matched
}

/// `G_GetHelpers` (mbf g_game.c:1817-1826): the `-dog`/`-dogs` argv
/// overlay for the helper count -- a parm WITH a value takes the value,
/// a BARE parm means 1, no parm means the cfg value (`default_dogs`).
fn get_helpers() -> c_int { get_helpers_with_fallback(cfg_knobs().dogs as c_int) }

/// The parameterized core of [`get_helpers`]: the no-parm fallback is
/// the caller's store value. DISCLOSED DEVIATION (the C1 review's
/// finding): dsda's mbf21 path has NO `G_GetHelpers` at all --
/// `dogs = netgame ? 0 : options->player_helpers` reads the store
/// directly (dsda g_game.c:2785); `G_GetHelpers` is MBF's argv reader
/// (mbf g_game.c:1817-1823). Our overlay of `-dog`/`-dogs` onto the
/// MBF21 store is therefore an MBF-parity shape, not dsda-mbf21
/// parity: an mbf21 recording made with `-dogs N` carries N where dsda
/// would carry the store value (recorded in the module doc's deviation
/// list).
fn get_helpers_with_fallback(fallback: c_int) -> c_int
{
    let mut j = crate::doom::m_argv::lookup::check_parm(c"-dog".as_ptr());
    if j == 0 { j = crate::doom::m_argv::lookup::check_parm(c"-dogs".as_ptr()); }
    if j > 0
    {
        // The reference's `j+1 < myargc` window: a value must exist.
        if j + 1 < unsafe { crate::doom::m_argv::myargc }
        {
            // SAFETY: myargv points at myargc NUL-terminated strings (the
            // m_argv contract); `j + 1 < myargc` pins the index.
            let value = unsafe { *crate::doom::m_argv::myargv.add((j + 1) as usize) };
            unsafe { libc::atoi(value as *const c_char) }
        }
        else { 1 }
    }
    else { fallback }
}

/// The parm-pass latch (F3-B item 7): install the cfg/argv option values
/// as the engine-effective row, at the boom d_main.c:1632-1636 position
/// -- inside boot's `-record` arm, BEFORE `G_RecordDemo` copies the row
/// into the demo latch and the recorded header. The one argv overlay the
/// reference applies here is the helper count (`dogs = netgame ? 0 :
/// G_GetHelpers()`, mbf g_game.c:1847); `netgame` is read by the boot
/// caller and passed in -- compat stays engine-state-free.
///
/// # Boot-order contract (the M3-T6 caveat, closed)
///
/// The parm pass runs before boot's `G_InitNew`, so a recording
/// session's map-setup RNG draws and AI walks run the SAME knob values
/// the recorded header carries and the playback session reconstructs
/// from it. Nothing after boot may write the row: a mid-session knob
/// change is a determinism hazard, exactly like a mid-game asset swap.
pub fn init_from_cfg_and_argv(netgame: bool)
{
    let mut knobs = cfg_knobs();
    knobs.dogs = if netgame { 0 } else { get_helpers() } as u8;
    write_cfg_knobs(knobs);
    // The MBF21 session row takes the SAME argv overlay at its own
    // store: dsda's G_ReloadDefaults derives dogs once per tier-selected
    // store (`dogs = netgame ? 0 : options->player_helpers`,
    // dsda g_game.c:2792), and the fallback is the store value the lump
    // rows (or the seed) carry.
    let mut state = mbf21_cfg_state();
    state.knobs.dogs = if netgame
    {
        0
    }
    else
    {
        get_helpers_with_fallback(state.knobs.dogs as c_int)
    } as u8;
    write_mbf21_cfg(state);
}

//* --- The MBF21 session row + the OPTIONS lump (F3-C C1) ------------------

//* The MBF21 cfg store: the dsda `default_latest_options` row
//* (`dsda/options.c:105-151`), the seed an mbf21 recording session
//* runs -- the knob set with `help_friends` 0 (MBF's own m_misc table
//* carries 1; the mbf21 "MBF21 Defaults" row, options.md:44-86, carries
//* 0) and the comp row with the five flipped flags (comp_pursuit 12,
//* comp_zombie 15, comp_ledgeblock 28, comp_friendlyspawn 29,
//* comp_reservedlineflag 31). The deoptionalized flags (comp_moveblock
//* 19, comp_sound 21, comp_666 22, comp_maskedanim 24, comp_ouchface
//* 25, comp_maxhealth 26, comp_translucency 27) sit at 0 by
//* construction. Read by the g_game MBF21 recording writer; the demo
//* latch (compat::demo) stays demo-scoped and always wins at demo
//* load -- the two stores never mix.
static mut MBF21_CFG: MbfDemoState = MbfDemoState
{
    knobs: MbfKnobs
    {
        monster_infighting: 1,
        dogs: 0,
        distfriend: 128,
        monster_backing: 0,
        monster_avoid_hazards: 1,
        monster_friction: 1,
        help_friends: 0,
        dog_jumping: 1,
        monkeys: 0
    },
    comp:
    {
        let mut comp = [0u8; 32];
        comp[12] = 1; // comp_pursuit (the mbf21 default flip, developer_spec.md:512-513)
        comp[15] = 1; // comp_zombie
        comp[28] = 1; // comp_ledgeblock
        comp[29] = 1; // comp_friendlyspawn
        comp[31] = 1; // comp_reservedlineflag
        comp
    }
};

/// The MBF21 session row (the engine-effective values the 221 recording
/// writer stores): the `default_latest_options` seed overlaid by any
/// OPTIONS-lump rows parsed at boot. Read by value -- a shared
/// reference into a mutable static is never taken.
pub fn mbf21_cfg_state() -> MbfDemoState { unsafe { std::ptr::addr_of!(MBF21_CFG).read() } }

//* The single store-writer every MBF21-row mutation funnels through
//* (the argv overlay and the tests).
pub(crate) fn write_mbf21_cfg(state: MbfDemoState) { unsafe { std::ptr::addr_of_mut!(MBF21_CFG).write(state); } }

//* One row of the OPTIONS-lump key table: the exact reference name, the
//* apply target, and the BETWEEN(min, max) clamp
//* (`dsda/options.c:154-201`, the option_list rows). `Target::Knob`
//* carries the MbfKnobs field slot, `Target::Comp` the comp[32] index;
//* `Target::None` marks the keys the reference recognizes but this tree
//* leaves at their engine-effective constants (`weapon_recoil`,
//* `monsters_remember` -- no port at any tier, the M3-T6 adjudication).
#[derive(Clone, Copy)]
enum Target
{
    Knob(u8),
    Comp(usize),
    None,
}

const OPTION_LIST: [(&str, Target, c_int, c_int); 37] =
[
    ("weapon_recoil", Target::None, 0, 1),
    ("monsters_remember", Target::None, 0, 1),
    ("monster_infighting", Target::Knob(0), 0, 1),
    ("monster_backing", Target::Knob(1), 0, 1),
    ("monster_avoid_hazards", Target::Knob(2), 0, 1),
    ("monkeys", Target::Knob(3), 0, 1),
    ("monster_friction", Target::Knob(4), 0, 1),
    ("help_friends", Target::Knob(5), 0, 1),
    ("player_helpers", Target::Knob(6), 0, 3),
    ("friend_distance", Target::Knob(7), 0, 999),
    ("dog_jumping", Target::Knob(8), 0, 1),
    ("comp_telefrag", Target::Comp(0), 0, 1),
    ("comp_dropoff", Target::Comp(1), 0, 1),
    ("comp_vile", Target::Comp(2), 0, 1),
    ("comp_pain", Target::Comp(3), 0, 1),
    ("comp_skull", Target::Comp(4), 0, 1),
    ("comp_blazing", Target::Comp(5), 0, 1),
    ("comp_doorlight", Target::Comp(6), 0, 1),
    ("comp_model", Target::Comp(7), 0, 1),
    ("comp_god", Target::Comp(8), 0, 1),
    ("comp_falloff", Target::Comp(9), 0, 1),
    ("comp_floors", Target::Comp(10), 0, 1),
    ("comp_skymap", Target::Comp(11), 0, 1),
    ("comp_pursuit", Target::Comp(12), 0, 1),
    ("comp_doorstuck", Target::Comp(13), 0, 1),
    ("comp_staylift", Target::Comp(14), 0, 1),
    ("comp_zombie", Target::Comp(15), 0, 1),
    ("comp_stairs", Target::Comp(16), 0, 1),
    ("comp_infcheat", Target::Comp(17), 0, 1),
    ("comp_zerotags", Target::Comp(18), 0, 1),
    ("comp_respawn", Target::Comp(20), 0, 1),
    ("comp_respawnfix", Target::Comp(20), 0, 1),
    ("comp_soul", Target::Comp(23), 0, 1),
    ("comp_ledgeblock", Target::Comp(28), 0, 1),
    ("comp_friendlyspawn", Target::Comp(29), 0, 1),
    ("comp_voodooscroller", Target::Comp(30), 0, 1),
    ("comp_reservedlineflag", Target::Comp(31), 0, 1),
];

/// What one [`parse_options_lump`] pass recognized.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct OptionsLumpScan
{
    /// Rows matching a key in the table (applied or engine-constant).
    pub applied: usize,
    /// Lines skipped for having no `key value` pair (comments,
    /// garbage, the dsda-only `mapcolor_*` config rows -- absent from
    /// mbf21/docs/options.md's key set).
    pub skipped: usize,
}

/// `BETWEEN(min, max, value)` (dsda options.c:292): the lump value
/// clamp. `min`/`max` come from the table row.
fn between(min: c_int, max: c_int, value: c_int) -> c_int
{
    if value < min { min }
    else if value > max { max }
    else { value }
}

/// Apply one recognized row to the [`MBF21_CFG`] store.
fn apply_option_row(target: Target, value: c_int)
{
    let mut state = mbf21_cfg_state();
    match target
    {
        Target::Knob(slot) =>
        {
            // The MbfKnobs field slots, in OPTION_LIST's declaration
            // order (see the Knob(..) rows above).
            match slot
            {
                0 => state.knobs.monster_infighting = value as u8,
                1 => state.knobs.monster_backing = value as u8,
                2 => state.knobs.monster_avoid_hazards = value as u8,
                3 => state.knobs.monkeys = value as u8,
                4 => state.knobs.monster_friction = value as u8,
                5 => state.knobs.help_friends = value as u8,
                6 => state.knobs.dogs = value as u8,
                7 => state.knobs.distfriend = value as u16,
                _ => state.knobs.dog_jumping = value as u8,
            }
        }
        Target::Comp(index) => { state.comp[index] = value as u8; }
        Target::None => { return; }
    }
    write_mbf21_cfg(state);
}

/// Parse the OPTIONS lump (`dsda_ParseOptionsLump`, `dsda
/// options.c:263-301`; the lump semantics are
/// `mbf21/docs/options.md`): line-oriented `key value` rows from `data`,
/// `#`-prefixed comment lines skipped, values clamped to the table row's
/// min/max, unknown keys skipped, the scan stopping at a NUL byte
/// (`dsda_ReadOption`'s while condition, `:251`). Recognized rows write
/// straight into the [`MBF21_CFG`] session store -- the boot caller runs
/// this once, before the `-record` arm's argv overlay and
/// `G_RecordDemo`'s store read. WAD-input reachable: never panics, never
/// aborts -- malformed lines count as skipped.
///
/// Line fidelity: `dsda_ReadOption` copies at most 79 chars per line
/// (`OPTIONS_LINE_LENGTH` 80) stopping at `\n`, so a longer line SPLITS
/// and its tail parses as its own (garbage) line -- reproduced with the
/// same window. `sscanf("%79s %d")` accepts a signed decimal integer
/// after the key; anything else is `count != 2` -> skip.
pub fn parse_options_lump(data: &[u8]) -> OptionsLumpScan
{
    let mut scan = OptionsLumpScan::default();
    // The dsda_ReadOption walk: stop at the first NUL byte, hand out at
    // most 79 chars up to (and including) each newline.
    let data = match data.iter().position(|b| *b == 0)
    {
        Some(nul) => &data[..nul],
        None => data,
    };
    let mut rest = data;
    while !rest.is_empty()
    {
        let window_len = rest.
            iter().
            take(79).
            position(|b| *b == b'\n').
            unwrap_or(rest.len().min(79));
        let line = &rest[..window_len];
        rest = &rest[window_len..];
        if let Some(after_nl) = rest.first()
        {
            if *after_nl == b'\n' { rest = &rest[1..]; }
        }
        parse_options_line(line, &mut scan);
    }
    scan
}

/// `sscanf("%d")` over one whitespace token: optional sign, then a
/// DECIMAL DIGIT PREFIX -- the scan ends at the first non-digit and
/// accepts trailing garbage, exactly like the reference's
/// `sscanf(..., "%79s %d", ...)` value half (`dsda options.c:276-298`;
/// the review's finding: `str::parse` would reject `2abc` where the
/// reference scans 2). Overflow clamps at the `c_int` bounds where C
/// is UB, deterministic. `None` when the token has no digit run (the
/// scan's `count != 2` skip).
fn sscanf_percent_d(token: &str) -> Option<c_int>
{
    let bytes = token.as_bytes();
    let digits_start = usize::from(matches!(bytes.first(), Some(b'+') | Some(b'-')));
    let negative = bytes.first() == Some(&b'-');

    if digits_start >= bytes.len() || !bytes[digits_start].is_ascii_digit()
    {
        return None;
    }

    let mut acc: i64 = 0;
    let mut i = digits_start;
    while i < bytes.len() && bytes[i].is_ascii_digit()
    {
        acc = acc.saturating_mul(10).saturating_add(i64::from(bytes[i] - b'0'));
        i += 1;
    }

    let signed = if negative { -acc } else { acc };
    Some(signed.clamp(c_int::MIN as i64, c_int::MAX as i64) as c_int)
}

/// Decode one OPTIONS line into `scan` (the sscanf half of
/// `dsda_ParseOptionsLump`, `dsda options.c:276-298`).
fn parse_options_line(line: &[u8], scan: &mut OptionsLumpScan)
{
    let text = String::from_utf8_lossy(line);
    let trimmed = text.trim_start();
    if trimmed.is_empty() || trimmed.starts_with('#')
    {
        scan.skipped += 1;
        return;
    }
    let mut parts = trimmed.split_whitespace();
    let key = match parts.next()
    {
        Some(k) => k,
        None =>
        {
            scan.skipped += 1;
            return;
        }
    };
    let value = match parts.next().and_then(sscanf_percent_d)
    {
        Some(v) => v,
        None =>
        {
            scan.skipped += 1;
            return;
        }
    };
    for (name, target, min, max) in OPTION_LIST
    {
        // dsda compares with strncmp (options.c:284): CASE-SENSITIVE,
        // byte-exact -- a non-canonical-case key is an unknown-key skip
        // there, and here too (the review's finding: the landed
        // case-insensitive match was a misattributed strcasecmp).
        if key == name
        {
            scan.applied += 1;
            apply_option_row(target, between(min, max, value));
            return;
        }
    }
    scan.skipped += 1;
}

#[cfg(test)]
mod tests
{
    use std::ffi::{c_char, c_int, CString};

    use super::super::demo::{MbfDemoState, MbfKnobs};
    use super::{
        cfg_knobs, get_helpers, init_from_cfg_and_argv, mbf21_cfg_state, parse_options_lump,
        set_config_option, write_cfg_knobs, write_mbf21_cfg,
    };
    use crate::doom::m_argv::{myargc, myargv};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The compiled-in row IS the m_misc.c defaults table (every row
    /// verified against `reference/mbf/src/m_misc.c`); a fresh process
    /// answers it with no writer having run. Note the deliberate
    /// difference from `MbfKnobs::default()` (the neutral demo-latch
    /// forcing): the cfg row carries MBF's defaults -- distfriend 128,
    /// the helper-side knobs 1 -- and that difference is the layering.
    #[test]
    fn compiled_in_row_is_the_m_misc_defaults_table()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            cfg_knobs(),
            MbfKnobs
            {
                monster_infighting: 1,
                dogs: 0,
                distfriend: 128,
                monster_backing: 0,
                monster_avoid_hazards: 1,
                monster_friction: 1,
                help_friends: 1,
                dog_jumping: 1,
                monkeys: 0
            }
        );
    }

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

    //* Snapshots/restores the cfg row around one argv-shaped drive; the
    //* row + argv are process-global, so every test runs under the
    //* shared engine-statics lock and restores everything it touches.
    fn with_row_and_argv(args: &[&str], run: impl FnOnce())
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_row = cfg_knobs();
        let old_argv = unsafe { install_argv(args) };
        run();
        unsafe { restore_argv(old_argv) };
        write_cfg_knobs(saved_row);
    }

    /// The cfg writer keys by the EXACT m_misc.c names, case-insensitive,
    /// writing the named knob and nothing else; an unknown key answers
    /// false and writes nothing.
    #[test]
    fn set_config_option_keys_by_the_reference_names()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_row = cfg_knobs();

        assert!(set_config_option(c"MONSTER_INFIGHTING".as_ptr(), 0));
        assert_eq!(cfg_knobs().monster_infighting, 0);
        assert!(set_config_option(c"player_helpers".as_ptr(), 3));
        assert_eq!(cfg_knobs().dogs, 3);
        assert!(set_config_option(c"Friend_Distance".as_ptr(), 200));
        assert_eq!(cfg_knobs().distfriend, 200);
        assert!(set_config_option(c"monster_backing".as_ptr(), 1));
        assert_eq!(cfg_knobs().monster_backing, 1);
        assert!(set_config_option(c"monster_avoid_hazards".as_ptr(), 0));
        assert_eq!(cfg_knobs().monster_avoid_hazards, 0);
        assert!(set_config_option(c"monster_friction".as_ptr(), 0));
        assert_eq!(cfg_knobs().monster_friction, 0);
        assert!(set_config_option(c"help_friends".as_ptr(), 0));
        assert_eq!(cfg_knobs().help_friends, 0);
        assert!(set_config_option(c"dog_jumping".as_ptr(), 0));
        assert_eq!(cfg_knobs().dog_jumping, 0);
        assert!(set_config_option(c"monkeys".as_ptr(), 1));
        assert_eq!(cfg_knobs().monkeys, 1);

        // An unknown key: false, and no knob moved. (The two probes are
        // Boom-prefix options on purpose: they have NO cfg knob in this
        // tree -- `set_config_option` must not grow one silently.)
        assert!(!set_config_option(c"variable_friction".as_ptr(), 1));
        assert!(!set_config_option(c"demo_insurance".as_ptr(), 2));
        assert_eq!(
            cfg_knobs(),
            MbfKnobs
            {
                monster_infighting: 0,
                dogs: 3,
                distfriend: 200,
                monster_backing: 1,
                monster_avoid_hazards: 0,
                monster_friction: 0,
                help_friends: 0,
                dog_jumping: 0,
                monkeys: 1
            }
        );

        write_cfg_knobs(saved_row);
    }

    /// `G_GetHelpers`' argv overlay (mbf g_game.c:1817-1826), applied by
    /// the parm-pass latch: `-dogs 2` takes 2, a BARE `-dogs` means 1,
    /// `-dog` is the first-scanned alias, no parm keeps the cfg value
    /// (0). The netgame clamp (`dogs = netgame ? 0 : G_GetHelpers()`,
    /// mbf g_game.c:1847) wins over every argv shape, and every other
    /// knob survives the overlay untouched.
    #[test]
    fn parm_pass_applies_the_helpers_overlay()
    {
        with_row_and_argv(
            &["room"],
            ||
            {
                super::init_from_cfg_and_argv(false);
                assert_eq!(cfg_knobs().dogs, 0, "no parm keeps the cfg value");
            }
        );

        with_row_and_argv(
            &["room", "-dogs", "2"],
            ||
            {
                super::init_from_cfg_and_argv(false);
                assert_eq!(cfg_knobs().dogs, 2, "-dogs 2 takes the value");
                super::init_from_cfg_and_argv(true);
                assert_eq!(cfg_knobs().dogs, 0, "the netgame clamp wins");
            }
        );

        with_row_and_argv(
            &["room", "-dogs"],
            ||
            {
                super::init_from_cfg_and_argv(false);
                assert_eq!(cfg_knobs().dogs, 1, "a bare -dogs means 1");
            }
        );

        with_row_and_argv(
            &["room", "-dog", "3"],
            ||
            {
                super::init_from_cfg_and_argv(false);
                assert_eq!(cfg_knobs().dogs, 3, "-dog is the first-scanned alias");
            }
        );

        // The cfg writer feeds the overlay's fallback: a parsed value
        // (not a parm) is what "no parm" answers.
        with_row_and_argv(
            &["room"],
            ||
            {
                assert!(set_config_option(c"player_helpers".as_ptr(), 2));
                super::init_from_cfg_and_argv(false);
                assert_eq!(cfg_knobs().dogs, 2, "the cfg value stands without a parm");
            }
        );

        // Every knob except `dogs` survives the overlay untouched.
        with_row_and_argv(
            &["room", "-dogs", "2"],
            ||
            {
                let before = cfg_knobs();
                super::init_from_cfg_and_argv(false);
                let after = cfg_knobs();
                assert_eq!(after.monster_infighting, before.monster_infighting);
                assert_eq!(after.distfriend, before.distfriend);
                assert_eq!(after.monster_backing, before.monster_backing);
                assert_eq!(after.monster_avoid_hazards, before.monster_avoid_hazards);
                assert_eq!(after.monster_friction, before.monster_friction);
                assert_eq!(after.help_friends, before.help_friends);
                assert_eq!(after.dog_jumping, before.dog_jumping);
                assert_eq!(after.monkeys, before.monkeys);
            }
        );
    }

    /// `get_helpers` on an empty argv answers the cfg value without
    /// dereferencing the null myargv (the m_argv contract allows it).
    #[test]
    fn helpers_overlay_survives_an_empty_command_line()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_row = cfg_knobs();
        let (saved_argc, saved_argv) = unsafe { (myargc, myargv) };
        unsafe
        {
            myargc = 0;
            myargv = std::ptr::null_mut();
        }
        let expected = cfg_knobs().dogs as c_int;
        assert_eq!(get_helpers(), expected);
        unsafe
        {
            myargc = saved_argc;
            myargv = saved_argv;
        }
        write_cfg_knobs(saved_row);
    }

    //* --- The MBF21 session row + the OPTIONS lump (F3-C C1) --------------

    /// The compiled-in MBF21 row IS the dsda `default_latest_options`
    /// table (`dsda/options.c:105-151`; the mbf21 "MBF21 Defaults",
    /// options.md:44-86): the knob set with `help_friends` 0 (the
    /// deliberate difference from the MBF cfg row's 1) and the comp row
    /// with exactly the five flipped flags -- pursuit 12, zombie 15,
    /// ledgeblock 28, friendlyspawn 29, reservedlineflag 31 -- the
    /// deoptionalized indexes (19, 21, 22, 24..27) sitting at 0 by
    /// construction.
    #[test]
    fn mbf21_cfg_row_is_the_default_latest_options_table()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = mbf21_cfg_state();
        let expected = MbfDemoState
        {
            knobs: MbfKnobs
            {
                monster_infighting: 1,
                dogs: 0,
                distfriend: 128,
                monster_backing: 0,
                monster_avoid_hazards: 1,
                monster_friction: 1,
                help_friends: 0,
                dog_jumping: 1,
                monkeys: 0
            },
            comp:
            {
                let mut comp = [0u8; 32];
                comp[12] = 1;
                comp[15] = 1;
                comp[28] = 1;
                comp[29] = 1;
                comp[31] = 1;
                comp
            }
        };
        assert_eq!(mbf21_cfg_state(), expected, "a fresh process answers the seed row");
        write_mbf21_cfg(saved);
    }

    /// The lump decode writes recognized rows into the MBF21 store with
    /// the reference's clamps and aliases (`dsda/options.c:276-298`):
    /// knob rows land in the knobs, comp rows at their comp[32] indexes,
    /// `comp_respawnfix` is the `comp_respawn` alias (options.c:189),
    /// values clamp to the row's BETWEEN window (`player_helpers` 0..3,
    /// `friend_distance` 0..999), unknown keys and comment lines are
    /// skipped, and the engine-constant keys (`weapon_recoil`,
    /// `monsters_remember`) are recognized but leave the store alone.
    #[test]
    fn parse_options_lump_writes_the_mbf21_store()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = mbf21_cfg_state();

        let lump = b"\
# a comment line
monster_infighting 0
player_helpers 5
friend_distance 2000
dog_jumping 0
comp_pursuit 0
comp_respawnfix 1
comp_ledgeblock 0
comp_reservedlineflag 0
weapon_recoil 1
totally_unknown_key 7
monkeys
";
        let scan = parse_options_lump(lump);
        let state = mbf21_cfg_state();
        assert_eq!(scan.applied, 9, "the nine recognized rows");
        assert_eq!(scan.skipped, 3, "the comment, the unknown key, the valueless line");
        assert_eq!(state.knobs.monster_infighting, 0);
        assert_eq!(state.knobs.dogs, 3, "player_helpers clamps to the 0..3 window");
        assert_eq!(state.knobs.distfriend, 999, "friend_distance clamps to the 0..999 window");
        assert_eq!(state.knobs.dog_jumping, 0);
        assert_eq!(state.knobs.monkeys, 0, "the seed value stands: a valueless line is skipped");
        assert_eq!(state.comp[12], 0, "comp_pursuit 0 unsets the mbf21 default");
        assert_eq!(state.comp[20], 1, "comp_respawnfix is the comp_respawn alias");
        assert_eq!(state.comp[28], 0);
        assert_eq!(state.comp[31], 0);

        write_mbf21_cfg(saved);
    }

    /// The reference line-windowing: `dsda_ReadOption` copies at most 79
    /// chars per line stopping at `\n`, so an 80+ char line SPLITS and
    /// the tail parses (as garbage) on its own; a NUL byte in the lump
    /// ENDS the whole scan (`dsda_ReadOption`'s while condition). The
    /// key match is the reference's strncmp: CASE-SENSITIVE, byte-exact
    /// (a non-canonical-case row is an unknown-key skip, options.c:284),
    /// and the value is the `%d` digit-prefix scan (trailing garbage
    /// parses; the leading digit run wins).
    #[test]
    fn parse_options_lump_line_windowing_and_nul_stop()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = mbf21_cfg_state();

        // CRLF tolerance (the \r rides the value token's whitespace
        // trim) on the canonical-case key.
        let scan = parse_options_lump(b"comp_ledgeblock 0\r\n");
        assert_eq!(scan.applied, 1);
        assert_eq!(mbf21_cfg_state().comp[28], 0);

        // The case-SENSITIVE key match: non-canonical case is the
        // unknown-key skip, exactly like dsda's strncmp.
        let scan = parse_options_lump(b"COMP_LEDGEBLOCK 0\r\n");
        assert_eq!(scan.applied, 0, "strncmp is case-sensitive: the row skips");
        assert_eq!(scan.skipped, 1);

        // The %d digit-prefix scan: `1abc` scans as 1 (windowed to the
        // row's 0..1 range), where a whole-token parse would skip.
        let scan = parse_options_lump(b"comp_staylift 1abc\n");
        assert_eq!(scan.applied, 1);
        assert_eq!(mbf21_cfg_state().comp[14], 1);

        // A NUL byte stops the scan: the row after it never applies.
        let scan = parse_options_lump(b"comp_staylift 1\0comp_zerotags 1\n");
        assert_eq!(scan.applied, 1);
        assert_eq!(mbf21_cfg_state().comp[14], 1);
        assert_eq!(mbf21_cfg_state().comp[18], 0, "the row behind the NUL never applies");

        // An overlong line splits at the 79-char window
        // (`dsda_ReadOption`): the first window carries the whole
        // `key value` pair (the zero run parses as 0, exactly like the
        // reference sscanf), the 21-zero tail cannot form a pair and
        // skips.
        let long_line = format!("comp_stairs {}", "0".repeat(100));
        let scan = parse_options_lump(long_line.as_bytes());
        assert_eq!(scan.applied, 1, "the first 79-char window carries the row");
        assert_eq!(mbf21_cfg_state().comp[16], 0);
        assert_eq!(scan.skipped, 1, "the tail line has no value");

        write_mbf21_cfg(saved);
    }

    /// The parm-pass argv overlay reaches the MBF21 row too: `-dogs 2`
    /// writes the mbf21 store's dogs (the G_ReloadDefaults derivation,
    /// dsda g_game.c:2792), the netgame clamp wins over argv, and a lump
    /// `player_helpers` value is the no-parm fallback. Leave-no-trace on
    /// both stores.
    #[test]
    fn parm_pass_overlays_the_mbf21_row()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_mbf21 = mbf21_cfg_state();
        let saved_row = cfg_knobs();
        let old_argv = unsafe { install_argv(&["room", "-dogs", "2"]) };
        init_from_cfg_and_argv(false);
        unsafe { restore_argv(old_argv) };
        assert_eq!(mbf21_cfg_state().knobs.dogs, 2, "-dogs 2 reaches the mbf21 store");

        let old_argv = unsafe { install_argv(&["room"]) };
        init_from_cfg_and_argv(true);
        unsafe { restore_argv(old_argv) };
        assert_eq!(mbf21_cfg_state().knobs.dogs, 0, "the netgame clamp wins");

        // The lump value is the no-parm fallback.
        parse_options_lump(b"player_helpers 3\n");
        let old_argv = unsafe { install_argv(&["room"]) };
        init_from_cfg_and_argv(false);
        unsafe { restore_argv(old_argv) };
        assert_eq!(mbf21_cfg_state().knobs.dogs, 3, "the lump row is the no-parm fallback");

        write_mbf21_cfg(saved_mbf21);
        write_cfg_knobs(saved_row);
    }
}
