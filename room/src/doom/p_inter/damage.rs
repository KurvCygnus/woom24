//! Kill accounting and damage application: `P_KillMobj` (kill/frag
//! counters, corpse transition, death-tic roll, weapon drops) and
//! `P_DamageMobj` (knockback thrust, god/invulnerability gates, armor
//! absorption, pain and target acquisition) -- bit-exact with the
//! corresponding half of `vendor/doomgeneric/p_inter.c`. The genuinely
//! pure computations are extracted in [`super::dtmc`]; the draws stay
//! at these call sites.

#![allow(non_snake_case)]

use std::os::raw::c_int;

use crate::doom::am_map::{automapactive, AM_Stop};
use crate::doom::compat::queries::{infighting_style, mbf_friends, InfightStyle};
use crate::doom::d_items::table::WPF_NOTHRUST;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_loop::gametic;
use crate::doom::d_player::{consoleplayer, players, PlayerT, CF_GODMODE};
use crate::doom::doomstat::gameversion;
use crate::doom::g_game::{gameskill, netgame};
use crate::doom::i_system::I_Tactile;
use crate::doom::info;
use crate::doom::info::{
    MF_CORPSE, MF_COUNTKILL, MF_DROPPED, MF_DROPOFF, MF_FLOAT, MF_FRIEND, MF_JUSTHIT, MF_NOCLIP,
    MF_NOGRAVITY, MF_SHOOTABLE, MF_SKULLFLY, MF_SOLID, MT_CHAINGUN, MT_CHAINGUY, MT_CLIP,
    MT_SHOTGUN, MT_SHOTGUY, MT_SKULL, MT_POSSESSED, MT_VILE, MT_WOLFSS, S_NULL, State, MobjInfo,
};
use crate::doom::m_fixed::{FixedMul, FRACUNIT};
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_mobj::{P_SetMobjState, P_SpawnMobj};
use crate::doom::p_pspr::P_DropWeapon;
use crate::doom::p_telept::mobj_t;
use crate::doom::r_main::R_PointToAngle2;
use crate::doom::tables::{finecosine, finesine, ANG180, ANGLETOFINESHIFT};

use super::consts::{exe_chex, sk_baby, wp_chainsaw, BASETHRESHOLD, ONFLOORZ, pw_invulnerability};
use super::dtmc;

// ---------------------------------------------------------------------------
// P_KillMobj
// ---------------------------------------------------------------------------

/// Kill map object `target`, optionally crediting `source` with the kill.
///
/// Clears movement flags (`MF_SHOOTABLE`, `MF_FLOAT`, `MF_SKULLFLY`),
/// sets `MF_CORPSE | MF_DROPOFF`, halves the height, transitions to the
/// appropriate death state (normal or extra-gory `xdeathstate`), and
/// randomises the initial death-animation tic offset by up to 3 tics.
///
/// Kill counters: if `source` is a player, `killcount` and `frags` are
/// updated.  If `source` is null in a single-player game, `players[0]`
/// still gets the kill credit (e.g. barrel chain-kills).
///
/// Weapon drops: `MT_WOLFSS` / `MT_POSSESSED` drop `MT_CLIP`;
/// `MT_SHOTGUY` drops `MT_SHOTGUN`; `MT_CHAINGUY` drops `MT_CHAINGUN`.
/// No items are dropped in Chex Quest.
///
/// If `target` is a player, the player enters `PST_DEAD`, the automap is
/// stopped for the console player, and `P_DropWeapon` is called.
///
/// # Safety
///
/// `target` must be a valid, non-null pointer to a live `mobj_t`.
/// `source` may be null (environmental kill).  All global game-state
/// statics must only be accessed from the game-logic thread.
#[no_mangle]
pub unsafe extern "C" fn P_KillMobj(source: *mut mobj_t, target: *mut mobj_t)
{
    let info = (*target).info as *mut MobjInfo;
    (*target).flags &= !(MF_SHOOTABLE | MF_FLOAT | MF_SKULLFLY);
    if(*target).mobjtype != MT_SKULL { (*target).flags &= !MF_NOGRAVITY; }
    (*target).flags |= MF_CORPSE | MF_DROPOFF;
    (*target).height >>= 2;

    // killough 8/29/98 (mbf p_inter.c:657-658): remove the corpse from
    // its friend/enemy class thread -- health is now <= 0, so the
    // `P_UpdateThinker` classification drops it to th_misc. MBF-tier
    // only; a no-op for untracked mobjs.
    if crate::doom::compat::queries::mbf_friends()
    {
        crate::doom::p_enemy::friends::mbf_rethread(target);
    }

    if !source.is_null() && !(*source).player.is_null()
    {
        let source_player = (*source).player as *mut PlayerT;
        // killough 7/20/98 (mbf p_inter.c:662-664): don't count friends
        // -- count only count-kill AND not-friend. MF_FRIEND is never
        // set below the MBF tier, so this is the vanilla check there.
        if (*target).flags & MF_COUNTKILL != 0 && (*target).flags & MF_FRIEND == 0
        {
            (*source_player).killcount += 1;
        }
        if !(*target).player.is_null()
        {
            let target_player = (*target).player as *mut PlayerT;
            let idx = target_player.offset_from(std::ptr::addr_of_mut!(players[0])) as usize;
            (*source_player).frags[idx] += 1;
        }
    }
    else if netgame == 0
        && (*target).flags & MF_COUNTKILL != 0
        && (*target).flags & MF_FRIEND == 0
    {
        players[0].killcount += 1;
    }

    if !(*target).player.is_null()
    {
        let target_player = (*target).player as *mut PlayerT;
        if source.is_null()
        {
            let idx = target_player.offset_from(std::ptr::addr_of_mut!(players[0])) as usize;
            (*target_player).frags[idx] += 1;
        }
        (*target).flags &= !MF_SOLID;
        (*target_player).playerstate = 1; // PST_DEAD
        P_DropWeapon(target_player);
        if std::ptr::eq(
            target_player,
            std::ptr::addr_of_mut!(players[0]).add(consoleplayer as usize),
        ) && automapactive != 0
        {
            AM_Stop();
        }
    }

    if(*target).health < -(*info).spawnhealth && (*info).xdeathstate != 0 { P_SetMobjState(target, (*info).xdeathstate); }
    else { P_SetMobjState(target, (*info).deathstate); }
    (*target).tics = dtmc::death_tic_roll((*target).tics, P_Random_class(PrClass::Killtics));

    if gameversion == exe_chex { return; }

    let item: c_int = match (*target).mobjtype
    {
        MT_WOLFSS | MT_POSSESSED => MT_CLIP,
        MT_SHOTGUY => MT_SHOTGUN,
        MT_CHAINGUY => MT_CHAINGUN,
        _ => return,
    };

    let mo = P_SpawnMobj((*target).x, (*target).y, ONFLOORZ, item);
    (*mo).flags |= MF_DROPPED;
    if gametic >= 700
    {
        let ss_index = ((*mo).subsector as usize
            - crate::doom::p_setup::subsectors as usize)
            / std::mem::size_of::<crate::doom::r_bsp::types::subsector_t>();
        let ss = (*mo).subsector;
        let sec = (*ss).sector;
        let sec_index = (sec as usize
            - crate::doom::p_setup::sectors as usize)
            / std::mem::size_of::<crate::doom::c_ffi::sector_t>();
        eprintln!(
            "DROP g={} item={} x={} y={} z={} floorz={} srcz={} srcflz={} sub={} sec={} fl={} cl={} spec={} tag={}",
            gametic, item, (*mo).x, (*mo).y, (*mo).z, (*mo).floorz,
            (*target).z, (*target).floorz, ss_index, sec_index,
            (*sec).floorheight, (*sec).ceilingheight, (*sec).special, (*sec).tag
        );
    }
}

// ---------------------------------------------------------------------------
// P_DamageMobj
// ---------------------------------------------------------------------------

/// Apply `damage` points to map object `target`.
///
/// `inflictor` is the projectile or object that physically caused the
/// damage (used to compute knockback direction); it may be null for
/// environmental damage such as slime floors or barrel explosions.
/// `source` is the actor to blame for the damage and to set as
/// `target.target`; it may also be null.  `source` and `inflictor` are
/// the same for hitscan and melee attacks.
///
/// Behavior summary:
/// - On skill `sk_baby`, player damage is halved.
/// - Knockback thrust is applied unless the source is using the chainsaw or
///   the target has `MF_NOCLIP`.  A random forward-fall is possible when the
///   target is damaged from below and has low remaining health.
/// - In the end-of-game hell sector (special 11) damage is capped so the
///   player cannot be killed.
/// - `CF_GODMODE` and the invulnerability power-up block damage below 1000.
/// - Green armor absorbs 1/3 of damage; blue armor absorbs 1/2.  Armor is
///   consumed when points are exhausted.
/// - If health drops to zero `P_KillMobj` is called.
/// - On surviving hits a pain state may be entered and the monster's target
///   is updated to `source`.
///
/// # Safety
///
/// `target` must be a valid, non-null pointer to a live `mobj_t`.
/// `inflictor` and `source` may be null.  If `target.player` is non-null
/// it must point to a valid `PlayerT`.  All global game-state statics must
/// only be accessed from the game-logic thread.
#[no_mangle]
pub unsafe extern "C" fn P_DamageMobj(
    target: *mut mobj_t,
    inflictor: *mut mobj_t,
    source: *mut mobj_t,
    mut damage: c_int,
)
{
    if (2460..=2480).contains(&gametic)
    {
        eprintln!(
            "DMG g={} target={} th={} damage={} source={} inflictor={}",
            gametic, (*target).mobjtype, (*target).health, damage,
            if source.is_null() { -1 } else { (*source).mobjtype },
            if inflictor.is_null() { -1 } else { (*inflictor).mobjtype }
        );
    }
    // killough 8/31/98 (dsda `p_inter.c:1229-1230`): allow bouncers
    // to take damage -- the entry gate widens to
    // `MF_SHOOTABLE | MF_BOUNCES` at the tier (the T3d-parked
    // divergence, resolved tier-gated by the C3-T5 fix round 1 review
    // directive; the T3d pit's entry join and the vanilla pit's join
    // feed it). Below the tier the vanilla SHOOTABLE-only shape is
    // byte-frozen.
    let damageable = if crate::doom::compat::queries::mbf21_bouncer_damage()
    {
        (*target).flags & (MF_SHOOTABLE | crate::doom::info::MF_BOUNCES) != 0
    }
    else { (*target).flags & MF_SHOOTABLE != 0 };
    if !damageable { return; }
    if(*target).health <= 0 { return; }
    if ((*target).flags & MF_SKULLFLY) != 0
    {
        (*target).momx = 0;
        (*target).momy = 0;
        (*target).momz = 0;
    }

    let player = (*target).player as *mut PlayerT;
    if !player.is_null() && gameskill == sk_baby { damage >>= 1; }

    if !inflictor.is_null()
        && ((*target).flags & MF_NOCLIP) == 0
        && (source.is_null()
            || (*source).player.is_null()
            || {
                let readyweapon = (*((*source).player as *mut PlayerT)).readyweapon;
                // mbf21 (dsda `p_inter.c:1484-1493`): the source arm of
                // the thrust guard reads the ready weapon's
                // `WPF_NOTHRUST` flag in place of the vanilla chainsaw
                // check -- `(hexen || weaponinfo[..].flags &
                // WPF_NOTHRUST)` with hexen dead in this tree (the
                // default chainsaw row carries the flag, `d_items.c:158`,
                // so the un-patched tables agree). Below the tier the
                // vanilla check stands byte-frozen.
                if crate::doom::compat::queries::mbf21_damage_nothrust()
                {
                    (weaponinfo[readyweapon as usize].flags & WPF_NOTHRUST) == 0
                }
                else { readyweapon != wp_chainsaw }
            })
    {
        let mut ang = R_PointToAngle2((*inflictor).x, (*inflictor).y, (*target).x, (*target).y);
        let info = (*target).info as *mut MobjInfo;
        if (*info).mass == 0
        {
            eprintln!(
                "MASS0 g={} type={} health={} dmg={} flags={}",
                gametic, (*target).mobjtype, (*target).health, damage, (*target).flags
            );
        }
        let mut thrust = dtmc::thrust_for(damage, (*info).mass);

        //* Short-circuit order is load-bearing: the three cheap arms
        //* stay ahead of the call so the `P_Random()` argument is only
        //* DRAWN when the original guard would draw (the helper
        //* re-verifies all four arms -- the no-draw property is pinned
        //* by the `baseline_damage_fall_forward_flip_draw_pins`
        //* vectors in `dtmc.rs`).
        if damage < 40
            && damage > (*target).health
            && (*target).z - (*inflictor).z > 64 * FRACUNIT
            && dtmc::fall_forward_flip(
                damage,
                (*target).health,
                (*target).z - (*inflictor).z,
                P_Random_class(PrClass::DamageMobj),
            )
        {
            ang = ang.wrapping_add(ANG180);
            thrust *= 4;
        }

        ang >>= ANGLETOFINESHIFT;
        (*target).momx += FixedMul(thrust, *finecosine.0.add(ang as usize));
        (*target).momy += FixedMul(thrust, finesine[ang as usize]);
    }

    if !player.is_null()
    {
        // end of game hell hack
        if(*(*(*target).subsector).sector).special == 11 && damage >= (*target).health { damage = (*target).health - 1; }

        // killough 3/26/98: 100% god mode (boom p_inter.c:754-759): at the
        // Boom tier the CF_GODMODE cheat ignores the 1000-damage cap;
        // invulnerability keeps it. Vanilla: both gated below the cap.
        let god = ((*player).cheats & CF_GODMODE) != 0;
        if (damage < 1000 || (god && crate::doom::compat::queries::god_mode()))
            && (god || (*player).powers[pw_invulnerability] != 0)
        {
            return;
        }

        if (*player).armortype != 0
        {
            let (damage_after, armorpoints_after, armortype_after) =
                dtmc::armor_absorption(damage, (*player).armortype, (*player).armorpoints);
            (*player).armorpoints = armorpoints_after;
            (*player).armortype = armortype_after;
            damage = damage_after;
        }
        (*player).health -= damage;
        if(*player).health < 0 { (*player).health = 0; }
        (*player).attacker = source as *mut crate::doom::d_player::mobj_t;
        (*player).damagecount += damage;
        if(*player).damagecount > 100 { (*player).damagecount = 100; }
        let temp = if damage < 100 { damage } else { 100 };
        if std::ptr::eq(
            player,
            std::ptr::addr_of_mut!(players[0]).add(consoleplayer as usize),
        )
        {
            I_Tactile(40, 10, 40 + temp * 2);
        }
    }

    (*target).health -= damage;
    if (*target).health <= 0
    {
        P_KillMobj(source, target);
        return;
    }

    let info = (*target).info as *mut MobjInfo;

    // killough 9/7/98 (mbf p_inter.c:853-874): keep track of targets so
    // that friends can help friends -- MBF-tier only, draw-free. If the
    // target is a player, point its mobj target at the source (so a
    // friend can tell who is hurting the player); if its health fell
    // under 50%, move it to the front of its class thread (alert
    // friends of danger).
    if mbf_friends()
    {
        if !player.is_null() { (*target).target = source; }
        if (*target).health * 2 < (*info).spawnhealth
        {
            crate::doom::p_enemy::friends::mbf_thread_move_to_front(target);
        }
    }

    let justhit = P_Random_class(PrClass::PainChance) < (*info).painchance
        && ((*target).flags & MF_SKULLFLY) == 0;
    if justhit
    {
        // Vanilla sets MF_JUSTHIT together with the pain state; MBF
        // defers the flag write to the tail guard (`mbf p_inter.c:876-878,
        // 908-911`). Both shapes land: the vanilla write runs below the
        // MBF tier, the guard at the tail runs at it.
        if !mbf_friends() { (*target).flags |= MF_JUSTHIT; }
        P_SetMobjState(target, (*info).painstate);
    }

    (*target).reactiontime = 0;

    // mbf21 (dsda `p_inter.c:1785-1801`): the retaliation gate's two
    // archvile type arms generalize to the per-thing `flags2` reads --
    // `!(source->flags2 & MF2_DMGIGNORED)` ("other things ignore its
    // attacks"; the seeded Vile row carries it, `dsda/global.c:291`) and
    // `target->flags2 & MF2_NOTHRESHOLD` (the Vile never holds a
    // threshold) -- the exact subjects being the SOURCE for the ignore
    // read and the TARGET for the threshold read. Below the tier the
    // landed MBF `MT_VILE` arms stand byte-frozen (the recorded
    // gate-drift posture; dsda's reads are ungated).
    let dmg_target_flags = crate::doom::compat::queries::mbf21_damage_target_flags();
    let threshold_open = if dmg_target_flags
    {
        (*target).threshold == 0
            || (*target).flags2 & crate::doom::deh::mbf21::MF2_NOTHRESHOLD != 0
    }
    else
    {
        (*target).threshold == 0 || (*target).mobjtype == MT_VILE
    };
    if threshold_open
        && !source.is_null()
        && source != target
        && (if dmg_target_flags
        {
            (*source).flags2 & crate::doom::deh::mbf21::MF2_DMGIGNORED == 0
        }
        else { (*source).mobjtype != MT_VILE })
    {
        // killough 9/9/98 (mbf p_inter.c:884-887): MBF adds the
        // infighting gate -- fight back across the friend/enemy divide,
        // or when the monster_infighting knob allows it. The reference's
        // `|| demo_version < 203` third arm makes the gate all-true
        // below the MBF tier.
        //
        // mbf21 (dsda `p_inter.c:1216-1220` + `:1800`): the
        // `P_InfightingImmune` refusal joins the same gate -- things
        // sharing a non-default deh infighting-group column never
        // retarget onto each other (`spec.md:64-68`). The column read
        // is the helper's; gated off below the tier.
        let infight_ok = if mbf_friends()
        {
            ((*source).flags ^ (*target).flags) & MF_FRIEND != 0
                || infighting_style() == InfightStyle::Vanilla
        }
        else { true } && !(crate::doom::compat::queries::mbf21_infighting_groups()
            && crate::doom::p_enemy::mbf21::infighting_immune(target, source));

        if infight_ok
        {
            // killough 2/15/98, 9/9/98 (mbf p_inter.c:891-899): remember
            // the last enemy -- at 203, when the remembered one is gone
            // or same-friendliness AND the current target differs from
            // the source.
            if mbf_friends()
            {
                let lastenemy = crate::doom::p_enemy::friends::mbf_lastenemy(target);
                if lastenemy.is_null()
                    || (*lastenemy).health <= 0
                    || ((((*target).flags ^ (*lastenemy).flags) & MF_FRIEND) == 0
                        && (*target).target != source)
                {
                    crate::doom::p_enemy::friends::mbf_set_lastenemy(target, (*target).target);
                }
            }
            else if crate::doom::compat::queries::generalized_specials()
            {
                //* Boom's arm (boom p_inter.c:497-514): keep a live player
                //* lastenemy instead of overwriting it, so the
                //* `monsters_remember` fallback can reuse it after a failed
                //* sight scan.
                let lastenemy = crate::doom::p_enemy::friends::mbf_lastenemy(target);
                if lastenemy.is_null()
                    || (*lastenemy).health <= 0
                    || (*lastenemy).player.is_null()
                {
                    crate::doom::p_enemy::friends::mbf_set_lastenemy(target, (*target).target);
                }
            }
            (*target).target = source;
            (*target).threshold = BASETHRESHOLD;
            let state_ptr = (*target).state as *mut State;
            let spawnstate_ptr = &info::states[(*info).spawnstate as usize] as *const State;
            if std::ptr::eq(state_ptr, spawnstate_ptr) && (*info).seestate != S_NULL
            {
                P_SetMobjState(target, (*info).seestate);
            }
        }
    }

    // killough 11/98 (mbf p_inter.c:908-911): don't attack a friend,
    // unless hit by that friend. The guard's friend term is all-true
    // below the MBF tier -- where the vanilla unconditional write above
    // already ran -- so the MBF arm is the only one that reaches this.
    if justhit
        && mbf_friends()
        && ((*target).target == source
            || (*target).target.is_null()
            || (((*target).flags & (*(*target).target).flags & MF_FRIEND) == 0))
    {
        (*target).flags |= MF_JUSTHIT;
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// Site test for the landed comp_god arm (`boom p_inter.c:754-759`):
    /// at Boom byte 0 the `CF_GODMODE` cheat blocks even 1000+ damage
    /// (100% god); vanilla and Boom byte 1 let the cap through -- the
    /// telefrag kills-god behavior.
    #[test]
    fn god_mode_100_percent_blocks_damage_above_1000_only_at_boom_byte_0()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut minfo: MobjInfo = unsafe { std::mem::zeroed() };
        let mut sec: crate::doom::c_ffi::sector_t = unsafe { std::mem::zeroed() };
        let mut sub: crate::doom::c_ffi::subsector_t = unsafe { std::mem::zeroed() };
        sub.sector = &mut sec as *mut crate::doom::c_ffi::sector_t as *mut _;

        let run_telefrag = |player: *mut PlayerT, target: *mut mobj_t| unsafe {
            P_DamageMobj(target, std::ptr::null_mut(), std::ptr::null_mut(), 1000);
            ((*player).health, (*target).health, (*player).damagecount)
        };

        let reset = |player: *mut PlayerT, target: *mut mobj_t| unsafe
        {
            (*player).health = 1500;
            (*player).cheats = CF_GODMODE;
            (*player).armortype = 0;
            (*player).armorpoints = 0;
            (*player).damagecount = 0;
            (*target).health = 1500;
        };

        let mut player = unsafe { std::mem::zeroed::<PlayerT>() };
        let mut target: mobj_t = unsafe { std::mem::zeroed() };
        target.flags = MF_SHOOTABLE;
        target.player = &mut player as *mut PlayerT as *mut _;
        target.subsector = &mut sub as *mut crate::doom::c_ffi::subsector_t as *mut _;
        target.info = &mut minfo as *mut MobjInfo as *mut _;

        // Not the baby skill: the halving would shrink 1000 under the
        // 1000 cap and the gate would return for the wrong reason.
        let gameskill_before = unsafe { gameskill };
        unsafe { gameskill = 2 };

        // Boom, byte 0: 100% god -- the 1000 cap does not bite.
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        reset(&mut player, &mut target);
        let (php, thp, dc) = run_telefrag(&mut player, &mut target);
        assert_eq!(php, 1500, "byte 0 god blocks the 1000-damage tick");
        assert_eq!(thp, 1500);
        assert_eq!(dc, 0);

        // Boom, byte 1: the compatibility arm -- the cap applies.
        latch_boom_demo_state(true, Default::default());
        reset(&mut player, &mut target);
        let (php, thp, dc) = run_telefrag(&mut player, &mut target);
        assert_eq!(php, 500, "byte 1 lets the 1000 damage through");
        assert_eq!(thp, 500);
        assert_eq!(dc, 100, "damagecount clamps at 100");

        // Vanilla: same cap-through as Boom's compatibility arm.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        reset(&mut player, &mut target);
        let (php, thp, _) = run_telefrag(&mut player, &mut target);
        assert_eq!(php, 500, "vanilla lets the 1000 damage through");
        assert_eq!(thp, 500);

        unsafe { gameskill = gameskill_before };
    }

    /// The mbf21 retaliation gate (dsda `p_inter.c:1785-1801` +
    /// `p_inter.c:1216-1220`): the per-thing DMGIGNORED source read,
    /// the NOTHRESHOLD target read and the deh infighting-group
    /// refusal drive the retarget -- with the seeded Vile rows
    /// reproducing the landed MBF type arms and the same MOBJ_EXT
    /// state inert below the tier.
    #[test]
    fn mbf21_damage_flags_and_groups_drive_the_retaliation_gate()
    {
        use crate::doom::deh::mbf21::{decode_infighting_group, MF2_DMGIGNORED, MF2_NOTHRESHOLD};

        use crate::doom::info::{MT_TROOP, MT_VILE};

        use crate::doom::p_enemy::mbf21::test_support::{boot_spawn_engine_once, mobj, World};

        boot_spawn_engine_once();

        let world = World::install();

        unsafe
        {
            // A hostile wound with no pain roll (painchance 0), no
            // wake-up dispatch (the target parked at S_NULL) and no
            // player: the ONLY observable is the retarget block.
            let shoot = |target: *mut mobj_t, source: *mut mobj_t| {
                (*target).flags = MF_SHOOTABLE;
                (*target).health = 1000;
                (*target).state = std::ptr::addr_of!(info::states[S_NULL as usize])
                    as *mut crate::doom::p_telept::state_t;
                P_DamageMobj(target, std::ptr::null_mut(), source, 10);
                ((*target).target, (*target).threshold)
            };

            let target = mobj();
            (*target).mobjtype = MT_TROOP;
            let source = mobj();
            (*source).mobjtype = MT_TROOP;

            // Baseline: an unpatched trooper pair retargets (the
            // vanilla/MBF shape at the tier).
            let (tgt, thr) = shoot(target, source);
            assert_eq!(tgt, source, "unpatched troopers retarget");
            assert_eq!(thr, BASETHRESHOLD);
            (*target).target = std::ptr::null_mut();
            (*target).threshold = 0;

            // The infighting group: an authored shared group refuses
            // the retarget outright.
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].infighting_group =
                decode_infighting_group(2).unwrap();
            let (tgt, thr) = shoot(target, source);
            assert!(tgt.is_null(), "same infighting group refuses the retarget");
            assert_eq!(thr, 0, "the refusal never builds a threshold");
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].infighting_group = 0;

            // DMGIGNORED on the SOURCE: the victim ignores its attacks.
            (*source).flags2 = MF2_DMGIGNORED;
            let (tgt, _) = shoot(target, source);
            assert!(tgt.is_null(), "a DMGIGNORED source is ignored");
            (*source).flags2 = 0;

            // NOTHRESHOLD on the TARGET: a held threshold no longer
            // blocks the retarget.
            (*target).threshold = BASETHRESHOLD;
            let (tgt, _) = shoot(target, source);
            assert!(tgt.is_null(), "a built threshold blocks (vanilla arm)");
            (*target).flags2 = MF2_NOTHRESHOLD;
            let (tgt, thr) = shoot(target, source);
            assert_eq!(tgt, source, "NOTHRESHOLD retargets through the threshold");
            assert_eq!(thr, BASETHRESHOLD);
            (*target).flags2 = 0;
            (*target).threshold = 0;

            // The seeded Vile rows reproduce the MBF type arms: a real
            // Vile source is ignored (DMGIGNORED seed) and a real Vile
            // target retargets through a held threshold (NOTHRESHOLD
            // seed).
            let onfloorz: c_int = i32::MIN;
            let vile_target =
                crate::doom::p_mobj::P_SpawnMobj(0, 0, onfloorz, MT_VILE);
            let vile_source =
                crate::doom::p_mobj::P_SpawnMobj(64 * FRACUNIT, 0, onfloorz, MT_VILE);
            (*vile_target).state =
                std::ptr::addr_of!(info::states[S_NULL as usize]) as *mut crate::doom::p_telept::state_t;
            let (tgt, _) = shoot(vile_target, vile_source);
            assert!(tgt.is_null(), "the seeded vile source is DMGIGNORED");

            (*vile_target).threshold = BASETHRESHOLD;
            let (tgt, _) = shoot(vile_target, vile_source);
            assert!(tgt.is_null(), "the seeded vile source is still ignored");

            let troop_source2 = mobj();
            (*troop_source2).mobjtype = MT_TROOP;
            let (tgt, _) = shoot(vile_target, troop_source2);
            assert_eq!(tgt, troop_source2, "the seeded vile target is NOTHRESHOLD");
        }

        // Freeze pin: the same MOBJ_EXT state below the tier keeps the
        // landed MBF type arms -- the trooper pair retargets despite
        // the authored group, and the DMGIGNORED/NOTHRESHOLD words are
        // unread.
        set_live_complevel(Complevel::Mbf);

        unsafe
        {
            let shoot = |target: *mut mobj_t, source: *mut mobj_t| {
                (*target).flags = MF_SHOOTABLE;
                (*target).health = 1000;
                (*target).threshold = 0;
                (*target).state = std::ptr::addr_of!(info::states[S_NULL as usize])
                    as *mut crate::doom::p_telept::state_t;
                P_DamageMobj(target, std::ptr::null_mut(), source, 10);
                (*target).target
            };

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].infighting_group = 3;
            let target = mobj();
            (*target).mobjtype = MT_TROOP;
            let source = mobj();
            (*source).mobjtype = MT_TROOP;
            (*source).flags2 = MF2_DMGIGNORED;
            (*target).flags2 = MF2_NOTHRESHOLD;

            assert_eq!(
                shoot(target, source),
                source,
                "below the tier the flags and groups are inert: the MBF type arms retarget"
            );
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].infighting_group = 0;
        }

        drop(world);
    }
}
