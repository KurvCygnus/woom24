//! A_AddFlags / A_RemoveFlags: the standard-`flags` and per-thing
//! `flags2` word mutators, with the T3c representation ruling block
//! -- split out of the mbf21 campaign module (F10 per-mechanism
//! anatomy).

use crate::doom::compat::queries::mbf21_codepointers;
use crate::doom::info::{MF_NOBLOCKMAP, MF_NOSECTOR};
use crate::doom::p_maputl::{P_SetThingPosition, P_UnsetThingPosition};
use crate::doom::p_telept::mobj_t;
use super::state_args;
use super::super::consts::CffiMobj;

//* --- Batch 3: the flag mutators -------------------------------------------
//* `A_AddFlags` / `A_RemoveFlags` (dsda `p_enemy.c:3624-3686`, spec.md:365 /
//* :371). The T3b note that used to sit here (the per-type
//* `MOBJ_EXT[mobjtype]` read behind `A_JumpIfFlagsSet`) is dissolved by the
//* T3c representation ruling: dsda's `actor->flags2` is PER THING
//* (`p_mobj.h:394`), so the runtime `mobj_t` now carries its own
//* `flags2: u64` word -- appended past the vanilla tail, seeded per thing at
//* spawn from the info-level `MOBJ_EXT` column (`p_mobj/spawn.rs`, mirroring
//* dsda `p_mobj.c:1740`), and mutated per thing by the two bodies below.
//* The full ruling and the rejected alternatives (pointer-keyed shadow
//* table; patch-grammar unreachability) are recorded on
//* `p_telept::mobj_t::flags2`. Both flag words read the per-thing stores
//* directly, exactly like the reference's `actor->flags` / `actor->flags2`
//* field accesses (`p_enemy.c:3649-3650`, `:3681-3682`).
/// `A_AddFlags` (dsda `p_enemy.c:3630-3654`): ORs `args[0]` into the
/// caller's standard `flags` word and `args[1]` into its per-thing
/// mbf21 `flags2` word (spec.md:365). Both args are MASKS by the time
/// the body runs -- the post-pass translated them against the engine
/// tables (`d_deh.c:3464-3468`: args[0] via `deh_mobjflags_standard`,
/// args[1] via `deh_mobjflags_mbf21`; this tree's landed twin
/// `deh/apply.rs` `flag_arg_kind` shape 0) -- so the body is a plain
/// field OR, no shift/ordinal decode (the reference reads
/// `actor->state->args[0]` as a `uint64_t` mask and ORs it verbatim,
/// `p_enemy.c:3638` + `:3649`). Adding `MF_NOBLOCKMAP` or
/// `MF_NOSECTOR` unlinks the thing from the blockmap first and
/// relinks after (`:3646-3647` + `:3652-3653`), because a link pass
/// running with the new flag set would skip it -- the relink re-enters
/// through `P_SetThingPosition`, which honors the now-set flag and
/// leaves the thing out.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_AddFlags")]
#[export_name = "A_AddFlags"]
pub unsafe extern "C" fn action_add_flags(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args        = state_args(actor);
    let flags: u64  = args[0] as u64;
    let flags2: u64 = args[1] as u64;

    // The reference's own update_blockmap expression (p_enemy.c:3643-3644):
    // relink only when a hide-from-spatial-query flag is newly ADDED.
    let update_blockmap =
        (flags & MF_NOBLOCKMAP as u64) !=
            0 &&
            ((*actor).flags as u64 & MF_NOBLOCKMAP as u64) ==
            0 ||
            (flags & MF_NOSECTOR as u64) !=
            0 &&
            ((*actor).flags as u64 & MF_NOSECTOR as u64) ==
            0;

    if update_blockmap { P_UnsetThingPosition(actor as *mut CffiMobj); }

    // `actor->flags |= flags` computes in `uint64_t` and wraps back
    // into the 32-bit store (p_enemy.c:3649); the post-pass masks top
    // out at bit 30 (`STANDARD_MOBJ_FLAG_MNEMONICS` -> FRIEND
    // 0x40000000), so the truncating cast is exact.
    (*actor).flags |= flags as i64;
    (*actor).flags2 |= flags2;

    if update_blockmap { P_SetThingPosition(actor as *mut CffiMobj); }
}

/// `A_RemoveFlags` (dsda `p_enemy.c:3662-3686`): the mirror of
/// [`action_add_flags`] -- clears `args[0]` from the standard `flags`
/// word and `args[1]` from the per-thing mbf21 `flags2` word
/// (spec.md:371), relinking through the blockmap when `MF_NOBLOCKMAP`
/// or `MF_NOSECTOR` is newly REMOVED (`p_enemy.c:3675-3676`: the link
/// test flips to `&& (actor->flags & ...)`, so the churn happens only
/// when the thing currently carries the flag being cleared).
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_RemoveFlags")]
#[export_name = "A_RemoveFlags"]
pub unsafe extern "C" fn action_remove_flags(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args        = state_args(actor);
    let flags: u64  = args[0] as u64;
    let flags2: u64 = args[1] as u64;

    // The reference's own update_blockmap expression (p_enemy.c:3675-3676):
    // relink only when a hide-from-spatial-query flag is newly REMOVED.
    let update_blockmap =
        (flags & MF_NOBLOCKMAP as u64) !=
            0 &&
            ((*actor).flags as u64 & MF_NOBLOCKMAP as u64) !=
            0 ||
            (flags & MF_NOSECTOR as u64) !=
            0 &&
            ((*actor).flags as u64 & MF_NOSECTOR as u64) !=
            0;

    if update_blockmap { P_UnsetThingPosition(actor as *mut CffiMobj); }

    // `actor->flags &= ~flags` in the reference (p_enemy.c:3681-3682);
    // same truncation reasoning as the add twin.
    (*actor).flags &= !(flags as i64);
    (*actor).flags2 &= !flags2;

    if update_blockmap { P_SetThingPosition(actor as *mut CffiMobj); }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use super::*;

    use super::super::test_support::{
        arm_args, boot_spawn_engine_once, mobj, place_subsector, World
    };

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MF_SHOOTABLE, MT_SPIDER, MT_TROOP, S_VILE_HEAL1, states};

    use crate::doom::p_setup::blocklinks;

    /// THE design-duty proof (the T3c representation ruling): two
    /// same-type things, one takes `A_AddFlags`, the other's mbf21
    /// word stays put.  dsda's `actor->flags2` is per thing
    /// (`p_mobj.h:394`), which the per-type `MOBJ_EXT` column could
    /// never express -- this test pins the per-thing semantics the
    /// landed `mobj_t::flags2` word provides.
    #[test]
    fn flag_mutators_two_things_of_one_type_diverge()
    {
        let _world = World::install();

        unsafe 
        {
            let a = mobj();
            let b = mobj();

            // Same type on both -- the old per-type read would have
            // leaked the mutation into `b` through the shared row.
            (*a).mobjtype = MT_TROOP;
            (*b).mobjtype = MT_TROOP;
            arm_args(a, S_VILE_HEAL1, [0, 0x1, 0, 0, 0, 0, 0, 0]);

            action_add_flags(a);

            assert_eq!((*a).flags2, 0x1, "the mutated thing carries the bit");
            assert_eq!((*b).flags2, 0, "its sibling of the same type does not");
        }
    }

    /// A_AddFlags port fidelity (dsda p_enemy.c:3630-3654): both words
    /// OR the post-pass masks in, and adding MF_NOBLOCKMAP unlinks the
    /// thing from the blockmap and leaves it unlinked (the relink pass
    /// honors the now-set flag, `p_enemy.c:3646-3647` + `:3652-3653`).
    #[test]
    fn add_flags_sets_both_words_and_unlinks_the_blockmap()
    {
        let mut world = World::install();

        unsafe 
        {
            let actor = mobj();

            place_subsector(actor, world._subsector_box.as_mut_ptr());
            world.link_thing(0, 0, actor);
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x1, 0, 0, 0, 0, 0, 0]
            );

            let flags_before = (*actor).flags;

            action_add_flags(actor);

            assert_eq!(
                (*actor).flags,
                flags_before | MF_NOBLOCKMAP,
                "the standard mask ORs into the flags word"
            );
            assert_eq!((*actor).flags2, 0x1, "the mbf21 mask ORs into flags2");
            // The unlink emptied the cell (the thing was the head, so
            // blocklinks[0] took its bnext = null) and the relink pass
            // honored the newly set NOBLOCKMAP by skipping the arm.
            assert!(
                std::ptr::addr_of!(*blocklinks).read().is_null(),
                "the NOBLOCKMAP add leaves the thing out of the blockmap"
            );
            assert!((*actor).bnext.is_null() && (*actor).bprev.is_null());
        }
    }

    /// The add relink arm is conditional (p_enemy.c:3643-3644): flags
    /// ALREADY set add no bit, so no unlink/relink churn happens -- a
    /// linked thing stays linked and an unlinked one stays untouched.
    #[test]
    fn add_flags_without_a_new_hide_bit_keeps_the_links()
    {
        let _world = World::install();

        unsafe 
        {
            // A hidden thing (NOSECTOR pre-set, unlinked) gaining only
            // a visibility flag: with no hide-from-query flag in the
            // mask, the update_blockmap arm cannot fire -- no unlink
            // (which would legitimately rewrite the cell head, dsda's
            // Unset-before-mutate order), no relink, no reposition.
            let actor = mobj();

            (*actor).flags = MF_NOSECTOR | MF_SHOOTABLE;
            std::ptr::addr_of_mut!(*blocklinks).
                write(0xDEAD as *mut c_void);
            arm_args(actor, S_VILE_HEAL1, [MF_SHOOTABLE as i64, 0x1, 0, 0, 0, 0, 0, 0]);

            action_add_flags(actor);

            assert_eq!(
                (*actor).flags,
                MF_NOSECTOR | MF_SHOOTABLE,
                "the present bits add nothing new"
            );
            assert_eq!((*actor).flags2, 0x1, "the mbf21 half still lands");
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                0xdead as *mut c_void,
                "no unlink/relink churn without a hide flag in the mask"
            );
            assert!((*actor).subsector.is_null(), "no reposition either");
        }
    }

    /// A_RemoveFlags port fidelity (dsda p_enemy.c:3662-3686): both
    /// words clear, and removing MF_NOBLOCKMAP from a hidden thing
    /// relinks it into the blockmap (`p_enemy.c:3675-3676`).
    #[test]
    fn remove_flags_clears_both_words_and_relinks_the_blockmap()
    {
        let mut world = World::install();

        unsafe 
        {
            let actor = mobj();

            place_subsector(actor, world._subsector_box.as_mut_ptr());
            (*actor).flags =  MF_NOBLOCKMAP;
            (*actor).flags2 = 0x1;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x1, 0, 0, 0, 0, 0, 0]
            );

            action_remove_flags(actor);

            assert_eq!((*actor).flags, 0, "the standard mask clears");
            assert_eq!((*actor).flags2, 0, "the mbf21 mask clears");
            // The relink ran with NOBLOCKMAP cleared: the thing is the
            // new head of its cell.
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                actor as *mut c_void,
                "the revealed thing rejoins the blockmap"
            );
            assert_eq!((*actor).bnext, std::ptr::null_mut());
        }
    }

    /// The remove relink arm is conditional (p_enemy.c:3675-3676):
    /// clearing flags the thing does not carry is inert -- no
    /// unlink/relink churn, no state change at all.
    #[test]
    fn remove_flags_of_absent_flags_is_inert()
    {
        let _world = World::install();

        unsafe 
        {
            let actor = mobj();

            std::ptr::addr_of_mut!(*blocklinks).
                write(0xBEEF as *mut c_void);
            arm_args(actor, S_VILE_HEAL1, [MF_NOBLOCKMAP as i64, 0, 0, 0, 0, 0, 0, 0]);

            let links_before = (*actor).flags;

            action_remove_flags(actor);

            assert_eq!((*actor).flags, links_before, "nothing to clear");
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                0xbeef as *mut c_void,
                "no blockmap churn for an absent flag"
            );
        }
    }

    /// Add-then-remove round trip on the same masks: the add MOVES
    /// both words (the masks start absent, so `|=` is not identity and
    /// the NOBLOCKMAP relink actually runs), and the remove restores
    /// BOTH words byte-for-byte (the pair is `|=` / `&= ~` on the same
    /// stores, p_enemy.c:3649-3650 / :3681-3682).
    #[test]
    fn add_then_remove_round_trips_both_words()
    {
        let mut world = World::install();

        unsafe 
        {
            let actor = mobj();

            place_subsector(actor, world._subsector_box.as_mut_ptr());
            (*actor).flags =  MF_SHOOTABLE;
            (*actor).flags2 = 0x2;

            let flags_orig  = (*actor).flags;
            let flags2_orig = (*actor).flags2;

            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x5, 0, 0, 0, 0, 0, 0]
            );
            action_add_flags(actor);
            assert_eq!(
                (*actor).flags,
                flags_orig | MF_NOBLOCKMAP,
                "the add moves the standard word"
            );
            assert_eq!((*actor).flags2, 0x7, "the mbf21 mask ORs into the per-thing word");

            action_remove_flags(actor);
            assert_eq!((*actor).flags, flags_orig, "the remove returns the standard word exactly");
            assert_eq!(
                (*actor).flags2,
                flags2_orig,
                "the remove returns the mbf21 word exactly"
            );
        }

        let _ = &mut world;
    }

    /// The tier self-gate (the reference opens both bodies with
    /// `if (!mbf21 ...) return;`, p_enemy.c:3635-3636 / :3667-3668):
    /// below the mbf21 tier neither body touches either word.
    #[test]
    fn flag_mutators_noop_below_the_tier()
    {
        let _world = World::install();

        unsafe 
        {
            let add = mobj();

            (*add).flags = MF_SHOOTABLE;
            arm_args(add, S_VILE_HEAL1, [MF_SHOOTABLE as i64, 0x1, 0, 0, 0, 0, 0, 0]);

            set_live_complevel(Complevel::Vanilla);
            action_add_flags(add);
            action_remove_flags(add);

            assert_eq!((*add).flags, MF_SHOOTABLE, "no flag moved below the tier");
            assert_eq!((*add).flags2, 0, "the mbf21 word stayed put");

            // The reference's own null-actor arm (`|| !actor`): the
            // call must be a safe no-op at the tier.
            action_add_flags(std::ptr::null_mut());
            action_remove_flags(std::ptr::null_mut());
        }
    }

    /// The spawn-defaults half of the design-duty proof: a freshly
    /// spawned thing of a patched type carries the `MOBJ_EXT` flags2
    /// default (dsda `p_mobj.c:1740 mobj->flags2 = info->flags2`,
    /// landed in `p_mobj/spawn.rs`), per-thing mutation on one
    /// spawn leaves its sibling spawn at the default -- the real
    /// spawner, not a fabricated record -- and an OVERRIDDEN type
    /// carries its dsda init end state (C3-T3d-B) with no column
    /// write at all.
    #[test]
    fn spawn_seeds_the_per_thing_flags2_default()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        // The LastLook draw inside spawn_mobj must not shift the
        // cursors for the sibling tests -- snapshot and restore (the
        // Boom seed chain re-derives from the demo state, which the
        // World restore resets).
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before  = unsafe { crate::doom::m_random::rndindex };

        unsafe 
        {
            // `ONFLOORZ` (`p_mobj/consts.rs:28`, `i32::MIN`) snaps z to
            // the sector floor of the World's fabricated sector.
            // The corrected dsda end state flows for an OVERRIDDEN type
            // untouched: Spider Mastermind's boot default is dsda's
            // global.c:294 row -- NORADIUSDMG|RANGEHALF|FULLVOLSOUNDS|
            // E3M8BOSS|E4M8BOSS = our positional 0x54048.
            let spider = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_SPIDER);

            assert_eq!(
                (*spider).flags2,
                0x54048,
                "dsda's per-type init override seeds the spawn"
            );

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0x21;

            let a = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);
            let b = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);

            assert_eq!((*a).flags2, 0x21, "spawn copies the patched type default");
            assert_eq!((*b).flags2, 0x21, "every fresh spawn re-seeds");

            // Per-thing mutation after spawn: only the mutated thing.
            arm_args(a, S_VILE_HEAL1, [0, 0x40, 0, 0, 0, 0, 0, 0]);
            action_add_flags(a);
            assert_eq!((*a).flags2, 0x21 | 0x40, "the mutation lands on its thing");
            assert_eq!((*b).flags2, 0x21, "the sibling spawn stays at the default");

            // The default tracks the applier column: clear it and the
            // next spawn of the same type comes out unpatched (0 IS the
            // corrected trooper default -- no overridden type here).
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0;

            let after = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);

            assert_eq!((*after).flags2, 0, "the default tracks the applier column");
        }

        unsafe 
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex =  rnd_before;
        }
    }

    /// Both mutators end to end: a real `[CODEPTR]` patch naming them
    /// with NUMERIC flag args flows parse -> apply -> post-pass
    /// translation into `STATE_EXT` (args[1] bit 4 -> the standard
    /// table's NOBLOCKMAP 0x10, args[2] bit 9 -> the mbf21 table's
    /// BOSS 0x200, dsda d_deh.c:3464-3468 / this tree's `flag_arg_kind`
    /// shape 0), and the resolved bodies mutate the per-thing words
    /// with exactly those translated masks.
    #[test]
    fn flags_mutators_after_the_full_patch_path()
    {
        let mut world = World::install();
        let patch     = "\
Frame 6\n\
Args1 = 16\n\
Args2 = 512\n\
\n\
Frame 7\n\
Args1 = 16\n\
Args2 = 512\n\
\n\
[CODEPTR]\n\
FRAME 6 = A_AddFlags\n\
FRAME 7 = A_RemoveFlags\n";
        let doc       = crate::doom::deh::parse_document("flags-e2e", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe 
        {
            // The translations, both frames: numeric bit 4 -> the
            // standard NOBLOCKMAP mask, numeric bit 9 -> the mbf21 BOSS bit.
            for slot in [6, 7]
            {
                assert_eq!(STATE_EXT[slot].args[0], MF_NOBLOCKMAP as i64, "standard translated");
                assert_eq!(STATE_EXT[slot].args[1], 0x200, "mbf21 translated");
            }

            // Resolution landed the pointers at apply time, tier-blind.
            for (row, body) in [
                (16usize, action_add_flags as unsafe extern "C" fn(*mut mobj_t)),
                (17, action_remove_flags as unsafe extern "C" fn(*mut mobj_t))
            ]
            {
                let resolved = crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action;

                assert!(
                    std::ptr::fn_addr_eq(resolved.unwrap(), body),
                    "row {row} resolved to the landed body"
                );
            }

            // A_AddFlags on the actor in states[6] (the new NOBLOCKMAP
            // arms the blockmap dance, so the thing needs a position).
            let adder = mobj();

            place_subsector(adder, world._subsector_box.as_mut_ptr());
            (*adder).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            action_add_flags(adder);
            assert_eq!((*adder).flags, MF_NOBLOCKMAP, "the translated mask landed");
            assert_eq!((*adder).flags2, 0x200);

            // A_RemoveFlags on the actor in states[7] (the newly
            // removed NOBLOCKMAP arms the relink).
            let remover = mobj();

            place_subsector(remover, world._subsector_box.as_mut_ptr());
            (*remover).flags =  MF_NOBLOCKMAP | MF_SHOOTABLE;
            (*remover).flags2 = 0x200;
            (*remover).state =  std::ptr::addr_of!(states[7]) as *mut crate::doom::p_telept::state_t;
            action_remove_flags(remover);
            assert_eq!((*remover).flags, MF_SHOOTABLE, "the translated mask cleared");
            assert_eq!((*remover).flags2, 0);
        }

        let _ = &mut world;
    }
}
