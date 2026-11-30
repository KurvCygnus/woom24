//! Applies settings values to engine globals and the shell video surface.

use std::ffi::c_int;

use super::schema::{
    ResolutionPreset, SettingId, SettingValue, AUDIO_CHANNELS, AUDIO_MUSIC_VOLUME,
    AUDIO_SFX_VOLUME, CONTROLS_MOUSE_SENSITIVITY, GAMEPLAY_DETAIL, GAMEPLAY_MESSAGES,
    GAMEPLAY_SCREEN_SIZE, GAMEPLAY_SHOW_ENDOOM, GAMEPLAY_VANILLA_DEMO_LIMIT,
    GAMEPLAY_VANILLA_SAVEGAME_LIMIT, VIDEO_ASPECT, VIDEO_FOV, VIDEO_GAMMA, VIDEO_RESOLUTION,
};
use super::value::Settings;
use crate::doom::s_sound::{S_SetMusicVolume, S_SetSfxVolume};
use crate::doom::video_cfg::{self, AspectMode, VideoConfig};

/// Shell-side hook for resizing its present surface after the core commits a
/// raster. The core applies the raster first so the shell can read the
/// committed geometry through `video_cfg::present_scale()`.
pub trait VideoControl {
    fn apply(&self, cfg: VideoConfig) -> Result<(), String>;
}

static mut VIDEO_CONTROL: Option<Box<dyn VideoControl>> = None;

/// Register the shell's video control. Called once at shell boot.
pub fn set_video_control(control: Box<dyn VideoControl>) {
    // SAFETY: registration happens on the engine's main thread before the
    // first frame; no reference to the registry escapes this call.
    unsafe { VIDEO_CONTROL = Some(control) };
}

/// Whether a shell control is registered.
pub fn video_control_set() -> bool {
    // SAFETY: raw-pointer access avoids materialising a reference to the
    // static slot; all access stays on the main thread with serial tests.
    unsafe { (*std::ptr::addr_of!(VIDEO_CONTROL)).is_some() }
}

/// Drop the registered control. Used by tests and by shell teardown.
pub fn clear_video_control() {
    // SAFETY: teardown runs on the main thread with no apply call in flight.
    unsafe { VIDEO_CONTROL = None };
}

fn as_int(settings: &Settings, id: SettingId) -> Result<i32, String> {
    match settings.get(id) {
        Some(SettingValue::Int(value)) => Ok(value),
        _ => Err(format!("setting {} must be an integer", id.0)),
    }
}

fn as_resolution(settings: &Settings, id: SettingId) -> Result<ResolutionPreset, String> {
    match settings.get(id) {
        Some(SettingValue::Resolution(value)) => Ok(value),
        _ => Err(format!("setting {} must be a resolution", id.0)),
    }
}

fn as_bool(settings: &Settings, id: SettingId) -> Result<bool, String> {
    match settings.get(id) {
        Some(SettingValue::Bool(value)) => Ok(value),
        _ => Err(format!("setting {} must be a boolean", id.0)),
    }
}

fn refresh_palette() {
    //* The spec's `I_SetPalette(0)` means palette INDEX 0 (the first 768 bytes
    //* of PLAYPAL), not a null pointer. A tolerant lump lookup keeps a settings
    //* apply before WAD load safe: no palette refresh is possible then.
    let lump = crate::doom::w_wad::W_CheckNumForName(c"PLAYPAL".as_ptr());
    if lump < 0 {
        return;
    }
    // SAFETY: W_CacheLumpNum returns a pointer to the cached PLAYPAL lump,
    // which holds at least 768 readable bytes for I_SetPalette.
    unsafe {
        let palette = crate::doom::w_wad::W_CacheLumpNum(lump, 0) as *mut u8;
        crate::doom::i_video::I_SetPalette(palette);
    }
}

pub fn apply_video(settings: &Settings) -> Result<(), String> {
    let resolution = as_resolution(settings, VIDEO_RESOLUTION)?;
    let aspect = if as_int(settings, VIDEO_ASPECT)? == 0 {
        AspectMode::VanillaStretch
    } else {
        AspectMode::Wide
    };
    let fov = as_int(settings, VIDEO_FOV)? as u32;
    let gamma = as_int(settings, VIDEO_GAMMA)?.clamp(0, 4);
    let cfg = VideoConfig::new(resolution.width, resolution.height, aspect, fov);

    let old = video_cfg::current();
    let old_gamma = unsafe { crate::doom::i_video::usegamma };
    //* The core raster commits first: the shell control reads the committed
    //* geometry through video_cfg::present_scale() when it resizes its surface.
    video_cfg::apply(cfg)?;

    // SAFETY: raw-pointer access avoids materialising a shared reference to
    // the static slot; the registry is touched only on the engine main thread.
    let control = unsafe { (*std::ptr::addr_of!(VIDEO_CONTROL)).as_ref() };
    if let Some(control) = control {
        if let Err(error) = control.apply(cfg) {
            let rollback = video_cfg::apply(old);
            unsafe { crate::doom::i_video::usegamma = old_gamma };
            return match rollback {
                Ok(()) => Err(error),
                Err(rollback_error) => {
                    Err(format!("{error}; video rollback failed: {rollback_error}"))
                }
            };
        }
    }

    //* A reload is only needed when gamma actually changes. Re-applying the
    //* defaults at boot must leave the WAD-loaded palette untouched, or the
    //* first frame diverges from the vanilla palette goldens.
    if old_gamma != gamma
    {
        unsafe { crate::doom::i_video::usegamma = gamma };
        refresh_palette();
    }
    Ok(())
}

pub fn apply_gameplay(settings: &Settings) -> Result<(), String> {
    let messages = as_bool(settings, GAMEPLAY_MESSAGES)? as c_int;
    let screen_size = as_int(settings, GAMEPLAY_SCREEN_SIZE)?;
    let detail = as_int(settings, GAMEPLAY_DETAIL)?;
    let show_endoom = as_bool(settings, GAMEPLAY_SHOW_ENDOOM)? as c_int;
    let savegame_limit = as_bool(settings, GAMEPLAY_VANILLA_SAVEGAME_LIMIT)? as c_int;
    let demo_limit = as_bool(settings, GAMEPLAY_VANILLA_DEMO_LIMIT)? as c_int;

    //* The catalog's 0..8 screen-size index follows the menu's own mapping to
    //* screenblocks (size_display adds 3), so the engine's full-screen LUT
    //* branch is reachable at index 8.
    let blocks = screen_size + 3;
    unsafe {
        crate::doom::m_menu::showMessages = messages;
        crate::doom::m_menu::screenblocks = blocks;
        crate::doom::m_menu::detailLevel = detail;
        crate::doom::d_main::show_endoom = show_endoom;
        crate::doom::g_game::vanilla_savegame_limit = savegame_limit;
        crate::doom::g_game::vanilla_demo_limit = demo_limit;
        crate::doom::r_main::R_SetViewSize(blocks, detail);
    }
    Ok(())
}

pub fn apply_audio(settings: &Settings) -> Result<(), String> {
    let sfx = as_int(settings, AUDIO_SFX_VOLUME)?;
    let music = as_int(settings, AUDIO_MUSIC_VOLUME)?;
    //* The audio backend owns 1..=8 channels; guard the legacy int against a
    //* value outside that range reaching a backend that indexes a fixed array.
    let channels = as_int(settings, AUDIO_CHANNELS)?.clamp(1, 8);
    unsafe {
        crate::doom::s_sound::sfxVolume = sfx;
        crate::doom::s_sound::musicVolume = music;
        crate::doom::s_sound::snd_channels = channels;
    }
    //* Slider statics alone are config state; playback reads the scaled backend
    //* volumes, which the legacy menu synchronises through these same calls.
    S_SetSfxVolume(sfx * 8);
    S_SetMusicVolume(music * 8);
    Ok(())
}

pub fn apply_controls(settings: &Settings) -> Result<(), String> {
    unsafe { crate::doom::m_menu::mouseSensitivity = as_int(settings, CONTROLS_MOUSE_SENSITIVITY)? };
    Ok(())
}

#[cfg(test)]
mod tests
{
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Once;

    use super::*;
    use crate::doom::settings::schema::{
        AUDIO_CHANNELS, AUDIO_MUSIC_VOLUME, AUDIO_SFX_VOLUME, CONTROLS_MOUSE_SENSITIVITY,
        GAMEPLAY_DETAIL, GAMEPLAY_MESSAGES, GAMEPLAY_SCREEN_SIZE, GAMEPLAY_SHOW_ENDOOM,
        GAMEPLAY_VANILLA_DEMO_LIMIT, GAMEPLAY_VANILLA_SAVEGAME_LIMIT, ResolutionPreset,
        SettingValue, VIDEO_ASPECT, VIDEO_FOV, VIDEO_GAMMA, VIDEO_RESOLUTION,
    };
    use crate::doom::video_cfg::{AspectMode, VideoConfig};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
    use crate::types::Boolean;

    #[derive(Default)]
    struct RecordingControl
    {
        configs: RefCell<Vec<VideoConfig>>,
    }

    impl VideoControl for RecordingControl
    {
        fn apply(&self, cfg: VideoConfig) -> Result<(), String>
        {
            self.configs.borrow_mut().push(cfg);
            Ok(())
        }
    }

    impl VideoControl for Rc<RecordingControl>
    {
        fn apply(&self, cfg: VideoConfig) -> Result<(), String>
        {
            RecordingControl::apply(self, cfg)
        }
    }

    struct FailingControl;

    impl VideoControl for FailingControl
    {
        fn apply(&self, _cfg: VideoConfig) -> Result<(), String>
        {
            Err("shell video control failed".to_string())
        }
    }

    fn arm_zone()
    {
        static ZONE: Once = Once::new();
        ZONE.call_once(|| unsafe { crate::doom::z_zone::Z_Init() });
    }

    #[test]
    fn apply_video_commits_core_config_and_gamma()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        arm_zone();
        clear_video_control();

        let before = crate::doom::video_cfg::current();
        let old_gamma = unsafe { crate::doom::i_video::usegamma };

        let mut s = Settings::new();
        s.set_without_apply(
            VIDEO_RESOLUTION,
            SettingValue::Resolution(ResolutionPreset {
                width: 640,
                height: 400,
            }),
        )
        .unwrap();
        s.set_without_apply(VIDEO_ASPECT, SettingValue::Int(1)).unwrap();
        s.set_without_apply(VIDEO_FOV, SettingValue::Int(100)).unwrap();
        s.set_without_apply(VIDEO_GAMMA, SettingValue::Int(2)).unwrap();

        apply_video(&s).unwrap();

        assert_eq!(
            crate::doom::video_cfg::current(),
            VideoConfig::new(640, 400, AspectMode::Wide, 100)
        );
        assert_eq!(unsafe { crate::doom::i_video::usegamma }, 2);

        //* Leave the process-lifetime engine statics at their pre-test values.
        unsafe { crate::doom::i_video::usegamma = old_gamma };
        crate::doom::video_cfg::apply(before).unwrap();
        clear_video_control();
    }

    #[test]
    fn apply_video_calls_shell_control_after_committing_core_raster()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        arm_zone();
        clear_video_control();

        let before = crate::doom::video_cfg::current();
        let recorder = Rc::new(RecordingControl::default());
        set_video_control(Box::new(Rc::clone(&recorder)));
        assert!(video_control_set());

        let mut s = Settings::new();
        s.set(
            VIDEO_RESOLUTION,
            SettingValue::Resolution(ResolutionPreset {
                width: 640,
                height: 400,
            }),
        )
        .unwrap();

        let committed = VideoConfig::new(640, 400, AspectMode::VanillaStretch, 90);
        assert_eq!(crate::doom::video_cfg::current(), committed);
        assert_eq!(*recorder.configs.borrow(), vec![committed]);
        //* The control sees the committed raster: 640x400 presents pass-through.
        assert_eq!(
            crate::doom::video_cfg::present_scale(
                crate::doom::video_cfg::screen_width() as u32,
                crate::doom::video_cfg::screen_height() as u32
            ),
            1
        );

        clear_video_control();
        assert!(!video_control_set());
        crate::doom::video_cfg::apply(before).unwrap();
    }

    #[test]
    fn apply_video_rolls_back_on_control_failure()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        arm_zone();
        clear_video_control();

        let before = crate::doom::video_cfg::current();
        let old_gamma = unsafe { crate::doom::i_video::usegamma };
        set_video_control(Box::new(FailingControl));

        let mut s = Settings::new();
        s.set_without_apply(VIDEO_GAMMA, SettingValue::Int(2))
            .unwrap();
        let error = s
            .set(
                VIDEO_RESOLUTION,
                SettingValue::Resolution(ResolutionPreset {
                    width: 640,
                    height: 400,
                }),
            )
            .unwrap_err();
        assert!(error.contains("shell video control failed"));
        assert_eq!(crate::doom::video_cfg::current(), before);
        assert_eq!(unsafe { crate::doom::i_video::usegamma }, old_gamma);
        assert_eq!(
            s.get(VIDEO_RESOLUTION),
            Some(SettingValue::Resolution(ResolutionPreset {
                width: 320,
                height: 200,
            }))
        );

        clear_video_control();
    }

    #[test]
    fn apply_gameplay_maps_catalog_to_legacy_globals()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = unsafe {
            (
                crate::doom::m_menu::showMessages,
                crate::doom::m_menu::screenblocks,
                crate::doom::m_menu::detailLevel,
                crate::doom::d_main::show_endoom,
                crate::doom::g_game::vanilla_savegame_limit,
                crate::doom::g_game::vanilla_demo_limit,
                crate::doom::r_main::setsizeneeded,
                crate::doom::r_main::setblocks,
                crate::doom::r_main::setdetail,
            )
        };

        let mut s = Settings::new();
        s.set_without_apply(GAMEPLAY_MESSAGES, SettingValue::Bool(false))
            .unwrap();
        s.set_without_apply(GAMEPLAY_SCREEN_SIZE, SettingValue::Int(5))
            .unwrap();
        s.set_without_apply(GAMEPLAY_DETAIL, SettingValue::Int(1))
            .unwrap();
        s.set_without_apply(GAMEPLAY_SHOW_ENDOOM, SettingValue::Bool(false))
            .unwrap();
        s.set_without_apply(GAMEPLAY_VANILLA_SAVEGAME_LIMIT, SettingValue::Bool(false))
            .unwrap();
        s.set_without_apply(GAMEPLAY_VANILLA_DEMO_LIMIT, SettingValue::Bool(false))
            .unwrap();

        apply_gameplay(&s).unwrap();

        unsafe {
            assert_eq!(crate::doom::m_menu::showMessages, 0);
            assert_eq!(crate::doom::m_menu::screenblocks, 8);
            assert_eq!(crate::doom::m_menu::detailLevel, 1);
            assert_eq!(crate::doom::d_main::show_endoom, 0);
            assert_eq!(crate::doom::g_game::vanilla_savegame_limit, 0);
            assert_eq!(crate::doom::g_game::vanilla_demo_limit, 0);
            assert_eq!(crate::doom::r_main::setblocks, 8);
            assert_eq!(crate::doom::r_main::setdetail, 1);
            assert!(matches!(crate::doom::r_main::setsizeneeded, Boolean::TRUE));

            crate::doom::m_menu::showMessages = old.0;
            crate::doom::m_menu::screenblocks = old.1;
            crate::doom::m_menu::detailLevel = old.2;
            crate::doom::d_main::show_endoom = old.3;
            crate::doom::g_game::vanilla_savegame_limit = old.4;
            crate::doom::g_game::vanilla_demo_limit = old.5;
            crate::doom::r_main::setsizeneeded = old.6;
            crate::doom::r_main::setblocks = old.7;
            crate::doom::r_main::setdetail = old.8;
        }
    }

    #[test]
    fn apply_audio_and_controls_maps_legacy_globals()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = unsafe {
            (
                crate::doom::s_sound::sfxVolume,
                crate::doom::s_sound::musicVolume,
                crate::doom::s_sound::snd_channels,
                crate::doom::m_menu::mouseSensitivity,
                std::ptr::addr_of!(crate::doom::s_sound::snd_SfxVolume).read(),
            )
        };

        let mut s = Settings::new();
        s.set_without_apply(AUDIO_SFX_VOLUME, SettingValue::Int(15))
            .unwrap();
        s.set_without_apply(AUDIO_MUSIC_VOLUME, SettingValue::Int(0))
            .unwrap();
        s.set_without_apply(AUDIO_CHANNELS, SettingValue::Int(8))
            .unwrap();
        s.set_without_apply(CONTROLS_MOUSE_SENSITIVITY, SettingValue::Int(9))
            .unwrap();

        apply_audio(&s).unwrap();
        apply_controls(&s).unwrap();

        unsafe {
            assert_eq!(crate::doom::s_sound::sfxVolume, 15);
            assert_eq!(crate::doom::s_sound::musicVolume, 0);
            assert_eq!(crate::doom::s_sound::snd_channels, 8);
            assert_eq!(crate::doom::m_menu::mouseSensitivity, 9);
            //* The SFX slider must reach the backend static playback actually reads.
            assert_eq!(std::ptr::addr_of!(crate::doom::s_sound::snd_SfxVolume).read(), 120);

            crate::doom::s_sound::sfxVolume = old.0;
            crate::doom::s_sound::musicVolume = old.1;
            crate::doom::s_sound::snd_channels = old.2;
            crate::doom::m_menu::mouseSensitivity = old.3;
            crate::doom::s_sound::snd_SfxVolume = old.4;
        }
    }
}
