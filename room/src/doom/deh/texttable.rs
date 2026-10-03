//! The runtime string table behind every `deh_string()` / `DEH_String()`
//! seam in the tree: patches install replacements keyed by the built-in
//! English literal (the exact bytes the call sites pass today), and the
//! seams consult this table on every read. Without a table -- the default,
//! i.e. every path a `-deh`-free boot can reach -- the lookup is the
//! identity and the argument pointer comes back untouched, which is
//! byte-identical to the former identity stubs and keeps the demo goldens
//! unmoved.
//!
//! ## Lookup structure (disclosed)
//!
//! Content-keyed, exact match: the incoming pointer's NUL-terminated bytes
//! are hashed against a [`HashMap`] whose keys are the built-in literals'
//! bytes. This mirrors the reference seam one-for-one -- woof
//! `deh_strings.c` keeps `from_text`/`to_text` pairs in an FNV-hashed open
//! table, `DEH_String` compares the incoming string with `strcmp` and
//! returns the stored `to_text` on an exact hit (`SubstitutionForString`,
//! `deh_strings.c:47-72`), `DEH_AddStringReplacement` inserts or overwrites
//! (`:148-183`), and an uninitialized table returns the argument
//! (`:84-99`). The F3-A applier (T4) is the only writer: it resolves
//! `DehMutation::Text` runs and `[STRINGS]` mnemonics down to the exact
//! call-site literals and feeds [`install`]; the per-read cost outside
//! patched boots is one mutex lock plus a length check.
//!
//! ## Pointer lifetime
//!
//! A returned replacement pointer addresses a `CString` owned by the table
//! and stays valid for the process lifetime in engine paths, PROVIDED
//! installs stay boot-time: entries are only ever inserted or overwritten,
//! never removed -- but an OVERWRITE drops the old `CString` (the
//! reference has the identical hazard, woof `deh_strings.c:170` frees the
//! superseded `to_text`), so pointers handed out before that overwrite
//! dangle. The `-deh` loader applies patches strictly during boot, before
//! any long-lived pointer is returned, so the engine never hits the
//! hazard. [`clear`] (which frees them) exists for test isolation and is
//! never called by the engine.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Map key: one built-in literal's exact bytes (NUL excluded). The
/// `Borrow<[u8]>` indirection lets the lookup probe with the borrowed
/// C-string bytes instead of allocating a key per read.
#[derive(PartialEq, Eq, Hash)]
struct Literal(Vec<u8>);

impl Borrow<[u8]> for Literal
{
    fn borrow(&self) -> &[u8] { &self.0 }
}

/// The replacement set: built-in literal -> NUL-terminated replacement.
type Overrides = HashMap<Literal, CString>;

/// `None` until the first override is installed: the no-table identity
/// state every `-deh`-free boot stays in. The lock is uncontended in
/// practice (patches install during boot; reads happen on the game thread).
static TABLE: Mutex<Option<Overrides>> = Mutex::new(None);

/// Installs (or overwrites) the replacement for one built-in literal.
/// `key` must be the exact bytes a call site passes today; a later install
/// for the same key wins, matching `DEH_AddStringReplacement`'s
/// overwrite arm. Both sides are truncated at the first NUL byte, because
/// a C-string read could never see past one (this also makes a hostile
/// patch's interior NULs inert rather than a `CString` error).
pub(crate) fn install(key: &[u8], replacement: &[u8])
{
    let key         = truncate_at_nul(key);
    let replacement = truncate_at_nul(replacement);

    locked().get_or_insert_with(HashMap::new).insert(Literal(key.to_vec()), c_string(replacement));
}

/// The read seam behind the tree's identity stubs. No table / no entry
/// returns the argument unchanged; an exact hit returns the installed
/// replacement. Null always passes through without dereferencing.
///
/// # Safety
///
/// `s` must be null or point to a readable, NUL-terminated C string that
/// stays valid for the call (the same contract the C `DEH_String` puts on
/// its callers). The returned pointer is `s` itself, or a table-owned
/// string valid for the process lifetime (see the module docs).
pub(crate) unsafe fn lookup(s: *const c_char) -> *const c_char
{
    if s.is_null() { return s; }

    let guard = locked();
    let Some(table) = guard.as_ref() else { return s };

    // SAFETY: the caller's contract guarantees `s` is non-null (checked
    // above) and a readable, NUL-terminated C string.
    let key = unsafe { CStr::from_ptr(s) }.to_bytes();
    match table.get(key)
    {
        Some(replacement) => replacement.as_ptr().cast(),
        None => s
    }
}

/// Drops every installed override. Test isolation only: engine paths must
/// never call it, because previously returned replacement pointers die
/// with the table (the module docs pin the lifetime contract).
#[cfg(test)]
pub(crate) fn clear()
{
    *locked() = None;
}

/// Locks the table, absorbing a poison guard: a panic in some other thread
/// while the lock was held must not escalate into a panic on every later
/// string read. The map is left whatever state it reached, which is at
/// worst a missing or stale override -- never a crash.
fn locked() -> MutexGuard<'static, Option<Overrides>>
{
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The C view of a byte run: everything before the first NUL.
fn truncate_at_nul(bytes: &[u8]) -> &[u8]
{
    match bytes.iter().position(|&b| b == 0)
    {
        Some(end) => &bytes[..end],
        None => bytes
    }
}

/// Builds the stored replacement. The input carries no interior NUL after
/// [`truncate_at_nul`], so `CString::new` cannot fail; the fallback keeps
/// the invariant violation non-panicking all the same.
fn c_string(bytes: &[u8]) -> CString
{
    CString::new(bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests
{
    use std::ffi::CStr;

    use super::{clear, install, lookup};

    /// The table is process-global, and the CI gate runs the suite serially
    /// (`RUST_TEST_THREADS=1`): each test takes a guard that clears every
    /// override on exit, so nothing leaks into a later test even through a
    /// failing assertion's unwind.
    struct Guard;

    impl Drop for Guard
    {
        fn drop(&mut self) { clear(); }
    }

    fn guard() -> Guard { Guard }

    #[test]
    fn no_table_is_identity()
    {
        let _guard = guard();

        let literal = c"game saved.";
        let out = unsafe { lookup(literal.as_ptr()) };
        assert_eq!(out, literal.as_ptr());
    }

    #[test]
    fn null_pointer_passes_through_without_a_table()
    {
        let _guard = guard();

        let out = unsafe { lookup(std::ptr::null()) };
        assert!(out.is_null());
    }

    #[test]
    fn override_roundtrip()
    {
        let _guard = guard();

        install(b"Zombie", b"Shambler");
        let out = unsafe { lookup(c"Zombie".as_ptr()) };
        assert_ne!(out, c"Zombie".as_ptr());
        assert_eq!(unsafe { CStr::from_ptr(out) }.to_bytes(), b"Shambler");
    }

    #[test]
    fn reinstall_overwrites_the_replacement()
    {
        let _guard = guard();

        install(b"Zombie", b"Shambler");
        install(b"Zombie", b"Radiated soldier");
        let out = unsafe { lookup(c"Zombie".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(out) }.to_bytes(), b"Radiated soldier");
    }

    #[test]
    fn keying_is_on_the_exact_call_site_literals()
    {
        let _guard = guard();

        // Real built-in literals sampled from the tree's seams: a pickup
        // message (`p_inter/consts.rs`), the save message
        // (`g_game/savegentry.rs`), the sky flat (`g_game/actions.rs`),
        // a WAD lump name (`r_data/init.rs`), a cheat message
        // (`st_stuff/consts.rs`), the net-exit template
        // (`d_net/net_glue.rs`) and a map name (`hu_stuff/tables.rs`).
        install(b"Picked up the armor.", b"Armadura recogida.");
        install(b"F_SKY1", b"NOTSKY");
        install(b"E1M1: Hangar", b"E1M1: Entrance");

        // Hits replace.
        let armor = unsafe { lookup(c"Picked up the armor.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(armor) }.to_bytes(), b"Armadura recogida.");
        let sky = unsafe { lookup(c"F_SKY1".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(sky) }.to_bytes(), b"NOTSKY");
        let hangar = unsafe { lookup(c"E1M1: Hangar".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(hangar) }.to_bytes(), b"E1M1: Entrance");

        // Near-misses keep the argument: case differs, suffix differs, and
        // a literal that was never keyed stays identity even with a table
        // installed.
        assert_eq!(unsafe { lookup(c"f_sky1".as_ptr()) }, c"f_sky1".as_ptr());
        assert_eq!(unsafe { lookup(c"F_SKY10".as_ptr()) }, c"F_SKY10".as_ptr());
        assert_eq!(unsafe { lookup(c"PNAMES".as_ptr()) }, c"PNAMES".as_ptr());
        assert_eq!(unsafe { lookup(c"game saved.".as_ptr()) }, c"game saved.".as_ptr());
    }

    #[test]
    fn interior_nuls_truncate_like_a_c_read()
    {
        let _guard = guard();

        // A key or value past the first NUL is unreachable for C-string
        // reads; storing it truncated keeps a hostile patch inert.
        install(b"abc\0FORGOTTEN", b"X\0FORGOTTEN");
        let out = unsafe { lookup(c"abc".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(out) }.to_bytes(), b"X");
    }
}
