//! MBF21 actor codepointers (F3-C C3): batch 1 (T3a), the tracer/heal/
//! alert five -- `A_HealChase`, `A_SeekTracer`, `A_FindTracer`,
//! `A_ClearTracer`, `A_NoiseAlert` -- batch 2 (T3b), the jump six
//! -- `A_JumpIfHealthBelow`, `A_JumpIfTargetInSight`,
//! `A_JumpIfTargetCloser`, `A_JumpIfTracerInSight`,
//! `A_JumpIfTracerCloser`, `A_JumpIfFlagsSet` -- batch 3 (T3c),
//! the flag mutators `A_AddFlags` / `A_RemoveFlags` -- and batch 4
//! (T3d), the spawn half of the spawn/attack five -- `A_SpawnObject`,
//! `A_MonsterProjectile` -- fresh ports of
//! the dsda implementations (`reference/dsda-doom/prboom2/src/p_enemy.c:3197-3685`)
//! and the helpers they reach (`P_HealCorpse` `p_enemy.c:1941-2036`,
//! `PIT_VileCheck` `:1815-1873`, `P_SeekerMissile` / `P_FaceMobj`
//! `p_mobj.c:3237-3419`, `P_RoughTargetSearch` / `RoughBlockCheck`
//! `p_maputl.c:966-1122`, `P_CheckFov` `p_sight.c:999-1012`,
//! `FixedToAngle` / `AngleToSlope` / `DegToSlope`
//! `tables.h:113-140`).
//!
//! ## Batch 4 complete: the attack triple (rows 2-4)
//!
//! `A_MonsterBulletAttack` / `A_MonsterMeleeAttack` draw their damage
//! and spread through dsda's dedicated `pr_mbf21` class
//! (`p_enemy.c:3345-3347`, `:3383`; the `P_RandomHitscanAngle` /
//! `P_RandomHitscanSlope` helpers draw twice more through the same
//! class, `m_random.c:170-200`). dsda's frozen tail landed additively
//! (F3-C C3-T3d-A) -- `m_random/boom.rs` carries `PrClass::Mbf21`
//! (ordinal 63, after `pr_heretic` 62, before `pr_hexen` 64,
//! `dsda m_random.h:126-129`) with the M4-T2-shape prefix-stability
//! proof, and the formula-exact helpers live in `m_random/random.rs`;
//! the bodies below are their only engine consumers, at dsda's exact
//! draw sites.
//!
//! `A_RadiusDamage` needed dsda's 5-parameter
//! `P_RadiusAttack(spot, source, damage, distance, flags)`
//! (`p_map.c:2942`, with `P_SplashDamage` `:2805-2817`,
//! `P_SplashImmune` `:2798-2803` and the `MF2_NORADIUSDMG` /
//! `MF2_BOSS` / `MF2_FORCERADIUSDMG` immunity arm `:2856-2862`), whose
//! vanilla-type flags2 defaults dsda seeds at boot
//! (`dsda/global.c:291-300`: Cybie/Spidey carry `MF2_NORADIUSDMG`).
//! That substrate landed (C3-T3d-B): the `deh/mbf21.rs` defaults carry
//! the per-type init end state, so the verbatim flags2 immunity arm
//! reads dsda's true defaults through the spawn seed. The freeze-zone
//! `p_map/radius.rs` is untouched -- the doom-format core of dsda's
//! radius attack is ported BELOW ([`radius_attack_mbf21`](self::radius::radius_attack_mbf21) and its pit),
//! reusing the leaf primitives (`P_BlockThingsIterator`,
//! `P_CheckSight`, `P_DamageMobj`) and module-local bomb statics (the
//! [`HEAL_RADIUS`](self::heal::HEAL_RADIUS) precedent).
//!
//! ## Tier-blind resolution, runtime-gated bodies
//!
//! The DeHacked applier resolves these mnemonics at EVERY complevel and
//! writes `states[].action` exactly like a vanilla pointer: the
//! reference's deh path has no tier gate (the `[CODEPTR]` lookup builds
//! `A_` + the mnemonic and matches case-insensitively, dsda
//! `d_deh.c:1583-1606`, with no `mbf21` check anywhere in the applier).
//! What the reference gates is the bodies themselves -- every one of
//! the 28 opens with `if (!mbf21 ...) return;` against the
//! demo-load-scoped `mbf21` global (`p_enemy.c:3409`, `:3426`, `:3443`,
//! `:3463`, `:3480`). This port mirrors that split: resolution is
//! unconditional (the C2 pending-row mechanism dissolves for landed
//! pointers), and the bodies no-op below the tier through
//! `compat::queries::mbf21_codepointers()`.
//!
//! ## Args
//!
//! Each body reads its arguments from the mbf21 side table
//! (`deh::mbf21::STATE_EXT`) through the caller's state index: the
//! action ABI carries only the actor, so the index is recovered from
//! the live `states` table by address arithmetic (the
//! `p_mobj/movement.rs` probe precedent). The post-parse pass has
//! already applied defaults and translations by the time a body runs.
//!
//! ## RNG: batch 4's attack pair owns `pr_mbf21`
//!
//! Batches 1-3 and the batch-4 spawn pair draw no NEW class: whatever
//! randomness they reach comes through shared primitives (`P_SpawnMobj`'s
//! `pr_lastlook`, `P_SpawnMissile`'s shadow pair and tic jitter,
//! `A_FaceTarget`'s shadow pair) -- the exact classes the reference's
//! own shared paths use (`spec.md:221-269`). The attack pair is the
//! exception and the OWNER: `A_MonsterBulletAttack` draws
//! `P_Random(pr_mbf21)` once per bullet for damage, then the spread
//! pair through `P_RandomHitscanAngle` / `P_RandomHitscanSlope`
//! (`p_enemy.c:3345-3347`; 1 + 2 + 2 draws per bullet -- the slope
//! helper re-calls the angle helper, `m_random.c:189-191`);
//! `A_MonsterMeleeAttack` draws `P_Random(pr_mbf21)` once for damage
//! (`:3383`). All route `PrClass::Mbf21` through the landed
//! `m_random` helpers at dsda's exact call sites; nothing else in the
//! tree draws that class.

mod attacks;

mod boss;

mod flags;

mod groups;

mod heal;

mod jumps;

mod radius;

mod spawn;

mod tracer;

pub use self::attacks::{action_monster_bullet_attack, action_monster_melee_attack};

pub use self::flags::{action_add_flags, action_remove_flags};

pub use self::heal::action_heal_chase;

pub use self::jumps::{
    action_jump_if_flags_set, action_jump_if_health_below, action_jump_if_target_closer,
    action_jump_if_target_in_sight, action_jump_if_tracer_closer, action_jump_if_tracer_in_sight,
};

pub use self::radius::action_radius_damage;

pub use self::spawn::{action_monster_projectile, action_spawn_object};

pub use self::tracer::{
    action_clear_tracer, action_find_tracer, action_noise_alert, action_seek_tracer,
};

//* The C3-T5 shared predicates and gates: the freeze-zone consumer
//* sites (p_inter/damage.rs, p_map/move.rs, p_map/radius.rs,
//* p_enemy/map_events.rs) read the single implementations here.
pub use self::boss::{episode_boss_gate_tiered, map07_boss1_exit, map07_boss_gate};

pub use self::groups::{infighting_immune, projectile_immune, splash_immune};

use std::os::raw::c_int;

use crate::doom::deh::mbf21::STATE_EXT;

use crate::doom::info::{states, State};

use crate::doom::m_fixed::{fixed_t, FRACBITS};

use crate::doom::p_telept::mobj_t;

use crate::doom::tables::{finetangent, ANG45, ANG90, ANGLETOFINESHIFT};

use super::consts::angle_t;

/// `ANG1` (dsda `tables.h:66`): `ANG45/45`, the fixed-degrees-to-BAM
/// multiplier behind [`fixed_to_angle`].
const ANG1: angle_t = ANG45 / 45;

/// `FixedToAngle` (dsda `tables.h:113-117`, the Quasar/Eternity helper
/// the mbf21 spec builds its degree args on): a fixed-point degree
/// count into BAM. The multiply wraps like the reference's `uint64_t`
/// arithmetic -- a negative `fixed_t` sign-extends and the low 32 bits
/// land (the mbf21 A_SeekTracer/A_FindTracer args pass raw values).
fn fixed_to_angle(a: c_int) -> angle_t { ((a as i64 as u64).wrapping_mul(ANG1 as u64) >> FRACBITS) as angle_t }

/// The degree arg -> BAM conversion dsda's spawn/projectile bodies use
/// INLINE (`(unsigned int)(((int64_t)angle << 16) / 360)`,
/// `p_enemy.c:3244` / `:3300`): exact integer division by 360, with the
/// i64 shift absorbing negative args and the truncation matching C99.
/// This is deliberately NOT [`fixed_to_angle`] -- the two disagree by
/// the ANG1 rounding remainder (e.g. 45 fixed degrees: this form lands
/// at ANG45 exactly, the LUT multiply at `ANG45 - 32`), and the spawn
/// pair's observable angle is the division form.
pub(crate) fn deg_to_bam(deg: c_int) -> angle_t { (((deg as i64) << 16) / 360) as angle_t }

/// `AngleToSlope` (dsda `tables.h:118-134`, the clamped finetangent
/// projection the developer annex mandates for the pitch/spread args --
/// "the same approximated slope calculation that Doom's monster aim /
/// autoaim uses (finetangent table) ... rather than calculate true 3D
/// pitch", `developer_spec.md:255/:268/:401/:416`). The `int` spelling
/// is the reference's: `FixedToAngle`'s unsigned BAM wraps through the
/// signed parameter, so a >360-degree arg compares negative.
fn angle_to_slope(a: c_int) -> fixed_t
{
    if a > ANG90 as c_int { finetangent[0] }
    // ! The reference's `-a` on `INT_MIN` is C UB; the wrapping negation
    // keeps every defined input bit-exact without the debug panic.
    else if a.wrapping_neg() > ANG90 as c_int { finetangent[4095] }
    else
    {
        // ! The formula index reaches FINEANGLES/2 exactly at the
        // `-a == ANG90` boundary (and at degree counts whose BAM wraps
        // there) -- C then reads one past the 4096-slot table
        // (`finetangent[FINEANGLES/2]`, `tables.h:100`; adjacent-static
        // UB). The port saturates to the last slot -- the
        // continuity-preserving choice, since the indexes just below
        // the boundary are the huge-positive tan slopes -- leaving
        // every in-range index untouched. The subtraction wraps exactly
        // at that boundary (2*ANG90 overflows int); the reference's own
        // arithmetic is C UB there.
        let index = ((ANG90 as c_int).wrapping_sub(a) >> ANGLETOFINESHIFT) as usize;

        finetangent[index.min(4095)]
    }
}

/// `DegToSlope` (dsda `tables.h:135-140`): fixed-point degrees in,
/// clamped finetangent slope out. The negative arm negates the BAM
/// ANGLE, not the slope (`AngleToSlope(-(int)FixedToAngle(-a))`).
/// `pub(crate)` for the weapon-projectile sibling (`p_pspr/mbf21/`),
/// whose `A_WeaponProjectile` pitch arg mandates the identical helper
/// (dsda `p_pspr.c:1256`; the monster twin `p_enemy.c:3306`).
pub(crate) fn deg_to_slope(a: fixed_t) -> fixed_t
{
    // ! `-a` on `INT_MIN` is the reference's own UB; wrapping keeps the
    // defined range exact.
    if a >= 0 { angle_to_slope(fixed_to_angle(a) as c_int) }
    else { angle_to_slope((fixed_to_angle(a.wrapping_neg()) as c_int).wrapping_neg()) }
}

/// The caller's mbf21 args row (`dsda state_t::args[8]`): the action
/// ABI carries only the actor, so the state index is recovered from the
/// live `states` table by address arithmetic -- the
/// `p_mobj/movement.rs:244-247` probe shape -- and the args read
/// through the [`STATE_EXT`] side table, post-pass already applied.
///
/// # Safety
///
/// `actor` must be non-null with a `state` pointing into `info::states`
/// (every dispatcher write keeps that invariant).
unsafe fn state_args(actor: *mut mobj_t) -> [i64; 8]
{
    let state_ptr  = (*actor).state as *mut State;
    let states_ptr = std::ptr::addr_of!(states) as *const State;
    let state_idx  = (state_ptr as usize - states_ptr as usize) / std::mem::size_of::<State>();

    std::ptr::addr_of!(STATE_EXT[state_idx]).read().args
}

#[cfg(test)]
pub(crate) mod test_support
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use crate::doom::c_ffi as cffi;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::clear_boom_demo_state;

    use crate::doom::deh::mbf21::{MobjMbf21, StateMbf21, STATE_EXT};

    use crate::doom::g_game::deathmatch;

    use crate::doom::info::{states, MobjInfo, NUMMOBJTYPES, NUMSTATES};

    use crate::doom::m_fixed::fixed_t;

    use crate::doom::p_setup::{
        blocklinks, bmapheight, bmaporgx, bmaporgy, bmapwidth, nodes, numnodes, numsectors,
        numsubsectors, rejectmatrix, sectors, segs, subsectors,
    };

    use crate::doom::p_telept::mobj_t;

    use crate::doom::r_main::validcount;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::super::vile::{corpsehit, vileobj, viletryx, viletryy};

    /// A fabricated minimal map world under the shared engine-statics
    /// lock: one sector, one empty subsector (`numnodes = 0` routes both
    /// `R_PointInSubsector` and the sight BSP straight to it, and the
    /// zeroed REJECT row leaves the pair visible), and a 4x4 empty
    /// blockmap at origin 0. Every global it re-points is restored on
    /// drop, along with the complevel, the demo state and the mbf21
    /// side tables -- leave no trace under the lock.
    pub struct World
    {
        _lock: std::sync::MutexGuard<'static, ()>,
        // Keeps the fabricated buffers alive for the whole test.
        pub _sector_box: Box<[cffi::sector_t; 1]>,
        pub _subsector_box: Box<[cffi::subsector_t; 1]>,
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
        deathmatch: c_int,
        bmaporgx: c_int,
        bmaporgy: c_int,
        bmapwidth: c_int,
        bmapheight: c_int,
        blocklinks: *mut *mut c_void,
        blockmap: *mut std::os::raw::c_int,
        blockmaplump: *mut std::os::raw::c_int,
        lines: *mut cffi::line_t,
        numlines: c_int,
        corpsehit: *mut mobj_t,
        vileobj: *mut mobj_t,
        viletryx: fixed_t,
        viletryy: fixed_t,
        state_ext: [StateMbf21; NUMSTATES],
        mobj_ext: [MobjMbf21; NUMMOBJTYPES],
        action6: Option<unsafe extern "C" fn()>,
        action7: Option<unsafe extern "C" fn()>
    }

    impl World
    {
        pub fn install() -> World
        {
            let lock = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

            // Pin the demo state the mbf21 queries read (the comp
            // vector defaults clear: the heal probes take the
            // ghost-FIX arm, like a 221 demo with no comp set).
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
                deathmatch: unsafe { deathmatch },
                bmaporgx: unsafe { bmaporgx },
                bmaporgy: unsafe { bmaporgy },
                bmapwidth: unsafe { bmapwidth },
                bmapheight: unsafe { bmapheight },
                blocklinks: unsafe { std::ptr::addr_of!(blocklinks).read() },
                blockmap: unsafe { crate::doom::p_setup::blockmap },
                blockmaplump: unsafe { crate::doom::p_setup::blockmaplump },
                lines: unsafe { crate::doom::p_setup::lines },
                numlines: unsafe { crate::doom::p_setup::numlines },
                corpsehit: unsafe { corpsehit },
                vileobj: unsafe { vileobj },
                viletryx: unsafe { viletryx },
                viletryy: unsafe { viletryy },
                state_ext: unsafe { std::ptr::addr_of!(STATE_EXT).read() },
                mobj_ext: unsafe { std::ptr::addr_of!(crate::doom::deh::mbf21::MOBJ_EXT).read() },
                action6: unsafe { std::ptr::addr_of!(states[6].action).read() },
                // Frame 7: the T3c e2e resolves A_RemoveFlags here.
                action7: unsafe { std::ptr::addr_of!(states[7].action).read() }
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
            // where a run of -1 terminators sits (the +1 skip arm of the
            // Boom blockmap_skip reads one further, still inside the
            // terminator run). `blockmap` is the lump past the 2-short
            // header. Every lines sweep in the fabricated world then
            // walks an empty line list.
            let mut bmap_box: Box<[std::os::raw::c_int; 32]> =
                unsafe { Box::new(std::mem::zeroed::<[std::os::raw::c_int; 32]>()) };

            for slot in bmap_box[2..18].iter_mut() { *slot = 18; }

            for slot in bmap_box[18..].iter_mut() { *slot = -1; }

            let bmap_base: *mut std::os::raw::c_int = bmap_box.as_mut_ptr();

            let sector_ptr: *mut cffi::sector_t = sector_box.as_mut_ptr();

            (*subsector_box)[0].sector = sector_ptr as *mut c_void;

            unsafe
            {
                sectors = sector_ptr;
                numsectors = 1;
                subsectors = subsector_box.as_mut_ptr();
                numsubsectors = 1;
                // numnodes = 0: `R_PointInSubsector` returns
                // `subsectors[0]` and `P_CheckSight`'s BSP entry
                // `P_CrossBSPNode(-1)` lands on `P_CrossSubsector(0)`,
                // whose `numlines = 0` leaves the ray visible.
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
                deathmatch = self.old.deathmatch;
                bmaporgx = self.old.bmaporgx;
                bmaporgy = self.old.bmaporgy;
                bmapwidth = self.old.bmapwidth;
                bmapheight = self.old.bmapheight;
                blocklinks = self.old.blocklinks;
                crate::doom::p_setup::blockmap = self.old.blockmap;
                crate::doom::p_setup::blockmaplump = self.old.blockmaplump;
                corpsehit = self.old.corpsehit;
                vileobj = self.old.vileobj;
                viletryx = self.old.viletryx;
                viletryy = self.old.viletryy;
                std::ptr::addr_of_mut!(STATE_EXT).write(self.old.state_ext);
                std::ptr::addr_of_mut!(crate::doom::deh::mbf21::MOBJ_EXT).write(self.old.mobj_ext);
                std::ptr::addr_of_mut!(states[6].action).write(self.old.action6);
                std::ptr::addr_of_mut!(states[7].action).write(self.old.action7);
            }

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// A zeroed heap mobj with a zeroed heap info record.
    pub unsafe fn mobj() -> *mut mobj_t
    {
        let mo = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

        (*mo).info = Box::into_raw(Box::new(std::mem::zeroed::<MobjInfo>()))
            as *mut crate::doom::p_telept::mobjinfo_t;
        mo
    }

    /// The info record of a fabricated mobj, typed for field writes.
    pub unsafe fn info_of(mo: *mut mobj_t) -> *mut MobjInfo { (*mo).info as *mut MobjInfo }

    /// Points `mo` at `states[slot]` and writes `args` into the
    /// matching `STATE_EXT` row (what the deh post-pass leaves behind
    /// for a patch-authored frame).
    pub unsafe fn arm_args(mo: *mut mobj_t, slot: c_int, args: [i64; 8])
    {
        (*mo).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::p_telept::state_t;
        STATE_EXT[slot as usize].args = args;
    }

    /// Points `mo` at a fabricated subsector (the sound flood and
    /// `P_CheckSight`'s sector lookup both go through it).
    pub unsafe fn place_subsector(mo: *mut mobj_t, sub: *mut cffi::subsector_t)
        { (*mo).subsector = sub as *mut crate::doom::p_telept::subsector_t; }

    //* --- Batch 3: A_AddFlags / A_RemoveFlags --------------------------------
    /// One-time zone/thinker boot for the spawn-defaults probe (the
    /// `p_genlin` conformance boot shape): the real `spawn_mobj`
    /// `Z_Malloc`s from `PU_LEVEL` and registers the thinker, both of
    /// which need the zone heap and the thinkercap.  Runs under the
    /// World's engine-statics lock like every sibling.
    pub fn boot_spawn_engine_once()
    {
        static BOOT: std::sync::Once = std::sync::Once::new();

        BOOT.call_once(
            | | unsafe
        {
            crate::doom::z_zone::Z_Init();
            crate::doom::p_tick::P_InitThinkers();
            // The level-init companion (the friend-thread caps self-point
            // here; spawn registration at the mbf tier appends through
            // them).
            crate::doom::p_enemy::friends::mbf_init_thinkers();
        }
        );
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::m_fixed::FRACUNIT;

    /// PINS the FixedToAngle helper against dsda tables.h:113-117:
    /// 65536 fixed degrees = ANG1 BAM (1 degree); the multiply wraps
    /// in u64 exactly like the reference's cast, so a full 360 fixed
    /// degrees lands at the truncated 360*ANG1, not a clean zero.
    #[test]
    fn fixed_to_angle_matches_the_reference_helper()
    {
        assert_eq!(ANG1, 0x2000_0000 / 45);
        assert_eq!(fixed_to_angle(FRACUNIT), ANG1);
        assert_eq!(fixed_to_angle(2 * FRACUNIT), 2 * ANG1);
        assert_eq!(fixed_to_angle(360 * FRACUNIT), 360 * ANG1);
    }

    //* --- Batch 4: the spawn/attack five (landed half) -----------------------
    /// The degree->BAM pin for the spawn pair's INLINE conversion
    /// (`(unsigned int)(((int64_t)angle << 16) / 360)`, dsda
    /// p_enemy.c:3244/:3300): exact at 45/90 degrees and wrapping for
    /// negatives exactly like the C's unsigned cast -- and deliberately
    /// NOT [`fixed_to_angle`], whose ANG1 LUT rounding lands 45 degrees
    /// at ANG45-32.
    #[test]
    fn deg_to_bam_is_the_reference_division_form_not_the_lut()
    {
        assert_eq!(deg_to_bam(45 * FRACUNIT), ANG45);
        assert_eq!(deg_to_bam(90 * FRACUNIT), ANG90);
        assert_ne!(fixed_to_angle(45 * FRACUNIT), ANG45, "the LUT form differs");
        assert_eq!(fixed_to_angle(45 * FRACUNIT), ANG45 - 32);
        // Negative degrees: the i64 shift sign-extends, the division
        // truncates toward zero, the u32 cast wraps.
        assert_eq!(deg_to_bam(-FRACUNIT), (-11930464i32) as u32);
    }

    /// DegToSlope/AngleToSlope (dsda tables.h:118-140): zero pitch
    /// routes to the table's zero-crossing slot, 1 fixed degree routes
    /// through FixedToAngle into the finetangent index, >90 degrees
    /// clamps to finetangent[0], and the negative arm negates the BAM
    /// ANGLE (not the slope). The -a == ANG90 boundary -- where the C
    /// index arithmetic overflows the signed int (UB; gcc's wrap reads
    /// ~4096 slots before the table) -- saturates to the last slot (the
    /// guard documented at `angle_to_slope`).
    #[test]
    fn deg_to_slope_matches_the_finetangent_approximation()
    {
        // Zero: the table's zero-crossing slot -- the vendor data holds
        // +25 there, not 0 (the approximation's half-step bias: no
        // exact-tan(0) sample exists in 4096 entries).
        assert_eq!(
            deg_to_slope(0),
            finetangent[((ANG90 as c_int) >> ANGLETOFINESHIFT) as usize]
        );

        // +/-1 fixed degree: the mandated approximation's index
        // arithmetic, `(ANG90 -/+ FixedToAngle(deg)) >> ANGLETOFINESHIFT`.
        let one_deg_bam = fixed_to_angle(FRACUNIT);
        let plus = ((ANG90 as c_int - one_deg_bam as c_int) >> ANGLETOFINESHIFT) as usize;

        assert_eq!(deg_to_slope(FRACUNIT), finetangent[plus]);

        let minus = ((ANG90 as c_int + one_deg_bam as c_int) >> ANGLETOFINESHIFT) as usize;

        assert_eq!(deg_to_slope(-FRACUNIT), finetangent[minus]);
        assert_ne!(plus, minus, "the two signs index opposite table halves");

        // +100 degrees: past ANG90 -> the high clamp arm.
        assert_eq!(deg_to_slope(100 * FRACUNIT), finetangent[0]);

        // The -a == ANG90 boundary: reference OOB, port saturates.
        assert_eq!(angle_to_slope(-(ANG90 as c_int)), finetangent[4095]);
    }
}
