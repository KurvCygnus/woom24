//! The MBF21 behavior-inventory census (F3-C C3-T8b).
//!
//! One pinned lock on the landed MBF21 behavior surface: every feature of
//! the wave's inventory must still have its query/consumer present and
//! wired, so a future revert breaks THIS compilation, not a demo. Three
//! assertion shapes, mirroring the campaign checklist:
//!
//! * the 28 `[CODEPTR]` mnemonics resolve through the applier's real
//!   resolution path to rows that still carry their landed bodies;
//! * the semantic query surface -- the pure `is_mbf21()` tier gates, the
//!   four comp[28..31] consumers, the comp_stairs complement and the MBF
//!   deh-codepointer family gate -- resolves by name and answers its tier
//!   truth (live only at the tier; comp-keyed arms follow the latch);
//! * the thing/weapon/engine-fix/RNG symbols resolve by reference, so
//!   deleting any one of them fails to compile.
//!
//! This is a census, not a behavior suite: each landed arm keeps its own
//! focused tests; this module only pins that the inventory is present.

use crate::doom::compat::complevel::{live_complevel, set_live_complevel, Complevel};
use crate::doom::compat::demo::{clear_boom_demo_state, latch_mbf_demo_state, MbfDemoState, MbfKnobs};
use crate::doom::compat::queries;
use crate::doom::deh::mbf21::{MBF21_BEXPTRS, MF2_RIP, STATEF_SKILL5FAST, STATE_EXT};
use crate::doom::m_random::boom::NUM_PR_CLASS;
use crate::doom::m_random::PrClass;
use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

/// The 28 codepointer resolutions: every mnemonic in the mbf21 row table
/// resolves through the applier's `[CODEPTR]` path (`deh::apply::
/// pending_bexptr_row` -- dsda's case-insensitive `A_`-stripped lookup,
/// `d_deh.c:1583-1606`) back to its own row, and every row still carries
/// its C3-landed body in exactly one ABI column. A reverted body or a
/// dropped row breaks this loop, not an mbf21 demo.
#[test]
fn mbf21_census_all_28_codepointers_resolve_to_landed_bodies()
{
    assert_eq!(
        MBF21_BEXPTRS.len(),
        28,
        "the [CODEPTR] row table drifted from dsda's 28 (d_deh.c:1515-1542)"
    );
    for (row_index, row) in MBF21_BEXPTRS.iter().enumerate()
    {
        assert_eq!(
            crate::doom::deh::apply::pending_bexptr_row(row.lookup),
            Some(row_index),
            "mnemonic {} does not resolve to its own row",
            row.lookup
        );
        assert!(
            matches!((row.action, row.weapon_action), (Some(_), None) | (None, Some(_))),
            "row {} lost its landed body (exactly one ABI column must carry it)",
            row.lookup
        );
    }
}

/// The semantic query surface at its tiers: the census asserts the GATE
/// TRUTH, not behavior. The pure `is_mbf21()` gates answer true ONLY at
/// the mbf21 complevel (dead at Vanilla/Boom/Mbf), the four comp[28..31]
/// consumers key the demo-latched comp vector AND the tier (dsda's
/// levels-table scoping, `g_game.c:2698-2705`, so an MBF-format demo
/// cannot arm them), the comp_stairs complement flips with its byte, and
/// the MBF deh codepointer family gate stays a Mbf+Mbf21 capability (the
/// lxdoom ordering). A reverted tier gate or a mis-scoped comp read
/// shows here.
#[test]
fn mbf21_census_query_surface_answers_tier_truth()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    type QueryFn = fn() -> bool;

    //* The pure tier gates (queries.rs, F3-C C3): each wraps `is_mbf21()`
    //* exactly -- live at Mbf21, dead at Vanilla/Boom/Mbf. Grouped per
    //* surface so a deleted row is identifiable from the failure name.
    let tier_gates: &[(&str, QueryFn)] = &[
        //* the codepointer body gate itself
        ("mbf21_codepointers", queries::mbf21_codepointers),
        //* weapon surface
        ("mbf21_check_ammo_aps", queries::mbf21_check_ammo_aps),
        ("mbf21_subtract_aps", queries::mbf21_subtract_aps),
        ("mbf21_damage_nothrust", queries::mbf21_damage_nothrust),
        ("mbf21_fire_silent", queries::mbf21_fire_silent),
        ("mbf21_weapon_ready_noautofire", queries::mbf21_weapon_ready_noautofire),
        ("mbf21_chase_flee_melee", queries::mbf21_chase_flee_melee),
        ("mbf21_masked_fire_aim", queries::mbf21_masked_fire_aim),
        ("mbf21_player_melee_aim", queries::mbf21_player_melee_aim),
        ("mbf21_pickup_autoswitch", queries::mbf21_pickup_autoswitch),
        //* thing surface
        ("mbf21_missile_range_flags", queries::mbf21_missile_range_flags),
        ("mbf21_melee_range_column", queries::mbf21_melee_range_column),
        ("mbf21_full_volume_sounds", queries::mbf21_full_volume_sounds),
        ("mbf21_damage_target_flags", queries::mbf21_damage_target_flags),
        ("mbf21_infighting_groups", queries::mbf21_infighting_groups),
        ("mbf21_projectile_groups", queries::mbf21_projectile_groups),
        ("mbf21_radius_flags", queries::mbf21_radius_flags),
        ("mbf21_boss_death_flags", queries::mbf21_boss_death_flags),
        ("mbf21_low_gravity", queries::mbf21_low_gravity),
        ("mbf21_ripper_projectiles", queries::mbf21_ripper_projectiles),
        ("mbf21_fast_parms_columns", queries::mbf21_fast_parms_columns),
        ("mbf21_bouncer_damage", queries::mbf21_bouncer_damage),
        ("mbf21_extra_validcount", queries::mbf21_extra_validcount),
        //* map features
        ("mbf21_sector_specials", queries::mbf21_sector_specials),
        ("mbf21_line_flags", queries::mbf21_line_flags),
        ("mbf21_tag_scrollers", queries::mbf21_tag_scrollers),
        //* the engine-fix arms
        ("mbf21_vertical_door_identity", queries::mbf21_vertical_door_identity),
        ("mbf21_checkreload_downstate", queries::mbf21_checkreload_downstate),
        ("mbf21_divline_side_y_test", queries::mbf21_divline_side_y_test),
        ("mbf21_intercept_i64", queries::mbf21_intercept_i64),
        ("mbf21_gen_crusher_walkover", queries::mbf21_gen_crusher_walkover),
        ("mbf21_blockmap_skipblstart", queries::mbf21_blockmap_skipblstart),
        ("mbf21_comp_dropoff_permit", queries::mbf21_comp_dropoff_permit),
    ];
    //* The comp[28..31] consumers: tier AND the demo-latched byte.
    let comp_gates: &[(&str, QueryFn, usize)] = &[
        ("ledge_blocking", queries::ledge_blocking, 28),
        ("friendly_spawn", queries::friendly_spawn, 29),
        ("voodoo_scroller_bug", queries::voodoo_scroller_bug, 30),
        ("reserved_line_flag", queries::reserved_line_flag, 31),
    ];

    // Vanilla: the whole tier surface is dead.
    set_live_complevel(Complevel::Vanilla);
    clear_boom_demo_state();
    for (name, q) in tier_gates
    {
        assert!(!q(), "{name} must be dead at Vanilla");
    }
    for (name, q, _) in comp_gates
    {
        assert!(!q(), "{name} must be dead at Vanilla");
    }
    assert!(!queries::mbf_deh_codepointers(), "the deh family gate must be dead at Vanilla");

    // Mbf: still dead -- mbf21 is demo-load-scoped ABOVE the Mbf tier.
    // Only the MBF deh codepointer family gate is live (the lxdoom gate
    // covers both MBF-format tiers).
    set_live_complevel(Complevel::Mbf);
    assert!(!queries::mbf21_codepointers(), "the mbf21 bodies must be dead at Mbf");
    assert!(queries::mbf_deh_codepointers(), "the deh family gate is the lxdoom gate (Mbf+Mbf21)");

    // Mbf21, comp row clear (`mbf_comp` answers false outside a demo,
    // and the mbf21 default row carries comp_stairs 0 -- dsda
    // default_latest_options): every pure tier gate lives, the comp
    // consumers stay dead, and the comp_stairs CLEAR byte is the
    // stair-restore arm.
    set_live_complevel(Complevel::Mbf21);
    for (name, q) in tier_gates
    {
        assert!(q(), "{name} must be live at Mbf21");
    }
    for (name, q, _) in comp_gates
    {
        assert!(!q(), "{name} must stay comp-keyed (byte clear) at Mbf21");
    }
    assert!(queries::mbf21_stair_outer_restore(), "comp_stairs clear = the restore arm");
    assert!(queries::mbf_deh_codepointers(), "the deh family gate is live at Mbf21");

    // An mbf21 demo latching the four comp bytes (and comp_stairs set --
    // the explicit override of the default-0 byte): the comp consumers
    // arm, and the stair restore flips to its set side.
    let mut comp = [0u8; 32];
    for bit in [16usize, 28, 29, 30, 31]
    {
        comp[bit] = 1;
    }
    latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp });
    for (name, q, _) in comp_gates
    {
        assert!(q(), "{name} must arm with its comp byte latched at Mbf21");
    }
    assert!(!queries::mbf21_stair_outer_restore(), "comp_stairs set = the vanilla-resume side");

    // The scoping pin: the SAME latched bytes answer nothing at Mbf --
    // dsda scopes comp 28-31 to mbf21 (fix=mbf21/opt=mbf21), so an
    // MBF-format demo cannot arm them.
    set_live_complevel(Complevel::Mbf);
    for (name, q, bit) in comp_gates
    {
        assert!(!q(), "{name} must be mbf21-scoped (byte {bit} latched)");
    }

    // Restore the session defaults.
    set_live_complevel(Complevel::Vanilla);
    clear_boom_demo_state();
    assert!(matches!(live_complevel(), Complevel::Vanilla));
}

/// The thing/weapon/RNG symbol anchors: compile-time presence pins.
/// Every line names one landed symbol -- deleting it breaks this
/// compilation -- and the value assertions pin only the cheap wire
/// encodings worth carrying while we are here. Behavior lives in each
/// arm's own focused tests.
#[test]
fn mbf21_census_thing_weapon_and_rng_symbols_resolve()
{
    //* Thing surface: the deh group-immunity predicates, the flags2 boss
    //* matrix, the SKILL5FAST side table + its seeding sweep, the RIP
    //* bit + its consumer pit, and the radius pit's SHOOTABLE|BOUNCES
    //* join.
    let _ = crate::doom::p_enemy::mbf21::infighting_immune;
    let _ = crate::doom::p_enemy::mbf21::projectile_immune;
    let _ = crate::doom::p_enemy::mbf21::splash_immune;
    let _ = crate::doom::p_enemy::mbf21::episode_boss_gate_tiered;
    let _ = crate::doom::g_game::actions::set_fast_monsters;
    let _ = std::ptr::addr_of!(STATE_EXT);
    assert_eq!(STATEF_SKILL5FAST, 0x001);
    assert_eq!(MF2_RIP, 1u64 << 17);
    let _ = crate::doom::p_map::move_::pit_check_thing;
    let _ = crate::doom::p_map::radius::pit_radius_attack;

    //* Weapon surface: the P_CheckAmmo aps arm, the friend-masked
    //* bulletslope twin, the pickup autoswitch ladder, and the six WPF
    //* consumer masks (the wire encodings the deh flag tables decode
    //* against).
    let _ = crate::doom::p_pspr::engine::P_CheckAmmo;
    let _ = crate::doom::p_pspr::mbf21::bullet_slope_masked_mbf21;
    let _ = crate::doom::p_inter::give::p_give_ammo_auto_switch;
    assert_eq!(crate::doom::d_items::table::WPF_NOTHRUST, 0x001);
    assert_eq!(crate::doom::d_items::table::WPF_SILENT, 0x002);
    assert_eq!(crate::doom::d_items::table::WPF_NOAUTOFIRE, 0x004);
    assert_eq!(crate::doom::d_items::table::WPF_FLEEMELEE, 0x008);
    assert_eq!(crate::doom::d_items::table::WPF_AUTOSWITCHFROM, 0x010);
    assert_eq!(crate::doom::d_items::table::WPF_NOAUTOSWITCHTO, 0x020);

    //* The RNG frozen tail: 65 classes, dsda's three appended last
    //* (prefix-stable behind the M4 pin).
    assert_eq!(NUM_PR_CLASS, 65);
    assert_eq!(PrClass::Heretic as usize, 62);
    assert_eq!(PrClass::Mbf21 as usize, 63);
    assert_eq!(PrClass::Hexen as usize, 64);
}
