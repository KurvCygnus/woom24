//! The weapon table itself: `weaponinfo_t`, the `am_*` ammo-type consts,
//! `NUMWEAPONS`, and the `weaponinfo` array. Copied byte-identically from
//! the pre-graduation `d_items.rs` (and `vendor/doomgeneric/d_items.c`);
//! the off-by-one history note below is the module's institutional
//! memory and moves with the data.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::ffi::c_int;

use crate::doom::statenum::*;

// ---------------------------------------------------------------------------
// Ammo type enum values (from doomdef.h)
// ---------------------------------------------------------------------------

/// Clip (bullet) ammo type.
const am_clip: c_int = 0;
/// Shell ammo type.
const am_shell: c_int = 1;
/// Cell (energy) ammo type.
const am_cell: c_int = 2;
/// Missile ammo type.
const am_misl: c_int = 3;
// NUMAMMO = 4 (not used directly)
/// Sentinel value: weapon uses no ammunition (fist, chainsaw).
const am_noammo: c_int = 5;

// ---------------------------------------------------------------------------
// State index constants (from info.h statenum_t enum)
// ---------------------------------------------------------------------------
//
// Previously these were hand-typed and were silently off-by-one from
// S_DSGUNFLASH1 onward because the S_DSNR1/S_DSNR2 super-shotgun reload
// states were missed, which caused wp_missile / wp_chainsaw / wp_plasma /
// wp_bfg to point at the wrong animation slots. Raising one of those weapons
// ran A_Lower instead of A_Raise, eventually driving readyweapon to
// the sentinel (then misdefined as NUMWEAPONS, i.e. 9) and indexing
// weaponinfo[9] past the nine-entry table.

// ---------------------------------------------------------------------------
// mbf21 weapon flags (d_items.h)
// ---------------------------------------------------------------------------

/// `WIF_ENABLEAPS`: the `ammopershot` field is deh-authoritative for
/// this weapon (`d_items.h:43`; set by the deh `Ammo per shot` key,
/// dsda `d_deh.c:2527-2531`).
pub const WIF_ENABLEAPS: c_int = 0x00000001;

/// `WPF_NOFLAG` (`d_items.h:47`).
pub const WPF_NOFLAG: c_int = 0x00000000;
/// `WPF_NOTHRUST`: doesn't thrust mobjs (`d_items.h:48`).
pub const WPF_NOTHRUST: c_int = 0x00000001;
/// `WPF_SILENT`: weapon is silent (`d_items.h:49`).
pub const WPF_SILENT: c_int = 0x00000002;
/// `WPF_NOAUTOFIRE`: weapon won't autofire in A_WeaponReady
/// (`d_items.h:50`).
pub const WPF_NOAUTOFIRE: c_int = 0x00000004;
/// `WPF_FLEEMELEE`: monsters consider it a melee weapon (`d_items.h:51`).
pub const WPF_FLEEMELEE: c_int = 0x00000008;
/// `WPF_AUTOSWITCHFROM`: can be switched away from when ammo is picked
/// up (`d_items.h:52`).
pub const WPF_AUTOSWITCHFROM: c_int = 0x00000010;
/// `WPF_NOAUTOSWITCHTO`: cannot be switched to when ammo is picked up
/// (`d_items.h:53`).
pub const WPF_NOAUTOSWITCHTO: c_int = 0x00000020;

// ---------------------------------------------------------------------------
// Weapon info table
// ---------------------------------------------------------------------------

/// Weapon info: sprite frames, ammunition use.
/// Matches `weaponinfo_t` from `d_items.h` (the vanilla prefix; the
/// three mbf21 tail fields follow dsda's `doom_weaponinfo` row).
#[repr(C)]
pub struct weaponinfo_t
{
    /// Ammo type consumed by this weapon (`am_*`).
    pub ammo: c_int,
    /// State index for the raise (weapon-up) animation.
    pub upstate: c_int,
    /// State index for the lower (weapon-down) animation.
    pub downstate: c_int,
    /// State index for the idle (weapon-ready) animation.
    pub readystate: c_int,
    /// State index for the attack/fire animation.
    pub atkstate: c_int,
    /// State index for the muzzle-flash animation (`S_NULL` if none).
    pub flashstate: c_int,
    /// mbf21 `ammopershot`: the per-shot ammo cost when
    /// `WIF_ENABLEAPS` is set (`d_items.h:65`; deh key dsda
    /// `d_deh.c:2527-2531`, `spec.md:190-201`). The defaults here are
    /// dsda's compiled-in `doom_weaponinfo` values (`d_items.c:54-175`)
    /// riding UNSET (`intflags` 0) -- no consumer reads them until the
    /// C3/C7 mbf21 weapon work gates on the tier.
    pub ammopershot: c_int,
    /// mbf21 internal weapon flags (`d_items.h:66`): bit 0 is
    /// `WIF_ENABLEAPS`.
    pub intflags: c_int,
    /// mbf21 `WPF_*` weapon flags (`d_items.h:67`; `spec.md:150-179`).
    /// Defaults are the spec's per-weapon row, exactly dsda's
    /// `doom_weaponinfo` (`d_items.c:54-175`).
    pub flags: c_int,
}

/// Number of weapons in the game (fist through super shotgun).
const NUMWEAPONS: usize = 9;

/// Weapon animation state table.
///
/// Order: wp_fist, wp_pistol, wp_shotgun, wp_chaingun, wp_missile,
///        wp_plasma, wp_bfg, wp_chainsaw, wp_supershotgun.
#[no_mangle]
// `static mut` since F3-A T4: the C table is non-const and the
// DeHacked applier rewrites entries in place (`deh_weapon.c` mutates
// `weaponinfo`); every engine reader is game-thread `unsafe fn` code,
// so the reads need no further wrapping.
pub static mut weaponinfo: [weaponinfo_t; NUMWEAPONS] = [
    // fist
    weaponinfo_t
    {
        ammo: am_noammo,
        upstate: S_PUNCHUP,
        downstate: S_PUNCHDOWN,
        readystate: S_PUNCH,
        atkstate: S_PUNCH1,
        flashstate: S_NULL,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_FLEEMELEE | WPF_AUTOSWITCHFROM | WPF_NOAUTOSWITCHTO,
    },
    // pistol
    weaponinfo_t
    {
        ammo: am_clip,
        upstate: S_PISTOLUP,
        downstate: S_PISTOLDOWN,
        readystate: S_PISTOL,
        atkstate: S_PISTOL1,
        flashstate: S_PISTOLFLASH,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_AUTOSWITCHFROM,
    },
    // shotgun
    weaponinfo_t
    {
        ammo: am_shell,
        upstate: S_SGUNUP,
        downstate: S_SGUNDOWN,
        readystate: S_SGUN,
        atkstate: S_SGUN1,
        flashstate: S_SGUNFLASH1,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_NOFLAG,
    },
    // chaingun
    weaponinfo_t
    {
        ammo: am_clip,
        upstate: S_CHAINUP,
        downstate: S_CHAINDOWN,
        readystate: S_CHAIN,
        atkstate: S_CHAIN1,
        flashstate: S_CHAINFLASH1,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_NOFLAG,
    },
    // rocket launcher
    weaponinfo_t
    {
        ammo: am_misl,
        upstate: S_MISSILEUP,
        downstate: S_MISSILEDOWN,
        readystate: S_MISSILE,
        atkstate: S_MISSILE1,
        flashstate: S_MISSILEFLASH1,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_NOAUTOFIRE,
    },
    // plasma rifle
    weaponinfo_t
    {
        ammo: am_cell,
        upstate: S_PLASMAUP,
        downstate: S_PLASMADOWN,
        readystate: S_PLASMA,
        atkstate: S_PLASMA1,
        flashstate: S_PLASMAFLASH1,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_NOFLAG,
    },
    // BFG 9000
    weaponinfo_t
    {
        ammo: am_cell,
        upstate: S_BFGUP,
        downstate: S_BFGDOWN,
        readystate: S_BFG,
        atkstate: S_BFG1,
        flashstate: S_BFGFLASH1,
        ammopershot: 40,
        intflags: 0,
        flags: WPF_NOAUTOFIRE,
    },
    // chainsaw(sucks)
    weaponinfo_t
    {
        ammo: am_noammo,
        upstate: S_SAWUP,
        downstate: S_SAWDOWN,
        readystate: S_SAW,
        atkstate: S_SAW1,
        flashstate: S_NULL,
        ammopershot: 1,
        intflags: 0,
        flags: WPF_NOTHRUST | WPF_FLEEMELEE | WPF_NOAUTOSWITCHTO,
    },
    // super shotgun
    weaponinfo_t
    {
        ammo: am_shell,
        upstate: S_DSGUNUP,
        downstate: S_DSGUNDOWN,
        readystate: S_DSGUN,
        atkstate: S_DSGUN1,
        flashstate: S_DSGUNFLASH1,
        ammopershot: 2,
        intflags: 0,
        flags: WPF_NOFLAG,
    },
];

#[cfg(test)]
mod tests
{
    use super::*;

    /// Verify the weapon table has exactly nine entries.
    #[test]
    fn test_weaponinfo_length()
    {
        // SAFETY: the `.len()` probe would take a shared reference to the
        // mutable static, so copy the table out first (`addr_of!.read()`).
        assert_eq!(unsafe { std::ptr::addr_of!(weaponinfo).read() }.len(), 9);
    }

    /// Verify the fist entry uses no ammo and has the correct ready state.
    #[test]
    fn test_fist_entry()
    {
        // SAFETY: read-only field loads on the table under test; the
        // `addr_of!.read()` shape avoids a shared reference to the
        // mutable static (`static_mut_refs`).
        unsafe
        {
            assert_eq!(std::ptr::addr_of!(weaponinfo[0].ammo).read(), am_noammo);
            assert_eq!(std::ptr::addr_of!(weaponinfo[0].readystate).read(), S_PUNCH);
        }
    }

    /// Verify the super-shotgun entry uses shells and has the correct flash state.
    #[test]
    fn test_super_shotgun_entry()
    {
        // SAFETY: as above.
        unsafe
        {
            assert_eq!(std::ptr::addr_of!(weaponinfo[8].ammo).read(), am_shell);
            assert_eq!(std::ptr::addr_of!(weaponinfo[8].flashstate).read(), S_DSGUNFLASH1);
        }
    }

    /// Verify `weaponinfo_t` is 36 bytes (nine `c_int` fields, 4 bytes
    /// each: the vanilla six plus the mbf21 `ammopershot`/`intflags`/
    /// `flags` tail). NOT pinned against the C oracle: the vendored
    /// doomgeneric headers are vanilla, and this table has no C reader
    /// (the C `d_items.c` is ported) -- the growth is the F3-C C2
    /// struct decision, disclosed in the module docs.
    #[test]
    fn test_weaponinfo_t_size() { assert_eq!(size_of::<weaponinfo_t>(), 36); }
}
