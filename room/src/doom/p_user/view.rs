//! Player view height: `P_CalcHeight`, the per-tic view-bob
//! computation that stores the momentum amplitude into `player.bob`
//! (via the extracted `dtmc::bob_amplitude`), advances the
//! `viewheight` step machine, and writes `viewz` with the sinusoidal
//! bob offset (phase via `dtmc::bob_phase`) -- bit-exact with the
//! `P_CalcHeight` half of `vendor/doomgeneric/p_user.c`.

#![allow(non_snake_case)]

use super::dtmc::{bob_amplitude, bob_phase};
use super::state::{onground, PST_LIVE, VIEWHEIGHT};
use crate::doom::d_player::{PlayerT, CF_NOMOMENTUM};
use crate::doom::m_fixed::{fixed_t, FixedMul, FRACUNIT};
use crate::doom::p_telept::mobj_t;
use crate::doom::p_tick::leveltime;
use crate::doom::tables::finesine;

/// Compute and set the player's view height (`viewz`) for the current tic.
///
/// Calculates the view-bob amplitude from the player's momentum, applies a
/// sinusoidal bob offset (unless `CF_NOMOMENTUM` is set or the player is
/// airborne), and clamps `viewz` to avoid clipping through the ceiling.
/// Also advances `viewheight` toward `VIEWHEIGHT` via `deltaviewheight`.
///
/// Corresponds to `P_CalcHeight` in `p_user.c`.
///
/// # Safety
/// `player` must be a valid, non-null pointer to an initialised `PlayerT`
/// whose `mo` field points to a valid `mobj_t`.
#[no_mangle]
pub extern "C" fn P_CalcHeight(player: *mut PlayerT)
{
    unsafe
    {
        let mo = (*player).mo as *mut mobj_t;

        // Regular movement bobbing. phares 2/26/98 (boom p_user.c:86-88):
        // Boom zeroes the bob when the demo header's `player_bobbing`
        // option byte is 0 -- upstream's `demo_compatibility` clause is
        // always false at the Boom tier (boom g_game.c:1993), so the byte
        // alone decides there; vanilla demos have no options block and
        // always bob.
        // F3-B item 8: the T_Friction window closed -- Boom's else arm
        // applies the phares 9/9/98 ice sub-clamp (`boom p_user.c:97-104`):
        // when the thing friction cache holds an icy value (> ORIG), the
        // bob clamps at MAXBOB>>2 instead of MAXBOB. The cache read is
        // non-consuming (the XY arm owns the consume-reset), so the
        // value survives into P_PlayerThink exactly as the reference
        // field does. `bob_amplitude` computes the shared
        // squares->>2-then-MAXBOB form; min-ing MAXBOB>>2 on ice is
        // value-equivalent to the reference's if/else clamp pair.
        // (MBF's killough 10/98 bobbing rewrite -- bob from the player
        // momentum fields, no sub-clamp -- is the render-side window.)
        let bobbing = match crate::doom::compat::demo::boom_options()
        {
            Some(o) => o.player_bobbing != 0,
            None => true,
        };
        // killough 10/98 (mbf p_user.c:220-227): at the MBF tiers the bob
        // amplitude reads the PLAYER momentum fields (the player-applied
        // thrust accumulated by P_Bob) rather than the mobj's true
        // momentum -- conveyors and ice no longer bob the view. The
        // `player_bobbing` byte decides at both tiers.
        let mut bob: fixed_t = if bobbing
        {
            if crate::doom::compat::queries::mbf_engine_fixes()
            {
                bob_amplitude((*player).momx, (*player).momy)
            }
            else
            {
                bob_amplitude((*mo).momx, (*mo).momy)
            }
        }
        else
        {
            0
        };
        if crate::doom::compat::queries::boom_friction()
            && !crate::doom::compat::queries::mbf_engine_fixes()
            && crate::doom::p_spec::friction::thing_friction(mo)
                > crate::doom::p_spec::friction::ORIG_FRICTION
        {
            let maxbob_quarter = super::state::MAXBOB >> 2;
            if bob > maxbob_quarter { bob = maxbob_quarter; }
        }
        (*player).bob = bob;

        if ((*player).cheats & CF_NOMOMENTUM) != 0 || onground == 0
        {
            (*player).viewz = (*mo).z + VIEWHEIGHT;

            if(*player).viewz > (*mo).ceilingz - 4 * FRACUNIT { (*player).viewz = (*mo).ceilingz - 4 * FRACUNIT; }

            // vanilla-faithful double write: this OVERWRITES the clamped
            // `z + VIEWHEIGHT` above, so the final viewz is always
            // `z + viewheight` on this branch (`p_user.c:92-97`). Carry
            // verbatim; never "simplify".
            (*player).viewz = (*mo).z + (*player).viewheight;
            return;
        }

        let angle: usize = bob_phase(leveltime);
        let bob: fixed_t = FixedMul((*player).bob / 2, finesine[angle]);

        // Move viewheight
        if (*player).playerstate == PST_LIVE
        {
            (*player).viewheight += (*player).deltaviewheight;

            if (*player).viewheight > VIEWHEIGHT
            {
                (*player).viewheight = VIEWHEIGHT;
                (*player).deltaviewheight = 0;
            }

            if (*player).viewheight < VIEWHEIGHT / 2
            {
                (*player).viewheight = VIEWHEIGHT / 2;
                if(*player).deltaviewheight <= 0 { (*player).deltaviewheight = 1; }
            }

            if (*player).deltaviewheight != 0
            {
                (*player).deltaviewheight += FRACUNIT / 4;
                if(*player).deltaviewheight == 0 { (*player).deltaviewheight = 1; }
            }
        }
        (*player).viewz = (*mo).z + (*player).viewheight + bob;

        if(*player).viewz > (*mo).ceilingz - 4 * FRACUNIT { (*player).viewz = (*mo).ceilingz - 4 * FRACUNIT; }
    }
}
