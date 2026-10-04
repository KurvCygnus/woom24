//! The MBF cfg-option surface (F3-B item 7): the config-side values of
//! the v203 AI knobs -- the `default_*` variables of `reference/mbf/src`
//! m_misc.c -- plus the parm-pass latch that installs them and the one
//! argv overlay the reference reads.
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

use std::ffi::{c_char, c_int};

use super::demo::MbfKnobs;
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
    monkeys: 0,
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
fn get_helpers() -> c_int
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
    else { cfg_knobs().dogs as c_int }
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
}

#[cfg(test)]
mod tests
{
    use std::ffi::{c_char, c_int, CString};

    use super::super::demo::MbfKnobs;
    use super::{cfg_knobs, get_helpers, set_config_option, write_cfg_knobs};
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
}
