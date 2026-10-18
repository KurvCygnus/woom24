//! The mbf21 DeHacked extension-data store (F3-C C2): the dsda
//! `state_t::args[8]` / `state_t::flags` and `mobjinfo_t::flags2` /
//! group / `ripsound` / `altspeed` / `meleerange` columns
//! (`reference/dsda-doom/prboom2/src/info.h:5755-5769`, `:6576-6584`)
//! carried as SIDE TABLES keyed by the `states` / `mobjinfo` index,
//! plus the flag-mnemonic decode tables and the per-codepointer arg
//! metadata the post-parse pass and the C3 consumers read.
//!
//! ## Why side tables, not struct growth
//!
//! `info::State` and `info::MobjInfo` are byte-pinned to the C oracle's
//! `state_t` / `mobjinfo_t` (the `c_tests/g_game_c.rs` sizeof/offsetof
//! guards compile against the vendored C; spec 3's LP64/wasm
//! model-aware guards). Growing them would break exactly what those
//! guards exist to prevent -- layout drift away from the C ABI mirror --
//! and rewrite ~1400 freeze-zone table literals. dsda embeds the mbf21
//! columns in its own structs; we carry them alongside, one entry per
//! table index, with the DeHacked applier as the only writer
//! (single-threaded boot path, like every other `-deh` write) and the
//! consumers (C3) reading by index. The defaults are dsda's
//! `dsda_ResetMobjInfo` row (`dsda/mobjinfo.c:33-45`): flags2 0, the
//! groups at `*_DEFAULT` (0), no rip sound, `altspeed` = `NO_ALTSPEED`
//! (-1), `meleerange` = `MELEERANGE` (64 << 16, `p_map.h:41`). A
//! `-deh`-less boot leaves every slot at those defaults, so the
//! no-patch = zero-change discipline holds structurally.
#![allow(non_upper_case_globals)]

use std::ffi::c_int;

use crate::doom::info::{NUMMOBJTYPES, NUMSTATES};

use crate::doom::m_fixed::FRACUNIT;

use crate::doom::sounds::Sfx;

/// Melee attack range in fixed point (`MELEERANGE`, `p_map.h:41`; the
/// per-module-const convention of `p_enemy/consts.rs:37`).
const MELEERANGE: c_int = 64 * FRACUNIT;

//* --- The engine-facing group / sentinel constants ------------------------
//* The C `infighting_group_t` / `projectile_group_t` / `splash_group_t`
//* enums (`dsda info.h:6499-6515`) and `NO_ALTSPEED` (`info.h`, right
//* after `mobjinfo_t`). The deh values are patch-verbatim in the IR;
//* these are what the engine slots actually hold.
/// `IG_END`: vanilla groups before the deh-authored ones
/// (`infighting_group_t`: `IG_DEFAULT`, `IG_END`).
pub const IG_END: c_int = 1;
/// `PG_GROUPLESS`: the deh-authored negative (`projectile_group_t`
/// leads with `PG_GROUPLESS = -1`).
pub const PG_GROUPLESS: c_int = -1;
/// `PG_END`: vanilla groups before the deh-authored ones
/// (`PG_GROUPLESS`, `PG_DEFAULT`, `PG_BARON`, `PG_END`).
pub const PG_END: c_int = 2;
/// `SG_END`: vanilla groups before the deh-authored ones
/// (`splash_group_t`: `SG_DEFAULT`, `SG_END`).
pub const SG_END: c_int = 1;
/// `NO_ALTSPEED`: the "no nightmare speed" sentinel (dsda
/// `mobjinfo.c:41`).
pub const NO_ALTSPEED: c_int = -1;

/// The mbf21 `Infighting group` engine decode (dsda `d_deh.c:1997-2005`):
/// negative values are the reference's unconditional startup
/// `I_Error("Infighting groups must be >= 0 (check your dehacked)")`
/// (carried as the `Err` half; the caller raises), otherwise the engine
/// group is the patch value shifted past the vanilla range.
pub fn decode_infighting_group(value: i32) -> Result<c_int, i32>
{
    if value < 0 { Err(value) }
    else { Ok(value + IG_END) }
}

/// The mbf21 `Projectile group` engine decode (dsda `d_deh.c:2006-2012`):
/// a negative patch value means `PG_GROUPLESS` (no projectile immunity,
/// `spec.md:69`), anything else shifts past the vanilla range.
pub fn decode_projectile_group(value: i32) -> c_int
{
    if value < 0 { PG_GROUPLESS }
    else { value + PG_END }
}

/// The mbf21 `Splash group` engine decode (dsda `d_deh.c:2013-2021`):
/// negative values are the reference's unconditional startup
/// `I_Error("Splash groups must be >= 0 (check your dehacked)")`
/// (carried as the `Err` half; the caller raises), otherwise the engine
/// group is the patch value shifted past the vanilla range.
pub fn decode_splash_group(value: i32) -> Result<c_int, i32>
{
    if value < 0 { Err(value) }
    else { Ok(value + SG_END) }
}

//* --- The side-table stores ------------------------------------------------
/// The mbf21 columns of one `states` slot (dsda `state_t::args[8]` +
/// `state_t::flags`, `info.h:5765-5766`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StateMbf21
{
    /// The `Args1..Args8` codepointer arguments (`statearg_t` = `long
    /// long`, `info.h:5755`); the deh values are int-width and
    /// sign-extend on the write (`d_deh.c:2231`).
    pub args: [i64; 8],
    /// The `STATEF_*` state flags (`info.h:5769`; `SKILL5FAST` = 0x1).
    pub flags: c_int
}

/// The mbf21 columns of one `mobjinfo` slot (dsda `mobjinfo_t::flags2`
/// and the mbf21 tail fields, `info.h:6576`, `:6579-6584`). No `Debug`:
/// `Sfx` carries none (compare the `ripsound` field by value).
#[derive(Clone, Copy, PartialEq)]
pub struct MobjMbf21
{
    /// The 19 `MF2_*` bits (`spec.md:105-131`).
    pub flags2: u64,
    /// `infighting_group` (0 = `IG_DEFAULT`, vanilla species infighting).
    pub infighting_group: c_int,
    /// `projectile_group` (-1 = `PG_GROUPLESS`, 0 = `PG_DEFAULT`).
    pub projectile_group: c_int,
    /// `splash_group`.
    pub splash_group: c_int,
    /// `ripsound`: the RIP-projectile rip sound.
    pub ripsound: Sfx,
    /// `altspeed`: the skill-5 / `-fast` speed (`NO_ALTSPEED` = none).
    pub altspeed: c_int,
    /// `meleerange`, fixed point (default `MELEERANGE`).
    pub meleerange: c_int
}

const STATE_EXT_DEFAULT: StateMbf21 = StateMbf21
{
    args: [0; 8],
    flags: 0
};

const MOBJ_EXT_DEFAULT: MobjMbf21 = MobjMbf21
{
    flags2: 0,
    infighting_group: 0,
    projectile_group: 0,
    splash_group: 0,
    ripsound: Sfx::None,
    altspeed: NO_ALTSPEED,
    meleerange: MELEERANGE
};

/// The mbf21 columns of the `states` table, one entry per state index.
/// Written only by the DeHacked applier (single-threaded boot);
/// read-only afterwards (the C3 consumers). A `-deh`-less boot leaves
/// every entry at the `dsda_ResetMobjInfo`-shaped default.
pub static mut STATE_EXT: [StateMbf21; NUMSTATES] = [STATE_EXT_DEFAULT; NUMSTATES];

/// The mbf21 columns of the `mobjinfo` table, one entry per thing type.
///
/// Writer contract: the DeHacked applier is STILL the only writer of
/// this table (single-threaded boot; read-only afterwards).  The T3c
/// flag mutators do NOT write it -- dsda's `actor->flags2` is a
/// per-thing word (`p_mobj.h:394`) whose mutations two same-type
/// things can diverge on, which a per-type row cannot express, so the
/// bodies mutate the runtime `p_telept::mobj_t::flags2` word instead
/// (the T3c representation ruling, recorded there).  What this column
/// feeds is the spawn-time default copy: `p_mobj/spawn.rs` reads
/// `MOBJ_EXT[type].flags2` into every freshly spawned thing, the same
/// read path dsda's `mobj->flags2 = info->flags2` takes
/// (`p_mobj.c:1740`) -- the runtime word is a COPY, so applier
/// single-writer discipline holds on both tables.  A `-deh`-less boot
/// leaves every entry at the `dsda_ResetMobjInfo`-shaped default.
pub static mut MOBJ_EXT: [MobjMbf21; NUMMOBJTYPES] = [MOBJ_EXT_DEFAULT; NUMMOBJTYPES];

//* --- The flag-mnemonic decode tables --------------------------------------
//* The mnemonic NAME SETS and their patch-facing ORDER are dsda's
//* `deh_mobjflags_mbf21` / `deh_weaponflags_mbf21` /
//* `deh_stateflags_mbf21` tables (`d_deh.c:1266-1297`,
//* `:1330-1333`); the MASKS are this engine's flag values. The mbf21
//* thing-flag masks are the spec's positional values (`spec.md:111-131`:
//* flag i = 1 << i, which the engine carries verbatim in `flags2`);
//* the weapon masks are `WPF_*` (`d_items.h:47-53`); the state mask is
//* `STATEF_SKILL5FAST` (`info.h:5769`).
/// The 19 mbf21 thing flags (`spec.md:105-131`; the dsda table order,
/// `d_deh.c:1266-1287`).
pub const MBF21_MOBJ_FLAG_MNEMONICS: &[(&str, u64)] =
&[
    ("LOGRAV", 0x00001),
    ("SHORTMRANGE", 0x00002),
    ("DMGIGNORED", 0x00004),
    ("NORADIUSDMG", 0x00008),
    ("FORCERADIUSDMG", 0x00010),
    ("HIGHERMPROB", 0x00020),
    ("RANGEHALF", 0x00040),
    ("NOTHRESHOLD", 0x00080),
    ("LONGMELEE", 0x00100),
    ("BOSS", 0x00200),
    ("MAP07BOSS1", 0x00400),
    ("MAP07BOSS2", 0x00800),
    ("E1M8BOSS", 0x01000),
    ("E2M8BOSS", 0x02000),
    ("E3M8BOSS", 0x04000),
    ("E4M6BOSS", 0x08000),
    ("E4M8BOSS", 0x10000),
    ("RIP", 0x20000),
    ("FULLVOLSOUNDS", 0x40000)
];

/// The 6 mbf21 weapon flags (`spec.md:150-165`; dsda `d_deh.c:1289-1297`).
pub const MBF21_WEAPON_FLAG_MNEMONICS: &[(&str, u64)] =
&[
    ("NOTHRUST", 0x001),
    ("SILENT", 0x002),
    ("NOAUTOFIRE", 0x004),
    ("FLEEMELEE", 0x008),
    ("AUTOSWITCHFROM", 0x010),
    ("NOAUTOSWITCHTO", 0x020)
];

/// The mbf21 state flags (dsda `deh_stateflags_mbf21`,
/// `d_deh.c:1330-1333`).
pub const MBF21_STATE_FLAG_MNEMONICS: &[(&str, u64)] = &[("SKILL5FAST", 0x001)];

/// The boom `deh_mobjflags_standard` table (`d_deh.c:1230-1263`): the
/// mnemonic set the `A_AddFlags` / `A_RemoveFlags` / `A_JumpIfFlagsSet`
/// arg translations decode against (`d_deh.c:3464-3473`). The masks are
/// THIS engine's `MF_*` values (the MBF-lineage 32-bit layout,
/// `info.rs:441-529`) -- note they differ from dsda's 64-bit
/// `p_mobj.h` extension bits, which is exactly why the table lives
/// here. `TRANSLUCENT` has no engine bit in this tree: Boom/MBF define
/// the bit as 0x80000000 (`reference/mbf/src/p_mobj.h:206`,
/// `reference/boom/src/p_mobj.h:207`), dsda as 0x40000000
/// (`p_mobj.h:211`), but this tree defines no such constant and has no
/// mobj-flag-keyed translucent draw path (the r_things colfunc ladder
/// is fuzz/trans/base only), so the row's mask is 0 -- inert rows
/// surface as a warning through [`decode_mnemonic_bits`]. Today the
/// table is reached ONLY through the numeric arg post-pass
/// ([`translate_bits`], dsda `d_deh.c:3466`, `:3471`), where the row
/// contributes 0 silently like the reference's own loop; mnemonic
/// routing of these tokens arrives with the C3 pointer bodies.
pub const STANDARD_MOBJ_FLAG_MNEMONICS: &[(&str, u64)] =
&[
    ("SPECIAL", 0x00000001),
    ("SOLID", 0x00000002),
    ("SHOOTABLE", 0x00000004),
    ("NOSECTOR", 0x00000008),
    ("NOBLOCKMAP", 0x00000010),
    ("AMBUSH", 0x00000020),
    ("JUSTHIT", 0x00000040),
    ("JUSTATTACKED", 0x00000080),
    ("SPAWNCEILING", 0x00000100),
    ("NOGRAVITY", 0x00000200),
    ("DROPOFF", 0x00000400),
    ("PICKUP", 0x00000800),
    ("NOCLIP", 0x00001000),
    ("SLIDE", 0x00002000),
    ("FLOAT", 0x00004000),
    ("TELEPORT", 0x00008000),
    ("MISSILE", 0x00010000),
    ("DROPPED", 0x00020000),
    ("SHADOW", 0x00040000),
    ("NOBLOOD", 0x00080000),
    ("CORPSE", 0x00100000),
    ("INFLOAT", 0x00200000),
    ("COUNTKILL", 0x00400000),
    ("COUNTITEM", 0x00800000),
    ("SKULLFLY", 0x01000000),
    ("NOTDMATCH", 0x02000000),
    ("TRANSLATION1", 0x04000000),
    ("TRANSLATION2", 0x08000000),
    ("TOUCHY", 0x10000000),
    ("BOUNCES", 0x20000000),
    ("FRIEND", 0x40000000),
    ("TRANSLUCENT", 0)
];

/// `deh_translate_bits` (`d_deh.c:1169-1183`): a numeric patch value is
/// a BIT-POSITION encoding -- bit i selects `flags[i]` -- so a patch's
/// numeric `MBF21 Bits` and its mnemonic spelling agree for every value
/// that only uses defined positions. Bits past the table end drop,
/// exactly like the reference's loop over the NULL-terminated table.
pub fn translate_bits(value: u64, flags: &[(&str, u64)]) -> u64
{
    let mut result: u64 = 0;
    let mut remaining   = value;

    for(_, mask) in flags
    {
        if remaining & 1 != 0 { result |= mask; }

        remaining >>= 1;
    }

    result
}

/// `deh_stringToFlags` (`d_deh.c:1556-1575`): split on the reference's
/// delimiter set (`,+| space tab \f \r` -- `deh_getBitsDelims`,
/// `d_deh.c:105-115`, the non-boom-compat set an mbf21 session runs),
/// tokens matched case-insensitively (`deh_strcasecmp`). Returns the
/// OR of the named masks plus two token lists: the mnemonics NO row
/// matched -- the reference logs `Could not find MBF21 bit mnemonic %s`
/// per unknown token (`d_deh.c:1571`), which the caller surfaces as a
/// Warning -- and the mnemonics a row matched whose mask is 0 (inert:
/// the token WAS found, so the reference's unknown-token text would be
/// a lie; the standard table's `TRANSLUCENT` is this tree's only such
/// row). The caller warns per inert token too, with its own message.
///
/// The level-dependent branch of `deh_getBitsDelims` (`d_deh.c:106-115`:
/// the `"+"`-only restricted set under `PC_BOOM_DEH_PARSER` at a
/// boom..boom_202 level) is deliberately unmodeled: the MBF21 Bits keys
/// carry meaning only at mbf21-family sessions, where dsda itself
/// selects this full set, so the restricted set is unreachable for them.
pub fn decode_mnemonic_bits(raw: &str, flags: &[(&str, u64)]) -> (u64, Vec<String>, Vec<String>)
{
    let mut value: u64           = 0;
    let mut unknown: Vec<String> = Vec::new();
    let mut inert: Vec<String>   = Vec::new();

    for word in raw.split([',', '+', '|', ' ', '\t', '\x0c', '\r'])
    {
        if word.is_empty() { continue; }

        match flags.iter().find(|(name, _)| name.eq_ignore_ascii_case(word))
        {
            Some((_, mask)) if *mask == 0 => inert.push(word.to_string()),
            Some((_, mask)) => value |= mask,
            None => unknown.push(word.to_string())
        }
    }

    (value, unknown, inert)
}

//* --- The per-codepointer arg metadata --------------------------------------
/// `TI_*`: the thing-index markers of a `deh_bexptr` row (`d_deh.c:1411-1421`):
/// bit 0 = `misc1`, bit 1 = `misc2`, bits 2..10 = `args[0..8]`.
pub const TI_MISC1: u16 = 0x0001;
/// `TI_MISC2` (`d_deh.c:1412`).
pub const TI_MISC2: u16 = 0x0002;
/// `TI_ARGSSHIFT` (`d_deh.c:1413`).
pub const TI_ARGSSHIFT: u16 = 2;

/// One row's mbf21 arg metadata -- the `argcount` / `default_args` /
/// `ti_flags` / `cptr` columns of dsda's `deh_bexptr` (`d_deh.c:1402-1409`).
/// The action POINTER carries the C3-landed bodies: the landed rows
/// are 0-1 and 5-17 (`p_enemy/mbf21.rs` -- the batch-4 spawn pair
/// `A_SpawnObject` / `A_MonsterProjectile`, the batch-1 tracer/heal/
/// alert five, the batch-2 jump six, the batch-3 flag mutators
/// `A_AddFlags` / `A_RemoveFlags`); rows 2-4 (the attack triple) and
/// the rest stay `None` -- the attack pair pending the `pr_mbf21`
/// RNG-class decision, `A_RadiusDamage` pending the 5-param radius
/// attack + the vanilla flags2-defaults ruling (the `p_enemy/mbf21.rs`
/// module doc carries the full blocker evidence) -- and a `[CODEPTR]`
/// naming a `None` row defers the pointer write through the pending-row
/// mechanism.
pub struct BexptrArgs
{
    /// The BEX mnemonic as dsda's table spells it (`d_deh.c:1515-1542`).
    pub lookup: &'static str,
    /// `argcount`: args past this index must be zero (`d_deh.c:3433-3438`).
    pub argcount: usize,
    /// `default_args`: the post-parse fill for unset args
    /// (`d_deh.c:3440-3443`).
    pub default_args: [i64; 8],
    /// `ti_flags`: which slots carry thing indexes to translate
    /// (`d_deh.c:3446-3461`). The translation is the identity on this
    /// tree's fixed thing table (no deh-number hash -- see the module
    /// doc in `super`), so the pass consumes the marker without
    /// arithmetic.
    pub ti_flags: u16,
    /// The landed body (`cptr`), in its native `mobj_t *` action ABI --
    /// the same shape every `p_enemy` action fn carries; the applier
    /// transmutes at the `states[].action` write (whose zero-arg `fn()`
    /// spelling is the unprototyped-table convention) and the post-pass
    /// matches state pointers against the row by function address.
    pub action: Option<unsafe extern "C" fn(*mut crate::doom::p_telept::mobj_t)>
}

const fn bexptr(
    lookup: &'static str,
    argcount: usize,
    default_args: [i64; 8],
    ti_flags: u16,
    action: Option<unsafe extern "C" fn(*mut crate::doom::p_telept::mobj_t)>
) -> BexptrArgs
{
    BexptrArgs
    {
        lookup,
        argcount,
        default_args,
        ti_flags,
        action
    }
}

/// The 28 new mbf21 codepointers, in dsda's table order
/// (`d_deh.c:1515-1542`); defaults per the same rows (`1 * FRACUNIT`
/// expands to 65536). Landed bodies resolve at deh apply time
/// (tier-blind, exactly like a vanilla pointer); the unlanded rows
/// still defer the pointer write through the pending mechanism while
/// the post-parse pass runs against the row's metadata either way (the
/// patch's intent is knowable from the `[CODEPTR]` line it named), so
/// excess-args errors and default fills behave exactly as the reference
/// computes them.
pub const MBF21_BEXPTRS: &[BexptrArgs] =
&[
    bexptr("A_SpawnObject", 8, [0; 8], TI_ARGS1, Some(crate::doom::p_enemy::mbf21::action_spawn_object)),
    bexptr("A_MonsterProjectile", 5, [0; 8], TI_ARGS1, Some(crate::doom::p_enemy::mbf21::action_monster_projectile)),
    bexptr("A_MonsterBulletAttack", 5, [0, 0, 1, 3, 5, 0, 0, 0], 0, None),
    bexptr("A_MonsterMeleeAttack", 4, [3, 8, 0, 0, 0, 0, 0, 0], 0, None),
    bexptr("A_RadiusDamage", 2, [0; 8], 0, None),
    bexptr("A_NoiseAlert", 0, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_noise_alert)),
    bexptr("A_HealChase", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_heal_chase)),
    bexptr("A_SeekTracer", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_seek_tracer)),
    bexptr("A_FindTracer", 2, [0, 10, 0, 0, 0, 0, 0, 0], 0, Some(crate::doom::p_enemy::mbf21::action_find_tracer)),
    bexptr("A_ClearTracer", 0, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_clear_tracer)),
    bexptr("A_JumpIfHealthBelow", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_health_below)),
    bexptr("A_JumpIfTargetInSight", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_target_in_sight)),
    bexptr("A_JumpIfTargetCloser", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_target_closer)),
    bexptr("A_JumpIfTracerInSight", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_tracer_in_sight)),
    bexptr("A_JumpIfTracerCloser", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_tracer_closer)),
    bexptr("A_JumpIfFlagsSet", 3, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_jump_if_flags_set)),
    bexptr("A_AddFlags", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_add_flags)),
    bexptr("A_RemoveFlags", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_remove_flags)),
    bexptr("A_WeaponProjectile", 5, [0; 8], TI_ARGS1, None),
    bexptr("A_WeaponBulletAttack", 5, [0, 0, 1, 5, 3, 0, 0, 0], 0, None),
    bexptr("A_WeaponMeleeAttack", 5, [2, 10, 65536, 0, 0, 0, 0, 0], 0, None),
    bexptr("A_WeaponSound", 2, [0; 8], 0, None),
    bexptr("A_WeaponAlert", 0, [0; 8], 0, None),
    bexptr("A_WeaponJump", 2, [0; 8], 0, None),
    bexptr("A_ConsumeAmmo", 1, [0; 8], 0, None),
    bexptr("A_CheckAmmo", 2, [0; 8], 0, None),
    bexptr("A_RefireTo", 2, [0; 8], 0, None),
    bexptr("A_GunFlashTo", 2, [0; 8], 0, None)
];

/// `TI_ARGS1` (the first arg carries a thing index; `d_deh.c:1414`).
pub const TI_ARGS1: u16 = 1 << TI_ARGSSHIFT;

#[cfg(test)]
mod tests
{
    use super::*;

    //* The mbf21 thing-flag table is POSITIONAL: flag i == 1 << i
    //* (`spec.md:111-131`), so the numeric bit-position encoding and
    //* the raw value coincide for every in-range value -- pinned here
    //* because the applier's numeric write depends on it.
    #[test]
    fn mbf21_mobj_flags_are_positional()
    {
        for(position, (name, mask)) in MBF21_MOBJ_FLAG_MNEMONICS.iter().enumerate()
        {
            assert_eq!(*mask, 1u64 << position, "flag {name} broke the positional layout");
        }

        assert_eq!(MBF21_MOBJ_FLAG_MNEMONICS.len(), 19);
    }

    #[test]
    fn weapon_flag_masks_match_the_wpf_defines()
    {
        let masks: Vec<u64> = MBF21_WEAPON_FLAG_MNEMONICS.iter().map(|(_, m)| *m).collect();

        assert_eq!(masks, vec![0x001, 0x002, 0x004, 0x008, 0x010, 0x020]);
        assert_eq!(MBF21_STATE_FLAG_MNEMONICS, &[("SKILL5FAST", 0x001)]);
    }

    #[test]
    fn translate_bits_maps_positions_not_raw_values()
    {
        // The reference's own helper: bit i of the patch value selects
        // table row i (d_deh.c:1169-1183); bits past the table drop.
        let flags: &[(&str, u64)] = &[("A", 0x10), ("B", 0x100), ("C", 0x1000)];

        assert_eq!(translate_bits(0b011, flags), 0x110);
        assert_eq!(translate_bits(0b1000, flags), 0, "bit 3 is past the table");
        assert_eq!(translate_bits(0, flags), 0);
    }

    #[test]
    fn mnemonic_decode_splits_on_the_reference_delimiters()
    {
        // The mbf21 delimiter set (deh_getBitsDelims, d_deh.c:105-115):
        // comma, plus, pipe, space, tab, \f, \r -- consecutive
        // delimiters collapse (strtok shape), matching is
        // case-insensitive, unknown tokens are reported.
        let (value, unknown, inert) = decode_mnemonic_bits(
            "SILENT, NoAutoFire|BOGUS  RIP\tfullvolSOUNDS",
            MBF21_WEAPON_FLAG_MNEMONICS
        );

        assert_eq!(value, 0x002 | 0x004);
        assert_eq!(unknown, vec!["BOGUS", "RIP", "fullvolSOUNDS"]);
        assert!(inert.is_empty(), "the weapon table has no 0-mask row");
    }

    //* The standard table is OUR-layout: bits 0-27 at their vanilla values,
    //* TOUCHY/BOUNCES/FRIEND at the MBF 32-bit positions (mbf p_mobj.h:201-203
    //* = info.rs:518/:522/:529), TRANSLUCENT absent -> 0 (boom/mbf would say
    //* 0x80000000, dsda 0x40000000; no engine bit here).
    #[test]
    fn standard_table_masks_are_this_engine_s_layout()
    {
        use crate::doom::info::{MF_BOUNCES, MF_FRIEND, MF_SHOOTABLE, MF_SPECIAL, MF_TOUCHY};

        assert_eq!(STANDARD_MOBJ_FLAG_MNEMONICS.len(), 32);

        let mask_of = |name: &str| STANDARD_MOBJ_FLAG_MNEMONICS.iter().find(|(n, _)| *n == name).unwrap().1;

        assert_eq!(mask_of("SPECIAL") as i32, MF_SPECIAL);
        assert_eq!(mask_of("SHOOTABLE") as i32, MF_SHOOTABLE);
        assert_eq!(mask_of("TOUCHY") as i32, MF_TOUCHY);
        assert_eq!(mask_of("BOUNCES") as i32, MF_BOUNCES);
        assert_eq!(mask_of("FRIEND") as i32, MF_FRIEND);
        // Positional encoding must agree with dsda's row ORDER: bit 30 = FRIEND.
        assert_eq!(translate_bits(1 << 30, STANDARD_MOBJ_FLAG_MNEMONICS), 0x40000000);
        // The TRANSLUCENT gap, pinned: patch bit 31 decodes to nothing.
        assert_eq!(translate_bits(1 << 31, STANDARD_MOBJ_FLAG_MNEMONICS), 0,
            "TRANSLUCENT has no engine bit in this tree");
    }

    #[test]
    fn inert_mnemonics_surface_distinct_from_unknown()
    {
        // A matched 0-mask row is not an unknown token: the row WAS
        // found, so the reference's "Could not find MBF21 bit mnemonic"
        // text would be a lie. TRANSLUCENT is the standard table's only
        // inert row; the caller turns the third vector into its warning.
        let (value, unknown, inert) = decode_mnemonic_bits(
            "SHOOTABLE+TRANSLUCENT+BOGUS",
            STANDARD_MOBJ_FLAG_MNEMONICS
        );

        assert_eq!(value, 0x00000004);
        assert_eq!(unknown, vec!["BOGUS"]);
        assert_eq!(inert, vec!["TRANSLUCENT"]);
    }

    #[test]
    fn group_decodes_apply_the_reference_offsets()
    {
        // d_deh.c:1997-2021: infighting/splash negative = the I_Error
        // half; projectile negative = GROUPLESS; the rest shift past
        // the vanilla ranges.
        assert_eq!(decode_infighting_group(0), Ok(1));
        assert_eq!(decode_infighting_group(4), Ok(5));
        assert_eq!(decode_infighting_group(-1), Err(-1));
        assert_eq!(decode_projectile_group(-1), PG_GROUPLESS);
        assert_eq!(decode_projectile_group(0), 2);
        assert_eq!(decode_projectile_group(7), 9);
        assert_eq!(decode_splash_group(0), Ok(1));
        assert_eq!(decode_splash_group(-3), Err(-3));
    }

    #[test]
    fn bexptr_table_carries_the_dsda_rows()
    {
        // Spot-pins against d_deh.c:1515-1542: count, the thing-index
        // markers, and the documented default rows (A_FindTracer's
        // arg2 = 10, A_WeaponMeleeAttack's FRACUNIT range, the bullet
        // attacks' 1/3/5 and 1/5/3 damage triples).
        assert_eq!(MBF21_BEXPTRS.len(), 28);
        assert_eq!(MBF21_BEXPTRS[0].lookup, "A_SpawnObject");
        assert_eq!(MBF21_BEXPTRS[0].argcount, 8);
        assert_eq!(MBF21_BEXPTRS[0].ti_flags, TI_ARGS1);
        assert_eq!(MBF21_BEXPTRS[1].ti_flags, TI_ARGS1);
        assert_eq!(MBF21_BEXPTRS[18].lookup, "A_WeaponProjectile");
        assert_eq!(MBF21_BEXPTRS[18].ti_flags, TI_ARGS1);
        assert_eq!(MBF21_BEXPTRS[2].default_args[2..5], [1, 3, 5]);
        assert_eq!(MBF21_BEXPTRS[19].default_args[2..5], [1, 5, 3]);
        assert_eq!(MBF21_BEXPTRS[8].default_args[0..2], [0, 10]);
        assert_eq!(MBF21_BEXPTRS[20].default_args[0..3], [2, 10, 65536]);
        assert_eq!(MBF21_BEXPTRS[3].default_args[0..4], [3, 8, 0, 0]);
        assert_eq!(MBF21_BEXPTRS[3].argcount, 4);
    }

    #[test]
    fn side_table_defaults_are_the_dsda_reset_row()
    {
        // The shared lock serializes against the applier suites that
        // write these statics (leave-no-trace discipline).
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // SAFETY: read-only view of one slot each; the lock above
        // guarantees no applier write races the read.
        let state = unsafe { std::ptr::addr_of!(STATE_EXT[6]).read() };

        assert_eq!(state.args, [0; 8]);
        assert_eq!(state.flags, 0);

        let mobj = unsafe { std::ptr::addr_of!(MOBJ_EXT[0]).read() };

        assert_eq!(mobj.flags2, 0);
        assert_eq!(mobj.infighting_group, 0);
        assert_eq!(mobj.projectile_group, 0);
        assert_eq!(mobj.splash_group, 0);
        assert!(mobj.ripsound == Sfx::None);
        assert_eq!(mobj.altspeed, NO_ALTSPEED);
        assert_eq!(mobj.meleerange, MELEERANGE);
    }
}
