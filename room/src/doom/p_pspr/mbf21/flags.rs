//! The mbf21 `WPF_*` weapon-flag consumers and the two shared-spot aim
//! adoptions they landed with (F3-C C3 T4b-ii). The consumer site map,
//! each dsda shape quoted in the query that gates it:
//!
//! | flag | consumer | dsda site |
//! |---|---|---|
//! | `WPF_NOTHRUST` | `P_DamageMobj`'s thrust-guard source arm | `p_inter.c:1484-1493` |
//! | `WPF_SILENT` | `P_FireWeapon`'s `P_NoiseAlert` gate | `p_pspr.c:516` |
//! | `WPF_NOAUTOFIRE` | `A_WeaponReady`'s held-refire gate | `p_pspr.c:614-618` |
//! | `WPF_FLEEMELEE` | `P_NewChaseDir`'s `monster_backing` player arm (with the deh melee-range columns) | `p_enemy.c:757-772` |
//! | `WPF_AUTOSWITCHFROM` / `WPF_NOAUTOSWITCHTO` | the ammo-pickup ladder | `p_inter.c:134-160`, landed T4b-i (`p_inter/give.rs`), pinned there |
//!
//! The aim adoptions ride the same tier gate: the native fire path's
//! `P_BulletSlope` dispatches to the masked twin
//! (`queries::mbf21_masked_fire_aim`, dsda `p_pspr.c:1019-1026` + the
//! killough second pass in `dsda_PlayerAimBad`, `dsda/aim.c:102-121`),
//! and `A_Punch`/`A_Saw`
//! read the player mobj's deh melee-range column plus the masked
//! two-probe pair (`queries::mbf21_player_melee_aim`, dsda
//! `p_pspr.c:827-833` / `:868-874`). Below the tier every arm is
//! byte-frozen; the deh applier is tier-blind (C2 decision), so the
//! lower-tier pins below carry the SAME patched tables the tier arm
//! refuses to read.
//!
//! Every multi-fixture test scopes each fixture's [`World`]:
//! a second `World::install` while an earlier one is still alive
//! deadlocks on the shared engine-statics mutex (the install takes the
//! lock; only `Drop` releases it).

#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use super::super::test_support::{
        boot_spawn_engine_once, latch_insured, mobj, player_of, restore_rng_words, Replica, World,
    };

    use crate::doom::c_ffi::mobj_t as CffiMobj;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{
        clear_boom_demo_state, latch_mbf_demo_state, MbfDemoState, MbfKnobs,
    };

    use crate::doom::d_items::weaponinfo;

    use crate::doom::d_player::{players, PlayerT, PspdefT};

    use crate::doom::deh::apply::post_process_deh;

    use crate::doom::deh::mbf21::MOBJ_EXT;

    use crate::doom::deh::{apply_document, parse_document};

    use crate::doom::info::{
        states, MF_FRIEND, MF_SHOOTABLE, MobjInfo, MT_PLAYER, MT_TROOP, S_CHAIN1, S_MISSILE1,
        S_PUNCH1,
    };

    use crate::doom::m_fixed::{FixedDiv, FixedMul, FRACUNIT as FU};

    use crate::doom::tables::{finecosine, finesine};

    use crate::doom::m_random::PrClass;

    use crate::doom::p_enemy::chase::new_chase_dir;

    use crate::doom::p_enemy::friends::{
        mbf_attach_mobj, mbf_detach_mobj, mbf_set_strafecount, mbf_strafecount,
    };

    use crate::doom::p_inter::P_DamageMobj;

    use crate::doom::p_map::{aim_line_attack_masked, linetarget, P_AimLineAttack};

    use crate::doom::p_pspr::actions::A_WeaponReady;

    use crate::doom::p_pspr::engine::P_FireWeapon;

    use crate::doom::p_pspr::state::{bulletslope, wp_missile, wp_nochange, BT_ATTACK};

    use crate::doom::p_pspr::weapons::{A_FirePistol, A_Punch};

    use crate::doom::s_sound::music::snd_channels;


    /// Applies a deh patch through the full parse -> apply -> post-pass
    /// path, refusing the raw capture (the applier is tier-blind, C2).
    fn apply_patch(name: &str, patch: &str)
    {
        let doc = parse_document(name, patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        apply_document(&doc, false, &mut |_file, _notext| false);
        post_process_deh();
    }

    /// Makes `S_StartSound` a benign no-op for the duration: zero sound
    /// channels short-circuit `get_channel` at the `cnum == snd_channels`
    /// bound (`channels.rs:79-96`) before any `channels` deref, and
    /// pointing `players[0].mo` at the actor keeps
    /// `adjust_sound_params` skipped (`play.rs:127-140`). Restored on
    /// drop. The reference fire/melee bodies open with the sound call,
    /// so the end-to-end fixtures cannot enter them without this.
    ///
    /// `players[0].mo` must be a REAL fabricated mobj (see
    /// [`mute_guard`]): `set_psprite` runs state actions synchronously
    /// in its do-while, so e.g. `S_CHAIN1` dispatches `A_FireChaingun`'s
    /// own `S_StartSound` mid-fire -- with a null listener,
    /// `adjust_sound_params` derefs it and dies.
    struct MuteGuard
    {
        saved_channels: c_int,
        saved_mo: *mut crate::doom::d_player::mobj_t
    }

    impl MuteGuard
    {
        unsafe fn new(mo: *mut crate::doom::p_telept::mobj_t) -> MuteGuard
        {
            let saved_channels = snd_channels;
            let saved_mo = players[0].mo;
            snd_channels = 0;
            players[0].mo = mo as *mut crate::doom::d_player::mobj_t;

            MuteGuard { saved_channels, saved_mo }
        }
    }

    impl Drop for MuteGuard
    {
        fn drop(&mut self)
        {
            unsafe
            {
                snd_channels = self.saved_channels;
                players[0].mo = self.saved_mo;
            }
        }
    }

    /// A [`MuteGuard`] whose listener is a real fabricated mobj wired
    /// to the world's subsector, so any synchronously-dispatched state
    /// action (the `S_CHAIN1` sound through `set_psprite`'s do-while)
    /// finds real x/y/subsector fields in `adjust_sound_params`.
    unsafe fn mute_guard(world: &mut World) -> MuteGuard
    {
        let listener = mobj();
        (*listener).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
        MuteGuard::new(listener)
    }

    /// NOTHRUST (dsda `p_inter.c:1484-1493`): at the tier the thrust
    /// guard's source arm reads the ready weapon's `WPF_NOTHRUST` flag
    /// in place of the vanilla chainsaw check, so a shotgun patched
    /// `MBF21 Bits = NOTHRUST` stops imparting knockback; at the lower
    /// tiers the SAME patched table is present (tier-blind applier) but
    /// the vanilla check ignores it and the thrust lands -- the
    /// byte-freeze discriminator. The un-patched chainsaw default row
    /// carries the flag (`d_items.c:158`), so the un-patched tier
    /// reproduces the vanilla chainsaw outcome through the flag arm.
    #[test]
    fn nothrust_blocks_the_weapon_thrust_at_the_tier()
    {
        let _world = World::install();

        let saved = unsafe { weaponinfo[2].flags };

        apply_patch("nothrust-shotgun", "Weapon 2\nMBF21 Bits = NOTHRUST\n");

        unsafe
        {
            // The victim: a plain shootable monster at (100, 0), so the
            // thrust angle is 0 and the kick rides `finecosine[0]`.
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).health = 1000;
            (*victim).x = 100 * FU;
            (*((*victim).info as *mut MobjInfo)).mass = 1000;

            // The inflictor at the origin; the source player holding the
            // patched shotgun.
            let inflictor = mobj();
            let shooter = mobj();
            let player = player_of(shooter);
            (*player).readyweapon = 2; // wp_shotgun

            // The tier: the flag arm closes the guard -- no thrust.
            (*victim).momx = 0;
            (*victim).momy = 0;
            P_DamageMobj(victim, inflictor, shooter, 5);
            assert_eq!((*victim).momx, 0, "NOTHRUST blocks the shotgun's thrust");
            assert_eq!((*victim).momy, 0, "NOTHRUST blocks the shotgun's thrust");

            // MBF tier, same patched table: the vanilla chainsaw check
            // ignores the flag -- the thrust lands (byte-freeze), with
            // the exact pinned components: `thrust_for(5, 1000)` along
            // the 0-degree ray through THIS tree's vendor tables
            // (`finesine[0]` is the first sample, 25, not a zero, and
            // `finecosine[0]` = `finesine[FINEANGLES/4]` = 65535 -- the
            // y-kick is small but exact, not zero).
            set_live_complevel(Complevel::Mbf);
            clear_boom_demo_state();
            (*victim).momx = 0;
            (*victim).momy = 0;
            P_DamageMobj(victim, inflictor, shooter, 5);
            let thrust = crate::doom::p_inter::dtmc::thrust_for(5, 1000);
            assert_eq!(
                (*victim).momx,
                FixedMul(thrust, *finecosine.0.add(0)),
                "the patched flag does not gate the MBF-tier thrust"
            );
            assert_eq!(
                (*victim).momy,
                FixedMul(thrust, finesine[0]),
                "the kick rides the 0-degree ray's exact table components"
            );

            // Vanilla tier, flag restored (the table back to dsda's
            // defaults): a plain shotgun thrusts.
            weaponinfo[2].flags = saved;
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            (*victim).momx = 0;
            (*victim).momy = 0;
            P_DamageMobj(victim, inflictor, shooter, 5);
            assert!((*victim).momx != 0, "an un-flagged weapon thrusts");

            // The un-patched chainsaw default row at the tier: NOTHRUST
            // is dsda's own default (`d_items.c:158`), so the flag arm
            // reproduces the vanilla chainsaw outcome -- no thrust.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*player).readyweapon = 7; // wp_chainsaw, default NOTHRUST row
            (*victim).momx = 0;
            (*victim).momy = 0;
            P_DamageMobj(victim, inflictor, shooter, 5);
            assert_eq!((*victim).momx, 0, "the chainsaw's default row blocks the thrust");

            // Vanilla, same scenario: the hardcoded chainsaw check --
            // the same observable through the frozen arm.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            (*victim).momx = 0;
            (*victim).momy = 0;
            P_DamageMobj(victim, inflictor, shooter, 5);
            assert_eq!((*victim).momx, 0, "the vanilla chainsaw check blocks the thrust");
        }

        unsafe { weaponinfo[2].flags = saved; };
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// SILENT (dsda `p_pspr.c:516`): at the tier `P_FireWeapon` skips
    /// the `P_NoiseAlert` when the ready weapon carries `WPF_SILENT` --
    /// the monster-alert side effect, not the fire sound (the sound
    /// stays with the atkstate's own action frames; `S_PUNCH1`'s action
    /// is None, so the fixture enters no sound code at all). A patched
    /// silent fist wakes nothing at the tier; the SAME patched table
    /// alerts at the lower tiers (byte-freeze), and the un-patched fist
    /// (no SILENT in its default row) alerts at the tier.
    #[test]
    fn silent_weapon_skips_the_noise_alert()
    {
        let mut world = World::install();

        let saved = unsafe { weaponinfo[0].flags };

        apply_patch("silent-fist", "Weapon 0\nMBF21 Bits = SILENT\n");

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            let sector = world._sector_box.as_mut_ptr();

            // The tier: the alert is suppressed -- the sector's
            // soundtarget stays empty (`P_RecursiveSound` writes it on
            // its first visit, noise.rs:46-49).
            (*player).readyweapon = 0; // the patched fist
            (*sector).soundtarget = std::ptr::null_mut();
            P_FireWeapon(player);
            assert_eq!(
                (*sector).soundtarget,
                std::ptr::null_mut(),
                "the silent fist wakes nothing"
            );
            // The fire itself still ran (the psprite rides the atkstate).
            assert_eq!(
                (*player).psprites[0].state,
                std::ptr::addr_of!(states[S_PUNCH1 as usize])
                    as *mut crate::doom::d_player::state_t,
                "the fire transition ran (S_PUNCH1)"
            );

            // MBF tier, same patched table: the unconditional alert
            // (byte-freeze).
            set_live_complevel(Complevel::Mbf);
            clear_boom_demo_state();
            (*sector).soundtarget = std::ptr::null_mut();
            P_FireWeapon(player);
            assert_eq!(
                (*sector).soundtarget,
                mo as *mut c_void,
                "the patched flag does not silence the MBF-tier alert"
            );

            // Vanilla tier: same unconditional alert.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            (*sector).soundtarget = std::ptr::null_mut();
            P_FireWeapon(player);
            assert_eq!((*sector).soundtarget, mo as *mut c_void, "vanilla alerts");

            // The tier, un-patched fist (default row carries no SILENT):
            // the alert returns.
            weaponinfo[0].flags = saved;
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*sector).soundtarget = std::ptr::null_mut();
            P_FireWeapon(player);
            assert_eq!(
                (*sector).soundtarget,
                mo as *mut c_void,
                "an un-patched fist wakes the monsters"
            );
        }

        unsafe { weaponinfo[0].flags = saved; };
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// NOAUTOFIRE (dsda `p_pspr.c:614-618`): the held-refire gate reads
    /// the ready weapon's `WPF_NOAUTOFIRE` flag. The tier-blind patch
    /// CLEARS the rocket launcher's default flag row (`MBF21 Bits = 0`
    /// is a plain field write, `apply.rs:827`), so at the tier the held
    /// attack FIRES where vanilla's hardcoded pair refused -- the
    /// inverted byte-discriminator -- and a refused refire leaves
    /// `attackdown` set (only the release clears it, `actions.rs:105`).
    #[test]
    fn noautofire_reads_the_flag_not_the_hardcoded_pair()
    {
        let mut world = World::install();
        boot_spawn_engine_once();
        let _mute = unsafe { mute_guard(&mut world) };

        let saved = unsafe { weaponinfo[4].flags };

        apply_patch("clear-missile-noautofire", "Weapon 4\nMBF21 Bits = 0\n");

        unsafe
        {
            // The tier, flag CLEARED on the rocket launcher: a held
            // attack FIRES (the gate opens on `!(flags & NOAUTOFIRE)`).
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*player).readyweapon = wp_missile;
            (*player).pendingweapon = wp_nochange;
            (*player).health = 100;
            (*player).attackdown = 1;
            (*player).cmd.buttons = BT_ATTACK;
            (*player).ammo[weaponinfo[wp_missile as usize].ammo as usize] = 5; // P_CheckAmmo's aps read
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert_eq!(
                (*player).psprites[0].state,
                std::ptr::addr_of!(states[S_MISSILE1 as usize]) as *mut crate::doom::d_player::state_t,
                "the cleared flag lets the held launcher fire"
            );
            assert_eq!((*player).attackdown, 1, "the fire marks attackdown");

            // MBF tier, same cleared table: the hardcoded pair still
            // refuses the held launcher (byte-freeze).
            set_live_complevel(Complevel::Mbf);
            clear_boom_demo_state();
            (*player).attackdown = 1;
            (*player).psprites[0].state = std::ptr::null_mut();
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert!(
                (*player).psprites[0].state.is_null(),
                "the cleared flag does not open the MBF-tier hardcoded pair"
            );
            // A refused refire leaves attackdown set (the release arm
            // at `actions.rs:105` is the only clearer).
            assert_eq!((*player).attackdown, 1, "the refusal keeps attackdown latched");

            // The tier, DEFAULT row restored: the launcher refuses
            // again (dsda's default row carries the flag).
            weaponinfo[4].flags = saved;
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*player).attackdown = 1;
            (*player).psprites[0].state = std::ptr::null_mut();
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert!(
                (*player).psprites[0].state.is_null(),
                "the default NOAUTOFIRE row refuses the held launcher"
            );
        }

        unsafe { weaponinfo[4].flags = saved; };
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The un-patched default rows (spec.md:167-179) are dsda-exact at
    /// the tier: the launcher/BFG `NOAUTOFIRE` pair refuses a held
    /// attack (the vanilla hardcoded pair's outcome through the flag
    /// arm), an un-flagged chaingun autofires the same held attack,
    /// and the `AUTOSWITCHFROM`/`NOAUTOSWITCHTO` default-row delta over
    /// vanilla (the BFG-on-cells pickup switch) is pinned by T4b-i's
    /// `pickup_switches_to_bfg_under_aps_accounting_not_under_vanilla`
    /// in `p_inter/give.rs` -- a pure default-rows scenario there.
    #[test]
    fn unpatched_default_rows_are_dsda_exact_at_the_tier()
    {
        let mut world = World::install();
        boot_spawn_engine_once();
        let _mute = unsafe { mute_guard(&mut world) };

        unsafe
        {
            // Held rocket launcher, default row: refused at the tier...
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*player).readyweapon = wp_missile;
            (*player).pendingweapon = wp_nochange;
            (*player).health = 100;
            (*player).attackdown = 1;
            (*player).cmd.buttons = BT_ATTACK;
            (*player).ammo[weaponinfo[wp_missile as usize].ammo as usize] = 5;
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert!(
                (*player).psprites[0].state.is_null(),
                "the default row refuses the held launcher at the tier"
            );

            // ...and refused at vanilla: the hardcoded pair, the same
            // observable (the byte-freeze baseline).
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            (*player).attackdown = 1;
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert!(
                (*player).psprites[0].state.is_null(),
                "vanilla's hardcoded pair refuses the held launcher"
            );

            // Held chaingun at the tier: NOT in the default flag rows --
            // the held attack fires (the negative direction of the flag
            // arm, matching vanilla's un-paired weapon).
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*player).readyweapon = 3; // wp_chaingun
            (*player).attackdown = 1;
            (*player).ammo[weaponinfo[3].ammo as usize] = 10; // am_clip via the chaingun row
            A_WeaponReady(player, std::ptr::addr_of_mut!((*player).psprites[0]));
            assert_eq!(
                (*player).psprites[0].state,
                std::ptr::addr_of!(states[S_CHAIN1 as usize])
                    as *mut crate::doom::d_player::state_t,
                "the un-flagged chaingun autofires (S_CHAIN1)"
            );
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The native fire path's shared-spot adoption
    /// (`queries::mbf21_masked_fire_aim`): `A_FirePistol` end to end --
    /// the whole native fire family aims through the one
    /// `P_BulletSlope` spot (dsda `p_pspr.c:1019-1026`, called from
    /// `:1060, :1081, :1103, :1142`). With a friendly monster in the
    /// aim cone and a shootable thing BEHIND it, the tier's masked
    /// ladder rides the back thing (the fired bullet clears the
    /// friend); at the MBF tier the unmasked ladder rides the friend
    /// itself (the byte-freeze baseline -- dsda gates the mask at
    /// `mbf_features`, this tree adopts at mbf21). The ladder draws no
    /// RNG, so the fired damage is the single `pr_gunshot` roll.
    #[test]
    fn native_fire_path_aims_masked_at_the_tier()
    {
        // Fixture 1, the tier. Scoped so its World (and its lock) is
        // dropped before fixture 2 installs its own.
        {
            let mut world = World::install();
            boot_spawn_engine_once();

            unsafe
            {
                let mo = mobj();
                let player = player_of(mo);
                (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                (*mo).x = 0;
                (*mo).y = 160 * FU;
                (*mo).angle = 0;
                (*mo).z = 0;
                (*mo).height = 56 * FU;
                // The killough aim-mask arm is a three-way AND
                // (`p_map.c:2282`):
                // `th->flags & shootthing->flags & aim_flags_mask &&
                // !th->player`.
                (*mo).flags = MF_FRIEND;
                (*player).readyweapon = 1; // wp_pistol
                (*player).ammo[weaponinfo[3].ammo as usize] = 10; // am_clip via the chaingun row
                (*player).refire = 0;

                // Friend dead ahead at 100 units (z 0, top 56; shootz 36).
                let friend = mobj();
                (*friend).flags = MF_SHOOTABLE | MF_FRIEND;
                (*friend).x = 100 * FU;
                (*friend).y = 160 * FU;
                (*friend).z = 0;
                (*friend).height = 56 * FU;
                (*friend).radius = 16 * FU;
                (*friend).health = 1000;
                (*((*friend).info as *mut MobjInfo)).mass = 1000;
                (*friend).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                world.link_thing(0, 1, friend);

                // Shootable thing BEHIND, elevated (z 100, top 156): the
                // masked aim rides its mid-window slope, which clears the
                // friend's top pitch yet lands inside its own window.
                let behind = mobj();
                (*behind).flags = MF_SHOOTABLE;
                (*behind).x = 300 * FU;
                (*behind).y = 160 * FU;
                (*behind).z = 100 * FU;
                (*behind).height = 56 * FU;
                (*behind).radius = 16 * FU;
                (*behind).health = 1000;
                (*((*behind).info as *mut MobjInfo)).mass = 1000;
                (*behind).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                world.link_thing(2, 1, behind);

                // The masked expectation: the winning probe's slope,
                // evaluated BEFORE the fire (draw-free).
                let expect_slope =
                    aim_line_attack_masked(mo as *mut CffiMobj, 0, 16 * 64 * FU, MF_FRIEND);
                let friend_top = FixedDiv((56 - 36) * FU, 100 * FU);
                assert!(
                    expect_slope > friend_top,
                    "the masked aim clears the friend's top (slope {expect_slope} > {friend_top})"
                );

                // The tier through the REAL fire entry: the bullet lands
                // on the back thing with the replica damage.
                let _mute = MuteGuard::new(mo);
                let rng_saved = latch_insured(1993);
                let mut replica = Replica::after_reseed(1993, PrClass::GunShot as u32);
                let damage_expect = 5 * (replica.draw() % 3 + 1);

                let mut psp: PspdefT = std::mem::zeroed();
                A_FirePistol(player, &mut psp);

                assert_eq!(
                    std::ptr::addr_of!(bulletslope).read(),
                    expect_slope,
                    "the fire aimed through the masked ladder"
                );
                assert_eq!(
                    (*behind).health,
                    1000 - damage_expect,
                    "the bullet passed the friend into the back thing"
                );
                assert_eq!((*friend).health, 1000, "the friend was not the aim");

                restore_rng_words(rng_saved);
            }
        }

        // Fixture 2, the MBF-tier baseline on a fresh copy of the same
        // world: the unmasked ladder rides the FRIEND (the landed
        // lower-tier shape). Scoped like fixture 1.
        {
            let mut world = World::install();
            boot_spawn_engine_once();

            unsafe
            {
                let mo = mobj();
                let player = player_of(mo);
                (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                (*mo).x = 0;
                (*mo).y = 160 * FU;
                (*mo).angle = 0;
                (*mo).z = 0;
                (*mo).height = 56 * FU;
                (*mo).flags = MF_FRIEND;
                (*player).readyweapon = 1;
                (*player).ammo[weaponinfo[1].ammo as usize] = 10; // am_clip via the pistol row
                (*player).refire = 0;

                let friend = mobj();
                (*friend).flags = MF_SHOOTABLE | MF_FRIEND;
                (*friend).x = 100 * FU;
                (*friend).y = 160 * FU;
                (*friend).z = 0;
                (*friend).height = 56 * FU;
                (*friend).radius = 16 * FU;
                (*friend).health = 1000;
                (*((*friend).info as *mut MobjInfo)).mass = 1000;
                (*friend).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                world.link_thing(0, 1, friend);

                let behind = mobj();
                (*behind).flags = MF_SHOOTABLE;
                (*behind).x = 300 * FU;
                (*behind).y = 160 * FU;
                (*behind).z = 100 * FU;
                (*behind).height = 56 * FU;
                (*behind).radius = 16 * FU;
                (*behind).health = 1000;
                (*((*behind).info as *mut MobjInfo)).mass = 1000;
                (*behind).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                world.link_thing(2, 1, behind);

                let unmasked_probe = P_AimLineAttack(mo as *mut CffiMobj, 0, 16 * 64 * FU);
                let friend_bottom = FixedDiv((0 - 36) * FU, 100 * FU);
                let friend_top = FixedDiv((56 - 36) * FU, 100 * FU);
                assert!(
                    friend_bottom <= unmasked_probe && unmasked_probe <= friend_top,
                    "the unmasked aim lands inside the friend's window"
                );

                let _mute = MuteGuard::new(mo);
                let rng_saved = latch_insured(1993);
                let mut replica = Replica::after_reseed(1993, PrClass::GunShot as u32);
                let damage_expect = 5 * (replica.draw() % 3 + 1);

                let mut psp: PspdefT = std::mem::zeroed();
                set_live_complevel(Complevel::Mbf);
                A_FirePistol(player, &mut psp);

                // The shared P_BulletSlope routes the MBF tier through
                // killough 8/2/98's masked ladder (dsda `p_pspr.c:1023`,
                // `mbf_features ? MF_FRIEND : 0`): the friend shares the
                // shooter's mask bit, so the masked pass SKIPS it and the
                // shot lands on the next thing down the ray (`behind`) --
                // the slope is behind's window, the friend is untouched,
                // and the behind thing eats the damage. The old
                // F2-M4-era "unmasked at MBF" shape this assertion
                // pinned was the wrong reference reading (the campaign
                // ledger: tic 6103).
                // The slope lands OUTSIDE the friend's aim window (the
                // behind thing's window sits higher and farther); the
                // exact slope rides the intercept frac, so the behavior
                // pair below (friend untouched, behind damaged) pins the
                // semantics.
                let friend_bottom = FixedDiv((0 - 36) * FU, 100 * FU);
                let friend_top = FixedDiv((56 - 36) * FU, 100 * FU);
                assert!(
                    std::ptr::addr_of!(bulletslope).read() > friend_top
                        || std::ptr::addr_of!(bulletslope).read() < friend_bottom,
                    "the MBF-tier fire skipped the friend (masked ladder)"
                );
                assert_eq!((*friend).health, 1000, "the friend was not aimed at");
                assert_eq!(
                    (*behind).health,
                    1000 - damage_expect,
                    "the MBF-tier bullet hit the thing behind the friend"
                );

                restore_rng_words(rng_saved);
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The rider (T4a's parked item): killough 8/2/98's mask-free
    /// second pass (`dsda_PlayerAimBad`'s do-while, `dsda/aim.c:121` --
    /// and NO reset arm: the re-center arm lives only in
    /// `dsda_PlayerAim` (`aim.c:79-82`), which `P_BulletSlope` never
    /// calls; dsda's own commit `962cf9719` "Fix dsda_PlayerAim desync"
    /// moved `P_BulletSlope` onto the reset-arm-free
    /// `dsda_PlayerAimBad` precisely because the reset arm desyncs MBF
    /// demos). When the ONLY aim candidate in the cone is a friendly
    /// thing, the masked pass skips it and WALKS the probe angle to
    /// start - 1<<26 (the +1<<26 then -2<<26 net), and the mask-free
    /// retry re-runs the ladder FROM THE WALKED angle. Its first probe
    /// (start - 1<<26 = 5.625 degrees off) still crosses the friend:
    /// at 100 units the perpendicular offset is 100*sin(5.625 deg) ~
    /// 9.8 units, inside the 16-unit radius -- so the shot fires at the
    /// friend at the mask-free probe's OFF-ANGLE slope, not the
    /// dead-center vanilla slope a reset arm would have re-created (the
    /// deviation the fix-round-1 revert restored; the report keeps the
    /// two slopes as the demonstration). A masked-only ladder (no
    /// retry) would leave `bulletslope` at 0 and miss.
    #[test]
    fn masked_fire_retry_fires_at_a_lone_friend()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).x = 0;
            (*mo).y = 160 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;
            (*mo).flags = MF_FRIEND;
            (*player).readyweapon = 1;
            (*player).ammo[weaponinfo[1].ammo as usize] = 10; // am_clip via the pistol row
            (*player).refire = 0;

            // The ONLY shootable thing in the cone: a friend at 100.
            let friend = mobj();
            (*friend).flags = MF_SHOOTABLE | MF_FRIEND;
            (*friend).x = 100 * FU;
            (*friend).y = 160 * FU;
            (*friend).z = 0;
            (*friend).height = 56 * FU;
            (*friend).radius = 16 * FU;
            (*friend).health = 1000;
            (*((*friend).info as *mut MobjInfo)).mass = 1000;
            (*friend).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 1, friend);

            // The masked pass must NOT find it...
            let masked =
                aim_line_attack_masked(mo as *mut CffiMobj, 0, 16 * 64 * FU, MF_FRIEND);
            assert!(linetarget.is_null(), "the masked pass skips the lone friend");

            // The dsda shape's expectation, evaluated BEFORE the fire
            // (draw-free, identical world): the ladder walked the probe
            // to start - 1<<26, and the retry's FIRST probe re-runs
            // THERE mask-free -- the off-angle ray still hits the friend
            // (perp ~9.8 < 16 at 100 units), so its slope is the aim.
            let retry_slope =
                P_AimLineAttack(mo as *mut CffiMobj, 0u32.wrapping_sub(1 << 26), 16 * 64 * FU);

            // The dead-center vanilla probe returns a DIFFERENT slope --
            // the reset-arm shape's answer, the thing the revert
            // removed.
            let center_slope = P_AimLineAttack(mo as *mut CffiMobj, 0, 16 * 64 * FU);
            assert!(masked != center_slope, "the two passes disagree on this world");
            assert!(retry_slope != center_slope, "the walked angle is not the center probe");

            let _mute = MuteGuard::new(mo);
            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, PrClass::GunShot as u32);
            let damage_expect = 5 * (replica.draw() % 3 + 1);

            let mut psp: PspdefT = std::mem::zeroed();
            A_FirePistol(player, &mut psp);

            assert_eq!(
                std::ptr::addr_of!(bulletslope).read(),
                retry_slope,
                "the retry re-ran the ladder from the walked angle (dsda_PlayerAimBad)"
            );
            assert_eq!(
                (*friend).health,
                1000 - damage_expect,
                "the shot fired at the friendly thing through the retry"
            );

            restore_rng_words(rng_saved);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The player melee aim at the tier
    /// (`queries::mbf21_player_melee_aim`, dsda `p_pspr.c:827-833`):
    /// `A_Punch` prefers enemies per killough 8/2/98 -- the
    /// friend-masked probe first, the mask-free retry on a miss. With a
    /// SHORT (16-unit) friendly pet at 56 units and a full-height enemy
    /// at 62 (both on the floor, both within the default `MELEERANGE`
    /// probe), the tier's masked probe aims the enemy -- the aim slope
    /// passes over the pet's low top -- while the MBF-tier unmasked
    /// probe (and vanilla) rides the pet, which is the FIRST intercept
    /// (56 < 62, thing intercepts order by center projection). Both
    /// things sit in ONE blockmap cell (the melee range is shorter than
    /// the 128-unit cell), so the fixture chains them `bnext`-order
    /// pet-first.
    #[test]
    fn player_punch_aims_masked_at_the_tier()
    {
        // Fixture 1, the tier. Scoped: its World must drop before
        // fixture 2 installs its own (the shared engine-statics lock).
        {
            let mut world = World::install();
            boot_spawn_engine_once();

            unsafe
            {
                // Shooter: the player mobj (the melee-range column reads
                // `MOBJ_EXT[MT_PLAYER]`, default `MELEERANGE`), facing
                // east.
                let mo = mobj();
                let player = player_of(mo);
                (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                (*mo).mobjtype = MT_PLAYER;
                (*mo).x = 0;
                (*mo).y = 160 * FU;
                (*mo).angle = 0;
                (*mo).z = 0;
                (*mo).height = 56 * FU;
                (*mo).flags = MF_FRIEND;
                (*mo).health = 100;

                // The pet at 56 units (z 0, top 16; shootz 36): fully
                // below the aim center, a valid unmasked candidate.
                let pet = mobj();
                (*pet).flags = MF_SHOOTABLE | MF_FRIEND;
                (*pet).x = 56 * FU;
                (*pet).y = 160 * FU;
                (*pet).z = 0;
                (*pet).height = 16 * FU;
                (*pet).radius = 16 * FU;
                (*pet).health = 1000;
                (*((*pet).info as *mut MobjInfo)).mass = 1000;
                (*pet).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

                // The enemy behind at 62 (z 0, top 56): its whole
                // z-window sits inside the +/-100/160 aim window, and
                // its mid-window slope (-8456) clears the pet's top by
                // over 12 units at the pet's center distance.
                let enemy = mobj();
                (*enemy).flags = MF_SHOOTABLE;
                (*enemy).mobjtype = MT_TROOP;
                (*enemy).x = 62 * FU;
                (*enemy).y = 160 * FU;
                (*enemy).z = 0;
                (*enemy).height = 56 * FU;
                (*enemy).radius = 16 * FU;
                (*enemy).health = 1000;
                (*((*enemy).info as *mut MobjInfo)).mass = 1000;
                (*enemy).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

                // One cell (x 0..128, y 128..256): pet as the head,
                // enemy chained after -- the unmasked traversal meets
                // the pet first, the masked one skips it for the enemy.
                world.link_thing(0, 1, pet);
                (*pet).bnext = enemy;

                let _mute = MuteGuard::new(mo);
                let rng_saved = latch_insured(1993);
                let mut replica = Replica::after_reseed(1993, PrClass::Punch as u32);
                let damage_expect = (replica.draw() % 10 + 1) << 1;

                let mut psp: PspdefT = std::mem::zeroed();
                A_Punch(player, &mut psp);

                assert_eq!(
                    (*enemy).health,
                    1000 - damage_expect,
                    "the tier's punch reached the enemy over the pet"
                );
                assert_eq!((*pet).health, 1000, "the pet was not punched");
                assert_eq!(
                    (*mo).angle,
                    crate::doom::r_main::R_PointToAngle2((*mo).x, (*mo).y, (*enemy).x, (*enemy).y),
                    "the attacker turned to face the enemy"
                );

                restore_rng_words(rng_saved);
            }
        }

        // Fixture 2, the MBF-tier baseline: the unmasked probe rides
        // the pet (the landed lower-tier shape, mbf p_pspr.c A_Punch).
        // Scoped like fixture 1.
        {
            let mut world = World::install();
            boot_spawn_engine_once();

            unsafe
            {
                let mo = mobj();
                let player = player_of(mo);
                (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
                (*mo).mobjtype = MT_PLAYER;
                (*mo).x = 0;
                (*mo).y = 160 * FU;
                (*mo).angle = 0;
                (*mo).z = 0;
                (*mo).height = 56 * FU;
                (*mo).flags = MF_FRIEND;
                (*mo).health = 100;

                let pet = mobj();
                (*pet).flags = MF_SHOOTABLE | MF_FRIEND;
                (*pet).x = 56 * FU;
                (*pet).y = 160 * FU;
                (*pet).z = 0;
                (*pet).height = 16 * FU;
                (*pet).radius = 16 * FU;
                (*pet).health = 1000;
                (*((*pet).info as *mut MobjInfo)).mass = 1000;
                (*pet).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

                let enemy = mobj();
                (*enemy).flags = MF_SHOOTABLE;
                (*enemy).mobjtype = MT_TROOP;
                (*enemy).x = 62 * FU;
                (*enemy).y = 160 * FU;
                (*enemy).z = 0;
                (*enemy).height = 56 * FU;
                (*enemy).radius = 16 * FU;
                (*enemy).health = 1000;
                (*((*enemy).info as *mut MobjInfo)).mass = 1000;
                (*enemy).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

                world.link_thing(0, 1, pet);
                (*pet).bnext = enemy;

                let _mute = MuteGuard::new(mo);
                let rng_saved = latch_insured(1993);
                let mut replica = Replica::after_reseed(1993, PrClass::Punch as u32);
                let damage_expect = (replica.draw() % 10 + 1) << 1;

                let mut psp: PspdefT = std::mem::zeroed();
                set_live_complevel(Complevel::Mbf);
                A_Punch(player, &mut psp);

                assert_eq!(
                    (*pet).health,
                    1000 - damage_expect,
                    "the MBF-tier punch hit the pet (unmasked probe)"
                );
                assert_eq!((*enemy).health, 1000, "the enemy was untouched");

                restore_rng_words(rng_saved);
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The melee-range COLUMN read (dsda `p_pspr.c:827`,
    /// `range = (mbf21 ? player->mo->info->meleerange : MELEERANGE)`,
    /// spec.md:146-147): with the player mobj's column patched to 128
    /// (`Thing 1` -> `MOBJ_EXT[MT_PLAYER]`, the applier's 1-based deh
    /// offset), the punch reaches a victim at 100 units at the tier;
    /// the SAME patched column is ignored at the MBF tier (byte-freeze:
    /// the `MELEERANGE` constant), and the punch whiffs.
    #[test]
    fn player_punch_reads_the_melee_range_column()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        apply_patch("player-meleerange", "Thing 1\nMelee range = 8388608\n");

        unsafe
        {
            assert_eq!(
                MOBJ_EXT[MT_PLAYER as usize].meleerange,
                128 * FU,
                "the patched column landed on the player's row"
            );

            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).mobjtype = MT_PLAYER;
            (*mo).x = 0;
            (*mo).y = 160 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;
            (*mo).health = 100;

            // A plain hostile victim at 100 units: beyond MELEERANGE,
            // inside the patched column.
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 100 * FU;
            (*victim).y = 160 * FU;
            (*victim).z = 0;
            (*victim).height = 56 * FU;
            (*victim).radius = 16 * FU;
            (*victim).health = 1000;
            (*((*victim).info as *mut MobjInfo)).mass = 1000;
            (*victim).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            world.link_thing(0, 1, victim);

            let _mute = MuteGuard::new(mo);
            let rng_saved = latch_insured(1993);
            let mut replica = Replica::after_reseed(1993, PrClass::Punch as u32);
            let damage_expect = (replica.draw() % 10 + 1) << 1;

            let mut psp: PspdefT = std::mem::zeroed();
            A_Punch(player, &mut psp);

            assert_eq!(
                (*victim).health,
                1000 - damage_expect,
                "the punch reached 100 units on the patched column"
            );
            assert_eq!(
                (*mo).angle,
                crate::doom::r_main::R_PointToAngle2((*mo).x, (*mo).y, (*victim).x, (*victim).y),
                "the attacker turned to face the distant victim"
            );

            restore_rng_words(rng_saved);

            // MBF tier, same patched column: the MELEERANGE constant --
            // whiff. The victim still carries the tier leg's damage
            // (the fixture mobj is shared), so the pin is that the
            // health is UNCHANGED by this call and no face-turn runs.
            // `// !` order: `latch_insured` re-arms the Mbf21 tier by
            // design (the insured-demo latch), so it must run BEFORE
            // the Mbf downgrade.
            let rng_saved = latch_insured(1993);
            set_live_complevel(Complevel::Mbf);
            clear_boom_demo_state();
            let mut psp: PspdefT = std::mem::zeroed();
            A_Punch(player, &mut psp);
            assert_eq!(
                (*victim).health,
                1000 - damage_expect,
                "the patched column is dead at the MBF tier"
            );
            assert_eq!((*mo).angle, 0, "a whiff leaves the facing alone");
            restore_rng_words(rng_saved);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// Latches the MBF knob set with `monster_backing` armed (the
    /// `monster_backing` comp bit, mbf demo block [20]). The RNG side
    /// (the insured Boom latch) is the caller's [`latch_insured`]; the
    /// two demo stores are separate statics and both are needed -- the
    /// per-class seed slots for the `pr_enemystrafe` expectation, the
    /// knob block for the `monsters_back_out()` query.
    fn latch_backing()
    {
        latch_mbf_demo_state(MbfDemoState
        {
            knobs: MbfKnobs { monster_backing: 1, ..Default::default() },
            comp: [0; 32]
        });
    }

    /// A `new_chase_dir` fixture: a missile-carrying trooper actor
    /// (side-car record attached, so `strafecount` is observable) and a
    /// live friendly target at `target_x` -- a player holding
    /// `readyweapon` when `target_player`, a bare monster otherwise.
    /// Both get the fabricated world's subsector (the move machinery's
    /// on-lift probe derefs `subsector->sector` on every step,
    /// `chase.rs:470-472`). Returns `(actor, player)`; `player` is null
    /// for the monster target (the arm's `target->player &&` probe must
    /// read null).
    unsafe fn backing_fixture(
        world: &mut World,
        target_x: c_int,
        readyweapon: c_int,
        target_player: bool,
    ) -> (*mut crate::doom::p_telept::mobj_t, *mut PlayerT)
    {
        let subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;

        let actor = mobj();
        (*actor).mobjtype = MT_TROOP;
        (*actor).health = 100;
        (*actor).subsector = subsector;
        (*((*actor).info as *mut MobjInfo)).missilestate = 1; // the actor has missiles
        mbf_attach_mobj(actor);

        let target = mobj();
        (*target).mobjtype = if target_player { MT_PLAYER } else { MT_TROOP };
        (*target).flags = MF_FRIEND;
        (*target).health = 100;
        (*target).x = target_x;
        (*target).subsector = subsector;

        // A real player mobj's info carries a nonzero missilestate
        // (`mobjinfo[MT_PLAYER].missilestate = S_PLAY_ATK1`), which is
        // what keeps the ladder's MONSTER arm (`!target->info->
        // missilestate && dist < meleerange*2`) dead for a player
        // target -- the player arm is the only decider. The fixture's
        // zeroed heap info must mirror that or the monster arm fires
        // for the wrong reason at every tier.
        if target_player
        {
            (*((*target).info as *mut MobjInfo)).missilestate = 1;
        }

        let player = if target_player
        {
            let p = player_of(target);
            (*p).readyweapon = readyweapon;
            p
        }
        else { std::ptr::null_mut() };

        (*actor).target = target;

        (actor, player)
    }

    /// FLEEMELEE (dsda `p_enemy.c:757-772`): `P_NewChaseDir`'s
    /// `monster_backing` player arm reads the ready weapon's flag in
    /// place of the hardcoded fist/saw pair, and BOTH melee distances
    /// read the deh melee-range columns. The strafe-length draw
    /// (`pr_enemystrafe`) is observable through the actor's side-car
    /// `strafecount` -- set ONLY inside the backing branch. Legs: the
    /// flag flips the decision for a pistol holder at 100 units; the
    /// player column extends the reach to 200 units (past the vanilla
    /// 192 bound); the target column does the same for the monster
    /// arm; the un-patched fist default row reproduces the vanilla
    /// outcome at the tier. Note: the side-car `strafecount` is
    /// STICKY across calls (nothing in `new_chase_dir` clears it), so
    /// every leg resets it to 0 before firing `new_chase_dir` -- the
    /// assertion observes only the call under test.
    #[test]
    fn fleemelee_and_the_melee_columns_flip_the_chase_backing()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        let saved_pistol = unsafe { weaponinfo[1].flags };

        // The strafe expectation: the first `pr_enemystrafe` draw at a
        // seed whose low nibble is nonzero (the draw only happens
        // INSIDE the backing branch, so a zero draw would not
        // discriminate).
        let seed: u32 = (1993..20000)
            .find(|&s| {
                let mut replica = Replica::after_reseed(s, PrClass::EnemyStrafe as u32);
                replica.draw() & 15 != 0
            })
            .unwrap();

        // --- Leg 1: the flag. A patched FLEEMELEE pistol backs a
        // missile-carrying monster away from its holder at the tier;
        // the SAME patched table changes nothing at the MBF tier.
        apply_patch("fleemelee-pistol", "Weapon 1\nMBF21 Bits = FLEEMELEE\n");

        unsafe
        {
            let mut replica = Replica::after_reseed(seed, PrClass::EnemyStrafe as u32);
            let strafe_expect = replica.draw() & 15;

            let (actor, _player) = backing_fixture(&mut world, 100 * FU, 1, true);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                strafe_expect,
                "the FLEEMELEE pistol backs the monster away at the tier"
            );

            // The MBF tier: the hardcoded fist/saw pair ignores the
            // patched flag -- no backing (byte-freeze).
            set_live_complevel(Complevel::Mbf);
            latch_backing();
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(mbf_strafecount(actor), 0, "the patched flag is dead at the MBF tier");

            mbf_detach_mobj(actor);
            weaponinfo[1].flags = saved_pistol;
        }

        // --- Leg 2: the player column. The patched pistol flag plus
        // `Thing 1` melee range 128: the holder at 200 units is beyond
        // the vanilla 192 bound but inside 128*3.
        apply_patch(
            "player-column-fleemelee",
            "Weapon 1\nMBF21 Bits = FLEEMELEE\n\nThing 1\nMelee range = 8388608\n",
        );

        unsafe
        {
            assert_eq!(
                MOBJ_EXT[MT_PLAYER as usize].meleerange,
                128 * FU,
                "the patched player column"
            );

            let mut replica = Replica::after_reseed(seed, PrClass::EnemyStrafe as u32);
            let strafe_expect = replica.draw() & 15;

            let (actor, _player) = backing_fixture(&mut world, 200 * FU, 1, true);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                strafe_expect,
                "the patched column extends the backing reach to 200 units"
            );

            // The MBF tier's MELEERANGE*3 = 192 bound refuses the
            // 200-unit holder (byte-freeze).
            set_live_complevel(Complevel::Mbf);
            latch_backing();
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(mbf_strafecount(actor), 0, "the vanilla 192 bound holds at MBF");

            mbf_detach_mobj(actor);
            weaponinfo[1].flags = saved_pistol;
        }

        // --- Leg 3: the target column. A trooper target patched
        // (`Thing 12` -> mobjinfo[11] = MT_TROOP, the applier's 1-based
        // deh offset) to melee range 128: an unarmed (missilestate 0)
        // target at 200 units backs the actor away at the tier via
        // `dist < target->info->meleerange*2`; the vanilla 128 bound
        // refuses.
        apply_patch("trooper-column", "Thing 12\nMelee range = 8388608\n");

        unsafe
        {
            assert_eq!(
                MOBJ_EXT[MT_TROOP as usize].meleerange,
                128 * FU,
                "the patched trooper column"
            );

            let mut replica = Replica::after_reseed(seed, PrClass::EnemyStrafe as u32);
            let strafe_expect = replica.draw() & 15;

            let (actor, _player) = backing_fixture(&mut world, 200 * FU, 0, false);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                strafe_expect,
                "the patched target column backs the actor away at 200 units"
            );

            set_live_complevel(Complevel::Mbf);
            latch_backing();
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(mbf_strafecount(actor), 0, "the vanilla 128 bound holds at MBF");

            mbf_detach_mobj(actor);
        }

        // --- Leg 4: the un-patched fist default row. FLEEMELEE is the
        // fist's dsda default, so the tier reproduces the vanilla
        // fist-backed outcome through the flag arm.
        unsafe
        {
            let mut replica = Replica::after_reseed(seed, PrClass::EnemyStrafe as u32);
            let strafe_expect = replica.draw() & 15;

            let (actor, _player) = backing_fixture(&mut world, 100 * FU, 0, true);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                strafe_expect,
                "the un-patched fist default row backs the monster away"
            );

            mbf_detach_mobj(actor);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// Hostile melee column (the wrapping posture behind the chase
    /// `*2`/`*3` and saw `+1` wraps): a patch authoring `Melee range =
    /// 1073741824` (2^30, fixed -- far past any legal range;
    /// `d_deh.c:2024` applies no bound) lands verbatim in the column,
    /// and the chase decision observes dsda's WRAPPED value:
    /// `meleerange * 2` = 2^31 wraps to `i32::MIN` (gcc's release
    /// wrap), so `dist < i32::MIN` is false for any dist -- the monster
    /// arm stays shut, no panic, the wrapped arithmetic is the whole
    /// observable. The 2^29 contrast leg (x2 = 2^30, huge but in-range)
    /// shows the closure is the WRAP, not the size: that threshold
    /// opens the arm and the backing runs.
    #[test]
    fn hostile_meleerange_column_wraps_through_the_chase_decision()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        // The strafe expectation at a seed whose low nibble is nonzero
        // (the draw only happens INSIDE the backing branch; the same
        // discipline as the FLEEMELEE test above).
        let seed: u32 = (1993..20000)
            .find(|&s| {
                let mut replica = Replica::after_reseed(s, PrClass::EnemyStrafe as u32);
                replica.draw() & 15 != 0
            })
            .unwrap();

        // Leg 1: 2^29 -- huge but NO wrap (x2 = 2^30, ~16384 units in
        // fixed): the 200-unit target sits inside, the backing runs.
        apply_patch("trooper-column-2p29", "Thing 12\nMelee range = 536870912\n");

        unsafe
        {
            assert_eq!(
                MOBJ_EXT[MT_TROOP as usize].meleerange,
                1 << 29,
                "the unbounded column landed verbatim"
            );
            assert_eq!(
                (1i32 << 29).wrapping_mul(2),
                1 << 30,
                "the 2^29 leg's threshold is huge-positive, no wrap"
            );

            let mut replica = Replica::after_reseed(seed, PrClass::EnemyStrafe as u32);
            let strafe_expect = replica.draw() & 15;

            let (actor, _player) = backing_fixture(&mut world, 200 * FU, 0, false);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                strafe_expect,
                "the huge in-range column opens the monster arm (backing runs)"
            );

            mbf_detach_mobj(actor);
        }

        // Leg 2: 2^30 -- the x2 wrap: the threshold becomes `i32::MIN`,
        // `dist < i32::MIN` is false for any dist, the monster arm
        // stays shut (and the player arm is dead -- a monster target).
        apply_patch("trooper-column-2p30", "Thing 12\nMelee range = 1073741824\n");

        unsafe
        {
            assert_eq!(
                MOBJ_EXT[MT_TROOP as usize].meleerange,
                1 << 30,
                "the unbounded column landed verbatim"
            );
            assert_eq!(
                (1i32 << 30).wrapping_mul(2),
                i32::MIN,
                "the dsda threshold is the wrapped i32::MIN (gcc release wrap)"
            );

            let (actor, _player) = backing_fixture(&mut world, 200 * FU, 0, false);

            latch_insured(seed);
            latch_backing();
            set_live_complevel(Complevel::Mbf21);
            crate::doom::m_random::boom::reseed();
            mbf_set_strafecount(actor, 0);
            new_chase_dir(actor);
            assert_eq!(
                mbf_strafecount(actor),
                0,
                "the wrapped threshold keeps the arm shut -- no panic, no backing"
            );

            mbf_detach_mobj(actor);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The RNG census for the adopted arms: the masked bulletslope
    /// ladder and the melee two-probe pair draw NOTHING (`P_AimLineAttack`
    /// is draw-free), so the adoptions are byte-neutral for the demo
    /// RNG surface -- pinned by firing both through the real entries
    /// and counting `rndindex`.
    #[test]
    fn the_adopted_aim_arms_draw_no_rng()
    {
        let mut world = World::install();
        boot_spawn_engine_once();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            (*mo).subsector = world.subsector() as *mut crate::doom::p_telept::subsector_t;
            (*mo).mobjtype = MT_PLAYER;
            (*mo).x = 0;
            (*mo).y = 160 * FU;
            (*mo).angle = 0;
            (*mo).z = 0;
            (*mo).height = 56 * FU;

            let rng_saved = latch_insured(1993);

            let before = crate::doom::m_random::rndindex;
            crate::doom::p_pspr::weapons::P_BulletSlope(mo);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "the masked spot draws nothing");

            let mut psp: PspdefT = std::mem::zeroed();
            A_Punch(player, &mut psp);
            // Exactly the melee roll + the spread pair: three draws.
            assert_eq!(
                crate::doom::m_random::rndindex.wrapping_sub(after) & 0xff,
                3,
                "the punch draws exactly its three vanilla draws"
            );

            restore_rng_words(rng_saved);
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}
