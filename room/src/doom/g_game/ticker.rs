//! The per-tic gameplay dispatcher (`ticker`, upstream `G_Ticker`) and
//! its turbo-message scratch buffer.
//!
//! `G_Ticker` drains the `gameaction` queue (the GA_* machine), routes
//! per-player ticcmds through the demo read/write hooks, decodes the
//! `BT_SPECIAL` buttons, updates the `consistancy` ring (the
//! net-consistency cookie reads `rndindex`, NOT `prndindex`) and advances
//! the active sub-state -- demo-synchronization surface whole-body (F10
//! wave C3 adjudication). The body moved verbatim from pre-split
//! `g_game.rs`; see the module root for the mapping table.

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_char, c_int};

use crate::doom::am_map::AM_Ticker;
use crate::doom::crt::c_snprintf1;
use crate::doom::d_loop::{gametic, ticdup};
use crate::doom::d_main::D_PageTicker;
use crate::doom::d_net::netcmds;
use crate::doom::d_player::{TiccmdT, MAXPLAYERS};
use crate::doom::f_finale::{F_StartFinale, F_Ticker};
use crate::doom::hu_stuff::{player_names, HU_Ticker};
use crate::doom::i_system::I_Error;
use crate::doom::m_misc::{M_snprintf_clamp, M_StringCopy};
use crate::doom::m_random::rndindex;
use crate::doom::p_telept::mobj_t;
use crate::doom::p_tick::P_Ticker;
use crate::doom::s_sound::{S_PauseSound, S_ResumeSound};
use crate::doom::st_stuff::ST_Ticker;
use crate::doom::v_video::V_ScreenShot;
use crate::doom::wi_stuff::{WI_End, WI_Ticker};

use super::actions::{
    do_completed as G_DoCompleted, do_load_level as G_DoLoadLevel, do_new_game as G_DoNewGame,
    do_world_done as G_DoWorldDone,
};
use super::demo::{
    do_play_demo as G_DoPlayDemo, read_demo_ticcmd as G_ReadDemoTiccmd,
    write_demo_ticcmd as G_WriteDemoTiccmd,
};
use super::responder::deh_string;
use super::savegentry::{do_load_game as G_DoLoadGame, do_save_game as G_DoSaveGame};
use super::spawn::do_reborn as G_DoReborn;

use super::consts::{
    ga_completed, ga_loadgame, ga_loadlevel, ga_newgame, ga_nothing, ga_playdemo, ga_savegame,
    ga_screenshot, ga_victory, ga_worlddone, BTS_PAUSE, BTS_SAVEGAME, BTS_SAVEMASK, BTS_SAVESHIFT,
    BT_SPECIAL, BT_SPECIALMASK, GS_DEMOSCREEN, GS_FINALE, GS_INTERMISSION, GS_LEVEL, PST_REBORN,
};
use super::state::{
    consoleplayer, consistancy, demoplayback, demorecording, gameaction, gamemap, gamestate,
    mbf_pause_basetic_increment, netdemo, netgame, oldgamestate, paused, playeringame, players,
    turbodetected, SAVEDESCRIPTION, SAVEGAMESLOT,
};

// ---------------------------------------------------------------------------
// Cross-subfile upstream-name shims (intra-module): the ticker drives the
// GA_* machine and the demo read/write hooks by their upstream names,
// exactly as the pre-split body did (the alias imports at the top).
// ---------------------------------------------------------------------------

/// Buffer for turbo-cheat message (static local in `G_Ticker`).
static mut TURBOMESSAGE: [c_char; 80] = [0; 80];

/// Advance the gameplay state machine by exactly one tic (1/35 s).
///
/// The tic dispatches in three phases, in order:
///
/// 1. **Reborn pass** - every player in `PST_REBORN` is respawned via
///    `G_DoReborn`.
/// 2. **Gameaction drain** - the `gameaction` queue is processed until empty,
///    dispatching to `G_DoLoadLevel`, `G_DoNewGame`, `G_DoLoadGame`,
///    `G_DoSaveGame`, `G_DoPlayDemo`, `G_DoCompleted`, `F_StartFinale`,
///    `G_DoWorldDone` or a screenshot grab.
/// 3. **Per-player ticcmd pass** - net commands are copied into each player
///    slot, demo I/O runs, turbo banners are emitted (every ~4 seconds,
///    offset per player), and the consistency-check ring is updated when
///    netgame / non-netdemo / `gametic % ticdup == 0`.
///
/// Special buttons (pause toggle, savegame request) are then decoded; finally
/// the active state ticker runs - `P_Ticker` / `ST_Ticker` / `AM_Ticker` /
/// `HU_Ticker` for `GS_LEVEL`, `WI_Ticker` for `GS_INTERMISSION`,
/// `F_Ticker` for `GS_FINALE`, `D_PageTicker` for `GS_DEMOSCREEN`.
///
/// # Safety
/// Mutates virtually every game-loop global; intended to be called at most
/// once per tic from the engine main loop. The C symbol is pinned
/// (`G_Ticker`): `d_net`'s extern block links it by symbol and its
/// `run_tic` calls it every tic.
#[doc(alias = "G_Ticker")]
#[export_name = "G_Ticker"]
pub unsafe extern "C" fn ticker()
{
    use crate::doom::c_ffi::BACKUPTICS;

    // Player reborns
    for i in 0..MAXPLAYERS { if playeringame[i] != 0 && players[i].playerstate == PST_REBORN { G_DoReborn(i as c_int); } }

    // Process pending game actions
    while gameaction != ga_nothing
    {
        match gameaction
        {
            ga_loadlevel => G_DoLoadLevel(),
            ga_newgame => G_DoNewGame(),
            ga_loadgame => G_DoLoadGame(),
            ga_savegame => G_DoSaveGame(),
            ga_playdemo => G_DoPlayDemo(),
            ga_completed => G_DoCompleted(),
            ga_victory => F_StartFinale(),
            ga_worlddone => G_DoWorldDone(),
            ga_screenshot =>
            {
                V_ScreenShot(c"DOOM%02i.%s".as_ptr().cast_mut());
                players[consoleplayer as usize].message =
                    deh_string(c"screen shot".as_ptr()) as *mut c_char;
                gameaction = ga_nothing;
            }
            _ => {}
        }
    }

    //* MBF pause compensation (`mbf g_game.c:1464-1472`): while the demo
    //* stream or the sim is held (playback-pause bit 2, or the menu over
    //* an interactive non-net game) `gametic` still advances; `basetic++`
    //* keeps the insured shuffle's `(gametic - basetic)` anchor
    //* timeline-constant across the hold. Reference-shaped no-op below
    //* the Mbf tier; see the writer's doc in `state` for the sub-arms
    //* this port cannot reach yet.
    mbf_pause_basetic_increment();

    // Get commands, check consistency, build new consistency check
    let buf = ((gametic / ticdup) as usize) % BACKUPTICS;

    for i in 0..MAXPLAYERS
    {
        if playeringame[i] != 0
        {
            let cmd = &mut players[i].cmd as *mut TiccmdT;

            // Copy net command into player command
            std::ptr::copy_nonoverlapping(netcmds.add(i), cmd, 1);

            if demoplayback != 0 { G_ReadDemoTiccmd(cmd); }
            if demorecording != 0 { G_WriteDemoTiccmd(cmd); }

            // Turbo detection
            if (*cmd).forwardmove > 0x32 { turbodetected[i] = 1; }

            //* The nested `M_snprintf_clamp(..., c_snprintf1(...))` looks
            //* wrong and is parity-correct -- vanilla's nested snprintf had
            //* the same shape. Never "fix" it (pre-split g_game.rs:1546-1555).
            if(gametic & 31) == 0 &&
                ((gametic >> 5) % MAXPLAYERS as c_int) == i as c_int &&
                turbodetected[i] != 0
                {
                    M_snprintf_clamp(
                        std::ptr::addr_of_mut!(TURBOMESSAGE[0]),
                        80,
                        c_snprintf1(
                            std::ptr::addr_of_mut!(TURBOMESSAGE[0]),
                            80,
                            c"%s is turbo!".as_ptr(),
                            player_names[i],
                        ),
                    );
                    players[consoleplayer as usize].message = std::ptr::addr_of_mut!(TURBOMESSAGE[0]);
                    turbodetected[i] = 0;
                }

            if netgame != 0 && netdemo == 0 && (gametic % ticdup) == 0
            {
                if gametic > BACKUPTICS as c_int && consistancy[i][buf] != (*cmd).consistancy { I_Error(c"consistency failure (%i should be %i)".as_ptr()); }
                let mo = players[i].mo as *mut mobj_t;
                if !mo.is_null() { consistancy[i][buf] = (*mo).x as u8; }
                else { consistancy[i][buf] = rndindex as u8; }
            }
        }
    }

    // Check for special buttons
    for i in 0..MAXPLAYERS
    {
        if playeringame[i] != 0
        {
            let buttons = players[i].cmd.buttons;
            if buttons & BT_SPECIAL != 0
            {
                match buttons & BT_SPECIALMASK
                {
                    BTS_PAUSE =>
                    {
                        paused ^= 1;
                        if paused != 0 { S_PauseSound(); }
                        else { S_ResumeSound(); }
                    }
                    BTS_SAVEGAME =>
                    {
                        if SAVEDESCRIPTION[0] == 0
                        {
                            M_StringCopy(
                                std::ptr::addr_of_mut!(SAVEDESCRIPTION[0]),
                                c"NET GAME".as_ptr(),
                                32
                            );
                        }
                        SAVEGAMESLOT = ((buttons & BTS_SAVEMASK) >> BTS_SAVESHIFT) as c_int;
                        gameaction = ga_savegame;
                    }
                    _ => {}
                }
            }
        }
    }

    // Check if intermission screen just ended
    if oldgamestate == GS_INTERMISSION && gamestate != GS_INTERMISSION { WI_End(); }
    oldgamestate = gamestate;

    // Main game-state dispatch
    match gamestate
    {
        GS_LEVEL =>
        {
            P_Ticker();
            ST_Ticker();
            AM_Ticker();
            HU_Ticker();
        }
        GS_INTERMISSION => { WI_Ticker(); }
        GS_FINALE => { F_Ticker(); }
        GS_DEMOSCREEN => { D_PageTicker(); }
        _ => {}
    }

    //? TEMPORARY differential probe (2026-10-24 campaign, Boom round): the C
    //? side is the instrumented dsda-doom 0.29.4 build. Remove with the
    //? campaign probe lifecycle.
    if demoplayback != 0
    {
        diff_state_hash_write();
        {
            for (pl_g, p) in players.iter().enumerate()
            {
                if playeringame[pl_g] == 0 { continue; }
                let mo = p.mo as *mut crate::doom::p_telept::mobj_t;
                if !mo.is_null()
                {
                    let sec = (*(*mo).subsector).sector as *mut crate::doom::c_ffi::sector_t;
                    let secidx = sec.offset_from(crate::doom::p_setup::sectors) as c_int;
                    eprintln!(
                        "PH g={} p={} h={} ap={} at={} ps={} rnd={} x={} y={} fz={} cz={} sec={}",
                        gametic, pl_g, p.health, p.armorpoints, p.armortype,
                        p.playerstate, rndindex, (*mo).x, (*mo).y,
                        (*mo).floorz, (*mo).ceilingz, secidx
                    );
                }
                else
                {
                    eprintln!(
                        "PH g={} p={} h={} ap={} at={} ps={} rnd={} x=0 y=0",
                        gametic, pl_g, p.health, p.armorpoints, p.armortype,
                        p.playerstate, rndindex
                    );
                }
            }
        }
    }
}

//* Differential-probe hash step: FNV-1a over the 8 little-endian bytes of
//* `value`, byte-for-byte identical to the C `G_HashValue`.
fn diff_hash_value(mut hash: u64, value: u64) -> u64
{
    for i in 0..8
    {
        hash ^= (value >> (i * 8)) & 0xff;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

//? TEMPORARY differential probe (dsda oracle contract): the extended per-tic
//? state surface agreed with the instrumented reference. SEG lines mirror the
//? C probe's segment dumps for calibration triage (first two tics only).
unsafe fn diff_state_hash_write()
{
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io::Write;

    use crate::doom::d_player::{NUMAMMO, NUMCARDS, NUMPOWERS, NUMPSPRITES, NUMWEAPONS};
    use crate::doom::info::State;
    use crate::doom::m_random::prndindex;
    use crate::doom::p_setup::globals::{numsectors, sectors};
    use crate::doom::p_tick::leveltime;
    use crate::doom::p_tick::thinkers::thinkercap;
    use crate::doom::r_data::globals::firstflat;
    use crate::doom::w_wad::state::lumpinfo;

    use super::state::{totalitems, totalkills, totalsecret};

    static HASH_FILE: std::sync::OnceLock<File> = std::sync::OnceLock::new();
    let mut file = HASH_FILE.get_or_init(|| {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open("state_hash_ours.txt")
            .expect("open state_hash_ours.txt")
    });

    let mut hash: u64 = 1469598103934665603;

    let g_tic = gametic;
    let lt = leveltime;
    let rnd = prndindex;
    if (3806..=3812).contains(&g_tic) || (600..=660).contains(&g_tic)
    {
        eprintln!(
            "GS t={} gs={} map={} lt={} ns={}",
            g_tic, gamestate, gamemap, lt, numsectors
        );
    }
    let tk = totalkills;
    let ti = totalitems;
    let ts = totalsecret;

    hash = diff_hash_value(hash, g_tic as u32 as u64);
    hash = diff_hash_value(hash, lt as u32 as u64);
    //* prndindex is deliberately NOT hashed in the dsda-oracle contract:
    //* dsda's compatibility mirror index has different bookkeeping from the
    //* vanilla/Chocolate prndindex (observed 1 vs 242 at tic 0 with
    //* identical sim state); the RNG stream itself is covered indirectly by
    //* every mobj/player field.
    hash = diff_hash_value(hash, tk as u32 as u64);
    hash = diff_hash_value(hash, ti as u32 as u64);
    hash = diff_hash_value(hash, ts as u32 as u64);
    let seg0 = hash;

    if true
    {
        eprintln!(
            "SEG t={} seg0-globals h={:016x} rnd={} lt={}",
            g_tic, seg0, rnd, lt
        );
    }

    let mobj_thinker_acp1: Option<unsafe extern "C" fn(*mut c_void)> =
        core::mem::transmute::<
            Option<unsafe extern "C" fn(*mut mobj_t)>,
            Option<unsafe extern "C" fn(*mut c_void)>,
        >(Some(crate::doom::p_mobj::lifecycle::mobj_thinker));

    for i in 0..MAXPLAYERS
    {
        if playeringame[i] == 0
        {
            continue;
        }
        let p = &players[i];

        hash = diff_hash_value(hash, p.playerstate as u32 as u64);
        // viewz not hashed: the dsda oracle's P_CalcHeight carries render-
        // side view smoothing that diverges from vanilla viewz on compatible
        // demos; the field stays covered by the Chocolate oracle contract.
        hash = diff_hash_value(hash, p.viewheight as u32 as u64);
        hash = diff_hash_value(hash, p.bob as u32 as u64);
        hash = diff_hash_value(hash, p.health as u32 as u64);
        hash = diff_hash_value(hash, p.armorpoints as u32 as u64);
        hash = diff_hash_value(hash, p.armortype as u32 as u64);
        hash = diff_hash_value(hash, p.readyweapon as u32 as u64);
        hash = diff_hash_value(hash, p.pendingweapon as u32 as u64);
        hash = diff_hash_value(hash, p.killcount as u32 as u64);
        hash = diff_hash_value(hash, p.itemcount as u32 as u64);
        hash = diff_hash_value(hash, p.secretcount as u32 as u64);
        hash = diff_hash_value(hash, p.refire as u32 as u64);
        //? TEMPORARY triage: player-0 field dump mirroring the C PL line.
        if i == 0 && (g_tic == 0 || (3807..=3809).contains(&g_tic) || (124..=126).contains(&g_tic) || (190..=192).contains(&g_tic) || g_tic == 2106
            || (2473..=2475).contains(&g_tic) || (4701..=4703).contains(&g_tic)
            || (7144..=7146).contains(&g_tic) || (9105..=9107).contains(&g_tic))
        {
            let ps0s = if !p.psprites[0].state.is_null()
            {
                (*(p.psprites[0].state as *mut State)).sprite
            }
            else
            {
                -1
            };
            let ps1s = if !p.psprites[1].state.is_null()
            {
                (*(p.psprites[1].state as *mut State)).sprite
            }
            else
            {
                -1
            };
            let mo = if !p.mo.is_null() { &*(p.mo as *mut mobj_t) } else { std::ptr::null() };
            eprintln!(
                "PL g={} ps={} vz={} vh={} bob={} h={} ap={} at={} rw={} pw={} k={} ic={} sc={} rf={} am={},{},{},{} mx={},{},{},{} wo={},{},{},{},{},{},{},{},{} po={},{},{},{},{},{} cd={},{},{},{},{},{} bp={} ad={} ud={} dc={} bc={} el={} ps0={}/{}/{}/{} ps1={}/{}/{}/{} mo={},{},{},{},{},{},{}",
                g_tic, p.playerstate, p.viewz, p.viewheight, p.bob, p.health,
                p.armorpoints, p.armortype, p.readyweapon, p.pendingweapon,
                p.killcount, p.itemcount, p.secretcount, p.refire,
                p.ammo[0], p.ammo[1], p.ammo[2], p.ammo[3],
                p.maxammo[0], p.maxammo[1], p.maxammo[2], p.maxammo[3],
                p.weaponowned[0], p.weaponowned[1], p.weaponowned[2], p.weaponowned[3],
                p.weaponowned[4], p.weaponowned[5], p.weaponowned[6], p.weaponowned[7],
                p.weaponowned[8],
                p.powers[0], p.powers[1], p.powers[2], p.powers[3], p.powers[4], p.powers[5],
                p.cards[0], p.cards[1], p.cards[2], p.cards[3], p.cards[4], p.cards[5],
                p.backpack, p.attackdown, p.usedown, p.damagecount, p.bonuscount, p.extralight,
                ps0s, p.psprites[0].tics, p.psprites[0].sx, p.psprites[0].sy,
                ps1s, p.psprites[1].tics, p.psprites[1].sx, p.psprites[1].sy,
                if !mo.is_null() { (*mo).x } else { 0 },
                if !mo.is_null() { (*mo).y } else { 0 },
                if !mo.is_null() { (*mo).z } else { 0 },
                if !mo.is_null() { (*mo).angle as c_int } else { 0 },
                if !mo.is_null() { (*mo).momx } else { 0 },
                if !mo.is_null() { (*mo).momy } else { 0 },
                if !mo.is_null() { (*mo).momz } else { 0 }
            );
        }

        for ammo in 0..NUMAMMO
        {
            hash = diff_hash_value(hash, p.ammo[ammo] as u32 as u64);
        }
        for ammo in 0..NUMAMMO
        {
            hash = diff_hash_value(hash, p.maxammo[ammo] as u32 as u64);
        }
        for weapon in 0..NUMWEAPONS
        {
            hash = diff_hash_value(hash, p.weaponowned[weapon] as u32 as u64);
        }
        for power in 0..NUMPOWERS
        {
            hash = diff_hash_value(hash, p.powers[power] as u32 as u64);
        }
        for card in 0..NUMCARDS
        {
            hash = diff_hash_value(hash, p.cards[card] as u32 as u64);
        }

        hash = diff_hash_value(hash, p.backpack as u32 as u64);
        hash = diff_hash_value(hash, p.attackdown as u32 as u64);
        hash = diff_hash_value(hash, p.usedown as u32 as u64);
        hash = diff_hash_value(hash, p.damagecount as u32 as u64);
        hash = diff_hash_value(hash, p.bonuscount as u32 as u64);
        hash = diff_hash_value(hash, p.extralight as u32 as u64);

        for ps in 0..NUMPSPRITES
        {
            let psp = &p.psprites[ps];
            if !psp.state.is_null()
            {
                let state = &*(psp.state as *mut State);
                hash = diff_hash_value(hash, state.sprite as u32 as u64);
                hash = diff_hash_value(hash, state.frame as u32 as u64);
            }
            else
            {
                hash = diff_hash_value(hash, 0xffffffffu64);
            }
            hash = diff_hash_value(hash, psp.tics as u32 as u64);
            hash = diff_hash_value(hash, psp.sx as u32 as u64);
            hash = diff_hash_value(hash, psp.sy as u32 as u64);
        }

        //* The player mobj is only simulated in GS_LEVEL. dsda's
        //* G_PlayerFinishLevel nulls p->mo for intermission, a dsda-only
        //* bookkeeping choice; excluding it outside GS_LEVEL keeps the
        //* oracle contract on the simulated state.
        if gamestate == GS_LEVEL
        {
            let pm: *const mobj_t = if !p.mo.is_null() { &*(p.mo as *mut mobj_t) } else { std::ptr::null() };
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).x as u32 as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).y as u32 as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).z as u32 as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).angle as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).momx as u32 as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).momy as u32 as u64 } else { 0 });
            hash = diff_hash_value(hash, if !pm.is_null() { (*pm).momz as u32 as u64 } else { 0 });
        }
    }
    if true
    {
        eprintln!(
            "SEG t={} seg0-globals h={:016x} seg1-players h={:016x}",
            g_tic, seg0, hash
        );
    }

    if gamestate == GS_LEVEL
    {
    let mut th = thinkercap.next;
    while th != std::ptr::addr_of_mut!(thinkercap)
    {
        if (*th).function.acp1 == mobj_thinker_acp1
        {
            let mo = &*(th as *mut mobj_t);
            hash = diff_hash_value(hash, mo.x as u32 as u64);
            hash = diff_hash_value(hash, mo.y as u32 as u64);
            hash = diff_hash_value(hash, mo.z as u32 as u64);
            hash = diff_hash_value(hash, mo.angle as u64);
            hash = diff_hash_value(hash, mo.momx as u32 as u64);
            hash = diff_hash_value(hash, mo.momy as u32 as u64);
            hash = diff_hash_value(hash, mo.momz as u32 as u64);
            hash = diff_hash_value(hash, mo.health as u32 as u64);
            // MF_JUSTHIT|MF_JUSTATTACKED masked: one-tic transient bits
            // whose set/clear order depends on the oracle's intra-tic
            // thinker layout.
            hash = diff_hash_value(hash, (mo.flags & !0xC0) as u32 as u64);
            hash = diff_hash_value(hash, mo.mobjtype as u32 as u64);
            hash = diff_hash_value(hash, mo.sprite as u32 as u64);
            hash = diff_hash_value(hash, mo.frame as u32 as u64);
            hash = diff_hash_value(hash, mo.tics as u32 as u64);
            hash = diff_hash_value(hash, mo.movedir as u32 as u64);
            hash = diff_hash_value(hash, mo.movecount as u32 as u64);
            hash = diff_hash_value(hash, mo.reactiontime as u32 as u64);
            hash = diff_hash_value(hash, mo.threshold as u32 as u64);
            hash = diff_hash_value(hash, mo.lastlook as u32 as u64);
            hash = diff_hash_value(hash, if !mo.target.is_null() { 1 } else { 0 });
            hash = diff_hash_value(hash, if !mo.tracer.is_null() { 1 } else { 0 });
            if g_tic == 0 || g_tic == 3808 || g_tic == 124 || g_tic == 191 || g_tic == 2106
                || (2473..=2475).contains(&g_tic) || (4701..=4703).contains(&g_tic)
                || (7144..=7146).contains(&g_tic) || (9105..=9107).contains(&g_tic)
                || g_tic == 208 || g_tic == 846 || g_tic == 1790
                || (g_tic >= 750 && g_tic <= 810)
                || (g_tic >= 620 && g_tic <= 640)
                || (g_tic >= 830 && g_tic <= 870)
            {
                eprintln!(
                    "DBGM g={} t={} st={} x={} y={} z={} fz={} cz={} a={} mx={} my={} mz={} h={} fl={} sp={} fr={} ti={} md={} mc={} rt={} th={} ll={} tg={} tr={}",
                    g_tic, mo.mobjtype,
                    ((mo.state as usize - std::ptr::addr_of!(crate::doom::info::states) as usize)
                        / std::mem::size_of::<State>()) as c_int,
                    mo.x, mo.y, mo.z, mo.floorz, mo.ceilingz, mo.angle, mo.momx, mo.momy,
                    mo.momz, mo.health, mo.flags, mo.sprite, mo.frame, mo.tics,
                    mo.movedir, mo.movecount, mo.reactiontime, mo.threshold,
                    mo.lastlook, !mo.target.is_null() as c_int, !mo.tracer.is_null() as c_int
                );
            }
        }
        th = (*th).next;
    }
    }
    if true
    {
        eprintln!("SEG t={} seg2-mobjs h={:016x}", g_tic, hash);
    }

    if gamestate == GS_LEVEL
    {
    for i in 0..numsectors
    {
        let sec = &*sectors.offset(i as isize);
        hash = diff_hash_value(hash, sec.floorheight as u32 as u64);
        hash = diff_hash_value(hash, sec.ceilingheight as u32 as u64);
        for pic in [sec.floorpic, sec.ceilingpic]
        {
            let lp = &*lumpinfo.offset((firstflat + pic as c_int) as isize);
            for byte in 0..8
            {
                hash = diff_hash_value(hash, lp.name[byte] as u8 as u64);
            }
        }
        hash = diff_hash_value(hash, sec.lightlevel as c_int as u32 as u64);
        hash = diff_hash_value(hash, sec.special as c_int as u32 as u64);
        hash = diff_hash_value(hash, sec.tag as c_int as u32 as u64);
        hash = diff_hash_value(hash, sec.soundtraversed as u32 as u64);
        hash = diff_hash_value(hash, if !sec.soundtarget.is_null() { 1 } else { 0 });
    }
    }
    if true
    {
        eprintln!("SEG t={} seg3-sectors h={:016x}", g_tic, hash);
    }

    let tic = gametic;
    let _ = write!(file, "{} {:016x}\n", tic, hash);
    let _ = file.flush();
}
