//! Boom's generalized linedef specials: the seven mover spawners of
//! `reference/boom/src/p_genlin.c` (`EV_DoGenFloor` .. `EV_DoGenDoor`),
//! `P_CanUnlockGenDoor` (`boom p_spec.c:784-920`), and the three
//! special-site dispatch ladders (walk `boom p_spec.c:1114-1198`, gun
//! `:1978-2074`, use/push `p_switch.c:230-331`) -- F3-B item 1b, the
//! integration half that closes the F2-M3-T5 `GeneralizedSpecials`
//! desync window.
//!
//! ## Submodule Responsibility
//!
//! - `events.rs` -- the spawners and the key check. Each spawner decodes
//!   its raw special through `compat::genlin::decode` (the 1a codec;
//!   mask-direct extraction is equivalent to the C's
//!   subtract-base-then-mask on every input, `compat/genlin.rs` module
//!   doc) and drives the graduated mover machinery: `T_MoveFloor` /
//!   `T_MoveCeiling` / `T_VerticalDoor` / `T_PlatRaise` thinkers, the
//!   `P_Find*` sweeps, the active-tables -- the same reuse shape the
//!   reference has (`EV_DoGenFloor` builds a `floormove_t`).
//! - `dispatch.rs` -- the per-site ladders: the trigger-class gates, the
//!   tag rules, the monster gates, `ML_SECRET`, the retriggerable-stairs
//!   direction flip, and the special-clear / switch-change follow-ups.
//!   Each dispatch site calls exactly one ladder (the same placement the
//!   reference gives the generalized block, ahead of the classic
//!   dispatch and behind the trigger-site filtering).
//!
//! ## Documented dispatch-layer deltas
//!
//! * `P_SectorActive(floor_special/ceiling_special, sec)` reads Boom's
//!   per-class `floordata`/`ceilingdata` split; this tree keeps the
//!   vanilla single-`specialdata` busy check at every mover site (the
//!   F2-M3-T3 `BoomSectorActive` structural window). The generalized
//!   spawners ride the same window: they check and set `specialdata`,
//!   so a floor-class and a ceiling-class mover still cannot share a
//!   sector at this tier.
//! * The spawners do not write Boom's `sector_t.oldspecial` transfer
//!   field (the completion arms note the dead store at each site): its
//!   only reader is Boom's generalized SECTOR-type decoder
//!   (boomref §6), which is not part of this port.
//! * `EV_DoGenCeiling`'s `Dirn? ceiling->topheight : ceiling->bottomheight
//!   = targheight` is GNU-C parsed (the assignment binds to the third
//!   operand only); both mature ports re-adjudicate it to assign the
//!   chosen height (`woof p_genlin.c:381-386` haleyjd's note, dsda
//!   p_genlin.c:356-357), and the port follows them -- Boom's literal
//!   form leaves the up-moving target unassigned, which is not a
//!   replicable behavior.

pub mod dispatch;
pub mod events;

#[cfg(test)]
pub(crate) mod conformance;

//* upstream-name shims: the seven spawners and the key check keep their
//* reference names reachable at the module root (no `#[export_name]`
//* pins -- nothing legacy declares these symbols; they are Boom-only
//* additions with no doomgeneric C counterpart).
pub use dispatch::{cross_generalized, shoot_generalized, use_generalized};
pub use events::{
    can_unlock_gen_door as P_CanUnlockGenDoor, do_gen_ceiling as EV_DoGenCeiling,
    do_gen_crusher as EV_DoGenCrusher, do_gen_door as EV_DoGenDoor,
    do_gen_floor as EV_DoGenFloor, do_gen_lift as EV_DoGenLift,
    do_gen_locked_door as EV_DoGenLockedDoor, do_gen_stairs as EV_DoGenStairs,
};
