//! Map-event actions keyed to monster deaths and explosions: the
//! Commander Keen secret-level opener, the boss-death special-line
//! dispatcher (with its private pre/post-ultimate episode/map matrix
//! `check_boss_end`), and the barrel/rocket radius blast -- bit-exact
//! with `A_KeenDie` / `CheckBossEnd` / `A_BossDeath` / `A_Explode` of
//! `vendor/doomgeneric/p_enemy.c`. The MBF-era `A_Mushroom`
//! (`action_mushroom`) rides here too -- it opens with the
//! `A_Explode` blast -- ported from the MBF 2.03 / dsda references,
//! not the vanilla anchor.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::os::raw::c_int;
use std::os::raw::c_uint;

use crate::doom::c_ffi::{line_t, vertex_t};
use crate::doom::doomstat::{gamemode, gameversion};
use crate::doom::d_player::{players, MAXPLAYERS};
use crate::doom::g_game::{gameepisode, gamemap, playeringame, G_ExitLevel};
use crate::doom::info::{
    MF_NOGRAVITY, MT_BABY, MT_BRUISER, MT_CYBORG, MT_FATSHOT, MT_FATSO, MT_SPIDER, MobjInfo,
};
use crate::doom::m_fixed::{fixed_t, FixedMul, FRACBITS, FRACUNIT};
use crate::doom::p_doors::EV_DoDoor;
use crate::doom::p_floor::EV_DoFloor;
use crate::doom::p_map::P_RadiusAttack;
use crate::doom::p_maputl::P_AproxDistance;
use crate::doom::p_mobj::{P_MobjThinker, P_SpawnMissile};
use crate::doom::p_telept::mobj_t;
use crate::doom::p_tick::{thinkercap, thinker_t};
use crate::types::Boolean;

use super::consts::{
    c_short, exe_ultimate, mobjtype_t, commercial, lowerFloorToLowest, raiseToTexture,
    vld_blazeOpen, vld_open,
};

/// Type alias used when casting a `line_t` pointer for `EV_DoDoor`/`EV_DoFloor` calls that
/// require the `p_lights` module's `line_t` definition; all `line_t` variants share an
/// identical `#[repr(C)]` layout so the cast is safe.
type PLineThing = crate::doom::p_lights::line_t;

/// Shared thinker-identity helper: the `acp1 == P_MobjThinker` function
/// pointer compare that upstream repeats verbatim at four scan sites
/// (`A_KeenDie`, `A_PainShootSkull`, `A_BossDeath`, `A_BrainAwake`),
/// single-sourced here at graduation. Pointer identity, not demo
/// arithmetic -- deliberately not `dtmc` surface (report 3.4 item 3).
/// Never a C symbol; `pub(super)` for the three consuming subfiles.
pub(super) unsafe fn is_mobj_thinker(thinker: *mut thinker_t) -> bool
{
    (*thinker).function.acp1 == core::mem::transmute::<
        Option<unsafe extern "C" fn(*mut mobj_t) -> ()>,
        Option<unsafe extern "C" fn(*mut c_void) -> ()>,
    >(Some(P_MobjThinker as unsafe extern "C" fn(*mut mobj_t) -> ()))
}

/// Action function for Commander Keen's death (Doom II map 32 special).
///
/// Calls `A_Fall` to make the corpse non-solid, then scans all thinkers; if any other
/// Keen of the same type is still alive the function returns early. When the last Keen
/// dies it synthesises a `line_t` with `tag = 666` and calls `EV_DoDoor` with
/// `vld_open` to open the tagged door, allowing exit from the secret level.
///
/// # Safety
///
/// `mo` must be a non-null, valid `mobj_t`. The thinker list (`thinkercap`) must be
/// consistent. Called from C via the state-machine action pointer.
#[doc(alias = "A_KeenDie")]
#[export_name = "A_KeenDie"]
pub unsafe extern "C" fn action_keen_die(mo: *mut mobj_t)
{
    let mut th: *mut thinker_t;

    let mut mo2: *mut mobj_t;

    let mut junk: line_t = line_t {
        v1: std::ptr::null_mut::<vertex_t>(),
        v2: std::ptr::null_mut::<vertex_t>(),
        dx: 0,
        dy: 0,
        flags: 0,
        special: 0,
        tag: 0,
        sidenum: [0; 2],
        bbox: [0; 4],
        slopetype: 0,
        frontsector: std::ptr::null_mut::<c_void>(),
        backsector: std::ptr::null_mut::<c_void>(),
        validcount: 0,
        specialdata: std::ptr::null_mut::<c_void>(),
    validcount2: 0,
};
    super::death::action_fall(mo);
    th = thinkercap.next;
    while !std::ptr::eq(th, &raw const thinkercap)
    {
        if is_mobj_thinker(th)
        {
            mo2 = th as *mut mobj_t;
            if mo2 != mo &&
                (*mo2).mobjtype as c_uint == (*mo).mobjtype as c_uint &&
                (*mo2).health > 0 as c_int { return; }
        }
        th = (*th).next;
    }
    junk.tag = 666 as c_short;
    EV_DoDoor(&mut junk as *mut line_t as *mut PLineThing, vld_open);
}

/// Determines whether the death of a monster of type `motype` should trigger episode-end effects.
///
/// Pre-v1.9 (before `exe_ultimate`): only triggers on map 8; Barons on episodes 2+ are ignored.
/// `exe_ultimate` and later: episode-specific logic introduced with Ultimate Doom episode 4 support:
/// - Ep 1 map 8: Barons.
/// - Ep 2 map 8: Cyberdemon.
/// - Ep 3 map 8: Spider Mastermind.
/// - Ep 4 map 6: Cyberdemon; map 8: Spider Mastermind.
/// - All other episodes: map 8 unconditionally.
///
/// # Safety
///
/// Reads `gameversion`, `gameepisode`, and `gamemap` globals which must be initialised.
#[doc(alias = "CheckBossEnd")]
pub(super) unsafe extern "C" fn check_boss_end(motype: mobjtype_t) -> Boolean
{
    if(gameversion as c_uint) < exe_ultimate as c_int as c_uint
    {
        if gamemap != 8 as c_int { return Boolean::FALSE; }
        if motype == MT_BRUISER && gameepisode != 1 as c_int { return Boolean::FALSE; }
        Boolean::TRUE
    }
    else
    {
        match gameepisode
        {
            1 => Boolean::from(gamemap == 8 as c_int && motype == MT_BRUISER),
            2 => Boolean::from(gamemap == 8 as c_int && motype == MT_CYBORG),
            3 => Boolean::from(gamemap == 8 as c_int && motype == MT_SPIDER),
            4 => Boolean::from(
                gamemap == 6 as c_int && motype == MT_CYBORG
                    || gamemap == 8 as c_int && motype == MT_SPIDER,
            ),
            _ => Boolean::from(gamemap == 8 as c_int),
        }
    }
}

/// Triggers map-special effects when a boss monster dies (if all bosses of the same type are dead).
///
/// Dispatch logic:
/// - Doom II (`commercial`), map 7: Mancubus death lowers floor tag 666;
///   Arachnotron death raises floor tag 667.
/// - Doom I episodes: calls `CheckBossEnd`; on success triggers `EV_DoFloor`/`EV_DoDoor`
///   with a synthetic `line_t` (tag 666) or falls through to `G_ExitLevel`.
///
/// Returns early if any player is dead, or if another live boss of the same type exists.
///
/// # Safety
///
/// `mo` must be non-null with a valid `mobjtype`. The thinker list and game-state globals
/// must be consistent. Called from C via state-machine action pointer.
#[doc(alias = "A_BossDeath")]
#[export_name = "A_BossDeath"]
pub unsafe extern "C" fn action_boss_death(mo: *mut mobj_t)
{
    let mut th: *mut thinker_t;

    let mut mo2: *mut mobj_t;

    let mut junk: line_t = line_t {
        v1: std::ptr::null_mut::<vertex_t>(),
        v2: std::ptr::null_mut::<vertex_t>(),
        dx: 0,
        dy: 0,
        flags: 0,
        special: 0,
        tag: 0,
        sidenum: [0; 2],
        bbox: [0; 4],
        slopetype: 0,
        frontsector: std::ptr::null_mut::<c_void>(),
        backsector: std::ptr::null_mut::<c_void>(),
        validcount: 0,
        specialdata: std::ptr::null_mut::<c_void>(),
    validcount2: 0,
};
    let _i: c_int = 0;
    // dsda's `A_BossDeath` opens with the `dsda_BossAction(mo)` head
    // (the mapinfo boss-action registry, `dsda/mapinfo.c:340-348`) --
    // a subsystem this tree does not carry; with no registry the
    // reference call returns false and falls through, so the port has
    // no arm there.
    if gamemode as c_uint == commercial as c_int as c_uint
    {
        if gamemap != 7 as c_int { return; }
        // mbf21 (dsda `p_enemy.c:2643-2644`, adjudication 7): the
        // Mancubus/Arachnotron type gate generalizes to the
        // MF2_MAP07BOSS1 | MF2_MAP07BOSS2 per-thing rows (the seeded
        // defaults put exactly those rows on exactly those types,
        // `dsda/global.c:294-295`). Below the tier the type pair is
        // byte-frozen (the recorded gate-drift posture).
        let map07_boss = if crate::doom::compat::queries::mbf21_boss_death_flags()
        {
            crate::doom::p_enemy::mbf21::map07_boss_gate((*mo).flags2)
        }
        else
        {
            (*mo).mobjtype as c_uint == MT_FATSO as c_int as c_uint
                || (*mo).mobjtype as c_uint == MT_BABY as c_int as c_uint
        };
        if !map07_boss { return; }
    }
    // mbf21 (dsda `p_enemy.c:2659-2706`): the doom1 episode/map gate
    // swaps the `check_boss_end` type terms for the five E?M?BOSS
    // per-thing rows; the helper carries the landed gameversion matrix
    // at the tier (the module doc records the comp_666 keying note).
    else if crate::doom::p_enemy::mbf21::episode_boss_gate_tiered((*mo).mobjtype, (*mo).flags2)
        .is_false()
    {
        return;
    }
    let mut i: usize = 0;
    while i < MAXPLAYERS
    {
        if playeringame[i] != 0 && players[i].health > 0 as c_int { break; }
        i += 1;
    }
    if i == MAXPLAYERS { return; }
    th = thinkercap.next;
    while !std::ptr::eq(th, &raw const thinkercap)
    {
        if is_mobj_thinker(th)
        {
            mo2 = th as *mut mobj_t;
            if mo2 != mo && (*mo2).mobjtype as c_uint == (*mo).mobjtype as c_uint && (*mo2).health > 0 as c_int { return; }
        }
        th = (*th).next;
    }
    if gamemode as c_uint == commercial as c_int as c_uint
    {
        if gamemap == 7 as c_int
        {
            // mbf21 (dsda `p_enemy.c:2731-2744`): the 666/667 tags key
            // on the MAP07 rows; the reference's if-chain takes the 666
            // arm first when both rows are authored, so the precedence
            // rides the helper. Below the tier the type pair is
            // byte-frozen.
            let boss1 = if crate::doom::compat::queries::mbf21_boss_death_flags()
            {
                crate::doom::p_enemy::mbf21::map07_boss1_exit((*mo).flags2)
            }
            else { (*mo).mobjtype as c_uint == MT_FATSO as c_int as c_uint };
            if boss1
            {
                junk.tag = 666 as c_short;
                EV_DoFloor(
                    &mut junk as *mut line_t as *mut PLineThing,
                    lowerFloorToLowest,
                );
                return;
            }
            // The 667 arm (dsda `:2738-2744`): at the tier the entry
            // gate already guaranteed the row; the vanilla type check
            // stands below it.
            let boss2 = if crate::doom::compat::queries::mbf21_boss_death_flags()
            {
                (*mo).flags2 & crate::doom::deh::mbf21::MF2_MAP07BOSS2 != 0
            }
            else { (*mo).mobjtype as c_uint == MT_BABY as c_int as c_uint };
            if boss2
            {
                junk.tag = 667 as c_short;
                EV_DoFloor(&mut junk as *mut line_t as *mut PLineThing, raiseToTexture);
                return;
            }
        }
    }
    else
    {
        match gameepisode
        {
            1 =>
            {
                junk.tag = 666 as c_short;
                EV_DoFloor(
                    &mut junk as *mut line_t as *mut PLineThing,
                    lowerFloorToLowest,
                );
                return;
            }
            4 =>
            {
                match gamemap
                {
                    6 =>
                    {
                        junk.tag = 666 as c_short;
                        EV_DoDoor(&mut junk as *mut line_t as *mut PLineThing, vld_blazeOpen);
                        return;
                    }
                    8 =>
                    {
                        junk.tag = 666 as c_short;
                        EV_DoFloor(
                            &mut junk as *mut line_t as *mut PLineThing,
                            lowerFloorToLowest,
                        );
                        return;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    G_ExitLevel();
}

/// Triggers a 128-unit radius blast centred on `thingy`, sourced from `thingy->target`.
///
/// Used by rockets and barrel explosions. Calls `P_RadiusAttack` which damages all
/// shootable things within range proportional to distance.
///
/// # Safety
///
/// `actor` (`thingy`) must be non-null; `thingy->target` may be null (passed directly
/// to `P_RadiusAttack`). Called from C.
#[doc(alias = "A_Explode")]
#[export_name = "A_Explode"]
pub unsafe extern "C" fn action_explode(thingy: *mut mobj_t)
{
    P_RadiusAttack(
        thingy as *mut super::consts::CffiMobj,
        (*thingy).target as *mut super::consts::CffiMobj,
        128 as c_int,
    );
}

/// Action function for the MBF mushroom-cloud explosion (killough
/// 10/98, "Original idea: Linguica"; dehacked-only -- no vanilla state
/// row names it, so a BEX `[CODEPTR]` patch is the only way in).
/// A normal [`action_explode`] blast first, then a ring of `MT_FATSHOT`
/// fireballs launched in 8-unit horizontal steps over `[-n, n]`
/// (`n = actor->info->damage`), each aimed `misc1` high and slowed by
/// the `misc2` scale, with `MF_NOGRAVITY` cleared so the debris falls.
///
/// mbf21 baseline: MBF 2.03's shape -- "Changed in pr+, reverted for
/// mbf21" (`developer_spec.md:615-617`, dsda commit `a330db45`): the
/// state's `misc1`/`misc2` frame parameters with the `4*FRACUNIT` /
/// `FRACUNIT/2` defaults (`mbf p_enemy.c:2072-2095`; dsda
/// `p_enemy.c:3048-3082`, whose `use_misc = mbf21 || (mbf && !PC...)`
/// is true at both of this tree's MBF-family tiers -- the
/// `PC_DO_NOT_USE_MISC12_FRAME_PARAMETERS_IN_A_MUSHROOM` runtime option
/// is not modeled here, like every `prboom_comp[]` static, and its
/// default (off) is the shape both references compute). There are no
/// fire/fortune-style arg variants in dsda: `misc1` is the height
/// scale, `misc2` the speed scale, and `n` is always the thing's
/// damage column. The body draws no RNG of its own (the blast and the
/// `P_SpawnMissile` aim are deterministic; the shadow jitter only
/// exists for `MF_SHADOW` spawners).
///
/// # Safety
///
/// `actor` must be non-null with a non-null `state` and `info`; the
/// zone heap and thinker list must be initialised (the spawns allocate).
#[doc(alias = "A_Mushroom")]
#[export_name = "A_Mushroom"]
pub unsafe extern "C" fn action_mushroom(actor: *mut mobj_t)
{
    // dsda's family gate (`p_enemy.c:3056-3058`): MBF-era codepointers
    // no-op below LxDoom. At this tree's tiers that is exactly Vanilla
    // (doom2_19) and Boom (boom_202), both sorting below lxdoom_1 in
    // the reference enum (`doomtype.h:120-135`), while Mbf/Mbf21 sit
    // above it -- the capability encodes that split.
    if !crate::doom::compat::queries::mbf_deh_codepointers() { return; }

    // killough's state parameters (`mbf p_enemy.c:2075-2078`): nonzero
    // frame misc1/misc2 win, else the vanilla-equivalent defaults.
    let state = (*actor).state as *mut crate::doom::info::State;
    let misc1: fixed_t = if (*state).misc1 != 0 { (*state).misc1 } else { 4 * FRACUNIT };
    let misc2: fixed_t = if (*state).misc2 != 0 { (*state).misc2 } else { FRACUNIT / 2 };
    let n: c_int = (*((*actor).info as *mut MobjInfo)).damage;

    action_explode(actor); // make normal explosion

    let mut i: c_int = n.wrapping_neg();
    while i <= n
    {
        let mut j: c_int = n.wrapping_neg();
        while j <= n
        {
            let mut target: mobj_t = *actor;
            // ! Deh-authored values (`info->damage` is a patchable Thing
            // column, `misc1`/`misc2` come from the patch) are unbounded,
            // so every arithmetic they touch wraps explicitly -- matching
            // gcc's release-wrap (the attack-triple policy, 91c0506). The
            // `<< FRACBITS` shifts cannot trap (16 < 32; the sign-bit
            // spillover is the gcc `sal` shape).
            target.x = target.x.wrapping_add(i << FRACBITS);
            target.y = target.y.wrapping_add(j << FRACBITS);
            target.z = target.z.wrapping_add(P_AproxDistance(i, j).wrapping_mul(misc1));
            let mo = P_SpawnMissile(actor, &mut target, MT_FATSHOT);
            (*mo).momx = FixedMul((*mo).momx, misc2);
            (*mo).momy = FixedMul((*mo).momy, misc2);
            (*mo).momz = FixedMul((*mo).momz, misc2);
            (*mo).flags &= !MF_NOGRAVITY; // make debris fall under gravity
            j = j.wrapping_add(8);
        }
        i = i.wrapping_add(8);
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::c_void;
    use std::os::raw::c_int;
    use std::sync::Mutex;

    use crate::doom::doomstat::gameversion;
    use crate::doom::g_game::{gameepisode, gamemap};
    use crate::doom::info::{MT_BABY, MT_BRUISER, MT_CYBORG, MT_FATSO, MT_SPIDER};
    use crate::doom::p_telept::mobj_t;
    use crate::doom::p_tick::thinker_t;

    // --- F10 wave B3c baseline vectors, retargeted post-move (F10 §2.3) ---

    /// The (version arm, episode, map, boss type) cross-product the matrix
    /// test sweeps: both `gameversion` arms of `check_boss_end`
    /// (pre-`exe_ultimate` 1.9 and `exe_ultimate`; the `exe_final2` default
    /// rides the same `>=` arm, pinned separately), episodes 0..=5 (0 =
    /// "no episode" floor, 5 = one past Ultimate's 4), maps 1/6/7/8/9
    /// (6/8 are the boss-map arms, 1/9 are non-boss controls), and the
    /// five boss types named by the matrix (Baron, Cyberdemon, Spider,
    /// Mancubus, Arachnotron).
    const MATRIX_VERSIONS: [c_int; 2] = [4, 6]; // exe_doom_1_9, exe_ultimate
    const MATRIX_EPISODES: [c_int; 6] = [0, 1, 2, 3, 4, 5];
    const MATRIX_MAPS: [c_int; 5] = [1, 6, 7, 8, 9];
    const MATRIX_TYPES: [c_int; 5] = [MT_BRUISER, MT_CYBORG, MT_SPIDER, MT_FATSO, MT_BABY];

    /// Baseline transcription of the `check_boss_end` episode/map matrix,
    /// verbatim from the pre-move private fn `CheckBossEnd`
    /// (`p_enemy.rs:1847-1868`, read from its doc comment, which restates
    /// the shipped branches). The matrix test asserts the fn against this
    /// table over the full cross-product.
    fn expected_boss_end(version: c_int, episode: c_int, map: c_int, motype: c_int) -> bool
    {
        if version < super::exe_ultimate
        {
            // Pre-ultimate: map 8 only; Barons ignored outside episode 1.
            if map != 8 { return false; }
            if motype == MT_BRUISER && episode != 1 { return false; }
            true
        }
        else
        {
            // Ultimate and later: per-episode boss assignment.
            match episode
            {
                1 => map == 8 && motype == MT_BRUISER,
                2 => map == 8 && motype == MT_CYBORG,
                3 => map == 8 && motype == MT_SPIDER,
                4 => map == 6 && motype == MT_CYBORG || map == 8 && motype == MT_SPIDER,
                _ => map == 8,
            }
        }
    }

    /// Baseline vectors (F10 §2.3, wave B3c): the full
    /// 2 x (episode x map x boss-type) boss-death matrix of the private
    /// `check_boss_end`, now retargeted onto `map_events::check_boss_end`
    /// (pre-move commit `7d60051` ran the same vectors against
    /// `CheckBossEnd` in place). The globals are saved and restored
    /// around the sweep; the fn reads no other state.
    #[test]
    fn baseline_check_boss_end_matrix()
    {
        static LOCK: Mutex<()> = Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let saved = (gameversion, gameepisode, gamemap);
            for &version in &MATRIX_VERSIONS
            {
                for &episode in &MATRIX_EPISODES
                {
                    for &map in &MATRIX_MAPS
                    {
                        for &motype in &MATRIX_TYPES
                        {
                            gameversion = version;
                            gameepisode = episode;
                            gamemap = map;
                            let got = super::check_boss_end(motype).is_truthy();
                            assert_eq!(
                                got,
                                expected_boss_end(version, episode, map, motype),
                                "version={version} episode={episode} map={map} type={motype}"
                            );
                        }
                    }
                }
            }
            // The >= pin: the shipped default (exe_final2) rides the same
            // ultimate arm, not a third matrix.
            gameversion = 8; // exe_final2
            gameepisode = 4;
            gamemap = 6;
            assert_eq!(
                super::check_boss_end(MT_CYBORG).is_truthy(),
                expected_boss_end(8, 4, 6, MT_CYBORG)
            );
            (gameversion, gameepisode, gamemap) = saved;
        }
    }

    /// Baseline vectors: a thinker whose `acp1` holds the
    /// `P_MobjThinker` function item compares equal (the live-mobj
    /// discriminator all four scan sites rely on); a null `acp1` and a
    /// foreign `acp1` (a non-mobj action) both miss. Retargeted onto the
    /// shared `map_events::is_mobj_thinker` helper (pre-move commit
    /// `7d60051` ran the same vectors against the in-file transcription).
    /// The sentinel-vs-live removal pattern itself is covered by the
    /// p_tick dtmc tests.
    #[test]
    fn baseline_is_mobj_thinker_discriminates()
    {
        let mut live = thinker_t {
            prev: std::ptr::null_mut(),
            next: std::ptr::null_mut(),
            function: crate::doom::p_tick::actionf_t { acp1: None },
        };
        // Foreign action: a real (non-mobj) single-argument action -- any
        // address other than P_MobjThinker's must miss.
        let foreign_ptr = unsafe {
            core::mem::transmute::<
                unsafe extern "C" fn(*mut mobj_t) -> (),
                unsafe extern "C" fn(*mut c_void),
            >(crate::doom::p_enemy::death::action_fall)
        };
        let mut foreign = thinker_t {
            prev: std::ptr::null_mut(),
            next: std::ptr::null_mut(),
            function: crate::doom::p_tick::actionf_t { acp1: Some(foreign_ptr) },
        };
        live.function.acp1 = Some(
            unsafe
            {
                core::mem::transmute::<
                    unsafe extern "C" fn(*mut mobj_t) -> (),
                    unsafe extern "C" fn(*mut c_void),
                >(crate::doom::p_mobj::P_MobjThinker)
            }
        );

        assert!(unsafe { super::is_mobj_thinker(&mut live) });
        assert!(!unsafe { super::is_mobj_thinker(&mut foreign) });
        let mut empty = thinker_t {
            prev: std::ptr::null_mut(),
            next: std::ptr::null_mut(),
            function: crate::doom::p_tick::actionf_t { acp1: None },
        };
        assert!(!unsafe { super::is_mobj_thinker(&mut empty) });
    }

    /// The action-level mbf21 arm: a flag-carrying death on E2M8 from
    /// a NON-boss type passes the generalized gate and falls through
    /// the episode dispatch to `G_ExitLevel` (the `gameaction` edge),
    /// while the same authored flags2 below the tier die silently (the
    /// vanilla `check_boss_end` type matrix). The MAP07 666/667 EV
    /// dispatch arms are covered at the gate level by the
    /// `mbf21::boss` matrix tests (the EV plumbing itself is the
    /// vanilla, tier-blind machinery).
    #[test]
    fn boss_death_flags_fire_the_episode_exit()
    {
        use crate::doom::deh::mbf21::MF2_E2M8BOSS;

        use crate::doom::g_game::{gameaction, playeringame, players};

        use crate::doom::info::MT_TROOP;

        use crate::doom::compat::complevel::{set_live_complevel, Complevel};

        use crate::doom::p_enemy::mbf21::test_support::{boot_spawn_engine_once, mobj, World};

        static LOCK: Mutex<()> = Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());

        boot_spawn_engine_once();

        unsafe
        {
            let saved = (gameversion, gameepisode, gamemap, gameaction);
            // The per-episode matrix arm (>= exe_ultimate) for both the
            // tier phase and the freeze pin.
            gameversion = super::exe_ultimate;
            let ingame0 = playeringame[0];
            let health0 = players[0].health;
            playeringame[0] = 1;
            players[0].health = 100;

            // A trooper-typed thing authored E2M8BOSS dies on E2M8:
            // the flag gate passes, the count scan finds no other live
            // trooper, and episode 2's dispatch falls to G_ExitLevel.
            let world = World::install();
            gameepisode = 2;
            gamemap = 8;
            gameaction = 0 /* ga_nothing */;

            let boss = mobj();
            (*boss).mobjtype = MT_TROOP;
            (*boss).flags2 = MF2_E2M8BOSS;
            super::action_boss_death(boss);

            let action = gameaction;
            assert_eq!(action, 6 /* ga_completed */, "the flag gate fired the exit");
            drop(world);

            // The deh gate: the same death WITHOUT the row exits
            // nowhere (the flag arm refuses).
            let world = World::install();
            gameepisode = 2;
            gamemap = 8;
            gameaction = 0 /* ga_nothing */;

            let boss = mobj();
            (*boss).mobjtype = MT_TROOP;
            super::action_boss_death(boss);

            let action = gameaction;
            assert_eq!(action, 0 /* ga_nothing */, "an unflagged death stays silent");
            drop(world);

            (gameversion, gameepisode, gamemap, gameaction) = saved;
            playeringame[0] = ingame0;
            players[0].health = health0;
        }

        // Freeze pin: the same authored flags2 below the tier -- the
        // vanilla type matrix refuses the trooper outright.
        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let world = World::install();
            let saved = (gameepisode, gamemap, gameaction);
            gameepisode = 2;
            gamemap = 8;
            gameaction = 0 /* ga_nothing */;

            let boss = mobj();
            (*boss).mobjtype = MT_TROOP;
            (*boss).flags2 = crate::doom::deh::mbf21::MF2_E2M8BOSS;
            super::action_boss_death(boss);

            let action = gameaction;
            assert_eq!(action, 0 /* ga_nothing */, "below the tier the authored row is inert");

            (gameepisode, gamemap, gameaction) = saved;
            drop(world);
        }
    }

    //* --- A_Mushroom (F3-C C3-T7c3) ------------------------------------------

    /// The deh name-table seam: both spellings resolve to the landed
    /// body (the table stores the short mnemonic and strips the `A_`
    /// prefix on lookup), and the post-pass reverse lookup spells the
    /// reference's full form (dsda's base-table row is
    /// `{A_Mushroom, "A_Mushroom"}`, `d_deh.c:1500`).
    #[test]
    fn mushroom_resolves_through_the_deh_name_table()
    {
        use crate::doom::info::{deh_action_by_name, deh_action_name_by_ptr};

        // SAFETY: type-level transmute only -- the table's zero-arg
        // convention vs the body's `mobj_t *` spelling, mirroring the
        // applier's write site; the pointer is never called here.
        let as_fn0: unsafe extern "C" fn() = unsafe
        {
            std::mem::transmute::<
                unsafe extern "C" fn(*mut mobj_t),
                unsafe extern "C" fn(),
            >(super::action_mushroom)
        };

        for name in ["A_Mushroom", "Mushroom"]
        {
            let resolved = deh_action_by_name(name).unwrap_or_else(|| panic!("{name} resolves"));
            assert!(std::ptr::fn_addr_eq(resolved, as_fn0), "{name} is the landed body");
        }
        assert_eq!(deh_action_name_by_ptr(as_fn0), Some("Mushroom"));
    }

    /// The mbf21 behavior shape through the real spawn engine: the
    /// blast plus the 8-step fireball ring over `[-n, n]` (damage 8 ->
    /// 3x3 = 9 `MT_FATSHOT` debris), each with `MF_NOGRAVITY` cleared
    /// and targeted at the spawner. The state `misc1`/`misc2` frame
    /// parameters are the live scales (misc2 halves the momenta at
    /// `FRACUNIT/2`), and the zeroed-state default run reproduces the
    /// `4*FRACUNIT` / `FRACUNIT/2` shape (`mbf p_enemy.c:2075-2078`).
    #[test]
    fn mushroom_launches_the_ring_per_the_state_and_default_args()
    {
        use crate::doom::d_player::players;
        use crate::doom::info::{states, MF_NOGRAVITY, MT_FATSHOT, S_VILE_HEAL1};
        use crate::doom::m_fixed::{FixedMul, FRACUNIT};
        use crate::doom::m_random::{prndindex, rndindex};
        use crate::doom::p_enemy::mbf21::test_support::{
            boot_spawn_engine_once, info_of, mobj, World
        };
        use crate::doom::p_setup::sectors;
        use crate::doom::s_sound::snd_channels;

        // World::install() holds the engine-statics lock for the whole
        // test (the states mutation below rides under it).
        boot_spawn_engine_once();

        let _world = World::install(); // Mbf21, comp defaults clear

        // The missile spawn path plays the debris' `seesound` with the
        // mobj as origin: give the sound mixer a fabricated listener
        // (players[0].mo is null in the fabricated world and the
        // attenuation pass derefs it).
        let listener: Box<mobj_t> = Box::new(unsafe { std::mem::zeroed() });
        let listener: *mut mobj_t = Box::into_raw(listener);
        let old_listener_mo = unsafe { players[0].mo };
        // snd_channels 0 keeps the channel walk (and the mixer's
        // uninitialized channel table) out of the test entirely.
        let old_snd_channels = unsafe { snd_channels };
        unsafe { snd_channels = 0; }
        // An open span on the fabricated sector: the debris' half-step
        // probe (P_CheckMissileSpawn's P_TryMove) reads the destination
        // sector's floor/ceiling, and a zeroed ceiling explodes every
        // fresh missile in place.
        unsafe
        {
            (*sectors).floorheight = 0;
            (*sectors).ceilingheight = 256 * FRACUNIT;
        }
        unsafe
        {
            players[0].mo = listener as *mut crate::doom::d_player::player::mobj_t;
            (*listener).x = 192 * FRACUNIT;
            (*listener).y = 192 * FRACUNIT;
        }

        // The ring draws (the spawn tic jitter): snapshot the cursors
        // so the sibling tests keep their chains.
        let prnd_before = unsafe { prndindex };
        let rnd_before = unsafe { rndindex };

        unsafe
        {
            // The state slot's frame parameters: save, drive, restore
            // (states is engine-global under the same lock).
            let slot = S_VILE_HEAL1 as usize;
            let (old_misc1, old_misc2) = (states[slot].misc1, states[slot].misc2);

            // One spawner helper: damage `n`, state misc pair, run the
            // pointer, collect the fresh debris in the spawner's block
            // cell (the 4x4 fabricated blockmap puts (192,192) in cell
            // (1,1) -- link slot 5).
            macro_rules! run_mushroom
            {
                ($n:expr, $misc1:expr, $misc2:expr) => {{
                    let actor = mobj();
                    (*actor).x = 192 * FRACUNIT;
                    (*actor).y = 192 * FRACUNIT;
                    (*info_of(actor)).damage = $n;
                    (*actor).state =
                        std::ptr::addr_of!(states[slot]) as *mut crate::doom::p_telept::state_t;
                    states[slot].misc1 = $misc1;
                    states[slot].misc2 = $misc2;

                    // Each run collects only ITS debris: the thinglist
                    // head before the call is the walk's terminator (new
                    // links prepend).
                    let marker = (*sectors).thinglist as *mut mobj_t;

                    super::action_mushroom(actor);

                    // MT_FATSHOT carries vanilla's NOBLOCKMAP flag (the
                    // doomgeneric info.c row), so the debris threads the
                    // SECTOR thinglist, never the blockmap links.
                    let mut fatshots: Vec<*mut mobj_t> = Vec::new();
                    let mut mo = (*sectors).thinglist as *mut mobj_t;
                    while mo != marker
                    {
                        if (*mo).mobjtype == MT_FATSHOT { fatshots.push(mo); }
                        mo = (*mo).snext;
                    }
                    (actor, fatshots)
                }};
            }

            // Run A: the state params live at full scale (misc2 =
            // FRACUNIT keeps the momenta geometric).
            let (_, ring_a) = run_mushroom!(8, FRACUNIT, FRACUNIT);
            assert_eq!(ring_a.len(), 9, "3x3 ring over [-8, 8] step 8");
            let momz_a = (*ring_a[0]).momz;
            for &mo in &ring_a
            {
                assert_eq!((*mo).flags & MF_NOGRAVITY, 0, "debris falls under gravity");
                assert!(!(*mo).target.is_null(), "P_SpawnMissile targets the spawner");
                assert_eq!((*mo).target, (*ring_a[0]).target, "uniform spawner wiring");
            }
            assert_ne!(momz_a, 0, "the misc1 aim lifts the ring");

            // Run B: misc2 = the half speed scale halves every momentum
            // against run A's geometry.
            let (_, ring_b) = run_mushroom!(8, FRACUNIT, FRACUNIT / 2);
            assert_eq!(ring_b.len(), 9);
            assert_eq!(
                (*ring_b[0]).momz,
                FixedMul(momz_a, FRACUNIT / 2),
                "misc2 scales the debris speed"
            );

            // Run C: zeroed frame params ride the vanilla-equivalent
            // defaults -- misc1 = 4*FRACUNIT quadruples the aim (and so
            // the z momentum) against run A at the same half scale.
            let (_, ring_c) = run_mushroom!(8, 0, 0);
            assert_eq!(ring_c.len(), 9);
            assert_eq!(
                (*ring_c[0]).momz,
                FixedMul(momz_a * 4, FRACUNIT / 2),
                "the defaults are misc1 4*FRACUNIT / misc2 FRACUNIT/2"
            );

            states[slot].misc1 = old_misc1;
            states[slot].misc2 = old_misc2;
        }

        unsafe
        {
            players[0].mo = old_listener_mo;
            snd_channels = old_snd_channels;
        }
        // SAFETY: the fabricated listener came from Box::into_raw above.
        unsafe { drop(Box::from_raw(listener)); }

        unsafe
        {
            prndindex = prnd_before;
            rndindex = rnd_before;
        }
    }

    /// The family gate: below LxDoom the pointer no-ops (Vanilla here;
    /// Boom rides the same capability bit), and the MBF tier runs the
    /// same MBF-shape body (`use_misc` is true at both of the tree's
    /// MBF-family tiers -- the revert mandate).
    #[test]
    fn mushroom_is_inert_below_the_mbf_family_and_live_at_mbf()
    {
        use crate::doom::compat::complevel::{set_live_complevel, Complevel};
        use crate::doom::d_player::players;
        use crate::doom::info::{states, MT_FATSHOT, S_VILE_HEAL1};
        use crate::doom::m_fixed::FRACUNIT;
        use crate::doom::m_random::{prndindex, rndindex};
        use crate::doom::p_enemy::mbf21::test_support::{
            boot_spawn_engine_once, info_of, mobj, World
        };
        use crate::doom::p_setup::sectors;
        use crate::doom::s_sound::snd_channels;

        // World::install() holds the engine-statics lock for the whole
        // test (the states mutation below rides under it).
        boot_spawn_engine_once();

        let _world = World::install();
        let prnd_before = unsafe { prndindex };
        let rnd_before = unsafe { rndindex };

        // The Mbf arm spawns sounding debris: fabricated listener for
        // the mixer (see the launches test).
        let listener: Box<mobj_t> = Box::new(unsafe { std::mem::zeroed() });
        let listener: *mut mobj_t = Box::into_raw(listener);
        let old_listener_mo = unsafe { players[0].mo };
        // snd_channels 0 keeps the channel walk (and the mixer's
        // uninitialized channel table) out of the test entirely.
        let old_snd_channels = unsafe { snd_channels };
        unsafe { snd_channels = 0; }
        // An open span on the fabricated sector: the debris' half-step
        // probe (P_CheckMissileSpawn's P_TryMove) reads the destination
        // sector's floor/ceiling, and a zeroed ceiling explodes every
        // fresh missile in place.
        unsafe
        {
            (*sectors).floorheight = 0;
            (*sectors).ceilingheight = 256 * FRACUNIT;
        }
        unsafe
        {
            players[0].mo = listener as *mut crate::doom::d_player::player::mobj_t;
            (*listener).x = 192 * FRACUNIT;
            (*listener).y = 192 * FRACUNIT;
        }

        unsafe
        {
            let slot = S_VILE_HEAL1 as usize;
            let (old_misc1, old_misc2) = (states[slot].misc1, states[slot].misc2);
            states[slot].misc1 = 0;
            states[slot].misc2 = 0;

            // The closures ride the test body's unsafe context (they are
            // defined and invoked inside it).
            let make_actor = | |
            {
                let actor = mobj();
                (*actor).x = 192 * FRACUNIT;
                (*actor).y = 192 * FRACUNIT;
                (*info_of(actor)).damage = 8;
                (*actor).state =
                    std::ptr::addr_of!(states[slot]) as *mut crate::doom::p_telept::state_t;
                actor
            };
            let count_fatshots = | |
            {
                // NOBLOCKMAP debris: the sector thinglist is the thread.
                let mut count = 0usize;
                let mut mo = (*sectors).thinglist as *mut mobj_t;
                while !mo.is_null()
                {
                    if (*mo).mobjtype == MT_FATSHOT { count += 1; }
                    mo = (*mo).snext;
                }
                count
            };

            // Vanilla: the lxdoom gate refuses the whole body.
            set_live_complevel(Complevel::Vanilla);
            super::action_mushroom(make_actor());
            assert_eq!(count_fatshots(), 0, "below the family the pointer is inert");

            // Mbf: the MBF 2.03 body runs (the same shape the mbf21
            // baseline restores).
            set_live_complevel(Complevel::Mbf);
            super::action_mushroom(make_actor());
            assert_eq!(count_fatshots(), 9, "the MBF tier runs the mushroom ring");

            states[slot].misc1 = old_misc1;
            states[slot].misc2 = old_misc2;
        }

        unsafe
        {
            players[0].mo = old_listener_mo;
            snd_channels = old_snd_channels;
        }
        // SAFETY: the fabricated listener came from Box::into_raw above.
        unsafe { drop(Box::from_raw(listener)); }

        // World's Drop restores Vanilla; leave the comp tier pinned
        // explicitly for the sibling tests either way.
        set_live_complevel(Complevel::Vanilla);
        unsafe
        {
            prndindex = prnd_before;
            rndindex = rnd_before;
        }
    }
}


