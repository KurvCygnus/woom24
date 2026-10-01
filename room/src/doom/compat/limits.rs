//! Limit tables: the vanilla rows document today's hardcoded values with
//! their current sites. F2-M2 made the CHECK sites callers of these
//! queries -- zero behavior change, every body still returns the vanilla
//! cap unconditionally -- and the removed rows activate in F2-M3 behind
//! `Feature::LimitRemoval` (each body then picks its row from the live
//! tier's profile). Array-sizing consts are NOT converted: the static
//! pools stay sized by their module consts; the query governs the
//! logical limit check only.

/// Maximum simultaneous visplanes. CHECK site: `r_plane/visplane.rs`
/// `find_plane` (the pool-full null return) reads this query; the pool
/// array keeps r_plane's `MAXVISPLANES` const for sizing.
///
/// Removed row (F2-M3 Boom profile): no fixed cap -- the pool grows on
/// demand (reference practice: crispy-doom `r_plane.c` doubles
/// `numvisplanes` via `I_Realloc`; dsda-doom `r_plane.c` dynamic
/// visplanes).
pub fn max_visplanes() -> usize { 128 }

/// Maximum openings buffer entries (M2-derived: MAXW * 64).
///
/// NO logical CHECK site exists: `MAXOPENINGS` is array-sizing only
/// (`r_plane/state.rs` `openings`), and `r_segs/wall.rs` advances
/// `lastopening` with no bound check -- matching vanilla, whose C
/// source has no openings check either (overflow is the vanilla memory
/// shape; limit-removal intake, not a converted check). Documented and
/// skipped per the M2 plan.
///
/// Removed row (F2-M3 Boom profile): the scratch buffer grows with
/// demand (crispy-doom grow-arrays shape).
pub fn max_openings() -> usize { 4096 * 64 }

/// Maximum drawsegs. CHECK site: `r_segs/wall.rs` `store_wall_range`
/// (the pool-full silent ignore) reads this query -- the duplicated
/// CHECK-era const pair (r_bsp + r_segs) is unified through it. The
/// static arrays keep their own consts for sizing: in this tree that
/// reduces to ONE array (`r_bsp/state.rs` `drawsegs`, sized by r_bsp's
/// `MAXDRAWSEGS`; the duplicate r_segs const retired with the
/// conversion). A future dynamic pool replaces the array together with
/// the query's removed row.
///
/// Removed row (F2-M3 Boom profile): grows on demand (crispy-doom
/// grow-arrays shape).
pub fn max_drawsegs() -> usize { 256 }

/// Maximum vissprites. CHECK site: `r_things/project.rs`
/// `new_vis_sprite` (the overflow-to-`overflowsprite` redirect) reads
/// this query; the pool array keeps r_things' `MAXVISSPRITES` const for
/// sizing.
///
/// Removed row (F2-M3 Boom profile): grows on demand (crispy-doom
/// vissprite pool growth).
pub fn max_vissprites() -> usize { 128 }

/// Maximum simultaneous platforms. CHECK/scan sites: the four
/// `activeplats` scans in `p_plats/events.rs` (`P_ActivateInStasis`,
/// `EV_StopPlat`, the `P_AddActivePlat` free-slot scan whose miss is
/// the fatal `I_Error`, and `P_RemoveActivePlat`) read this query; the
/// `activeplats` array keeps p_plats' `MAXPLATS` const for sizing.
///
/// Removed row (F2-M3 Boom profile): grows on demand (limit-removing
/// ports grow the active-plat table; crispy-doom plats).
pub fn max_plats() -> usize { 30 }

/// Maximum special-line crossings per tic (the spechit array width):
/// the Rust port's 20 slots, read verbatim from
/// p_map/consts.rs `MAXSPECIALCROSS` (vanilla's original 8 lives beside
/// it as `MAXSPECIALCROSS_ORIGINAL`). CHECK sites: the spechit store
/// bound (`p_map/move.rs` `pit_check_line`) and the two drain guards
/// (`p_map/move.rs` `try_move`, `p_enemy/chase.rs` `move_step`) read
/// this query. The `MAXSPECIALCROSS_ORIGINAL` trample trigger beside
/// the store is NOT a removable limit -- it stays verbatim (vanilla
/// workarounds catalog entry 1; the store-bound emulation keeps its
/// exact shape). The `spechit` array keeps the p_map const for sizing.
///
/// Removed row (F2-M3 Boom profile): no fixed cap -- Boom removes the
/// limit by array doubling (`spechit_max` doubles from 8 on overflow;
/// killough, `reference/boom` p_map.c:342). There is no Boom numeric row
/// to copy, which resolves the execution plan's "32?" guess: the plan
/// was written before this check against the reference.
pub fn max_specialcross() -> usize { crate::doom::p_map::MAXSPECIALCROSS }
