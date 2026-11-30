//! `room` – a Rust port of doomgeneric using winit and wgpu.
//!
//! This binary provides the platform back-end for the doomgeneric Doom engine.
//! The engine is compiled from the vendored C source (see `doomgeneric-sys`)
//! and linked into this binary.  The Rust code provides:
//!
//! - A winit window for display and keyboard input.
//! - A wgpu renderer that blits the engine's 640 × 400 frame buffer to the
//!   window each tick.
//! - Implementations of the six `DG_*` C callbacks required by doomgeneric.
//!
//! ## Usage
//!
//! ```text
//! room -- -iwad /path/to/doom1.wad
//! ```
//!
//! Any arguments following `--` are forwarded to the Doom engine as-is.
//! A DOOM WAD file (`doom1.wad`, `doom.wad`, `doom2.wad`, etc.) must be
//! provided.
//!
//! Shell-owned video flags (F1 M3): `-aspect wide|vanilla` and `-fov N`
//! (60..=120, 4:3-equivalent horizontal degrees) are parsed by the shell and
//! applied to the freshly booted engine before the first rendered frame.
//! They stay in the forwarded argv too, where they are inert (the engine
//! never looks them up). Malformed or out-of-range values fall back to the
//! engine defaults — never a panic.
//!
//! `-headless` is a shell-owned test flag: it skips window and GPU creation
//! and leaves `DG_DrawFrame` a no-op, while the engine tick loop still runs.
//! Tests that only need simulation/state output use it to avoid stealing
//! desktop focus; combine it with the engine's `-nodraw` flag.
//!
//! ## Architecture
//!
//! ```text
//!  main()
//!   └─ EventLoop::run_app(&mut App)
//!       ├─ App::resumed()      → create Window + GpuState, store in TLS
//!       ├─ App::window_event() → push key events into TLS queue
//!       └─ App::about_to_wait()
//!               first call  → doomgeneric_Create(argc, argv)
//!               later calls → doomgeneric_Tick()
//!                                ├─ I_StartTic() → I_GetEvent() → DG_GetKey()
//!                                └─ I_FinishUpdate() → DG_DrawFrame()
//! ```
//!
//! The six `DG_*` functions (defined in `platform.rs`) access window and
//! GPU resources through [`thread_local!`] statics, which is safe because
//! everything runs on the main thread.

/// Heap-profiling global allocator, enabled only when the `dhat-heap`
/// Cargo feature is active.  The matching [`dhat::Profiler::new_heap`] handle
/// in [`main`] enables collection for the lifetime of the binary.
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

mod audio_music;
mod gpu;
mod platform;
mod rodio_backend;
mod settings_store;
mod video_control;

use std::ffi::{c_char, c_int, CString};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use room::doom::doomgeneric::dg_res;

use gpu::GpuState;
use platform::keys::to_doom_key;
use platform::{GPU, KEY_QUEUE, QUIT_REQUESTED, WINDOW};
use rodio_backend::RodioBackend;

// ---------------------------------------------------------------------------
// App – the winit ApplicationHandler
// ---------------------------------------------------------------------------

/// Application state threaded through the winit event loop.
struct App {
    /// Command-line arguments to forward to `doomgeneric_Create`.
    ///
    /// Stored as `CString`s to ensure they remain alive for the entire
    /// duration of the programme (the engine saves `myargv` permanently).
    /// The field is never read back; its purpose is to prevent the `CString`
    /// heap allocations from being freed while the C engine is running.
    #[allow(dead_code)]
    args: Vec<CString>,

    /// Raw C-style pointer array derived from `args`, passed to
    /// `doomgeneric_Create` as `argv`.
    argv: Vec<*mut c_char>,

    /// Shell-owned video flags parsed from argv (F1 M3: `-aspect`,
    /// `-fov`); applied to the freshly booted engine before the first
    /// rendered frame.
    video: VideoOverride,

    /// `true` after `doomgeneric_Create` has returned and the first tick
    /// has been executed, so that subsequent `about_to_wait` calls use
    /// `doomgeneric_Tick` instead.
    doom_initialized: bool,

    /// `true` when `-headless` was passed: no window and no GPU are created,
    /// so the engine runs without touching the desktop. The event loop still
    /// drives the same `doomgeneric_Create`/`doomgeneric_frame` sequence.
    headless: bool,
}

/// Manual [`Send`] impl: the raw pointers in `argv` reference `CString` data
/// owned by `args` in the same struct, so moving `App` between threads keeps
/// the pointers valid.  In practice `App` is only used on the main thread.
///
/// # Safety
///
/// The raw pointers in `argv` point into the `CString` data owned by `args`,
/// which lives alongside them and is never freed for the duration of the
/// programme.  Concurrent mutation is impossible because `App` is only ever
/// used on the main thread (the winit event loop does not send it across
/// threads), so the non-`Send` raw pointers are fine.
unsafe impl Send for App {}

// ---------------------------------------------------------------------------
// Shell-owned video flags (F1 M3)
// ---------------------------------------------------------------------------

/// Shell-level video override parsed from argv (`-aspect wide|vanilla`,
/// `-fov N`). A `None` field keeps the engine's default for that knob.
struct VideoOverride
{
    aspect: Option<room::doom::video_cfg::AspectMode>,
    fov: Option<u32>,
}

impl VideoOverride
{
    /// Whether any override was requested at all (worth an apply after boot).
    fn is_present(&self) -> bool { self.aspect.is_some() || self.fov.is_some() }
}

/// Scans argv for the shell-owned video flags. Values are consumed per flag
/// and validated on the spot: a malformed or out-of-range value falls back to
/// the engine default for that knob (the plan's malformed-to-defaults
/// contract), and a trailing flag without a value is ignored cleanly.
fn parse_video_override(args: &[String]) -> VideoOverride
{
    let mut out = VideoOverride
    {
        aspect: None,
        fov: None,
    };
    let mut i = 0;
    while i < args.len()
    {
        match args[i].as_str()
        {
            "-aspect" =>
            {
                if let Some(v) = args.get(i + 1)
                {
                    out.aspect = match v.as_str()
                    {
                        "wide" => Some(room::doom::video_cfg::AspectMode::Wide),
                        "vanilla" => Some(room::doom::video_cfg::AspectMode::VanillaStretch),
                        _ => None,
                    };
                }
                i += 2;
            }
            "-fov" =>
            {
                if let Some(v) = args.get(i + 1)
                {
                    out.fov = v.parse::<u32>().ok().filter(|n| (60..=120).contains(n));
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    out
}

/// Scans argv for the shell-owned `-headless` switch.
fn is_headless(args: &[String]) -> bool
{
    args.iter().any(|a| a == "-headless")
}

/// Constructor and helpers for [`App`].
impl App {
    /// Build an `App` from the OS command-line arguments.
    ///
    /// Arguments are converted to null-terminated C strings, and a parallel
    /// `argv` array of raw pointers is built.
    fn new() -> Self
    {
        let mut args: Vec<String> = std::env::args().collect();

        //* `-config` is shell-owned: consume it before building argv so the
        //* engine never sees it, and back the settings store with the chosen
        //* file (or the portable default beside the executable).
        let config = crate::settings_store::take_config_arg(&mut args)
            .unwrap_or_else(crate::settings_store::FileSettingsStore::default_path);
        room::doom::settings::store::set_store(Box::new(
            crate::settings_store::FileSettingsStore::new(config),
        ));
        room::doom::settings::apply::set_video_control(Box::new(
            crate::video_control::NativeVideoControl,
        ));

        let cstrings: Vec<CString> = args
            .iter()
            .map(|a| CString::new(a.as_str()).expect("argument contained null byte"))
            .collect();

        let mut argv: Vec<*mut c_char> = cstrings
            .iter()
            .map(|s| s.as_ptr() as *mut c_char)
            .collect();
        // The C standard requires `argv[argc]` to be a null pointer.
        argv.push(std::ptr::null_mut());

        Self
        {
            args: cstrings,
            argv,
            video: parse_video_override(&args),
            doom_initialized: false,
            headless: is_headless(&args),
        }
    }

    /// Applies the parsed `-fov`/`-aspect` override to the just-booted engine
    /// (F1 M3), before the first rendered frame. The raster dimensions stay
    /// the engine's boot defaults; only the aspect mode and the FOV are
    /// shell-selectable here. A rejected reconfiguration keeps the defaults
    /// (logged, never fatal).
    fn apply_boot_video_override(&self)
    {
        if !self.video.is_present()
        {
            return;
        }
        let base = room::doom::video_cfg::current();
        let cfg = room::doom::video_cfg::VideoConfig::new(
            base.width,
            base.height,
            self.video.aspect.unwrap_or(base.aspect),
            self.video.fov.unwrap_or(base.fov),
        );
        if let Err(e) = room::doom::video_cfg::apply(cfg)
        {
            log::error!("video config rejected, keeping defaults: {e}");
        }
    }
}

/// Winit event-loop integration: window/GPU bring-up, input forwarding, and
/// the per-iteration game tick.
impl ApplicationHandler for App {
    /// Called when the application becomes active (e.g. on launch or resume).
    ///
    /// Creates the OS window, initialises wgpu, and stores both in the
    /// thread-local platform state so the `DG_*` callbacks can reach them.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.headless
        {
            // No window and no GPU: the engine only needs the clock for its
            // fixed-rate tick loop, and `DG_DrawFrame` returns immediately.
            platform::set_headless();
            platform::init_start_time();
            log::info!("Headless mode: window and GPU skipped");
            return;
        }

        let (boot_w, boot_h) = dg_res();
        log::info!(
            "Creating window ({}×{})",
            boot_w,
            boot_h
        );

        let window_attrs = Window::default_attributes()
            .with_title("room")
            .with_inner_size(LogicalSize::new(
                boot_w as u32,
                boot_h as u32,
            ))
            .with_resizable(false);

        let window = match event_loop.create_window(window_attrs) {
            Ok(w) => std::sync::Arc::new(w),
            Err(e) => {
                log::error!("Failed to create window: {e}");
                event_loop.exit();
                return;
            }
        };

        // Initialise the GPU renderer.
        match GpuState::new(window.clone()) {
            Ok(gpu) => {
                GPU.with_borrow_mut(|g| *g = Some(gpu));
                WINDOW.with_borrow_mut(|w| *w = Some(window));
                platform::init_start_time();
                log::info!("GPU initialised");
            }
            Err(e) => {
                log::error!("Failed to initialise GPU: {e}");
                event_loop.exit();
            }
        }
    }

    /// Called for each windowed event (keyboard, resize, close request, …).
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                log::info!("Close requested – exiting");
                QUIT_REQUESTED.with(|q| q.set(true));
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                GPU.with_borrow_mut(|g| {
                    if let Some(gpu) = g.as_mut() {
                        gpu.resize(new_size);
                    }
                });
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    // Ignore auto-repeat key presses (key held down).
                    if event.repeat {
                        return;
                    }

                    if let Some(doom_key) = to_doom_key(code) {
                        let pressed = event.state == ElementState::Pressed;
                        KEY_QUEUE.with_borrow_mut(|q| q.push_back((pressed, doom_key)));
                    }
                }
            }

            _ => {}
        }
    }

    /// Called when all pending events have been processed.
    ///
    /// This is the main "game loop" hook: on the first call, the Doom engine
    /// is initialised; on subsequent calls, one game tick is executed.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Skip ticking until the GPU is ready. Headless mode has no GPU by
        // design, so it is ready as soon as `resumed` has set the clock.
        let gpu_ready = GPU.with_borrow(|g| g.is_some());
        if !gpu_ready && !self.headless {
            return;
        }

        if QUIT_REQUESTED.with(|q| q.get()) {
            event_loop.exit();
            return;
        }

        if !self.doom_initialized
        {
            // First tick: initialise the engine.
            // SAFETY:
            // - `self.args` is alive for the lifetime of the programme.
            // - `self.argv` contains valid pointers into `self.args`.
            // - The `DG_*` callbacks are exported symbols in this binary.
            let argc = (self.argv.len() - 1) as c_int; // exclude trailing null
            unsafe {
                room::doom::doomgeneric::doomgeneric_Create(argc, self.argv.as_mut_ptr());
            }
            self.doom_initialized = true;
            // F1 M3: the shell-owned `-aspect`/`-fov` flags land on the
            // freshly booted engine before any frame renders.
            self.apply_boot_video_override();
        }
        else
        {
            // F1 M1 frame/pump split: pump 0..4 tics through the engine's own
            // ticker, then present one interpolated frame at the event loop's
            // rate. The clock is the same one DG_GetTicksMs feeds the engine,
            // so the interpolation fraction derives from the engine's own
            // heartbeat (no second time source). `doomgeneric_Tick` (one tic,
            // no interpolation) remains available for tests/compat.
            room::doom::d_main::doomgeneric_frame(platform::now_ms());
        }

        // Request a redraw so winit doesn't throttle to zero FPS while idle.
        WINDOW.with_borrow(|w| {
            if let Some(win) = w.as_ref() {
                win.request_redraw();
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Binary entry point.
///
/// Initialises logging and (optionally) the heap profiler, builds the winit
/// event loop, configures continuous polling so the Doom tick can run as
/// fast as possible, constructs the [`App`], and hands control to winit.  On
/// event-loop failure the process exits with status `1`.
fn main()
{
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();

    // Initialise the logger.  Set `RUST_LOG=debug` for verbose output.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    log::info!("room – doomgeneric Rust port");

    // Install the native audio backend before the event loop (and therefore
    // the engine) starts; `doom::i_sound` builds it when audio is initialised.
    // `-headless` runs are unattended fixed-rate simulation: no audio output
    // exists to serve, and a long unattended playback can outrun the mixer's
    // real-time drain far enough to stall a sound-engine call, so the rodio
    // backend is simply not installed and the engine's designed
    // silence-without-backend path applies.
    let headless_run = std::env::args().any(|a| a == "-headless");
    if !headless_run
    {
        room::audio::set_backend_factory(
            | |
            {
                RodioBackend::new().
                    map(|b| Box::new(b) as Box<dyn room::audio::AudioBackend>).
                    map_err(|e| e.to_string())
            }
        );
    }

    let event_loop = EventLoop::new().expect("failed to create event loop");

    // Poll continuously so we can tick the game as fast as possible.
    event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);

    let mut app = App::new();
    if let Err(e) = event_loop.run_app(&mut app)
    {
        log::error!("Event loop error: {e}");
        std::process::exit(1);
    }
}

// ---------------------------------------------------------------------------
// Tests — the argv video-flag parser (pure; no window/event loop involved)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests
{
    use super::*;

    fn args(list: &[&str]) -> Vec<String>
    {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn video_override_parses_both_flags()
    {
        let o = parse_video_override(&args(&[
            "room",
            "-iwad",
            "doom1.wad",
            "-aspect",
            "wide",
            "-fov",
            "100",
        ]));
        assert_eq!(o.aspect, Some(room::doom::video_cfg::AspectMode::Wide));
        assert_eq!(o.fov, Some(100));
        assert!(o.is_present());
    }

    #[test]
    fn video_override_absent_flags_keep_defaults()
    {
        let o = parse_video_override(&args(&["room", "-iwad", "doom1.wad"]));
        assert_eq!(o.aspect, None);
        assert_eq!(o.fov, None);
        assert!(!o.is_present(), "no override: the boot apply must be skipped");
    }

    #[test]
    fn video_override_malformed_values_fall_back_per_flag()
    {
        let o = parse_video_override(&args(&["-aspect", "square", "-fov", "999", "-iwad", "d.wad"]));
        assert_eq!(o.aspect, None);
        assert_eq!(o.fov, None);
        assert!(!o.is_present());
    }

    #[test]
    fn video_override_fov_range_boundaries()
    {
        assert_eq!(parse_video_override(&args(&["-fov", "60"])).fov, Some(60));
        assert_eq!(parse_video_override(&args(&["-fov", "120"])).fov, Some(120));
        assert_eq!(parse_video_override(&args(&["-fov", "59"])).fov, None);
        assert_eq!(parse_video_override(&args(&["-fov", "121"])).fov, None);
        // Negative and fractional values never parse as u32.
        assert_eq!(parse_video_override(&args(&["-fov", "-90"])).fov, None);
        assert_eq!(parse_video_override(&args(&["-fov", "90.5"])).fov, None);
    }

    #[test]
    fn video_override_aspect_vanilla_is_explicit()
    {
        let o = parse_video_override(&args(&["-aspect", "vanilla"]));
        assert_eq!(
            o.aspect,
            Some(room::doom::video_cfg::AspectMode::VanillaStretch)
        );
        assert!(o.is_present(), "explicit vanilla still goes through apply");
    }

    #[test]
    fn video_override_trailing_flag_without_value_is_ignored()
    {
        let o = parse_video_override(&args(&["room", "-fov"]));
        assert_eq!(o.fov, None);
        assert!(!o.is_present());
        let o = parse_video_override(&args(&["room", "-aspect"]));
        assert_eq!(o.aspect, None);
        assert!(!o.is_present());
    }

    #[test]
    fn video_override_last_flag_wins()
    {
        let o = parse_video_override(&args(&["-fov", "60", "-fov", "110", "-aspect", "wide", "-aspect", "vanilla"]));
        assert_eq!(o.fov, Some(110));
        assert_eq!(
            o.aspect,
            Some(room::doom::video_cfg::AspectMode::VanillaStretch)
        );
    }

    #[test]
    fn headless_flag_is_detected()
    {
        assert!(is_headless(&args(&["room", "-headless", "-iwad", "doom2.wad"])));
        assert!(!is_headless(&args(&["room", "-iwad", "doom2.wad"])));
    }
}
