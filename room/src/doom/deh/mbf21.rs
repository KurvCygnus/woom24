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
//! table index, with the DeHacked applier as the only RUNTIME writer
//! (single-threaded boot path, like every other `-deh` write) and the
//! consumers (C3) reading by index. The default rows are dsda's boot
//! end state (`dsda_InitDoom`, `dsda/global.c:158-311`): every slot
//! starts at the reset row (`dsda_InitializeMobjInfo` zero-callocs,
//! `dsda/mobjinfo.c:92-105`; the copy loop then writes `flags2 = 0`,
//! the `*_DEFAULT` groups, `sfx_None` rip, `NO_ALTSPEED`,
//! `MELEERANGE`, `global.c:268-282` -- the same shape as
//! `dsda_ResetMobjInfo`, `dsda/mobjinfo.c:33-45`, which itself only
//! re-defaults NEWLY appended deh slots) and the per-type init
//! overrides ride ON TOP (`global.c:286-310`, the "don't want to
//! reorganize info.c structure for a few tweaks" block) -- see
//! [`MOBJ_EXT`]. dsda runs that init ONCE at startup, complevel-blind
//! (`dsda_InitGlobal` dispatches on game mode only, `global.c:678-691`;
//! the call site `d_main.c:1969` sits inside `D_DoomMainSetup` before
//! any `-deh` parse), so ours is complevel-blind too and precedes the
//! applier the same way; a patch then overwrites columns wholesale,
//! exactly like the reference.
//!
//! ## The corrected end state changes nothing observable today
//!
//! (C3-T3d-B observable-change analysis, verified by grep.) Today's
//! only `flags2` readers are the mbf21 codepointer bodies
//! (`p_enemy/mbf21.rs`: `A_JumpIfFlagsSet` / `A_AddFlags` /
//! `A_RemoveFlags` -- tier-gated at runtime, reachable only through
//! deh-authored states) and the spawn seed that copies this column
//! into the per-thing word (`p_mobj/spawn.rs`, mirroring dsda
//! `p_mobj.c:1739-1740`). Corrected defaults therefore change the
//! per-thing `flags2` at spawn for the overridden types at ALL tiers
//! -- dsda-exact at every tier, because dsda's own init is
//! complevel-blind -- and no simulation byte moves anywhere else
//! (goldens read no flags2). The `projectile_group` / `altspeed`
//! override rows are the same story: no engine consumer exists yet;
//! they land with their C3 consumers, mirroring dsda's readers.
//!
//! Enumerated but NOT carried here: dsda's per-type `droppeditem`
//! rows (`global.c:286-289` -- no side-table column; the column lands
//! with `A_DropItem`) and `crashstate` (0 for every doom type, no
//! override). The `states`-table `STATEF_SKILL5FAST` seeding
//! (`global.c:309-310`) LANDED with the C3-T5 fast-parms consumer
//! ([`dsda_state_ext_end_state`]).
#![allow(non_upper_case_globals)]

use std::ffi::c_int;

use crate::doom::d_player::{PspdefT, PlayerT};

use crate::doom::info::{
    MT_BABY, MT_BRUISER, MT_BRUISERSHOT, MT_CYBORG, MT_FATSO, MT_HEADSHOT, MT_KNIGHT, MT_SKULL,
    MT_SPIDER, MT_TROOPSHOT, MT_UNDEAD, MT_VILE, NUMMOBJTYPES, NUMSTATES,
};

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
/// `IG_DEFAULT`: the vanilla species-infighting slot value (0; the
/// `infighting_group_t` enum leads with it, dsda `info.h:6499-6500`).
pub const IG_DEFAULT: c_int = 0;
/// `IG_END`: vanilla groups before the deh-authored ones
/// (`infighting_group_t`: `IG_DEFAULT`, `IG_END`).
pub const IG_END: c_int = 1;
/// `PG_GROUPLESS`: the deh-authored negative (`projectile_group_t`
/// leads with `PG_GROUPLESS = -1`).
pub const PG_GROUPLESS: c_int = -1;
/// `PG_DEFAULT`: the vanilla no-projectile-immunity-table slot value
/// (0; dsda `info.h:6506-6509`).
pub const PG_DEFAULT: c_int = 0;
/// `PG_END`: vanilla groups before the deh-authored ones
/// (`PG_GROUPLESS`, `PG_DEFAULT`, `PG_BARON`, `PG_END`).
pub const PG_END: c_int = 2;
/// `PG_BARON`: the vanilla baron-fireball group (the `projectile_group_t`
/// enum runs `PG_GROUPLESS`, `PG_DEFAULT`, `PG_BARON`, `PG_END`, dsda
/// `info.h:6506-6509`); the baron / hell-knight pair is born in it
/// (`dsda/global.c:302-303`).
pub const PG_BARON: c_int = 1;
/// `SG_DEFAULT`: the vanilla takes-all-splash slot value (0; the
/// `splash_group_t` enum leads with it, dsda `info.h:6512-6513`).
pub const SG_DEFAULT: c_int = 0;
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

/// `STATEF_SKILL5FAST` (dsda `info.h:5769`, the one `STATEF_*` bit the
/// doom state table carries): the frame's tics halve on nightmare /
/// `-fast` -- the `G_SetFastMonsters` sweep's row selector (dsda
/// `g_game.c:2923-2929`), pub for that site (`g_game/actions.rs`).
pub const STATEF_SKILL5FAST: c_int = 0x001;

/// The `STATE_EXT` boot end state: the reset row everywhere, then
/// dsda's per-state seeding applied on top -- the demon run/pain states
/// get `STATEF_SKILL5FAST` (`dsda_InitDoom`'s tail, `global.c:309-310`:
/// `for (i = S_SARG_RUN1; i <= S_SARG_PAIN2; ++i) states[i].flags |=
/// STATEF_SKILL5FAST;`), which is what makes the mbf21 tics sweep cover
/// exactly the vanilla hardcoded `S_SARG_RUN1..=S_SARG_PAIN2` range on
/// un-patched tables. Const-eval like [`dsda_init_end_state`], so the
/// static is BORN seeded and the DeHacked applier stays the only other
/// writer (patches OR their own state flags through the same column).
const fn dsda_state_ext_end_state() -> [StateMbf21; NUMSTATES]
{
    let mut table = [STATE_EXT_DEFAULT; NUMSTATES];

    // The seeding rider (C3-T3d-B residue, landed here): dsda seeds the
    // demon states complevel-blind at startup, before any `-deh` parse.
    let mut i = crate::doom::statenum::S_SARG_RUN1 as usize;

    while i <= crate::doom::statenum::S_SARG_PAIN2 as usize
    {
        table[i].flags |= STATEF_SKILL5FAST;
        i += 1;
    }

    table
}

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

//* --- The dsda per-type init overrides (C3-T3d-B) --------------------------
//* dsda's `dsda_InitDoom` applies per-type mobjinfo overrides AFTER the
//* reset/copy loop (`reference/dsda-doom/prboom2/src/dsda/global.c`
//* :291-307). The dsda engine masks (`p_mobj.h:492-512`, the mbf-lineage
//* 64-bit extension words) map BY NAME onto this table's positional
//* encoding -- each const below is the positional mask (= 1 << row) of
//* exactly the flag dsda names, per `MBF21_MOBJ_FLAG_MNEMONICS`
//* (`spec.md:105-131`); the consistency is pinned by
//* `override_masks_match_their_mnemonic_rows`.
/// `spec.md:111` LOGRAV, row 0: the eighth-gravity fall (`p_mobj.c:1065`)
/// -- pub for the `P_ZMovement` arm (`p_mobj/movement.rs`).
pub const MF2_LOGRAV: u64 = 1 << 0;
/// `spec.md:112` SHORTMRANGE, row 1: the arch-vile 14*64 missile
/// cutoff (`p_enemy.c:254`) -- pub for the `P_CheckMissileRange` flag
/// ladder (`p_enemy/chase.rs`).
pub const MF2_SHORTMRANGE: u64 = 1 << 1;
/// `spec.md:113` DMGIGNORED, row 2: the source-side "other things
/// ignore its attacks" retaliation blocker (`p_inter.c:1789`) -- pub
/// for the `P_DamageMobj` target-selection arm (`p_inter/damage.rs`).
pub const MF2_DMGIGNORED: u64 = 1 << 2;
/// The radius-attack immunity mask (`spec.md:114` NORADIUSDMG, row 3):
/// pub for the `A_RadiusDamage` pit (`p_enemy/mbf21.rs`), the only
/// engine consumer outside this table.
pub const MF2_NORADIUSDMG: u64 = 1 << 3;
/// `spec.md:116` HIGHERMPROB, row 5: the cyberdemon 160 distance cap
/// (`p_enemy.c:270`) -- pub for the `P_CheckMissileRange` flag ladder.
pub const MF2_HIGHERMPROB: u64 = 1 << 5;
/// `spec.md:118` FORCERADIUSDMG, row 4: the spot-side override that
/// pierces the target-side immunity (`p_map.c:2860`).
pub const MF2_FORCERADIUSDMG: u64 = 1 << 4;
/// `spec.md:120` BOSS, row 9: the heretic-lineage splash immunity
/// (`p_map.c:2860`).
pub const MF2_BOSS: u64 = 1 << 9;
/// `spec.md:117` RANGEHALF, row 6: the halved missile distance
/// (`p_enemy.c:264`) -- pub for the `P_CheckMissileRange` flag ladder.
pub const MF2_RANGEHALF: u64 = 1 << 6;
/// `spec.md:119` NOTHRESHOLD, row 7: the target-side "no targeting
/// threshold" retaliation arm (`p_inter.c:1790`) -- pub for the
/// `P_DamageMobj` target-selection arm.
pub const MF2_NOTHRESHOLD: u64 = 1 << 7;
/// `spec.md:121` LONGMELEE, row 8: the revenant 196-unit
/// melee-preference floor (`p_enemy.c:258`) -- pub for the
/// `P_CheckMissileRange` flag ladder (`p_enemy/chase.rs`).
pub const MF2_LONGMELEE: u64 = 1 << 8;
/// The seven level-boss rows (`spec.md:122-129`, dsda
/// `global.c:293-300`): the `A_BossDeath` gate keys (`p_enemy.c:2644`
/// / `:2662-2706` / `:2731-2744`) -- pub for the flag matrix helper
/// (`p_enemy/mbf21/boss.rs`).
pub const MF2_MAP07BOSS1: u64 = 1 << 10;
pub const MF2_MAP07BOSS2: u64 = 1 << 11;
pub const MF2_E1M8BOSS: u64 = 1 << 12;
pub const MF2_E2M8BOSS: u64 = 1 << 13;
pub const MF2_E3M8BOSS: u64 = 1 << 14;
pub const MF2_E4M6BOSS: u64 = 1 << 15;
pub const MF2_E4M8BOSS: u64 = 1 << 16;
/// `spec.md:130` RIP, row 17: the ripper pass-through (`p_map.c:1081`)
/// -- pub for the `PIT_CheckThing` arm (`p_map/move.rs`).
pub const MF2_RIP: u64 = 1 << 17;
/// `spec.md:131` FULLVOLSOUNDS, row 18: the see/death void-sound pair
/// (`p_enemy.c:1197`, `:2435`) -- pub for the `A_Look` / `A_Scream`
/// arms (`p_enemy/chase.rs` / `death.rs`).
pub const MF2_FULLVOLSOUNDS: u64 = 1 << 18;

/// The `MOBJ_EXT` boot end state: the reset row everywhere, then dsda's
/// per-type init overrides applied on top. Const-eval, so the static is
/// BORN in dsda's end state and the DeHacked applier stays the only
/// runtime writer -- dsda's own order (init once at startup,
/// `d_main.c:1969`, before any `-deh` parse; patches overwrite from
/// there, columns wholesale).
const fn dsda_init_end_state() -> [MobjMbf21; NUMMOBJTYPES]
{
    let mut table = [MOBJ_EXT_DEFAULT; NUMMOBJTYPES];

    // flags2 (dsda/global.c:291-300).
    table[MT_VILE as usize].flags2    = MF2_SHORTMRANGE | MF2_DMGIGNORED | MF2_NOTHRESHOLD;
    table[MT_CYBORG as usize].flags2  = MF2_NORADIUSDMG | MF2_HIGHERMPROB | MF2_RANGEHALF |
                                        MF2_FULLVOLSOUNDS | MF2_E2M8BOSS | MF2_E4M6BOSS;
    table[MT_SPIDER as usize].flags2  = MF2_NORADIUSDMG | MF2_RANGEHALF | MF2_FULLVOLSOUNDS |
                                        MF2_E3M8BOSS | MF2_E4M8BOSS;
    table[MT_SKULL as usize].flags2   = MF2_RANGEHALF;
    table[MT_FATSO as usize].flags2   = MF2_MAP07BOSS1;
    table[MT_BABY as usize].flags2    = MF2_MAP07BOSS2;
    table[MT_BRUISER as usize].flags2 = MF2_E1M8BOSS;
    table[MT_UNDEAD as usize].flags2  = MF2_LONGMELEE | MF2_RANGEHALF;

    // projectile groups (dsda/global.c:302-303).
    table[MT_BRUISER as usize].projectile_group = PG_BARON;
    table[MT_KNIGHT as usize].projectile_group  = PG_BARON;

    // altspeeds (dsda/global.c:305-307).
    table[MT_BRUISERSHOT as usize].altspeed = 20 * FRACUNIT;
    table[MT_HEADSHOT as usize].altspeed    = 20 * FRACUNIT;
    table[MT_TROOPSHOT as usize].altspeed   = 20 * FRACUNIT;

    table
}

/// The mbf21 columns of the `states` table, one entry per state index.
/// Written only by the DeHacked applier (single-threaded boot) and by
/// nothing else -- the `STATEF_SKILL5FAST` seeding rides the const
/// initializer (`dsda_state_ext_end_state`, mirroring dsda's
/// complevel-blind boot seeding, `dsda/global.c:309-310`); read-only
/// afterwards (the C3 consumers, the fast-parms sweep among them).
/// A `-deh`-less boot leaves every entry at dsda's init end state (the
/// reset row plus the demon-state seeding).
pub static mut STATE_EXT: [StateMbf21; NUMSTATES] = dsda_state_ext_end_state();

/// The mbf21 columns of the `mobjinfo` table, one entry per thing type.
///
/// Writer contract: the DeHacked applier is the boot-time writer of
/// this table (single-threaded boot; read-only during play) -- with
/// ONE sanctioned runtime writer joined by the C3-T5 fast-parms
/// consumer: dsda's `G_SetFastMonsters` altspeed swap writes
/// `mobjinfo[i].altspeed` back on every fast-state flip
/// (`g_game.c:2913-2919`: `swap = speed; speed = altspeed; altspeed =
/// swap`), and our `g_game/actions.rs` mirrors that into
/// `MOBJ_EXT[i].altspeed` at the mbf21 tier. The T3c flag mutators do
/// NOT write it -- dsda's `actor->flags2` is a per-thing word
/// (`p_mobj.h:394`) whose mutations two same-type things can diverge
/// on, which a per-type row cannot express, so the bodies mutate the
/// runtime `p_telept::mobj_t::flags2` word instead (the T3c
/// representation ruling, recorded there).  What this column feeds is
/// the spawn-time default copy: `p_mobj/spawn.rs` reads
/// `MOBJ_EXT[type].flags2` into every freshly spawned thing, the same
/// read path dsda's `mobj->flags2 = info->flags2` takes
/// (`p_mobj.c:1740`) -- the runtime word is a COPY, so applier
/// single-writer discipline holds on that column.  A `-deh`-less boot
/// leaves every entry at dsda's init end state (the reset row plus the
/// per-type overrides, `dsda_init_end_state`).
pub static mut MOBJ_EXT: [MobjMbf21; NUMMOBJTYPES] = dsda_init_end_state();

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
    ("TOUCHY", 0x1_00000000),
    ("BOUNCES", 0x2_00000000),
    ("FRIEND", 0x4_00000000),
    ("TRANSLUCENT", 0x40000000)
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
/// The action POINTER carries the C3-landed bodies: rows 0-17 in
/// [`Self::action`] (the whole ACTOR half, `p_enemy/mbf21.rs`) and rows
/// 18-27 in [`Self::weapon_action`] (the WEAPON half,
/// `p_pspr/mbf21.rs` -- the dsda `cptr` slot is unprototyped, so the
/// table mirrors its two call ABIs as two columns). Every row of the
/// 28 carries its body, so the C2 pending-row deferral has no
/// remaining population: a `[CODEPTR]` naming any row resolves
/// tier-blind at apply time, exactly like a vanilla pointer.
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
    /// Rows 0-17 (the whole ACTOR half) carry it; the weapon half's
    /// bodies live in [`Self::weapon_action`] -- dsda's `cptr` is one
    /// UNPROTOTYPED slot that the psprite runner calls with
    /// `(player, psp)` and the mobj runner with `(actor)`, so this
    /// table mirrors the two ABIs as two columns.
    pub action: Option<unsafe extern "C" fn(*mut crate::doom::p_telept::mobj_t)>,
    /// The landed WEAPON body (rows 18-27), in the psprite runner's
    /// `(player_t *, pspdef_t *)` action ABI (`p_pspr.c:124`
    /// `state->action(player, psp)`). Resolved and pointer-matched
    /// through the identical tier-blind path as [`Self::action`].
    pub weapon_action:
        Option<unsafe extern "C" fn(*mut PlayerT, *mut PspdefT)>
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
        action,
        weapon_action: None
    }
}

const fn weapon_bexptr(
    lookup: &'static str,
    argcount: usize,
    default_args: [i64; 8],
    ti_flags: u16,
    weapon_action: Option<
        unsafe extern "C" fn(*mut PlayerT, *mut PspdefT)
    >
) -> BexptrArgs
{
    BexptrArgs
    {
        lookup,
        argcount,
        default_args,
        ti_flags,
        action: None,
        weapon_action
    }
}

/// The 28 new mbf21 codepointers, in dsda's table order
/// (`d_deh.c:1515-1542`); defaults per the same rows (`1 * FRACUNIT`
/// expands to 65536). Every row carries its landed body (actor half in
/// `p_enemy/mbf21.rs`, weapon half in `p_pspr/mbf21.rs`) and resolves
/// at deh apply time tier-blind, exactly like a vanilla pointer; the
/// post-parse pass runs against the row's metadata either way (the
/// patch's intent is knowable from the `[CODEPTR]` line it named), so
/// excess-args errors and default fills behave exactly as the reference
/// computes them.
pub const MBF21_BEXPTRS: &[BexptrArgs] =
&[
    bexptr("A_SpawnObject", 8, [0; 8], TI_ARGS1, Some(crate::doom::p_enemy::mbf21::action_spawn_object)),
    bexptr("A_MonsterProjectile", 5, [0; 8], TI_ARGS1, Some(crate::doom::p_enemy::mbf21::action_monster_projectile)),
    bexptr("A_MonsterBulletAttack", 5, [0, 0, 1, 3, 5, 0, 0, 0], 0, Some(crate::doom::p_enemy::mbf21::action_monster_bullet_attack)),
    bexptr("A_MonsterMeleeAttack", 4, [3, 8, 0, 0, 0, 0, 0, 0], 0, Some(crate::doom::p_enemy::mbf21::action_monster_melee_attack)),
    bexptr("A_RadiusDamage", 2, [0; 8], 0, Some(crate::doom::p_enemy::mbf21::action_radius_damage)),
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
    weapon_bexptr("A_WeaponProjectile", 5, [0; 8], TI_ARGS1, Some(crate::doom::p_pspr::mbf21::action_weapon_projectile)),
    weapon_bexptr("A_WeaponBulletAttack", 5, [0, 0, 1, 5, 3, 0, 0, 0], 0, Some(crate::doom::p_pspr::mbf21::action_weapon_bullet_attack)),
    weapon_bexptr("A_WeaponMeleeAttack", 5, [2, 10, 65536, 0, 0, 0, 0, 0], 0, Some(crate::doom::p_pspr::mbf21::action_weapon_melee_attack)),
    weapon_bexptr("A_WeaponSound", 2, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_weapon_sound)),
    weapon_bexptr("A_WeaponAlert", 0, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_weapon_alert)),
    weapon_bexptr("A_WeaponJump", 2, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_weapon_jump)),
    weapon_bexptr("A_ConsumeAmmo", 1, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_consume_ammo)),
    weapon_bexptr("A_CheckAmmo", 2, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_check_ammo)),
    weapon_bexptr("A_RefireTo", 2, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_refire_to)),
    weapon_bexptr("A_GunFlashTo", 2, [0; 8], 0, Some(crate::doom::p_pspr::mbf21::action_gun_flash_to))
];
/// `TI_ARGS1` (the first arg carries a thing index; `d_deh.c:1414`).
pub const TI_ARGS1: u16 = 1 << TI_ARGSSHIFT;

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::info::{MT_PLAYER, MT_TROOP};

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

        assert_eq!(mask_of("SPECIAL") as i64, MF_SPECIAL);
        assert_eq!(mask_of("SHOOTABLE") as i64, MF_SHOOTABLE);
        assert_eq!(mask_of("TOUCHY") as i64, MF_TOUCHY);
        assert_eq!(mask_of("BOUNCES") as i64, MF_BOUNCES);
        assert_eq!(mask_of("FRIEND") as i64, MF_FRIEND);
        // Positional encoding must agree with dsda's row ORDER: bit 30 = FRIEND.
        assert_eq!(translate_bits(1 << 30, STANDARD_MOBJ_FLAG_MNEMONICS), 0x4_00000000);
        // Patch bit 31 = TRANSLUCENT: the boom-era translucency bit
        // (position 31 -> mask 0x40000000 at bit 30).
        assert_eq!(translate_bits(1 << 31, STANDARD_MOBJ_FLAG_MNEMONICS), 0x40000000);
    }

    #[test]
    fn unknown_mnemonics_surface_distinct_from_live()
    {
        // A matched 0-mask row would not be an unknown token -- but the
        // 64-bit migration gave every standard row a live mask (the
        // boom-era inert TRANSLUCENT row now carries its bit-30 word),
        // so this table has no inert rows left. The caller's warning
        // vector stays empty for fully-recognized spellings.
        let (value, unknown, inert) = decode_mnemonic_bits(
            "SHOOTABLE+TRANSLUCENT+BOGUS",
            STANDARD_MOBJ_FLAG_MNEMONICS
        );

        assert_eq!(value, 0x00000004 | 0x40000000);
        assert_eq!(unknown, vec!["BOGUS"]);
        assert_eq!(inert, vec![] as Vec<&str>);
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

    //* The defaults are dsda's BOOT END STATE, not the bare reset row:
    //* dsda_InitDoom applies the per-type overrides AFTER the reset/copy
    //* loop (global.c:291-307), and its init is complevel-blind
    //* (dsda_InitGlobal dispatches on game mode only, global.c:678-691),
    //* so ours are too. Pinned per row in OUR positional encoding with
    //* the dsda engine words cited (p_mobj.h:492-512).
    #[test]
    fn side_table_defaults_are_the_dsda_init_end_state()
    {
        // The shared lock serializes against the applier suites that
        // write these statics (leave-no-trace discipline).
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // SAFETY: read-only view of one slot each; the lock above
        // guarantees no applier write races the read.
        let mobj = |i: usize| unsafe { std::ptr::addr_of!(MOBJ_EXT[i]).read() };

        // MT_PLAYER stays at the reset row (global.c:268-282).
        let player = mobj(MT_PLAYER as usize);

        assert_eq!(player.flags2, 0);
        assert_eq!(player.infighting_group, 0);
        assert_eq!(player.projectile_group, 0);
        assert_eq!(player.splash_group, 0);
        assert!(player.ripsound == Sfx::None);
        assert_eq!(player.altspeed, NO_ALTSPEED);
        assert_eq!(player.meleerange, MELEERANGE);

        // So does MT_TROOP (the imp -- an un-overridden type), and the
        // STATE_EXT reset row is untouched by the mobj overrides.
        let troop = mobj(MT_TROOP as usize);

        assert_eq!(troop.flags2, 0);
        assert_eq!(troop.altspeed, NO_ALTSPEED);
        assert_eq!(troop.projectile_group, 0);

        let state = unsafe { std::ptr::addr_of!(STATE_EXT[6]).read() };

        assert_eq!(state.args, [0; 8]);
        assert_eq!(state.flags, 0);

        // The eight flags2 rows (global.c:291-300; dsda engine words in
        // the comments, ours positional).
        assert_eq!(mobj(MT_VILE as usize).flags2, 0x086,
            "dsda 0x00200000|0x00400000|0x08000000 = SHORTMRANGE|DMGIGNORED|NOTHRESHOLD");
        assert_eq!(mobj(MT_CYBORG as usize).flags2, 0x4a068,
            "dsda 0x00800000|0x02000000|0x04000000|0x80000000|0x200000000|0x1000000000 = NORADIUSDMG|HIGHERMPROB|RANGEHALF|E2M8BOSS|E4M6BOSS|FULLVOLSOUNDS");
        assert_eq!(mobj(MT_SPIDER as usize).flags2, 0x54048,
            "dsda 0x00800000|0x04000000|0x1000000000|0x100000000|0x400000000 = NORADIUSDMG|RANGEHALF|E3M8BOSS|E4M8BOSS|FULLVOLSOUNDS");
        assert_eq!(mobj(MT_SKULL as usize).flags2, 0x040, "dsda 0x04000000 = RANGEHALF");
        assert_eq!(mobj(MT_FATSO as usize).flags2, 0x400, "dsda 0x10000000 = MAP07BOSS1");
        assert_eq!(mobj(MT_BABY as usize).flags2, 0x800, "dsda 0x20000000 = MAP07BOSS2");
        assert_eq!(mobj(MT_BRUISER as usize).flags2, 0x1000, "dsda 0x40000000 = E1M8BOSS");
        assert_eq!(mobj(MT_UNDEAD as usize).flags2, 0x140,
            "dsda 0x800000000|0x04000000 = LONGMELEE|RANGEHALF");

        // The baron pair shares PG_BARON (global.c:302-303); the three
        // player shots carry dsda's 20 * FRACUNIT altspeed
        // (global.c:305-307).
        assert_eq!(mobj(MT_BRUISER as usize).projectile_group, PG_BARON);
        assert_eq!(mobj(MT_KNIGHT as usize).projectile_group, PG_BARON);
        assert_eq!(mobj(MT_BRUISERSHOT as usize).altspeed, 20 * FRACUNIT);
        assert_eq!(mobj(MT_HEADSHOT as usize).altspeed, 20 * FRACUNIT);
        assert_eq!(mobj(MT_TROOPSHOT as usize).altspeed, 20 * FRACUNIT);

        // The overridden types' OTHER columns stay at the reset row
        // (dsda's init overrides touch only the listed columns).
        let vile = mobj(MT_VILE as usize);

        assert_eq!(vile.infighting_group, 0);
        assert_eq!(vile.splash_group, 0);
        assert!(vile.ripsound == Sfx::None);
        assert_eq!(vile.altspeed, NO_ALTSPEED);
        assert_eq!(vile.meleerange, MELEERANGE);
    }

    //* The override masks must BE the positional rows by name: a drift
    //* between the MF2_ consts and MBF21_MOBJ_FLAG_MNEMONICS would
    //* silently desync the defaults from the encoding the applier
    //* writes (and the C3 consumers read).
    #[test]
    fn override_masks_match_their_mnemonic_rows()
    {
        let mask_of = |name: &str| {
            MBF21_MOBJ_FLAG_MNEMONICS.iter().find(|(n, _)| *n == name).unwrap().1
        };

        assert_eq!(MF2_SHORTMRANGE, mask_of("SHORTMRANGE"));
        assert_eq!(MF2_DMGIGNORED, mask_of("DMGIGNORED"));
        assert_eq!(MF2_NORADIUSDMG, mask_of("NORADIUSDMG"));
        assert_eq!(MF2_HIGHERMPROB, mask_of("HIGHERMPROB"));
        assert_eq!(MF2_RANGEHALF, mask_of("RANGEHALF"));
        assert_eq!(MF2_NOTHRESHOLD, mask_of("NOTHRESHOLD"));
        assert_eq!(MF2_LONGMELEE, mask_of("LONGMELEE"));
        assert_eq!(MF2_MAP07BOSS1, mask_of("MAP07BOSS1"));
        assert_eq!(MF2_MAP07BOSS2, mask_of("MAP07BOSS2"));
        assert_eq!(MF2_E1M8BOSS, mask_of("E1M8BOSS"));
        assert_eq!(MF2_E2M8BOSS, mask_of("E2M8BOSS"));
        assert_eq!(MF2_E3M8BOSS, mask_of("E3M8BOSS"));
        assert_eq!(MF2_E4M6BOSS, mask_of("E4M6BOSS"));
        assert_eq!(MF2_E4M8BOSS, mask_of("E4M8BOSS"));
        assert_eq!(MF2_FULLVOLSOUNDS, mask_of("FULLVOLSOUNDS"));
    }

    //* The C3-T5 seeding rider (the T3d-B residue gap, closed here):
    //* dsda seeds `STATEF_SKILL5FAST` over S_SARG_RUN1..=S_SARG_PAIN2
    //* at boot (`global.c:309-310`), which is what makes the mbf21
    //* fast-parms tics sweep cover exactly the vanilla hardcoded range
    //* on un-patched tables. Pinned inclusive-boundary-exact.
    #[test]
    fn state_ext_seeds_the_demon_skill5fast_rows()
    {
        use crate::doom::info::{S_SARG_PAIN2, S_SARG_RUN1};

        // The shared lock serializes against the applier suites.
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let flags = |i: usize| unsafe { std::ptr::addr_of!(STATE_EXT[i]).read().flags };

        assert_eq!(flags(S_SARG_RUN1 as usize), STATEF_SKILL5FAST, "run1 seeded");
        assert_eq!(flags(S_SARG_PAIN2 as usize), STATEF_SKILL5FAST, "pain2 seeded");

        // Both neighbors stay at the reset row: the seeding is the
        // inclusive reference range, nothing more.
        assert_eq!(flags(S_SARG_RUN1 as usize - 1), 0);
        assert_eq!(flags(S_SARG_PAIN2 as usize + 1), 0);

        // Only the flags column: the args rows keep the reset default.
        let args = unsafe { std::ptr::addr_of!(STATE_EXT[S_SARG_RUN1 as usize]).read().args };

        assert_eq!(args, [0; 8]);
    }
}
