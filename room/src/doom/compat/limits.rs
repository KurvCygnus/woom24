//! Limit tables: the vanilla rows document today's hardcoded values with
//! their current sites. F2-M2 (limit-removing) turns the sites into
//! callers of these queries and adds the removed rows.

/// Maximum simultaneous visplanes. Site: r_plane/state.rs:35.
pub fn max_visplanes() -> usize { 128 }

/// Maximum openings buffer entries (M2-derived: MAXW * 64). Site:
/// r_plane/state.rs:41.
pub fn max_openings() -> usize { 4096 * 64 }

/// Maximum drawsegs. Sites: r_bsp/state.rs:25 and r_segs/state.rs:58
/// (duplicated pair).
pub fn max_drawsegs() -> usize { 256 }

/// Maximum vissprites. Site: r_things/state.rs:18.
pub fn max_vissprites() -> usize { 128 }

/// Maximum simultaneous platforms. Site: p_plats/state.rs:30.
pub fn max_plats() -> usize { 30 }

/// Maximum special-line crossings per tic (the spechit array width):
/// the Rust port's 20 slots, read verbatim from
/// p_map/consts.rs `MAXSPECIALCROSS` (vanilla's original 8 lives beside
/// it as `MAXSPECIALCROSS_ORIGINAL`).
pub fn max_specialcross() -> usize { crate::doom::p_map::MAXSPECIALCROSS }
