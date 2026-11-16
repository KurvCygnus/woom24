//!
//! Width note: the LCG state is `u32` -- dsda/prboom2 (the matured
//! oracle) store `unsigned int seed[]`, so effective semantics are
//! mod 2^32 on every target; the DOS original is honored, not the
//! LP64-widened `long` reading. The Boom 2.02 / MBF 2.03 per-class
//! random number generator (F2-M3-T2, extended F2-M4-T2): killough's
//! seeded LCG set from `reference/boom/src/m_random.c:73-117` and
//! `reference/mbf/src/m_random.c:73-118`, byte-exact in `u32`
//! arithmetic. ONE LCG per RNG class: each of the 49 frozen Boom
//! classes (plus `pr_misc`, plus the `pr_all_in_one` collapse bucket)
//! owns an independently seeded state, so a stray or reordered
//! draw desynchronizes only its own class instead of the whole stream --
//! the entire point of the Boom rewrite. MBF APPENDS 12 classes to the
//! enum's end (`mbf m_random.h:110-121`, frozen order; the header
//! comment at `mbf m_random.h:50-58` pins the discipline), growing
//! `NUM_PR_CLASS` 50 -> 62 without touching a Boom-class ordinal. dsda
//! APPENDS THREE MORE in the same spot ("Start new entries -- add new
//! entries below", `dsda m_random.h:126-129`): `pr_heretic` #63 /
//! `pr_mbf21` #64 / `pr_hexen` #65 (F3-C C3-T3d-A). They are PLAIN
//! CHAINED CLASSES -- `P_Random` branches per class only on `pr_misc`
//! (cursor choice + collapse exemption, `dsda m_random.c:108-119`);
//! every other class takes the identical LCG step
//! `seed*1664525 + 221297 + class*2` and the identical
//! `(old >> 20) & 255` return (`:122-144`), so the tail needs no new
//! draw logic, only three more frozen ordinals. Nothing in this tree
//! draws the new classes yet: `pr_mbf21`'s consumers are the mbf21
//! attack codepointers (the C3 spawn/attack batch, next task) and
//! dsda's `pr_heretic`/`pr_hexen` draws (`HITDICE`, `P_SubRandom`,
//! `P_UseHexenRNG`, `m_random.h:160-161`, `m_random.c:202-215`) belong
//! to tiers this project does not target -- zero behavior change at
//! every complevel until those bodies land.
//!
//! ## Original Fn Name Mapping
//!
//! | Original (C) | New location | Notes |
//! |--------------|--------------|-------|
//! | `pr_class_t` | [`PrClass`] | the enum order is FROZEN (`boom m_random.h:42-56`: "Changing the order of this list breaks all previous versions' demos"); explicit discriminants pin it. MBF appends `pr_opendoor`..`pr_defect` after `pr_all_in_one` (`mbf m_random.h:110-121`; `pr_targetsearch`/`pr_threshold` are reserved -- no call site in `reference/mbf/src`); dsda appends `pr_heretic`/`pr_mbf21`/`pr_hexen` after `pr_defect` (`dsda m_random.h:126-129`) |
//! | `NUMPRCLASS` | [`NUM_PR_CLASS`] | 65: Boom's 50 (`boom m_random.h:108-112`) + MBF's 12 appended (`mbf m_random.h:110-121`) + dsda's 3-class tail (`dsda m_random.h:126-129`, `NUMPRCLASS` counts all 65 there) |
//! | `rng.seed[]` | [`BOOM_SEED`] | the per-class LCG states (`boom m_random.h:116-119`) |
//! | `P_Random(pr_class_t)` | [`draw`] | the LCG step; the `demo_compatibility` rndtable arm (`boom m_random.c:104-105`) is unreachable in this port -- the Boom tier is reachable only through Boom-format demos (or forced `-complevel boom`), where `demo_compatibility` is false by construction (`boom g_game.c:1993`) |
//! | `M_ClearRandom` seed half | [`reseed`] | `seed = rngseed*2+1`, then `seed *= 69069` per class in enum order (`boom m_random.c:126-133`; MBF's loop is the identical chain over 62 entries, `mbf m_random.c:127-134` -- PREFIX-STABLE: classes 0..50 receive Boom's exact seeds, so no Boom sequence can move; pinned by test) |
//! | `rngseed` | [`rngseed`] | read from the latched Boom demo options (`compat::demo::boom_options`, the demo's bytes 10-13 big-endian); Boom's global default 1993 otherwise (`boom m_random.c:71`) |
//! | `demo_insurance` | [`demo_insurance`] | the demo's byte 9 during playback (`boom g_game.c:1871`); Boom's cfg default maps to 0 outside one |
//!
//! The `demo_insurance` semantics (`boom m_random.c:95-96, 113-114`):
//! when 0, every class except `pr_misc` collapses onto `pr_all_in_one`
//! (one shared stream -- Boom 2.02's unstable default); when nonzero, each
//! class keeps its own seed AND every draw adds
//! `(gametic - levelstarttic) * 7` -- the level-start shuffle that makes
//! recordings robust to level-entry RNG divergence. Playback uses the
//! demo's byte, so both shapes are reachable exactly as Boom produced
//! them. MBF's ONE P_Random delta swaps the shuffle's tic for killough's
//! `basetic` (`mbf m_random.c:112-115`, "killough 9/29/98: but use
//! basetic now instead of levelstarttic"): at the Mbf tier the insured
//! draw adds `(gametic - basetic) * 7`, gated on the `MbfRngClasses`
//! capability so the graduated module never matches the tier.
use crate::doom::d_loop::gametic;
use crate::doom::g_game::basetic;
use crate::doom::g_game::levelstarttic;
use std::ffi::c_int;
use super::state::{prndindex, rndindex};

/// The RNG classes, in Boom's FROZEN enum order
/// (`reference/boom/src/m_random.h:58-113`), extended by MBF's 12
/// appended classes (`reference/mbf/src/m_random.h:110-121`) and dsda's
/// 3-class tail (`reference/dsda-doom/prboom2/src/m_random.h:126-129`).
/// The ordinal
/// IS demo-visible state: it picks the LCG seed and feeds the
/// `+ class*2` addend (`boom m_random.c:102`), so reordering or removing
/// entries breaks every Boom demo ever recorded -- MBF's own header
/// comment pins the same discipline ("Keep all current entries ... the
/// same", `mbf m_random.h:50-58`) and appends strictly at the end, which
/// is what keeps the seed chain prefix-stable. `pr_genlift` belonged to
/// Boom's generalized lifts (`boom p_genlin.c:555`) and had no callsite
/// in this port until F3-B item 1b landed the p_genlin lift spawner;
/// the class was kept in the frozen order throughout.
///
/// Note the cursor split vs vanilla: every class EXCEPT `pr_misc` ticks
/// `rndindex`; `pr_misc` (the presentation/miscellaneous class, what
/// Boom's `M_Random()` macro maps to) ticks `prndindex`
/// (`boom m_random.c:84-86`) -- the mirror image of vanilla, where the
/// simulation ticked `prndindex`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrClass
{
    /// `pr_skullfly` (#0) -- lost-soul skull-slam contact damage.
    SkullFly = 0,
    /// `pr_damage` (#1) -- missile-vs-thing contact damage.
    Damage = 1,
    /// `pr_crush` (#2) -- crusher victim momentum.
    Crush = 2,
    /// `pr_genlift` (#3) -- Boom generalized lift status coin
    /// (`P_Random(pr_genlift)&1` seeds the perpetual lift's start
    /// direction, `boom p_genlin.c:555`; consumed by the p_genlin lift
    /// spawner since F3-B item 1b).
    GenLift = 3,
    /// `pr_killtics` (#4) -- corpse death-tic jitter.
    Killtics = 4,
    /// `pr_damagemobj` (#5) -- the hit-fall-over coin in `P_DamageMobj`.
    DamageMobj = 5,
    /// `pr_painchance` (#6) -- the pain-state chance roll.
    PainChance = 6,
    /// `pr_lights` (#7) -- flicker / flash / strobe light durations.
    Lights = 7,
    /// `pr_explode` (#8) -- missile death-tic jitter.
    Explode = 8,
    /// `pr_respawn` (#9) -- nightmare monster respawn coin.
    Respawn = 9,
    /// `pr_lastlook` (#10) -- spawn-time `lastlook` target-search start.
    LastLook = 10,
    /// `pr_spawnthing` (#11) -- map-thing spawn tic jitter.
    SpawnThing = 11,
    /// `pr_spawnpuff` (#12) -- bullet puff placement + jitter.
    SpawnPuff = 12,
    /// `pr_spawnblood` (#13) -- blood splat placement + jitter.
    SpawnBlood = 13,
    /// `pr_missile` (#14) -- missile spawn tic jitter.
    Missile = 14,
    /// `pr_shadow` (#15) -- fuzz-target missile aim jitter.
    Shadow = 15,
    /// `pr_plats` (#16) -- plat raise status coin.
    Plats = 16,
    /// `pr_punch` (#17) -- fist damage roll.
    Punch = 17,
    /// `pr_punchangle` (#18) -- fist aim jitter pair.
    PunchAngle = 18,
    /// `pr_saw` (#19) -- chainsaw damage + aim jitter triple.
    Saw = 19,
    /// `pr_plasma` (#20) -- plasma rifle muzzle-flash coin.
    Plasma = 20,
    /// `pr_gunshot` (#21) -- bullet damage roll.
    GunShot = 21,
    /// `pr_misfire` (#22) -- non-accurate bullet aim jitter pair.
    Misfire = 22,
    /// `pr_shotgun` (#23) -- SSG pellet damage + jitter quintuple.
    Shotgun = 23,
    /// `pr_bfg` (#24) -- BFG spray damage ladder.
    Bfg = 24,
    /// `pr_slimehurt` (#25) -- radiation-suit nukage damage bypass.
    SlimeHurt = 25,
    /// `pr_dmspawn` (#26) -- deathmatch spawn spot selection.
    DmSpawn = 26,
    /// `pr_missrange` (#27) -- monster missile-opening gate.
    MissRange = 27,
    /// `pr_trywalk` (#28) -- walk success `movecount` init.
    TryWalk = 28,
    /// `pr_newchase` (#29) -- chase-direction swap coin.
    NewChase = 29,
    /// `pr_newchasedir` (#30) -- chase-direction sweep coin.
    NewChaseDir = 30,
    /// `pr_see` (#31) -- look/chase sound variant + active-sound gate.
    See = 31,
    /// `pr_facetarget` (#32) -- shadow-target aim jitter pair.
    FaceTarget = 32,
    /// `pr_posattack` (#33) -- zombieman shot jitter + damage.
    PosAttack = 33,
    /// `pr_sposattack` (#34) -- shotgun-guy shot jitter + damage.
    SPosAttack = 34,
    /// `pr_cposattack` (#35) -- chaingunner shot jitter + damage.
    CPosAttack = 35,
    /// `pr_spidrefire` (#36) -- mastermind refire gate.
    SpidRefire = 36,
    /// `pr_troopattack` (#37) -- imp melee damage.
    TroopAttack = 37,
    /// `pr_sargattack` (#38) -- demon melee damage.
    SargAttack = 38,
    /// `pr_headattack` (#39) -- cacodemon melee damage.
    HeadAttack = 39,
    /// `pr_bruisattack` (#40) -- baron melee damage.
    BruisAttack = 40,
    /// `pr_tracer` (#41) -- revenant smoke-puff jitter.
    Tracer = 41,
    /// `pr_skelfist` (#42) -- skeleton melee damage.
    SkelFist = 42,
    /// `pr_scream` (#43) -- death-sound variant.
    Scream = 43,
    /// `pr_brainscream` (#44) -- brain-spit rocket column jitter.
    BrainScream = 44,
    /// `pr_cposrefire` (#45) -- chaingunner refire gate.
    CPosRefire = 45,
    /// `pr_brainexp` (#46) -- brain explosion cube jitter.
    BrainExp = 46,
    /// `pr_spawnfly` (#47) -- spawn-cube monster pick.
    SpawnFly = 47,
    /// `pr_misc` (#48) -- the presentation/miscellaneous class: Boom's
    /// `M_Random()` mapping, exempt from the `pr_all_in_one` collapse and
    /// the only class that ticks `prndindex`.
    Misc = 48,
    /// `pr_all_in_one` (#49) -- the collapse bucket every non-`pr_misc`
    /// class shares while `demo_insurance` is 0.
    AllInOne = 49,
    //* MBF's 12 appended classes (`mbf m_random.h:110-121`, the header's
    //* own "Start new entries -- add new entries below" section). NO
    //* consumer draws from these until F2-M4-T4 wires the friend/enemy
    //* AI (T5 owns `pr_opendoor`'s door-stuck arm); the variants, seeds
    //* and vectors land here so the chain is already 62 wide.
    /// `pr_opendoor` (MBF #51, ordinal 50) -- the door-stuck retry coin
    /// replacing Boom's `pr_trywalk` draw (`mbf p_enemy.c:416-417`).
    OpenDoor = 50,
    /// `pr_targetsearch` (MBF #52, ordinal 51) -- RESERVED: no call site
    /// anywhere in `reference/mbf/src` (grep clean); kept for frozen-order
    /// fidelity, never observed.
    TargetSearch = 51,
    /// `pr_friends` (MBF #53, ordinal 52) -- the friend-target census in
    /// `P_LookForTargets` (`mbf p_enemy.c:908`).
    Friends = 52,
    /// `pr_threshold` (MBF #54, ordinal 53) -- RESERVED: no call site
    /// anywhere in `reference/mbf/src` (grep clean); kept for frozen-order
    /// fidelity, never observed.
    Threshold = 53,
    /// `pr_skiptarget` (MBF #55, ordinal 54) -- the `P_SetTarget`
    /// target-switch skip (`mbf p_enemy.c:742`).
    SkipTarget = 54,
    /// `pr_enemystrafe` (MBF #56, ordinal 55) -- the backing-away strafe
    /// roll (`mbf p_enemy.c:685`).
    EnemyStrafe = 55,
    /// `pr_avoidcrush` (MBF #57, ordinal 56) -- the avoid-hazard chase
    /// direction gate (`mbf p_enemy.c:470`).
    AvoidCrush = 56,
    /// `pr_stayonlift` (MBF #58, ordinal 57) -- the stay-on-lift chase
    /// gate (`mbf p_enemy.c:465`).
    StayOnLift = 57,
    /// `pr_helpfriend` (MBF #59, ordinal 58) -- the friend help call gate
    /// (`mbf p_enemy.c:966`).
    HelpFriend = 58,
    /// `pr_dropoff` (MBF #60, ordinal 59) -- the controlled-dropoff /
    /// dog ledge-jump coin (`mbf p_enemy.c:456`).
    Dropoff = 59,
    /// `pr_randomjump` (MBF #61, ordinal 60) -- the DEH-only
    /// `A_RandomJump` codepointer (`mbf p_enemy.c:2537-2541`); dormant
    /// without the DEH tier.
    RandomJump = 60,
    /// `pr_defect` (MBF #62, ordinal 61) -- the infighting defect roll
    /// (`mbf p_enemy.c:187-188`).
    Defect = 61,
    //* dsda's 3-class tail (`dsda m_random.h:126-129`, the header's own
    //* "Start new entries -- add new entries below" continuation after
    //* MBF's batch). NO consumer draws from these until the C3 spawn/
    //* attack pointer batch lands (`pr_mbf21`); `pr_heretic`/`pr_hexen`
    //* have no consumer in any tier this project targets (dsda's own
    //* draws are heretic/hexen-tier helpers, `m_random.c:160-161,
    //* 202-215`). The variants, seeds and vectors land here so the
    //* chain is already 65 wide -- the M4-T2 append posture, reused.
    /// `pr_heretic` (dsda #63, ordinal 62) -- RESERVED here: dsda's
    /// heretic dice class (`HITDICE` / `P_SubRandom`,
    /// `m_random.h:160-161`, `m_random.c:204-208`); no call site in any
    /// tier this project targets, kept for frozen-order fidelity.
    Heretic = 62,
    /// `pr_mbf21` (dsda #64, ordinal 63) -- the mbf21 attack-pointers
    /// class: dsda's `A_MonsterBulletAttack` / `A_MonsterMeleeAttack`
    /// damage rolls and the `P_RandomHitscanAngle`/`P_RandomHitscanSlope`
    /// spread pairs all draw here (`p_enemy.c:3345-3347`, `:3383`;
    /// `m_random.c:170-200`). Consumers land with the C3 attack batch;
    /// nothing draws it yet.
    Mbf21 = 63,
    /// `pr_hexen` (dsda #65, ordinal 64) -- RESERVED here: dsda's
    /// hexen-table class (`P_UseHexenRNG` swaps the compat rndtable,
    /// `m_random.c:212-215`); the compat rndtable arm is unreachable in
    /// this port (see [`draw`]) and no tier this project targets draws
    /// the class -- kept for frozen-order fidelity.
    Hexen = 64
}

/// `NUMPRCLASS`: every LCG state, `pr_misc` and the collapse bucket
/// included -- Boom's 50 (`boom m_random.h:112`) plus MBF's 12 appended
/// classes (`mbf m_random.h:110-121`, `NUMPRCLASS` = 62 there) plus
/// dsda's 3-class tail (`dsda m_random.h:126-129`, `NUMPRCLASS` = 65
/// there). The growth is purely additive: `reseed`'s chain just runs 3
/// steps further, leaving seeds 0..62 byte-identical to the M4-T2 tree.
pub const NUM_PR_CLASS: usize              = 65;

/// Every class in frozen order -- the tests' iteration spine (the array
/// order is itself asserted against the discriminants, so the enum and
/// the table cannot drift apart).
#[cfg(test)]
const ALL_CLASSES: [PrClass; NUM_PR_CLASS] =
    [
        PrClass::SkullFly,
        PrClass::Damage,
        PrClass::Crush,
        PrClass::GenLift,
        PrClass::Killtics,
        PrClass::DamageMobj,
        PrClass::PainChance,
        PrClass::Lights,
        PrClass::Explode,
        PrClass::Respawn,
        PrClass::LastLook,
        PrClass::SpawnThing,
        PrClass::SpawnPuff,
        PrClass::SpawnBlood,
        PrClass::Missile,
        PrClass::Shadow,
        PrClass::Plats,
        PrClass::Punch,
        PrClass::PunchAngle,
        PrClass::Saw,
        PrClass::Plasma,
        PrClass::GunShot,
        PrClass::Misfire,
        PrClass::Shotgun,
        PrClass::Bfg,
        PrClass::SlimeHurt,
        PrClass::DmSpawn,
        PrClass::MissRange,
        PrClass::TryWalk,
        PrClass::NewChase,
        PrClass::NewChaseDir,
        PrClass::See,
        PrClass::FaceTarget,
        PrClass::PosAttack,
        PrClass::SPosAttack,
        PrClass::CPosAttack,
        PrClass::SpidRefire,
        PrClass::TroopAttack,
        PrClass::SargAttack,
        PrClass::HeadAttack,
        PrClass::BruisAttack,
        PrClass::Tracer,
        PrClass::SkelFist,
        PrClass::Scream,
        PrClass::BrainScream,
        PrClass::CPosRefire,
        PrClass::BrainExp,
        PrClass::SpawnFly,
        PrClass::Misc,
        PrClass::AllInOne,
        //* MBF's 12 appended (`mbf m_random.h:110-121`), frozen order.
        PrClass::OpenDoor,
        PrClass::TargetSearch,
        PrClass::Friends,
        PrClass::Threshold,
        PrClass::SkipTarget,
        PrClass::EnemyStrafe,
        PrClass::AvoidCrush,
        PrClass::StayOnLift,
        PrClass::HelpFriend,
        PrClass::Dropoff,
        PrClass::RandomJump,
        PrClass::Defect,
        //* dsda's 3-class tail (`dsda m_random.h:126-129`), frozen order.
        PrClass::Heretic,
        PrClass::Mbf21,
        PrClass::Hexen
    ];

/// Boom's compiled-in default seed (`boom m_random.c:71`) -- what a fresh
/// (non-demo) Boom-tier session runs with; the cfg seed plumbing is not
/// ported in F2-M3.
const DEFAULT_RNG_SEED: u32                = 1993;

/// The engine's Boom seed default, shared with the recording writer
/// (F2-M3-T6): the value a fresh Boom-tier session reseeds from and the
/// `rngseed` bytes a Boom recording writes -- one constant for both so a
/// recorded header can never disagree with the seed the session used.
pub(crate) fn default_rng_seed() -> u32 { DEFAULT_RNG_SEED }

//* The per-class LCG states (`rng.seed`, `boom m_random.h:116-119`).
//* Zero until the first `M_ClearRandom`, exactly like Boom's BSS image.
static mut BOOM_SEED: [u32; NUM_PR_CLASS] = [0; NUM_PR_CLASS];

/// The seed source: the latched Boom demo's `rngseed` while a Boom demo
/// is in play, Boom's compiled-in default otherwise. Read once per
/// `M_ClearRandom` -- mirrors Boom's global being written by
/// `G_ReadOptions` before `G_InitNew` reseeds (`boom g_game.c:1875-1884`).
fn rngseed() -> u32 { crate::doom::compat::demo::boom_options().map(|o| o.rngseed).unwrap_or(DEFAULT_RNG_SEED) }

/// The `demo_insurance` latch: the latched Boom demo's byte 9 during
/// playback (`boom g_game.c:1871`), 0 otherwise -- the collapse shape.
fn demo_insurance() -> u32 { crate::doom::compat::demo::boom_options().map(|o| o.demo_insurance as u32).unwrap_or(0) }

/// Seed every class's LCG (`M_ClearRandom`'s arithmetic,
/// `boom m_random.c:126-133`): `s = rngseed*2+1`, then one
/// `s *= 69069` step per class in frozen order. Called from
/// `random.rs`'s `M_ClearRandom` before the cursors zero, exactly where
/// Boom's `G_InitNew` lands on every new game / demo start.
pub fn reseed()
{
    let mut s = rngseed().wrapping_mul(2).wrapping_add(1);

    unsafe 
    {
        for i in 0..NUM_PR_CLASS
        {
            s =            s.wrapping_mul(69069);
            BOOM_SEED[i] = s;
        }
    }
}

/// Boom's `P_Random(pr_class)` draw (`boom m_random.c:73-117`), in the
/// exact C statement order:
///
/// 1. tick ONE compatibility cursor, chosen by the ORIGINAL class
///    (`pr_misc` -> `prndindex`, everything else -> `rndindex`,
///    `:84-86`) -- unconditional, so the state-hash words keep moving at
///    Boom tier too;
/// 2. collapse the class onto `pr_all_in_one` when `demo_insurance` is 0
///    and the class is not `pr_misc` (`:95-96`);
/// 3. LCG step the collapsed class's seed:
///    `seed = seed*1664525 + 221297 + class*2` (all mod 2^32, `:102`);
/// 4. return `(old_seed >> 20) & 255`, plus the insured level-start
///    shuffle `* 7`: `(gametic - levelstarttic)` at Boom (`:107-116`),
///    `(gametic - basetic)` at Mbf (`mbf m_random.c:107-118` -- the
///    `MbfRngClasses` capability selects the anchor, the graduated
///    module never matches the tier).
///
/// The `demo_compatibility` rndtable arm (`:104-105`) is deliberately
/// absent: the Boom tier is only ever entered for Boom-format demos (or
/// forced `-complevel boom`), where `demo_compatibility` is false by
/// construction (`boom g_game.c:1993`) -- the vanilla rndtable walk lives
/// in `random.rs`'s `P_Random`, unchanged.
pub fn draw(class: PrClass) -> c_int
{
    unsafe 
    {
        if class == PrClass::Misc { prndindex = prndindex.wrapping_add(1) & 0xFF; }
        else { rndindex = rndindex.wrapping_add(1) & 0xFF; }

        let insured    = demo_insurance() != 0;
        let seed_class = if class != PrClass::Misc && !insured { PrClass::AllInOne }
            else { class };
        let slot       = seed_class as usize;
        let boom       = BOOM_SEED[slot];

        BOOM_SEED[slot] = boom.wrapping_mul(1664525).wrapping_add(221297).wrapping_add((slot as u32) * 2);

        let mut r = boom >> 20;

        if insured
        {
            //* MBF swapped the shuffle's tic anchor: killough's `basetic`
            //* instead of Boom's `levelstarttic` (`mbf m_random.c:112-115`
            //* vs `boom m_random.c:109-114`). Feature-gated -- the switch
            //* is inert at every tier below Mbf, so all Boom-tier
            //* insured sequences are unchanged (the prefix pin proves
            //* it). `basetic` is written by the MBF-gated lifecycle
            //* writers in `g_game::state` (demo load `mbf g_game.c:947`,
            //* new game `:1909`, pause compensation `:1464-1472`; F2-M4
            //* wave review M1); the RNG tests drive it directly.
            let base = if crate::doom::compat::queries::mbf_rng_classes() { basetic }
                else { levelstarttic };

            r = r.wrapping_add(gametic.wrapping_sub(base).wrapping_mul(7) as u32);
        }

        (r & 255) as c_int
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::c_int;

    use super::{draw, reseed, ALL_CLASSES, PrClass, NUM_PR_CLASS};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};

    use crate::doom::compat::queries::mbf_rng_classes;

    use crate::doom::d_loop::gametic;

    use crate::doom::g_game::{basetic, levelstarttic};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::m_random::state::{prndindex, rndindex};

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// Restores the RNG-adjacent statics the tests touch: the Boom demo
    /// latch, the live tier (pinned to Boom -- the `levelstarttic`
    /// addend; Mbf-tier tests re-latch after), the tier-independent
    /// cursors, and the tic triple. Call under the engine lock; run
    /// `reseed()` after for a known seed state.
    fn reset_rng_state()
    {
        clear_boom_demo_state();
        set_live_complevel(Complevel::Boom);

        unsafe 
        {
            prndindex =     0;
            rndindex =      0;
            gametic =       0;
            levelstarttic = 0;
            basetic =       0;
        }
    }

    /// Latches demo options with the given seed / insurance byte.
    fn latch_options(rngseed: u32, demo_insurance: u8)
        { latch_boom_demo_state(false, BoomOptions { rngseed, demo_insurance, ..Default::default() }); }

    /// Clears the Boom demo latch and restores the Vanilla tier when the
    /// test exits. The latched options block is global state other tests
    /// observe through the semantic queries (`P_CalcHeight` reads
    /// `player_bobbing`, the per-class RNG dispatch reads the tier):
    /// Drop also covers the panic path, so a failing test cannot leak
    /// the latch -- or a non-Vanilla tier -- into the rest of the
    /// binary.
    struct ClearBoomLatch;

    impl Drop for ClearBoomLatch
    {
        fn drop(&mut self)
        {
            clear_boom_demo_state();
            set_live_complevel(Complevel::Vanilla);
        }
    }

    /// The class table is the frozen order: the ordinal picks the seed
    /// slot AND the `+ class*2` LCG addend (`boom m_random.c:102`), so a
    /// reordering would silently reshuffle every Boom demo. The Boom
    /// extremes pin the documented ordinals (`pr_misc` 48,
    /// `pr_all_in_one` 49), MBF's appended extremes pin theirs
    /// (`pr_opendoor` 50, `pr_defect` 61, `mbf m_random.h:110-121`),
    /// dsda's tail pins the continuation (`pr_heretic` 62, `pr_mbf21`
    /// 63, `pr_hexen` 64, `dsda m_random.h:126-129` -- the header's
    /// 1-based comments call them #63/#64/#65), and the
    /// table/discriminant agreement check catches any drift in
    /// between -- the whole 65-wide table, Boom prefix and both
    /// extensions.
    #[test]
    fn class_ordinals_are_frozen()
    {
        assert_eq!(PrClass::SkullFly as usize, 0);
        assert_eq!(PrClass::Misc as usize, 48);
        assert_eq!(PrClass::AllInOne as usize, 49);
        assert_eq!(PrClass::OpenDoor as usize, 50);
        assert_eq!(PrClass::Defect as usize, 61);
        assert_eq!(PrClass::Heretic as usize, 62);
        assert_eq!(PrClass::Mbf21 as usize, 63);
        assert_eq!(PrClass::Hexen as usize, 64);
        assert_eq!(NUM_PR_CLASS, 65);

        for (i, class) in ALL_CLASSES.iter().enumerate()
        {
            assert_eq!(*class as usize, i, "ALL_CLASSES[{i}] drifted off the frozen ordinal");
        }
    }

    /// The seed chain reproduces `M_ClearRandom`'s arithmetic by hand for
    /// the default seed 1993: `s = 1993*2+1 = 3987`, then
    /// `s *= 69069` per class. First, second, mid and last Boom links
    /// are pinned -- and the extension links prove the chain merely
    /// CONTINUES (`mbf m_random.c:127-134` runs the identical loop to
    /// 62, dsda's `m_random.c:154-161` to `NUMPRCLASS` = 65):
    /// `seed[50]`/`seed[61]` are chain steps 51/62 and the dsda tail's
    /// `seed[62]`/`seed[63]`/`seed[64]` are steps 63/64/65 of the SAME
    /// recurrence, hand-computed from the reference constants -- so the
    /// append cannot have moved a prefix link (steps 1..62 are inputs
    /// to nothing but themselves).
    #[test]
    fn reseed_follows_the_reference_chain()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        reseed();

        unsafe 
        {
            assert_eq!(super::BOOM_SEED[0], 0x1069_EFB7);
            assert_eq!(super::BOOM_SEED[1], 0x75B8_408B);
            assert_eq!(super::BOOM_SEED[25], 0x0571_EEAB);
            assert_eq!(super::BOOM_SEED[48], 0xBDB3_B8F7);
            assert_eq!(super::BOOM_SEED[49], 0xC246_A8CB);
            assert_eq!(super::BOOM_SEED[50], 0xD1F2_798F);
            assert_eq!(super::BOOM_SEED[61], 0xF234_325B);
            assert_eq!(super::BOOM_SEED[62], 0xCCB5_F1DF);
            assert_eq!(super::BOOM_SEED[63], 0x1CDA_0293);
            assert_eq!(super::BOOM_SEED[64], 0x2F48_86B7);
        }
    }

    /// Draws run through the collapsed `pr_all_in_one` stream while
    /// uninsured: every non-`pr_misc` class draws the SAME evolving
    /// sequence, and it matches the hand-computed LCG
    /// (`seed = seed*1664525 + 221297 + 98`, return `(old >> 20) & 255`).
    #[test]
    fn uninsured_classes_collapse_onto_all_in_one()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        reseed();

        let expected: [c_int; 10] = [36, 10, 193, 98, 219, 53, 91, 132, 22, 212];

        for (i, want) in expected.iter().enumerate()
        {
            let class = if i % 2 == 0 { PrClass::Damage }
                else { PrClass::Saw };

            assert_eq!(draw(class), *want, "collapsed draw {i}");
        }
    }

    /// `pr_misc` never collapses: its seed is its own and the addend is
    /// `+96`, so the sequence differs from the collapsed stream.
    #[test]
    fn misc_class_keeps_its_own_seed()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        reseed();

        let expected: [c_int; 6] = [219, 223, 101, 18, 59, 213];

        for (i, want) in expected.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Misc), *want, "misc draw {i}");
        }
    }

    /// Insurance keeps every class on its own seed: with the tic shuffle
    /// neutralized (`gametic == levelstarttic`), the FIRST draw of each
    /// class is exactly `(seed[class] >> 20) & 255` -- the full 50-class
    /// Boom vector over the default seed chain. THE F2-M3-ERA VECTOR,
    /// byte-frozen: it must pass unchanged over the 62-entry chain
    /// (F2-M4-T2's prefix-stability proof, witness 1 of 2 -- witness 2
    /// is the cross-tier script pin below).
    #[test]
    fn insured_per_class_first_draws_match_the_reference()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        let expected: [c_int; 50] =
            [
                6,
                91,
                5,
                192,
                62,
                76,
                132,
                29,
                133,
                108,
                11,
                74,
                199,
                55,
                101,
                249,
                58,
                167,
                192,
                72,
                138,
                215,
                54,
                218,
                126,
                87,
                64,
                32,
                0,
                46,
                30,
                217,
                161,
                143,
                50,
                183,
                135,
                58,
                66,
                65,
                203,
                144,
                176,
                216,
                72,
                85,
                163,
                243,
                219,
                36
            ];

        for (cls, want) in expected.iter().enumerate()
        {
            assert_eq!(draw(ALL_CLASSES[cls]), *want, "class {cls} first draw");
        }
    }

    /// The insured level-start shuffle: each draw adds
    /// `(gametic - levelstarttic) * 7` before the `& 255` mask
    /// (`boom m_random.c:113-114`; the tier is pinned Boom by
    /// `reset_rng_state`, so the addend's anchor is `levelstarttic`). A
    /// 3-tic delta shifts the same seed
    /// state's draw by exactly 21 (mod 256), a 12-tic delta by 84; each
    /// probe reseeds so all three reads consume the same LCG state.
    #[test]
    fn insurance_adds_the_tic_shuffle()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;
        let probe       =
            |
                delta_tics: i32
            | 
            {
                reset_rng_state();
                latch_options(1993, 2);
                reseed();

                unsafe 
                {
                    levelstarttic = 100;
                    gametic =       100 + delta_tics;
                }

                draw(PrClass::Damage)
            };
        let base        = probe(0);

        assert_eq!(base, 91);
        assert_eq!(probe(3), (base + 21) & 255);
        assert_eq!(probe(12), (base + 84) & 255);
    }

    /// The cursor split (`boom m_random.c:84-86`): non-`pr_misc` classes
    /// tick `rndindex`, `pr_misc` ticks `prndindex` -- the mirror of the
    /// vanilla assignment. Cursor values keep the masked 0..=255 walk.
    #[test]
    fn cursor_split_mirrors_boom()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        reseed();
        draw(PrClass::Damage);
        draw(PrClass::Damage);

        let (rnd, prnd) = unsafe { (rndindex, prndindex) };

        assert_eq!(rnd, 2);
        assert_eq!(prnd, 0);
        draw(PrClass::Misc);

        let (rnd, prnd) = unsafe { (rndindex, prndindex) };

        assert_eq!(rnd, 2);
        assert_eq!(prnd, 1);
    }

    /// Determinism smoke (F2-M3 gate): a fixed seed produces the exact
    /// same mixed-class sequence across a full state reset -- the shape
    /// the Boom demo roundtrip (F2-M3-T6) will rely on. Also pins a
    /// custom seed (0xDEADBEEF) against its hand-computed prefix, so the
    /// seed-to-chain path is covered beyond the default.
    #[test]
    fn fixed_seed_replays_identically()
    {
        let _g                    = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch           = ClearBoomLatch;
        let script: [PrClass; 12] =
            [
                PrClass::SpawnFly,
                PrClass::Punch,
                PrClass::FaceTarget,
                PrClass::See,
                PrClass::Shotgun,
                PrClass::Bfg,
                PrClass::Misc,
                PrClass::Crush,
                PrClass::Lights,
                PrClass::Respawn,
                PrClass::SpawnThing,
                PrClass::MissRange
            ];
        let run                   = |
        | 
        {
            reset_rng_state();
            latch_options(0xDEAD_BEEF, 0);
            reseed();
            script.map(draw)
        };
        let first                 = run();
        let second                = run();

        assert_eq!(first, second);
        assert_eq!(first, [49, 34, 177, 215, 235, 6, 0, 240, 173, 127, 239, 187]);
    }

    //* --- MBF extension (F2-M4-T2): the 12 appended classes, the
    //* prefix-stability proof and the `basetic` insurance switch.
    /// MBF's 12 appended classes draw from their own insured seeds: with
    /// the tic shuffle neutralized, the FIRST draw of each is
    /// `(seed[class] >> 20) & 255` where `seed[class]` is chain steps
    /// 51-62 of the SAME `rngseed*2+1; *= 69069` recurrence
    /// (`mbf m_random.c:127-134` loops it to `NUMPRCLASS` = 62). The
    /// vector is hand-computed from the reference constants; the Mbf
    /// tier is latched exactly as the g_game caller does (the Boom-prefix
    /// options + `set_live_complevel(Mbf)`, g_game/demo.rs).
    #[test]
    fn mbf_classes_first_draws_match_the_reference()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        set_live_complevel(Complevel::Mbf);
        reseed();

        let expected: [c_int; 12] = [31, 142, 16, 146, 6, 192, 68, 2, 22, 137, 51, 35];

        for (i, want) in expected.iter().enumerate()
        {
            assert_eq!(draw(ALL_CLASSES[50 + i]), *want, "MBF class {} first draw", 50 + i);
        }

        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    /// Multi-draw sequences hand-computed from the reference LCG
    /// constants (`seed = seed*1664525 + 221297 + class*2`, return
    /// `(old >> 20) & 255`, `mbf m_random.c:98-102`): three of the
    /// twelve classes, six draws each, insured with a neutral tic pair
    /// -- `pr_opendoor` (the T5 door-stuck consumer, `+100` addend),
    /// `pr_friends` (the T4 friend census, `+104`) and `pr_defect` (the
    /// infighting defect roll, `+122`). Each class owns its seed slot,
    /// so the three scripts share one session. The reserved classes
    /// (`pr_targetsearch`/`pr_threshold` -- no reference call site) are
    /// covered by the first-draw vector above.
    #[test]
    fn mbf_class_sequences_hand_computed()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        set_live_complevel(Complevel::Mbf);
        reseed();

        let opendoor: [c_int; 6] = [31, 75, 169, 221, 84, 192];

        for (i, want) in opendoor.iter().enumerate()
        {
            assert_eq!(draw(PrClass::OpenDoor), *want, "opendoor draw {i}");
        }

        let friends: [c_int; 6] = [16, 29, 83, 116, 42, 249];

        for (i, want) in friends.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Friends), *want, "friends draw {i}");
        }

        let defect: [c_int; 6] = [35, 57, 115, 200, 223, 207];

        for (i, want) in defect.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Defect), *want, "defect draw {i}");
        }

        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    //* --- dsda tail (F3-C C3-T3d-A): the 3 appended classes. ---
    /// dsda's 3 appended classes draw from their own insured seeds: with
    /// the tic shuffle neutralized, the FIRST draw of each is
    /// `(seed[class] >> 20) & 255` where `seed[class]` is chain steps
    /// 63-65 of the SAME `rngseed*2+1; *= 69069` recurrence (dsda's
    /// `M_ClearRandom`, `m_random.c:154-161`, loops to `NUMPRCLASS` =
    /// 65). The vector is hand-computed from the reference constants.
    /// The tier stays Boom (the `reset_rng_state` default): the tier's
    /// only draw delta is the insured shuffle's tic anchor, and the
    /// neutral `gametic == base` pair makes both anchors add 0 -- the
    /// draws below are tier-identical by construction.
    #[test]
    fn dsda_tail_classes_first_draws_match_the_reference()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        let expected: [c_int; 3] = [203, 205, 244];

        for (i, want) in expected.iter().enumerate()
        {
            assert_eq!(draw(ALL_CLASSES[62 + i]), *want, "dsda tail class {} first draw", 62 + i);
        }
    }

    /// Multi-draw sequences hand-computed from the reference LCG
    /// constants (`seed = seed*1664525 + 221297 + class*2`, return
    /// `(old >> 20) & 255`, `dsda m_random.c:122-144`): all three tail
    /// classes, six draws each, insured with a neutral tic pair --
    /// `pr_heretic` (`+124` addend), `pr_mbf21` (`+126`, the class the
    /// C3 attack bodies draw through `P_RandomHitscanAngle`/
    /// `P_RandomHitscanSlope` and the damage rolls) and `pr_hexen`
    /// (`+128`). Each class owns its seed slot, so the three scripts
    /// share one session.
    #[test]
    fn dsda_tail_class_sequences_hand_computed()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        let heretic: [c_int; 6] = [203, 38, 140, 44, 190, 126];

        for (i, want) in heretic.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Heretic), *want, "heretic draw {i}");
        }

        let mbf21: [c_int; 6] = [205, 71, 162, 230, 26, 71];

        for (i, want) in mbf21.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Mbf21), *want, "mbf21 draw {i}");
        }

        let hexen: [c_int; 6] = [244, 67, 10, 44, 27, 240];

        for (i, want) in hexen.iter().enumerate()
        {
            assert_eq!(draw(PrClass::Hexen), *want, "hexen draw {i}");
        }
    }

    /// THE prefix-stability pin (F2-M4-T2): extending the class set
    /// 50 -> 62 must not move one Boom-tier sequence. A mixed 50-class
    /// script (every Boom class twice, `pr_misc` and the collapse bucket
    /// included) run at the Boom tier and at the Mbf tier produces
    /// byte-identical sequences -- uninsured, AND insured with the tic
    /// anchors equal (the tiers' ONLY delta, the shuffle's tic source,
    /// is inert while `levelstarttic == basetic`). The extension cannot
    /// have touched the Boom prefix: MBF's classes only extend the chain
    /// (`mbf m_random.c:127-134`), the collapse site is class-agnostic
    /// (`:95-96`), and the swap is capability-gated off at Boom.
    #[test]
    fn boom_sequences_are_prefix_stable_across_the_mbf_extension()
    {
        let _g                   = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch          = ClearBoomLatch;
        let script: Vec<PrClass> = ALL_CLASSES[..50].iter().copied().chain(ALL_CLASSES[..50].iter().copied()).collect();
        let run_uninsured        =
            |
                tier: Complevel
            | 
            {
                reset_rng_state();
                latch_options(0xDEAD_BEEF, 0);
                set_live_complevel(tier);
                reseed();
                script.iter().copied().map(draw).collect::<Vec<_>>()
            };

        assert_eq!(run_uninsured(Complevel::Boom), run_uninsured(Complevel::Mbf));

        let run_insured =
            |
                tier: Complevel
            | 
            {
                reset_rng_state();
                latch_options(1993, 2);
                set_live_complevel(tier);

                unsafe 
                {
                    levelstarttic = 100;
                    basetic =       100;
                    gametic =       137;
                }

                reseed();
                script.iter().copied().map(draw).collect::<Vec<_>>()
            };

        assert_eq!(run_insured(Complevel::Boom), run_insured(Complevel::Mbf));
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    /// The MBF insurance switch: the insured shuffle reads `basetic` at
    /// the Mbf tier and `levelstarttic` at Boom (`mbf m_random.c:112-115`
    /// vs `boom m_random.c:109-114`). With the anchors equal the tiers
    /// coincide; at Boom a `levelstarttic` move shifts the draw by
    /// exactly 7/tic while a `basetic` move is invisible; at Mbf the
    /// mirror image holds (an anchor moved 3 tics earlier shrinks the
    /// delta by 3, shifting the draw by -21 mod 256 -- the probe fixes
    /// `gametic` and moves the anchors). Each probe reseeds so all reads
    /// consume the same LCG state, and the capability the switch reads
    /// is pinned directly.
    #[test]
    fn insurance_tic_source_switches_with_the_tier()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;
        let probe       =
            |
                tier: Complevel,
                level_tic: i32,
                base_tic: i32
            | 
            {
                reset_rng_state();
                latch_options(1993, 2);
                set_live_complevel(tier);
                reseed();

                unsafe 
                {
                    levelstarttic = level_tic;
                    basetic =       base_tic;
                    gametic =       200;
                }

                draw(PrClass::Damage)
            };

        reset_rng_state();
        assert!(!mbf_rng_classes(), "the switch is off below Mbf");
        set_live_complevel(Complevel::Mbf);
        assert!(mbf_rng_classes(), "the switch is on at Mbf");

        let boom_base = probe(Complevel::Boom, 100, 100);
        let mbf_base  = probe(Complevel::Mbf, 100, 100);

        assert_eq!(boom_base, mbf_base, "equal anchors: identical insured streams");

        assert_eq!(probe(Complevel::Boom, 103, 100), (boom_base - 21) & 255, "boom reads levelstarttic");
        assert_eq!(probe(Complevel::Boom, 100, 103), boom_base, "boom is blind to basetic");
        assert_eq!(probe(Complevel::Mbf, 100, 103), (mbf_base - 21) & 255, "mbf reads basetic");
        assert_eq!(probe(Complevel::Mbf, 103, 100), mbf_base, "mbf is blind to levelstarttic");
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    //* --- dsda tail (F3-C C3-T3d-A): the frozen pre-append pin. ---
    /// THE pre-append pin for the dsda tail landing (C3-T3d-A): every
    /// existing class's draw sequence, frozen as literal vectors while
    /// the tree is still 62 classes wide. Appending `pr_heretic` /
    /// `pr_mbf21` / `pr_hexen` (dsda `m_random.h:126-129`) must not move
    /// one byte here: the tail only extends `reseed`'s chain (dsda
    /// `m_random.c:154-161` loops to `NUMPRCLASS`, so classes 0..62 keep
    /// their exact chain steps) and every existing ordinal, seed slot and
    /// `+ class*2` addend is untouched by a strictly-terminal append --
    /// the identical argument MBF's own 50 -> 62 extension relied on
    /// (witnessed above by `boom_sequences_are_prefix_stable_across_the_mbf_extension`).
    /// The script runs every existing class twice (mixed, so the
    /// collapse bucket, `pr_misc`'s private seed and the per-class
    /// insured slots are all exercised), uninsured at the default-tier
    /// custom seed AND insured with a live `(gametic - levelstarttic)`
    /// shuffle.
    #[test]
    fn existing_class_sequences_are_frozen_through_the_dsda_tail()
    {
        let _g                               = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch                      = ClearBoomLatch;
        let script: Vec<PrClass>             = ALL_CLASSES[..62].iter().copied().chain(ALL_CLASSES[..62].iter().copied()).collect();
        let run_uninsured                    =
            |
            | 
            {
                reset_rng_state();
                latch_options(0xDEAD_BEEF, 0);
                reseed();
                script.iter().copied().map(draw).collect::<Vec<_>>()
            };
        let expected_uninsured: [c_int; 124] =
            [
                49,
                34,
                177,
                215,
                235,
                6,
                240,
                173,
                127,
                239,
                187,
                26,
                92,
                16,
                13,
                27,
                38,
                55,
                4,
                181,
                11,
                108,
                125,
                194,
                138,
                115,
                79,
                58,
                232,
                118,
                86,
                76,
                163,
                19,
                146,
                111,
                12,
                9,
                153,
                190,
                100,
                205,
                161,
                213,
                159,
                69,
                88,
                121,
                0,
                36,
                223,
                214,
                52,
                190,
                88,
                222,
                73,
                3,
                90,
                183,
                29,
                106,
                72,
                215,
                107,
                88,
                105,
                161,
                120,
                102,
                184,
                121,
                145,
                18,
                153,
                108,
                7,
                41,
                177,
                170,
                241,
                37,
                34,
                23,
                243,
                189,
                107,
                43,
                71,
                238,
                45,
                109,
                78,
                175,
                20,
                189,
                224,
                160,
                31,
                176,
                161,
                240,
                152,
                74,
                160,
                169,
                222,
                62,
                112,
                194,
                229,
                105,
                14,
                13,
                23,
                27,
                57,
                195,
                158,
                73,
                190,
                85,
                8,
                152
            ];

        assert_eq!(run_uninsured(), expected_uninsured, "uninsured 62-class script moved");

        let run_insured                    =
            |
            | 
            {
                reset_rng_state();
                latch_options(1993, 2);

                unsafe 
                {
                    levelstarttic = 100;
                    gametic =       137;
                }

                reseed();
                script.iter().copied().map(draw).collect::<Vec<_>>()
            };
        let expected_insured: [c_int; 124] =
            [
                9,
                94,
                8,
                195,
                65,
                79,
                135,
                32,
                136,
                111,
                14,
                77,
                202,
                58,
                104,
                252,
                61,
                170,
                195,
                75,
                141,
                218,
                57,
                221,
                129,
                90,
                67,
                35,
                3,
                49,
                33,
                220,
                164,
                146,
                53,
                186,
                138,
                61,
                69,
                68,
                206,
                147,
                179,
                219,
                75,
                88,
                166,
                246,
                222,
                39,
                34,
                145,
                19,
                149,
                9,
                195,
                71,
                5,
                25,
                140,
                54,
                38,
                63,
                29,
                72,
                13,
                66,
                88,
                185,
                102,
                103,
                27,
                128,
                235,
                191,
                117,
                29,
                84,
                185,
                5,
                183,
                220,
                126,
                65,
                246,
                164,
                12,
                172,
                14,
                126,
                241,
                251,
                250,
                45,
                196,
                47,
                233,
                22,
                67,
                155,
                213,
                92,
                45,
                219,
                80,
                114,
                189,
                187,
                130,
                21,
                226,
                13,
                78,
                196,
                32,
                115,
                178,
                148,
                37,
                19,
                80,
                136,
                10,
                60
            ];

        assert_eq!(run_insured(), expected_insured, "insured 62-class script moved");
    }

    /// The `(int)` cast of the hitscan product (dsda `m_random.c:179`):
    /// a quotient beyond the int range lands WRAPPED -- gcc's
    /// modulo-2^32 truncation -- and the wrapped positive then takes
    /// the slope helper's `> ANG90` clamp arm instead of the negative
    /// one. Driven with a crafted `pr_mbf21` seed (this test module is
    /// the only place that reaches `BOOM_SEED` directly, hence the
    /// placement outside `random.rs`): seed `0x03B0_0000` makes the
    /// class's next pair (59, 255), so at a 240-fixed-degree spread
    /// (`spread_bam` = 2863311360) the quotient is -2200819712, which
    /// does not fit `int`; the cast wraps it to +2094147584
    /// (hand-computed from the reference constants) and the slope comes
    /// out `finetangent[0]`, not `finetangent[4095]`.
    #[test]
    fn hitscan_int_cast_wraps_like_gcc()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        unsafe 
        {
            super::BOOM_SEED[PrClass::Mbf21 as usize] = 0x03B0_0000;
        }

        let angle = crate::doom::m_random::P_RandomHitscanAngle(PrClass::Mbf21, 240 * FRACUNIT);

        assert_eq!(angle, 2094147584, "the cast wrapped the out-of-int quotient");

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        unsafe 
        {
            super::BOOM_SEED[PrClass::Mbf21 as usize] = 0x03B0_0000;
        }

        let slope = crate::doom::m_random::P_RandomHitscanSlope(PrClass::Mbf21, 240 * FRACUNIT);

        assert_eq!(slope, crate::doom::tables::finetangent[0], "wrapped positive takes the >ANG90 arm");
    }

    /// The slope guard's LOAD-BEARING case (fix-round review finding):
    /// the `-angle == ANG90` boundary IS constructible from WAD input,
    /// by direct construction through the BAM wrap -- spread
    /// `754_882_605` truncates (`as u32`) to `spread_bam = 0xFF000000`
    /// exactly (the staircase point `s*ANG1 = 0x1FFF_0000_0000`), and
    /// `0xFF000000 = ANG90*255/64`, so the drawable pair (191, 255)
    /// -- delta -64 -- yields `angle == -ANG90` exactly. The index
    /// arithmetic then overflows the signed int (`ANG90 - angle =
    /// 2*ANG90`; dsda's C is UB at `m_random.c:199`; gcc's wrap makes
    /// `INT_MIN >> 19 = -4096`, reading ~4096 slots BEFORE the table);
    /// without the saturation guard the port would slice-panic from
    /// dehacked-authored spread args (`developer_spec.md:260/:406` are
    /// unbounded ints). Crafted `pr_mbf21` seed `0x0BF0_0030` produces
    /// exactly the pair (191, 255); hand-computed from the reference
    /// constants, this test module being the only place that reaches
    /// `BOOM_SEED` directly.
    #[test]
    fn hitscan_slope_guard_survives_the_exact_neg_ang90_boundary()
    {
        let _g          = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _boom_latch = ClearBoomLatch;

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        unsafe 
        {
            super::BOOM_SEED[PrClass::Mbf21 as usize] = 0x0BF0_0030;
        }

        let angle = crate::doom::m_random::P_RandomHitscanAngle(PrClass::Mbf21, 754_882_605);

        assert_eq!(angle, -1_073_741_824, "the boundary lands at -ANG90 exactly");

        reset_rng_state();
        latch_options(1993, 2);
        reseed();

        unsafe 
        {
            super::BOOM_SEED[PrClass::Mbf21 as usize] = 0x0BF0_0030;
        }

        let slope = crate::doom::m_random::P_RandomHitscanSlope(PrClass::Mbf21, 754_882_605);

        assert_eq!(slope, crate::doom::tables::finetangent[4095], "the saturated last slot, not a panic");
    }
}
