//! MBF21 weapon codepointers (F3-C C3-T4a): the WEAPON half of the 28
//! -- `A_WeaponProjectile`, `A_WeaponBulletAttack`,
//! `A_WeaponMeleeAttack`, `A_WeaponSound`, `A_WeaponAlert`,
//! `A_WeaponJump`, `A_ConsumeAmmo`, `A_CheckAmmo`, `A_RefireTo`,
//! `A_GunFlashTo` -- fresh ports of the dsda implementations
//! (`reference/dsda-doom/prboom2/src/p_pspr.c:1227-1513`). The actor
//! half lives in `p_enemy/mbf21/` under the identical conventions.
//!
//! ## The weapon-player context and the psprite ABI
//!
//! These pointers run on WEAPON states: the psprite runner
//! (`P_SetPsprite` / `P_SetPspritePtr`, `p_pspr.c:124`) invokes
//! `state->action(player, psp)`, so every body here carries the
//! `(player_t *, pspdef_t *)` action ABI -- the same two-arg shape as
//! the vanilla weapon actions this module sits beside (`A_Punch` and
//! friends). dsda's deh table stores them in ONE unprototyped `cptr`
//! slot; our `MBF21_BEXPTRS` mirrors the two ABIs as two columns
//! (`deh/mbf21.rs` `BexptrArgs::weapon_action`). A deh patch CAN hang
//! one of these on a monster state (the mobj runner would call it with
//! a bare `mobj_t *`) -- that exposure is the vanilla weapon actions'
//! own (`A_Punch` on a monster state is the same wild read in every
//! tree, C and Rust alike); the null-player guard note below covers
//! what a body can soundly check.
//!
//! Every body opens with the reference's `CHECK_WEAPON_CODEPOINTER`
//! shape (`p_pspr.c:63-73`): `if (!player->mo->player) { I_Error(...);
//! return; }`. That macro is compiled ONLY under PRBOOM_DEBUG --
//! release dsda expands it to NOTHING, so the shipped reference has no
//! guard at all. This port keeps the check always-on (WAD input must
//! not fault) with the debug-only abort degraded to the macro's own
//! silent-return tail: every in-range call (a real weapon state:
//! `player->mo` set, `mo->player` back-linked) passes it unchanged.
//!
//! ## Tier-blind resolution, runtime-gated bodies
//!
//! Resolution is unconditional (the `p_enemy/mbf21/` module doc
//! carries the ruling): the reference deh path has no mbf21 gate, and
//! what the reference gates is the bodies themselves -- each opens with
//! `if (!mbf21 ...) return;` against the demo-load-scoped `mbf21`
//! global (`p_pspr.c:1235`, `:1286`, `:1324`, `:1376`, `:1390`,
//! `:1407`, `:1426`, `:1461`, `:1487`, `:1506`). Below the tier every
//! body here no-ops through `compat::queries::mbf21_codepointers()`.
//!
//! ## The masked bulletslope and the shared spot
//!
//! `A_WeaponBulletAttack` aims through the masked bulletslope twin in
//! `attacks/` (dsda `P_BulletSlope` -> `dsda_PlayerAimBad` with the
//! `MF_FRIEND` mask and killough's mask-free second pass,
//! `p_pspr.c:1023` + the `dsda_PlayerAimBad` do-while,
//! `dsda/aim.c:102-121`). T4b-ii adopted the shared
//! spot at the mbf21 tier: the native fire path's `weapons::P_BulletSlope`
//! dispatches to the twin through `queries::mbf21_masked_fire_aim()`,
//! so the whole native fire path (and the punch/saw pair, through
//! `mbf21_player_melee_aim`) aims masked exactly like the reference's
//! mbf-feature tiers. Note: dsda gates the mask at `mbf_features`;
//! this tree adopts at mbf21 so the landed lower tiers stay byte-frozen
//! (the MBF-tier adoption is F2-M4's ledger, not this one).
//!
//! ## Args
//!
//! Read from the mbf21 side table (`deh::mbf21::STATE_EXT`) through the
//! running psprite's state index -- `psp->state->args[N]` in the
//! reference, the side-table probe here ([`state_args`], the
//! `p_enemy/mbf21/` address-arithmetic twin keyed off `psp` instead
//! of `actor`). The post-parse pass has already applied the row
//! defaults and the `TI_*` thing-index translation (the identity) by
//! the time a body runs.
//!
//! ## RNG
//!
//! `A_WeaponBulletAttack` / `A_WeaponMeleeAttack` / `A_WeaponJump`
//! draw `P_Random(pr_mbf21)` -- NOT the `pr_randomjump` class
//! the vanilla `A_RandomJump` uses (`p_enemy.c:3158`): the weapon jump
//! is a new mbf21 pointer and draws the new class, verified at
//! `p_pspr.c:1410` (`P_Random(pr_mbf21) < psp->state->args[1]`). The
//! bullet spreads route through `P_RandomHitscanAngle` /
//! `P_RandomHitscanSlope` (`PrClass::Mbf21`), the landed T3d-A helpers
//! in `m_random/random.rs`; dsda's own class for every draw here is
//! `pr_mbf21` (`p_pspr.c:1299-1301`, `:1336-1344`, `:1410`).
//!
//! ## The finetangent mandates
//!
//! `A_WeaponProjectile`'s pitch arg and `A_WeaponBulletAttack`'s
//! vspread arg go through the finetangent approximation, per the
//! developer annex -- "the `pitch` arg must use the same approximated
//! slope calculation that Doom's monster aim / autoaim uses (finetangent
//! table) & only adjust the projectile's z-velocity, rather than
//! calculate true 3D pitch" (`developer_spec.md` `A_WeaponProjectile`
//! notes, the annex line the task cites as :401; the monster twins
//! carry the identical mandate at :255/:268), and "the `vspread` arg
//! must use the same approximated slope calculation that Doom's monster
//! aim / autoaim uses (finetangent table), rather than calculate true
//! 3D pitch" (`developer_spec.md` `A_WeaponBulletAttack` notes, the
//! annex line cited as :416). The shared helpers are
//! `p_enemy/mbf21/`'s `deg_to_slope` (imported through
//! `crate::doom::p_enemy::mbf21`; the `pub(crate)` widening is the
//! only touch to the actor module) and the `m_random` spread pair --
//! one implementation, two consumer families.

mod attacks;

#[cfg(test)]
mod flags;

mod projectile;

mod util;

pub use self::attacks::{action_weapon_bullet_attack, action_weapon_melee_attack};

// The shared bulletslope spot's masked twin, re-exported for the native
// fire path's tier dispatch in `weapons::P_BulletSlope` (T4b-ii; the
// `attacks` module itself stays private to the campaign module).
pub(crate) use self::attacks::bullet_slope_masked_mbf21;

pub use self::projectile::action_weapon_projectile;

pub use self::util::{
    action_check_ammo, action_consume_ammo, action_gun_flash_to, action_refire_to,
    action_weapon_alert, action_weapon_jump, action_weapon_sound,
};

use crate::doom::d_player::{PlayerT, PspdefT};

use crate::doom::deh::mbf21::STATE_EXT;

use crate::doom::info::{states, State};

use crate::doom::p_telept::mobj_t;

/// The running psprite's mbf21 args row (dsda `psp->state->args[8]`):
/// the state index is recovered from the live `states` table by
/// address arithmetic -- the `p_enemy/mbf21/` `state_args` twin,
/// keyed off the psprite instead of the actor -- and the args read
/// through the [`STATE_EXT`] side table, post-pass already applied.
///
/// # Safety
///
/// `(*psp).state` must point into `info::states` (every
/// `P_SetPsprite`/`P_SetPspritePtr` write keeps that invariant).
unsafe fn state_args(psp: *mut PspdefT) -> [i64; 8]
{
    let state_ptr  = (*psp).state as *mut State;
    let states_ptr = std::ptr::addr_of!(states) as *const State;
    let state_idx  = (state_ptr as usize - states_ptr as usize) / std::mem::size_of::<State>();

    std::ptr::addr_of!(STATE_EXT[state_idx]).read().args
}

/// `CHECK_WEAPON_CODEPOINTER` (dsda `p_pspr.c:63-73`) as this port can
/// soundly express it: null `mo` or a `mo` without a player back-link
/// returns before any body deref. The reference compiles this
/// only under PRBOOM_DEBUG (an `I_Error` there); release has NO
/// guard -- this always-on form passes every in-range call unchanged
/// and degrades the abort to the macro's silent-return tail. It does
/// NOT make a monster-state mis-dispatch (the mobj runner calling the
/// two-arg ABI) memory-safe -- no check on a wild first argument can;
/// that exposure is the vanilla weapon actions' own.
///
/// # Safety
///
/// `player` must be a readable `PlayerT` pointer (the in-range callers
/// pass a real player); see the module doc for the mis-dispatch case.
unsafe fn weapon_pointer_context_ok(player: *mut PlayerT) -> bool
{
    !(*player).mo.is_null() && !(*((*player).mo as *mut mobj_t)).player.is_null()
}

#[cfg(test)]
pub(crate) mod test_support
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use crate::doom::c_ffi as cffi;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state, BoomOptions};

    use crate::doom::deh::mbf21::{MobjMbf21, StateMbf21, STATE_EXT};

    use crate::doom::d_player::{PlayerT, PspdefT};

    use crate::doom::info::{states, MobjInfo, NUMMOBJTYPES, NUMSTATES};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::p_map::linetarget;

    use crate::doom::p_pspr::state::bulletslope;

    use crate::doom::p_setup::{
        blocklinks, bmapheight, bmaporgx, bmaporgy, bmapwidth, nodes, numnodes, numsectors,
        numsubsectors, rejectmatrix, sectors, segs, subsectors,
    };

    use crate::doom::p_telept::mobj_t;

    use crate::doom::r_main::validcount;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// A fabricated minimal map world under the shared engine-statics
    /// lock (the `p_enemy/mbf21/` World harness twin -- the actor
    /// fixture is module-private, so the pattern, not the item, is
    /// reused): one sector, one empty subsector (`numnodes = 0` routes
    /// both `R_PointInSubsector` and the sight BSP straight to it, and
    /// the zeroed REJECT row leaves the pair visible), and a 4x4 empty
    /// blockmap at origin 0. Every global it re-points is restored on
    /// drop, along with the complevel, the demo state and the mbf21
    /// side tables -- leave no trace under the lock.
    pub struct World
    {
        _lock: std::sync::MutexGuard<'static, ()>,
        pub _sector_box: Box<[cffi::sector_t; 1]>,
        _subsector_box: Box<[cffi::subsector_t; 1]>,
        _reject_box: Box<[u8; 64]>,
        _links_box: Box<[*mut c_void; 16]>,
        _nodes_box: Box<[cffi::node_t; 1]>,
        _segs_box: Box<[cffi::seg_t; 1]>,
        _bmap_box: Box<[std::os::raw::c_int; 32]>,
        old: Snapshot
    }

    struct Snapshot
    {
        sectors: *mut cffi::sector_t,
        numsectors: c_int,
        subsectors: *mut cffi::subsector_t,
        numsubsectors: c_int,
        nodes: *mut cffi::node_t,
        numnodes: c_int,
        segs: *mut cffi::seg_t,
        rejectmatrix: *mut u8,
        validcount: c_int,
        bmaporgx: c_int,
        bmaporgy: c_int,
        bmapwidth: c_int,
        bmapheight: c_int,
        blocklinks: *mut *mut c_void,
        blockmap: *mut std::os::raw::c_int,
        blockmaplump: *mut std::os::raw::c_int,
        lines: *mut cffi::line_t,
        numlines: c_int,
        state_ext: [StateMbf21; NUMSTATES],
        mobj_ext: [MobjMbf21; NUMMOBJTYPES],
        bulletslope: c_int,
        linetarget: *mut cffi::mobj_t,
        action6: Option<unsafe extern "C" fn()>
    }

    impl World
    {
        pub fn install() -> World
        {
            let lock = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

            // Pin the demo state the mbf21 queries read (the comp
            // vector defaults clear).
            clear_boom_demo_state();
            set_live_complevel(Complevel::Mbf21);

            // SAFETY: read-only views of each global under the lock;
            // the writes below re-point them for this test and Drop
            // puts every value back.
            let old = Snapshot
            {
                sectors: unsafe { std::ptr::addr_of!(sectors).read() },
                numsectors: unsafe { numsectors },
                subsectors: unsafe { std::ptr::addr_of!(subsectors).read() },
                numsubsectors: unsafe { numsubsectors },
                nodes: unsafe { std::ptr::addr_of!(nodes).read() },
                numnodes: unsafe { numnodes },
                segs: unsafe { std::ptr::addr_of!(segs).read() },
                rejectmatrix: unsafe { std::ptr::addr_of!(rejectmatrix).read() },
                validcount: unsafe { validcount },
                bmaporgx: unsafe { bmaporgx },
                bmaporgy: unsafe { bmaporgy },
                bmapwidth: unsafe { bmapwidth },
                bmapheight: unsafe { bmapheight },
                blocklinks: unsafe { std::ptr::addr_of!(blocklinks).read() },
                blockmap: unsafe { crate::doom::p_setup::blockmap },
                blockmaplump: unsafe { crate::doom::p_setup::blockmaplump },
                lines: unsafe { crate::doom::p_setup::lines },
                numlines: unsafe { crate::doom::p_setup::numlines },
                state_ext: unsafe { std::ptr::addr_of!(STATE_EXT).read() },
                mobj_ext: unsafe { std::ptr::addr_of!(crate::doom::deh::mbf21::MOBJ_EXT).read() },
                bulletslope: unsafe { bulletslope },
                linetarget: unsafe { linetarget },
                action6: unsafe { std::ptr::addr_of!(states[6].action).read() }
            };

            let mut sector_box: Box<[cffi::sector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::sector_t; 1]>()) };
            let mut subsector_box: Box<[cffi::subsector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::subsector_t; 1]>()) };
            let mut reject_box: Box<[u8; 64]> = unsafe { Box::new(std::mem::zeroed::<[u8; 64]>()) };
            let mut links_box: Box<[*mut c_void; 16]> =
                unsafe { Box::new(std::mem::zeroed::<[*mut c_void; 16]>()) };
            let mut nodes_box: Box<[cffi::node_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::node_t; 1]>()) };
            let mut segs_box: Box<[cffi::seg_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::seg_t; 1]>()) };
            // The blockmap lump: the 16 cells all point at offset 18,
            // where a run of -1 terminators sits. Every lines sweep in
            // the fabricated world then walks an empty line list.
            let mut bmap_box: Box<[std::os::raw::c_int; 32]> =
                unsafe { Box::new(std::mem::zeroed::<[std::os::raw::c_int; 32]>()) };

            for slot in bmap_box[2..18].iter_mut() { *slot = 18; }

            for slot in bmap_box[18..].iter_mut() { *slot = -1; }

            let bmap_base: *mut std::os::raw::c_int = bmap_box.as_mut_ptr();

            let sector_ptr: *mut cffi::sector_t = sector_box.as_mut_ptr();

            (*subsector_box)[0].sector = sector_ptr as *mut c_void;

            // A walkable sector: the zeroed ceiling would fail every
            // P_CheckPosition height probe (the rocket-spawn TryMove
            // needs headroom), so give the fabricated sector 128 units
            // of ceiling.
            unsafe
            {
                (*sector_ptr).floorheight = 0;
                (*sector_ptr).ceilingheight = 128 * FRACUNIT;
            }

            unsafe
            {
                sectors = sector_ptr;
                numsectors = 1;
                subsectors = subsector_box.as_mut_ptr();
                numsubsectors = 1;
                nodes = nodes_box.as_mut_ptr();
                numnodes = 0;
                segs = segs_box.as_mut_ptr();
                rejectmatrix = reject_box.as_mut_ptr();
                bmaporgx = 0;
                bmaporgy = 0;
                bmapwidth = 4;
                bmapheight = 4;
                blocklinks = links_box.as_mut_ptr();
                crate::doom::p_setup::blockmaplump = bmap_base;
                crate::doom::p_setup::blockmap = bmap_base.add(2);

                // The prboom sight dispatch (Boom-family tiers) reads the
                // per-subsector sslines table on every P_CheckSight; the
                // real flow builds it in P_SetupLevel. Zero the linedef
                // globals (snapshotted above) so the table build sees a
                // closed empty world regardless of ambient state -- an
                // empty table leaves every sight ray visible, which is the
                // fixture's contract -- then build over the zeroed counts.
                crate::doom::p_setup::lines = std::ptr::null_mut();
                crate::doom::p_setup::numlines = 0;
                crate::doom::p_sight::prboom::init_subsectors_lines();
            }

            World
            {
                _lock: lock,
                _sector_box: sector_box,
                _subsector_box: subsector_box,
                _reject_box: reject_box,
                _links_box: links_box,
                _nodes_box: nodes_box,
                _segs_box: segs_box,
                _bmap_box: bmap_box,
                old
            }
        }

        /// Links `thing` into blockmap cell `(x, y)`.
        pub fn link_thing(&mut self, x: c_int, y: c_int, thing: *mut mobj_t)
        {
            unsafe
            {
                let index = (y * bmapwidth + x) as isize; *
                self._links_box.as_mut_ptr().offset(index) = thing as *mut c_void;
            }
        }

        /// The fabricated subsector pointer (the sound flood and
        /// `P_CheckSight`'s sector lookup both go through it).
        pub fn subsector(&mut self) -> *mut cffi::subsector_t { self._subsector_box.as_mut_ptr() }
    }

    impl Drop for World
    {
        fn drop(&mut self)
        {
            unsafe
            {
                // The ssline table points into this fixture's seg/subsector
                // boxes; drop it with the fixture so no later sight call
                // walks dangling entries.
                crate::doom::p_sight::prboom::clear_subsectors_lines();
                // The parked secnode list belongs to this fixture's mobjs
                // (it dies with them); a stale head would send the next
                // P_CreateSecNodeList through freed memory.
                crate::doom::p_map::secnodes::sector_list = std::ptr::null_mut();
                crate::doom::p_setup::lines = self.old.lines;
                crate::doom::p_setup::numlines = self.old.numlines;
                sectors = self.old.sectors;
                numsectors = self.old.numsectors;
                subsectors = self.old.subsectors;
                numsubsectors = self.old.numsubsectors;
                nodes = self.old.nodes;
                numnodes = self.old.numnodes;
                segs = self.old.segs;
                rejectmatrix = self.old.rejectmatrix;
                validcount = self.old.validcount;
                bmaporgx = self.old.bmaporgx;
                bmaporgy = self.old.bmaporgy;
                bmapwidth = self.old.bmapwidth;
                bmapheight = self.old.bmapheight;
                blocklinks = self.old.blocklinks;
                crate::doom::p_setup::blockmap = self.old.blockmap;
                crate::doom::p_setup::blockmaplump = self.old.blockmaplump;
                std::ptr::addr_of_mut!(STATE_EXT).write(self.old.state_ext);
                std::ptr::addr_of_mut!(crate::doom::deh::mbf21::MOBJ_EXT).write(self.old.mobj_ext);
                bulletslope = self.old.bulletslope;
                linetarget = self.old.linetarget;
                std::ptr::addr_of_mut!(states[6].action).write(self.old.action6);
            }

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// A zeroed heap mobj with a zeroed heap info record (the actor
    /// fixture's shape).
    pub unsafe fn mobj() -> *mut mobj_t
    {
        let mo = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

        (*mo).info = Box::into_raw(Box::new(std::mem::zeroed::<MobjInfo>()))
            as *mut crate::doom::p_telept::mobjinfo_t;
        mo
    }

    /// A zeroed heap player whose `mo` back-link is armed (what the
    /// reference's debug `CHECK_WEAPON_CODEPOINTER` probe reads).
    pub unsafe fn player_of(mo: *mut mobj_t) -> *mut PlayerT
    {
        let player = Box::into_raw(Box::new(std::mem::zeroed::<PlayerT>()));

        (*player).mo = mo as *mut crate::doom::d_player::mobj_t;
        (*mo).player = player as *mut crate::doom::p_telept::player_s;
        player
    }

    /// Points `psp` at `states[slot]` and writes `args` into the
    /// matching `STATE_EXT` row (what the deh post-pass leaves behind
    /// for a patch-authored frame).
    pub unsafe fn arm_args(psp: *mut PspdefT, slot: c_int, args: [i64; 8])
    {
        (*psp).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::d_player::state_t;
        STATE_EXT[slot as usize].args = args;
    }

    /// Points `psp` at `states[slot]` WITHOUT touching the STATE_EXT
    /// row (the post-pass already wrote the args this test asserts on).
    pub unsafe fn aim_psp_at(psp: *mut PspdefT, slot: c_int)
    {
        (*psp).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::d_player::state_t;
    }

    /// One-time zone/thinker boot for the spawn-driven probes (the
    /// actor fixture's shape): the real `spawn_mobj` `Z_Malloc`s from
    /// `PU_LEVEL` and registers the thinker.
    pub fn boot_spawn_engine_once()
    {
        static BOOT: std::sync::Once = std::sync::Once::new();

        BOOT.call_once(
            | | unsafe
        {
            crate::doom::z_zone::Z_Init();
            crate::doom::p_tick::P_InitThinkers();
            crate::doom::p_enemy::friends::mbf_init_thinkers();
        }
        );
    }

    /// The per-class draw replica behind the value pins: with an
    /// INSURED demo latched (byte 9 nonzero) every class draws its OWN
    /// seed slot (`pr_mbf21` is ordinal 63), so the pins discriminate
    /// the class too -- the uninsured collapse bucket would make
    /// `pr_randomjump` (= `PrClass::RandomJump`, ordinal 60; ordinal
    /// 61 is `pr_defect`) and `pr_mbf21` indistinguishable.
    /// `reseed()` seeds every slot from `s = rngseed*2+1`, one
    /// `*= 69069` step per class in frozen order; each draw returns
    /// `(seed >> 20) & 255` then advances
    /// `seed = seed*1664525 + 221297 + slot*2` (`boom m_random.c:95-102`).
    pub struct Replica
    {
        pub cursor: u32,
        slot: u32
    }

    impl Replica
    {
        /// The `slot` cursor after a fresh `reseed()` at `rngseed`.
        pub fn after_reseed(rngseed: u32, slot: u32) -> Replica
        {
            let mut cursor: u32 = rngseed.wrapping_mul(2).wrapping_add(1);

            for _ in 0..=slot { cursor = cursor.wrapping_mul(69069); }

            Replica { cursor, slot }
        }

        /// One draw, exactly the landed `draw()` arithmetic.
        pub fn draw(&mut self) -> c_int
        {
            let v = ((self.cursor >> 20) & 255) as c_int;

            self.cursor = self.cursor.wrapping_mul(1664525).wrapping_add(221297)
                .wrapping_add(self.slot * 2);

            v
        }
    }

    /// Latches an INSURED Mbf21 demo (byte 9 = 1: per-class seed
    /// slots) and reseeds from `rngseed`, with the level-start shuffle
    /// neutralized (`gametic == basetic` keeps the `(gametic - base)*7`
    /// addend at 0). Returns the saved words for [`restore_rng_words`].
    pub unsafe fn latch_insured(rngseed: u32) -> (c_int, c_int)
    {
        let saved = (crate::doom::d_loop::gametic, crate::doom::g_game::basetic);

        latch_boom_demo_state(
            true,
            BoomOptions { rngseed, demo_insurance: 1, ..Default::default() }
        );
        set_live_complevel(Complevel::Mbf21);
        crate::doom::m_random::boom::reseed();

        saved
    }

    /// Restores the RNG-adjacent words and the no-demo state.
    pub unsafe fn restore_rng_words(saved: (c_int, c_int))
    {
        crate::doom::d_loop::gametic = saved.0;
        crate::doom::g_game::basetic = saved.1;
        clear_boom_demo_state();
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::test_support::{arm_args, mobj, player_of, World};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::info::S_CHAIN1;

    /// The shared guards: below the tier every body no-ops even with a
    /// live context, and a null `mo` (the reference's debug probe's
    /// failure shape) returns before any deref -- for ALL TEN bodies.
    #[test]
    fn weapon_bodies_guard_the_tier_and_the_null_player_context()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            let player = player_of(mo);
            let mut psp: PspdefT = std::mem::zeroed();
            arm_args(&mut psp as *mut PspdefT, S_CHAIN1, [1, 1, 1, 1, 1, 0, 0, 0]);
            let armed_state = psp.state;

            // Below the tier: no body may touch a thing.
            set_live_complevel(Complevel::Vanilla);

            action_weapon_projectile(player, &mut psp);
            action_weapon_bullet_attack(player, &mut psp);
            action_weapon_melee_attack(player, &mut psp);
            action_weapon_sound(player, &mut psp);
            action_weapon_alert(player, &mut psp);
            action_weapon_jump(player, &mut psp);
            action_consume_ammo(player, &mut psp);
            action_check_ammo(player, &mut psp);
            action_refire_to(player, &mut psp);
            action_gun_flash_to(player, &mut psp);

            assert_eq!(psp.state, armed_state, "the below-tier bodies touch nothing");
            assert_eq!((*mo).angle, 0, "no body ran below the tier");

            // Back at the tier: a null-mo context (the reference's
            // debug probe would I_Error) is refused silently.
            set_live_complevel(Complevel::Mbf21);
            (*player).mo = std::ptr::null_mut();

            action_weapon_projectile(player, &mut psp);
            action_weapon_bullet_attack(player, &mut psp);
            action_weapon_melee_attack(player, &mut psp);
            action_weapon_sound(player, &mut psp);
            action_weapon_alert(player, &mut psp);
            action_weapon_jump(player, &mut psp);
            action_consume_ammo(player, &mut psp);
            action_check_ammo(player, &mut psp);
            action_refire_to(player, &mut psp);
            action_gun_flash_to(player, &mut psp);

            assert_eq!(psp.state, armed_state, "the null-context bodies touch nothing");
        }

        // restore the process-default tier: the null-context arm leaves
        // the latch at Mbf21, which would leak into parallel-order victims.
        set_live_complevel(Complevel::Vanilla);
    }
}
