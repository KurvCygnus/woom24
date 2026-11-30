//! Shell-side video control for the settings framework.
//!
//! The core commits the raster configuration first, then calls this hook so
//! the native window and GPU surface can follow the committed geometry. With
//! no window (headless) both closures are no-ops.

use room::doom::settings::apply::VideoControl;
use room::doom::video_cfg::{self, VideoConfig};
use winit::dpi::PhysicalSize;

/// Resizes the native presentation surface to the committed raster.
pub struct NativeVideoControl;

impl VideoControl for NativeVideoControl
{
    fn apply(&self, cfg: VideoConfig) -> Result<(), String>
    {
        let scale = video_cfg::present_scale(cfg.width, cfg.height);
        let size = PhysicalSize::new(cfg.width * scale, cfg.height * scale);

        crate::platform::WINDOW.with_borrow(|window| {
            if let Some(window) = window
            {
                let _ = window.request_inner_size(size);
            }
        });
        crate::platform::GPU.with_borrow_mut(|gpu| {
            if let Some(gpu) = gpu
            {
                gpu.resize(size);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use room::doom::video_cfg::AspectMode;

    #[test]
    fn apply_without_window_or_gpu_is_noop()
    {
        let control = NativeVideoControl;
        let cfg = VideoConfig::new(320, 200, AspectMode::VanillaStretch, 90);
        assert!(control.apply(cfg).is_ok());
    }
}
