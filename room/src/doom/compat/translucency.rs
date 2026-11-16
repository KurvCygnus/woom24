//! The predefined translucent-sprite table (the PrBoom/dsda
//! `deh_changeCompTranslucency` pass, `d_deh.c:1587-1638`): at every tier
//! from Boom up the 17 predefined types carry dsda's `MF_TRANSLUCENT`
//! (0x40000000, `p_mobj.h:211`) unless a patch authored that thing's
//! `Bits` (the `edited_mobjinfo_bits` guard, `d_deh.c:1606/1612`, set at
//! `:2131/2142` -- the flags-word write arms only). Vanilla keeps the
//! tables clean: the pass never runs there and Chocolate-faithful tables
//! carry no such bit, which the KDiKDiZD oracle round pins.
//!
//! Tier mapping: `translucency_active =
//! (compatibility_level >= boom_compatibility_compatibility) ?
//! !comp[comp_translucency] : vanilla_translucent_sprites`
//! (`d_deh.c:1602`). The comp row is `{boom(7), prboom_6(17)}`
//! (`g_game.c:2875-2893`) and the seed loop only assigns when
//! `cl < opt`, so `comp_translucency` stays at its initial 0 for every
//! tier at or above Boom in this tree's set (Boom, MBF, MBF21) -- the
//! `!comp` arm is uniformly true, which is what
//! [`crate::doom::compat::queries::boom_translucency`] models. The
//! config knob (`boom_translucent_sprites`, default 1,
//! `configuration.c:1274-1277`) stays unmodeled: no runtime
//! configuration surface exists in this tree.
//!
//! Call site: once per map load, before things spawn (`P_SetupLevel`'s
//! `load_things` precedes every `P_SpawnMapThing` read of
//! `mobjinfo[].flags`). The reference's in-game mobj live-patch arm
//! (`d_deh.c:1617-1637`) is unreachable at this site -- no thinkers
//! exist before the first map's things load -- and its per-map re-entry
//! is idempotent (clear-then-set on a fresh table).

use std::ffi::c_int;

use super::queries::boom_translucency;

/// dsda's `MF_TRANSLUCENT` flag value (`p_mobj.h:211`). The MBF-lineage
/// render bit (0x80000000, `reference/mbf/src/p_mobj.h:206`) is a
/// different constant in the reference family; this tree models the
/// dsda shape because the compatibility pass is dsda's mechanism and
/// the renderer here has no translucent arm for either value.
pub const MF_TRANSLUCENT: i64 = 0x4000_0000;

/// The 17 predefined types (`d_deh.c:1592-1596`), in reference order:
/// `MT_FIRE, MT_SMOKE, MT_FATSHOT, MT_BRUISERSHOT, MT_SPAWNFIRE,
/// MT_TROOPSHOT, MT_HEADSHOT, MT_PLASMA, MT_BFG, MT_ARACHPLAZ, MT_PUFF,
/// MT_TFOG, MT_IFOG, MT_MISC12, MT_INV, MT_INS, MT_MEGA`.
const PREDEFINED_TRANSLUCENCY: [c_int; 17] = [4, 7, 9, 16, 29, 31, 32, 34, 35, 36, 37, 39, 40, 55, 56, 58, 62];

/// The dsda `edited_mobjinfo_bits` byte (`dsda/mobjinfo.c:104`):
/// session-lifetime, set only when a patch writes a thing's `Bits`
/// (`d_deh.c:2131/2142`), never cleared. Mirrored as a plain bool set;
/// [`crate::doom::deh::apply::apply_thing`] records the index.
static mut EDITED_BITS: [bool; crate::doom::info::NUMMOBJTYPES] = [false; crate::doom::info::NUMMOBJTYPES];

/// Records that a patch authored thing `index`'s flags word (`Bits` /
/// `Bits mnemonic`): the translucency pass then skips the entry, like
/// dsda's `edited_mobjinfo_bits` guard. Session-lifetime, never reset.
pub fn record_edited_bits(index: usize)
{
    if index >= crate::doom::info::NUMMOBJTYPES { return; }

    // SAFETY: `index` is bounds-checked above; a plain bool set.
    unsafe { EDITED_BITS[index] = true; }
}

/// Whether a patch authored thing `index`'s flags word. Test-visible
/// because the translucency tests reseed the engine between cases.
#[doc(hidden)]
pub fn thing_bits_edited(index: usize) -> bool
{
    if index >= crate::doom::info::NUMMOBJTYPES { return false; }

    // SAFETY: bounds-checked above; a plain bool read.
    unsafe { EDITED_BITS[index] }
}

/// Applies the predefined table pass: clears the bit on every
/// non-patch-authored predefined entry, then sets it when the tier is
/// Boom or above. Clear-then-set keeps the pass idempotent across maps
/// and tiers (a vanilla table entering a Boom demo gets the bit; a Boom
/// table entering a vanilla session -- impossible in one process today,
/// but the clear arm keeps the contract total).
pub unsafe fn apply_map_translucency()
{
    use crate::doom::info::mobjinfo;

    let active = boom_translucency();

    for predefined in PREDEFINED_TRANSLUCENCY
    {
        let index = predefined as usize;
        if super::translucency::thing_bits_edited(index) { continue; }

        let thing = std::ptr::addr_of_mut!(mobjinfo[index]);
        (*thing).flags &= !MF_TRANSLUCENT;
        if active { (*thing).flags |= MF_TRANSLUCENT; }
    }
}

#[cfg(test)]
mod tests
{
    use super::PREDEFINED_TRANSLUCENCY;
    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::translucency::{apply_map_translucency, thing_bits_edited, MF_TRANSLUCENT, EDITED_BITS};
    use crate::doom::info::{mobjinfo, NUMMOBJTYPES};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use std::ffi::c_int;

    // Restores `mobjinfo[].flags` for the predefined rows and the
    // edited-bits set; the table is otherwise engine-boot data.
    struct TranslucencyGuard
    {
        saved: Vec<(usize, i64)>,
    }

    impl TranslucencyGuard
    {
        unsafe fn take() -> Self
        {
            let saved = PREDEFINED_TRANSLUCENCY.iter().map(|&t| (t as usize, mobjinfo[t as usize].flags)).collect::<Vec<(usize, i64)>>();
            // Deh-applier tests elsewhere in the binary mark edited bits
            // on the shared statics; this module's premises need the
            // clean boot state.
            EDITED_BITS = [false; NUMMOBJTYPES];
            Self { saved }
        }
    }

    impl Drop for TranslucencyGuard
    {
        fn drop(&mut self)
        {
            unsafe
            {
                for (index, flags) in &self.saved { mobjinfo[*index].flags = *flags; }
                EDITED_BITS = [false; NUMMOBJTYPES];
            }
        }
    }

    #[test]
    fn boom_sets_the_bit_vanilla_clears_it()
    {
        let _lock = ENGINE_STATICS_TEST_LOCK.lock();
        let _guard = unsafe { TranslucencyGuard::take() };

        unsafe
        {
            set_live_complevel(Complevel::Vanilla);
            apply_map_translucency();
            for &t in &PREDEFINED_TRANSLUCENCY
            {
                assert_eq!(mobjinfo[t as usize].flags & MF_TRANSLUCENT, 0, "type {} stayed clean at vanilla", t);
            }

            set_live_complevel(Complevel::Boom);
            apply_map_translucency();
            for &t in &PREDEFINED_TRANSLUCENCY
            {
                assert_ne!(mobjinfo[t as usize].flags & MF_TRANSLUCENT, 0, "type {} carries the bit at Boom", t);
            }

            set_live_complevel(Complevel::Mbf21);
            apply_map_translucency();
            for &t in &PREDEFINED_TRANSLUCENCY
            {
                assert_ne!(mobjinfo[t as usize].flags & MF_TRANSLUCENT, 0, "type {} carries the bit at MBF21", t);
            }

            set_live_complevel(Complevel::Vanilla);
            apply_map_translucency();
            for &t in &PREDEFINED_TRANSLUCENCY
            {
                assert_eq!(mobjinfo[t as usize].flags & MF_TRANSLUCENT, 0, "type {} cleared again at vanilla", t);
            }
        }
    }

    #[test]
    fn non_predefined_types_never_gain_the_bit()
    {
        let _lock = ENGINE_STATICS_TEST_LOCK.lock();
        let _guard = unsafe { TranslucencyGuard::take() };

        unsafe
        {
            set_live_complevel(Complevel::Boom);
            apply_map_translucency();

            for index in 0..NUMMOBJTYPES
            {
                if PREDEFINED_TRANSLUCENCY.contains(&(index as c_int)) { continue; }
                assert_eq!(mobjinfo[index].flags & MF_TRANSLUCENT, 0, "type {} is outside the predefined set", index);
            }
        }
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    #[test]
    fn patch_authored_bits_skip_the_pass()
    {
        let _lock = ENGINE_STATICS_TEST_LOCK.lock();
        let _guard = unsafe { TranslucencyGuard::take() };

        let troopshot = 31usize;
        super::record_edited_bits(troopshot);
        assert!(thing_bits_edited(troopshot));

        unsafe
        {
            set_live_complevel(Complevel::Boom);
            apply_map_translucency();

            assert_eq!(mobjinfo[troopshot].flags & MF_TRANSLUCENT, 0, "edited thing keeps its authored word");

            for &t in &PREDEFINED_TRANSLUCENCY
            {
                if t as usize == troopshot { continue; }
                assert_ne!(mobjinfo[t as usize].flags & MF_TRANSLUCENT, 0, "type {} still carries the bit", t);
            }
        }
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }
}
