//! The demo format layer (F2-M1): codec selection and playback detection
//! policy. Filled by Task 2.

/// The demo byte format a recording writes / a playback parses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DemoFormat
{
    /// Vanilla: 4 bytes per tic.
    Vanilla,
    /// Longtics ("v1.91", cph's hack): 5 bytes per tic, 16-bit turn.
    Longtics,
}
