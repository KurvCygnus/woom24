//! Settings module wiring and the global runtime instance.

pub mod apply;
pub mod menu;
pub mod schema;
pub mod store;
pub mod text;
pub mod value;

pub use schema::*;
pub use value::{index_of, index_of_key, Settings, MAX_SETTINGS};

static mut SETTINGS: Option<Settings> = None;

fn global() -> &'static mut Settings {
    // SAFETY: all settings access is confined to the engine's main thread and tests are serial.
    // The raw pointer avoids materialising a reference to the static slot; the returned instance
    // is created on first use and lives for the rest of the process.
    unsafe {
        (*std::ptr::addr_of_mut!(SETTINGS)).get_or_insert_with(Settings::new)
    }
}

fn set_legacy_cvar(name: &str, value: i32) -> bool {
    use crate::doom::m_config::M_SetVariable;

    let mut name_bytes: Vec<std::ffi::c_char> = name
        .bytes()
        .map(|byte| byte as std::ffi::c_char)
        .chain(std::iter::once(0))
        .collect();
    let value_text = value.to_string();
    let mut value_bytes: Vec<std::ffi::c_char> = value_text
        .bytes()
        .map(|byte| byte as std::ffi::c_char)
        .chain(std::iter::once(0))
        .collect();
    M_SetVariable(name_bytes.as_mut_ptr(), value_bytes.as_mut_ptr())
}

fn mirror_legacy_cvars(settings: &Settings) {
    let as_int = |id: SettingId| match settings.get(id) {
        Some(SettingValue::Int(value)) => value,
        Some(SettingValue::Bool(value)) => value as i32,
        _ => 0,
    };

    //* Settings own the canonical values; the m_config statics remain the legacy mirror for
    //* code that reads them between load and apply. An unbound cvar is expected in unit tests
    //* that call load_values before D_BindVariables; apply_all writes the statics directly.
    let _ = set_legacy_cvar("show_messages", as_int(GAMEPLAY_MESSAGES));
    //* The catalog's 0..8 screen-size index maps to engine screenblocks with the same +3
    //* offset apply_gameplay uses, so the full-screen LUT branch stays reachable.
    let _ = set_legacy_cvar("screenblocks", as_int(GAMEPLAY_SCREEN_SIZE) + 3);
    let _ = set_legacy_cvar("detaillevel", as_int(GAMEPLAY_DETAIL));
    let _ = set_legacy_cvar("show_endoom", as_int(GAMEPLAY_SHOW_ENDOOM));
    let _ = set_legacy_cvar("vanilla_savegame_limit", as_int(GAMEPLAY_VANILLA_SAVEGAME_LIMIT));
    let _ = set_legacy_cvar("vanilla_demo_limit", as_int(GAMEPLAY_VANILLA_DEMO_LIMIT));
    let _ = set_legacy_cvar("sfx_volume", as_int(AUDIO_SFX_VOLUME));
    let _ = set_legacy_cvar("music_volume", as_int(AUDIO_MUSIC_VOLUME));
    let _ = set_legacy_cvar("snd_channels", as_int(AUDIO_CHANNELS));
    let _ = set_legacy_cvar("mouse_sensitivity", as_int(CONTROLS_MOUSE_SENSITIVITY));
}

pub fn load_values() -> Result<(), String> {
    let text = match store::load_text()? {
        Some(text) => text,
        None => return Ok(()),
    };
    let mut parsed = Settings::new();
    if let Err(error) = text::parse(&text, &mut parsed) {
        //* Corrupt text is quarantined so a later boot does not replay the same rejection.
        //* I/O errors and absent files are not corruption and never trigger quarantine.
        if let Err(quarantine_error) = store::quarantine_text() {
            eprintln!("settings: could not quarantine corrupt config: {quarantine_error}");
        }
        return Err(error);
    }
    mirror_legacy_cvars(&parsed);
    *global() = parsed;
    Ok(())
}

pub fn save() -> Result<(), String> {
    let text = text::serialize(global());
    store::save_text(&text)
}

pub fn apply_all() -> Result<(), String> {
    global().apply_all()
}

pub fn get(id: SettingId) -> Option<SettingValue> {
    global().get(id)
}

pub fn adjust(id: SettingId, direction: i32) -> Result<(), String> {
    global().adjust(id, direction)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Once;

    use super::*;
    use crate::doom::settings::apply::{clear_video_control, set_video_control, VideoControl};
    use crate::doom::settings::store::SettingsStore;
    use crate::doom::video_cfg::{AspectMode, VideoConfig};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    #[derive(Default)]
    struct TestStore {
        text: RefCell<Option<String>>,
        load_error: Cell<bool>,
        quarantines: RefCell<u32>,
    }

    impl SettingsStore for Rc<TestStore> {
        fn load(&self) -> Result<Option<String>, String> {
            if self.load_error.get() {
                return Err("disk unreadable".to_string());
            }
            Ok(self.text.borrow().clone())
        }

        fn save(&self, text: &str) -> Result<(), String> {
            *self.text.borrow_mut() = Some(text.to_string());
            Ok(())
        }

        fn is_persistent(&self) -> bool {
            false
        }

        fn quarantine_corrupt(&self) -> Result<(), String> {
            *self.quarantines.borrow_mut() += 1;
            Ok(())
        }
    }

    #[derive(Default)]
    struct BootRecorder {
        configs: RefCell<Vec<VideoConfig>>,
    }

    impl VideoControl for BootRecorder {
        fn apply(&self, cfg: VideoConfig) -> Result<(), String> {
            self.configs.borrow_mut().push(cfg);
            Ok(())
        }
    }

    impl VideoControl for Rc<BootRecorder> {
        fn apply(&self, cfg: VideoConfig) -> Result<(), String> {
            BootRecorder::apply(self, cfg)
        }
    }

    fn arm_zone() {
        static ZONE: Once = Once::new();
        ZONE.call_once(|| unsafe { crate::doom::z_zone::Z_Init() });
    }

    fn reset_global() {
        // SAFETY: the slot is a plain Option and no settings reference escapes a call.
        unsafe { *std::ptr::addr_of_mut!(SETTINGS) = None };
    }

    #[test]
    fn module_wrappers_save_and_load_round_trip() {
        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
        adjust(VIDEO_FOV, 5).unwrap();
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(115)));
        save().unwrap();
        adjust(VIDEO_FOV, -5).unwrap();
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(90)));
        load_values().unwrap();
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(115)));

        //* Restore defaults and a clean store for any later test in this binary.
        adjust(VIDEO_FOV, -5).unwrap();
        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
    }

    #[test]
    fn load_values_quarantines_only_parse_rejections() {
        let _g = ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        reset_global();
        let store = Rc::new(TestStore::default());
        store::set_store(Box::new(Rc::clone(&store)));

        store.load_error.set(true);
        assert!(load_values().is_err());
        assert_eq!(*store.quarantines.borrow(), 0);

        store.load_error.set(false);
        assert!(load_values().is_ok());
        assert_eq!(*store.quarantines.borrow(), 0);

        store.text.replace(Some("version=999\n".to_string()));
        assert!(load_values().is_err());
        assert_eq!(*store.quarantines.borrow(), 1);
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(90)));

        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
    }

    #[test]
    fn load_values_mirrors_persisted_values_into_legacy_cvars() {
        let _g = ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::doom::m_config::M_BindVariable;

        let bind = |name: *const std::ffi::c_char, location: *mut std::ffi::c_int| {
            M_BindVariable(name.cast_mut(), location.cast());
        };
        bind(c"show_messages".as_ptr(), std::ptr::addr_of_mut!(crate::doom::m_menu::showMessages));
            bind(c"screenblocks".as_ptr(), std::ptr::addr_of_mut!(crate::doom::m_menu::screenblocks));
            bind(c"detaillevel".as_ptr(), std::ptr::addr_of_mut!(crate::doom::m_menu::detailLevel));
            bind(c"show_endoom".as_ptr(), std::ptr::addr_of_mut!(crate::doom::d_main::show_endoom));
            bind(
                c"vanilla_savegame_limit".as_ptr(),
                std::ptr::addr_of_mut!(crate::doom::g_game::vanilla_savegame_limit),
            );
            bind(
                c"vanilla_demo_limit".as_ptr(),
                std::ptr::addr_of_mut!(crate::doom::g_game::vanilla_demo_limit),
            );
            bind(c"sfx_volume".as_ptr(), std::ptr::addr_of_mut!(crate::doom::s_sound::sfxVolume));
            bind(c"music_volume".as_ptr(), std::ptr::addr_of_mut!(crate::doom::s_sound::musicVolume));
            bind(c"snd_channels".as_ptr(), std::ptr::addr_of_mut!(crate::doom::s_sound::snd_channels));
            bind(
                c"mouse_sensitivity".as_ptr(),
                std::ptr::addr_of_mut!(crate::doom::m_menu::mouseSensitivity),
            );

        let old = unsafe {
            (
                crate::doom::m_menu::showMessages,
                crate::doom::m_menu::screenblocks,
                crate::doom::m_menu::detailLevel,
                crate::doom::d_main::show_endoom,
                crate::doom::g_game::vanilla_savegame_limit,
                crate::doom::g_game::vanilla_demo_limit,
                crate::doom::s_sound::sfxVolume,
                crate::doom::s_sound::musicVolume,
                crate::doom::s_sound::snd_channels,
                crate::doom::m_menu::mouseSensitivity,
            )
        };

        store::set_store(Box::new(store::MemorySettingsStore::new()));
        store::save_text(concat!(
            "version=1\n",
            "gameplay.messages=0\n",
            "gameplay.screen_size=5\n",
            "gameplay.detail=1\n",
            "gameplay.show_endoom=0\n",
            "gameplay.vanilla_savegame_limit=0\n",
            "gameplay.vanilla_demo_limit=0\n",
            "audio.sfx_volume=15\n",
            "audio.music_volume=0\n",
            "audio.channels=4\n",
            "controls.mouse_sensitivity=9\n",
        ))
        .unwrap();
        load_values().unwrap();

        unsafe {
            let mirrored = (
                *std::ptr::addr_of!(crate::doom::m_menu::showMessages),
                *std::ptr::addr_of!(crate::doom::m_menu::screenblocks),
                *std::ptr::addr_of!(crate::doom::m_menu::detailLevel),
                *std::ptr::addr_of!(crate::doom::d_main::show_endoom),
                *std::ptr::addr_of!(crate::doom::g_game::vanilla_savegame_limit),
                *std::ptr::addr_of!(crate::doom::g_game::vanilla_demo_limit),
                *std::ptr::addr_of!(crate::doom::s_sound::sfxVolume),
                *std::ptr::addr_of!(crate::doom::s_sound::musicVolume),
                *std::ptr::addr_of!(crate::doom::s_sound::snd_channels),
                *std::ptr::addr_of!(crate::doom::m_menu::mouseSensitivity),
            );
            assert_eq!(mirrored, (0, 8, 1, 0, 0, 0, 15, 0, 4, 9));

            crate::doom::m_menu::showMessages = old.0;
            crate::doom::m_menu::screenblocks = old.1;
            crate::doom::m_menu::detailLevel = old.2;
            crate::doom::d_main::show_endoom = old.3;
            crate::doom::g_game::vanilla_savegame_limit = old.4;
            crate::doom::g_game::vanilla_demo_limit = old.5;
            crate::doom::s_sound::sfxVolume = old.6;
            crate::doom::s_sound::musicVolume = old.7;
            crate::doom::s_sound::snd_channels = old.8;
            crate::doom::m_menu::mouseSensitivity = old.9;
        }
        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
    }

    #[test]
    fn apply_all_applies_defaults_when_no_config_was_loaded() {
        let _g = ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        arm_zone();
        clear_video_control();
        reset_global();

        let old_video = crate::doom::video_cfg::current();
        let old_gamma = unsafe { crate::doom::i_video::usegamma };
        let old = unsafe {
            (
                crate::doom::m_menu::showMessages,
                crate::doom::m_menu::screenblocks,
                crate::doom::m_menu::detailLevel,
                crate::doom::d_main::show_endoom,
                crate::doom::g_game::vanilla_savegame_limit,
                crate::doom::g_game::vanilla_demo_limit,
                crate::doom::s_sound::sfxVolume,
                crate::doom::s_sound::musicVolume,
                crate::doom::s_sound::snd_channels,
                crate::doom::m_menu::mouseSensitivity,
                crate::doom::r_main::setsizeneeded,
                crate::doom::r_main::setblocks,
                crate::doom::r_main::setdetail,
            )
        };

        store::set_store(Box::new(store::MemorySettingsStore::new()));
        load_values().unwrap();

        let recorder = Rc::new(BootRecorder::default());
        set_video_control(Box::new(Rc::clone(&recorder)));
        apply_all().unwrap();
        //* Every VIDEO descriptor calls apply_video, so the recorder sees the same
        //* default video config once per descriptor even though nothing was loaded.
        let expected = VideoConfig::new(320, 200, AspectMode::VanillaStretch, 90);
        {
            let configs = recorder.configs.borrow();
            assert!(!configs.is_empty(), "apply_all must reach the shell video control");
            assert!(configs.iter().all(|cfg| *cfg == expected));
        }
        assert_eq!(
            unsafe { *std::ptr::addr_of!(crate::doom::m_menu::screenblocks) },
            10
        );

        //* A second boot reads the saved defaults back; screen_size=7 must still map to 10.
        save().unwrap();
        load_values().unwrap();
        apply_all().unwrap();
        assert_eq!(
            unsafe { *std::ptr::addr_of!(crate::doom::m_menu::screenblocks) },
            10
        );
        {
            let configs = recorder.configs.borrow();
            assert!(configs.iter().all(|cfg| *cfg == expected));
        }

        clear_video_control();
        crate::doom::video_cfg::apply(old_video).unwrap();
        unsafe {
            crate::doom::i_video::usegamma = old_gamma;
            crate::doom::m_menu::showMessages = old.0;
            crate::doom::m_menu::screenblocks = old.1;
            crate::doom::m_menu::detailLevel = old.2;
            crate::doom::d_main::show_endoom = old.3;
            crate::doom::g_game::vanilla_savegame_limit = old.4;
            crate::doom::g_game::vanilla_demo_limit = old.5;
            crate::doom::s_sound::sfxVolume = old.6;
            crate::doom::s_sound::musicVolume = old.7;
            crate::doom::s_sound::snd_channels = old.8;
            crate::doom::m_menu::mouseSensitivity = old.9;
            crate::doom::r_main::setsizeneeded = old.10;
            crate::doom::r_main::setblocks = old.11;
            crate::doom::r_main::setdetail = old.12;
        }
        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
    }

    #[test]
    fn boot_order_loads_values_before_apply_all() {
        let _g = ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        arm_zone();
        clear_video_control();
        reset_global();

        let old_video = crate::doom::video_cfg::current();
        let old_gamma = unsafe { crate::doom::i_video::usegamma };
        let old = unsafe {
            (
                crate::doom::m_menu::showMessages,
                crate::doom::m_menu::screenblocks,
                crate::doom::m_menu::detailLevel,
                crate::doom::d_main::show_endoom,
                crate::doom::g_game::vanilla_savegame_limit,
                crate::doom::g_game::vanilla_demo_limit,
                crate::doom::s_sound::sfxVolume,
                crate::doom::s_sound::musicVolume,
                crate::doom::s_sound::snd_channels,
                crate::doom::m_menu::mouseSensitivity,
                crate::doom::r_main::setsizeneeded,
                crate::doom::r_main::setblocks,
                crate::doom::r_main::setdetail,
            )
        };

        store::set_store(Box::new(store::MemorySettingsStore::new()));
        store::save_text("version=1\nvideo.fov=115\n").unwrap();
        load_values().unwrap();
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(115)));

        let recorder = Rc::new(BootRecorder::default());
        set_video_control(Box::new(Rc::clone(&recorder)));
        apply_all().unwrap();
        assert_eq!(
            recorder.configs.borrow().last(),
            Some(&VideoConfig::new(320, 200, AspectMode::VanillaStretch, 115))
        );

        clear_video_control();
        crate::doom::video_cfg::apply(old_video).unwrap();
        unsafe {
            crate::doom::i_video::usegamma = old_gamma;
            crate::doom::m_menu::showMessages = old.0;
            crate::doom::m_menu::screenblocks = old.1;
            crate::doom::m_menu::detailLevel = old.2;
            crate::doom::d_main::show_endoom = old.3;
            crate::doom::g_game::vanilla_savegame_limit = old.4;
            crate::doom::g_game::vanilla_demo_limit = old.5;
            crate::doom::s_sound::sfxVolume = old.6;
            crate::doom::s_sound::musicVolume = old.7;
            crate::doom::s_sound::snd_channels = old.8;
            crate::doom::m_menu::mouseSensitivity = old.9;
            crate::doom::r_main::setsizeneeded = old.10;
            crate::doom::r_main::setblocks = old.11;
            crate::doom::r_main::setdetail = old.12;
        }
        reset_global();
        store::set_store(Box::new(store::MemorySettingsStore::new()));
    }
}
