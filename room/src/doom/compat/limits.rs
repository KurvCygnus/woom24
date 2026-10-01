//! Limit tables: the vanilla rows document today's hardcoded values with
//! their current sites. F2-M2 turns the sites into callers of these
//! queries -- zero behavior change, every body still returns the vanilla
//! cap unconditionally -- and the removed rows activate in F2-M3 behind
//! `Feature::LimitRemoval` (each body then picks its row from the live
//! tier's profile).

/// Maximum simultaneous visplanes. Site: r_plane/state.rs:35.
///
/// Removed row (F2-M3 Boom profile): no fixed cap -- the pool grows on
/// demand (reference practice: crispy-doom `r_plane.c` doubles
/// `numvisplanes` via `I_Realloc`; dsda-doom `r_plane.c` dynamic
/// visplanes).
pub fn max_visplanes() -> usize { 128 }

/// Maximum openings buffer entries (M2-derived: MAXW * 64). Site:
/// r_plane/state.rs:41.
///
/// Removed row (F2-M3 Boom profile): the scratch buffer grows with
/// demand (crispy-doom grow-arrays shape).
pub fn max_openings() -> usize { 4096 * 64 }

/// Maximum drawsegs. Sites: r_bsp/state.rs:25 and r_segs/state.rs:58
/// (duplicated pair).
///
/// Removed row (F2-M3 Boom profile): grows on demand (crispy-doom
/// grow-arrays shape; a dynamic pool replaces both static arrays
/// together).
pub fn max_drawsegs() -> usize { 256 }

/// Maximum vissprites. Site: r_things/state.rs:18.
///
/// Removed row (F2-M3 Boom profile): grows on demand (crispy-doom
/// vissprite pool growth).
pub fn max_vissprites() -> usize { 128 }

/// Maximum simultaneous platforms. Site: p_plats/state.rs:30.
///
/// Removed row (F2-M3 Boom profile): grows on demand (limit-removing
/// ports grow the active-plat table; crispy-doom plats).
pub fn max_plats() -> usize { 30 }

/// Maximum special-line crossings per tic (the spechit array width):
/// the Rust port's 20 slots, read verbatim from
/// p_map/consts.rs `MAXSPECIALCROSS` (vanilla's original 8 lives beside
/// it as `MAXSPECIALCROSS_ORIGINAL`).
///
/// Removed row (F2-M3 Boom profile): no fixed cap -- Boom removes the
/// limit by array doubling (`spechit_max` doubles from 8 on overflow;
/// killough, `reference/boom` p_map.c:342). There is no Boom numeric row
/// to copy, which resolves the execution plan's "32?" guess: the plan
/// was written before this check against the reference.
pub fn max_specialcross() -> usize { crate::doom::p_map::MAXSPECIALCROSS }
