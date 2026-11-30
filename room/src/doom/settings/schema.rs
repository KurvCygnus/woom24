//! Compile-time settings schema: one declarative source for every setting.

use super::apply::{apply_audio, apply_controls, apply_gameplay, apply_video};
use super::value::Settings;

pub type SettingPageId = usize;
pub type ApplyFn = fn(&Settings) -> Result<(), String>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SettingId(pub &'static str);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingValue {
    Bool(bool),
    Int(i32),
    Resolution(ResolutionPreset),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResolutionPreset {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EnumVariant {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub enum SettingKind {
    Bool,
    IntRange { min: i32, max: i32, step: i32 },
    Enum { variants: &'static [EnumVariant] },
    Resolution { presets: &'static [ResolutionPreset] },
}

#[derive(Clone, Copy)]
pub struct SettingDescriptor {
    pub id: SettingId,
    pub page: SettingPageId,
    pub label: &'static str,
    pub kind: SettingKind,
    pub default: SettingValue,
    pub persist: bool,
    pub sim_affecting: bool,
    pub apply: ApplyFn,
}

#[derive(Clone, Copy)]
pub struct SettingPage {
    pub id: SettingPageId,
    pub label: &'static str,
    pub descriptors: &'static [SettingDescriptor],
}

macro_rules! settings_schema {
    (@kind Bool) => { SettingKind::Bool };
    (@kind IntRange, min = $min:expr, max = $max:expr, step = $step:expr) => {
        SettingKind::IntRange { min: $min, max: $max, step: $step }
    };
    (@kind Enum, variants = $variants:expr) => {
        SettingKind::Enum { variants: $variants }
    };
    (@kind Resolution, presets = $presets:expr) => {
        SettingKind::Resolution { presets: $presets }
    };
    (version = $version:literal; $(
        page $page:ident, $page_label:literal, $page_index:tt {
            $(
                $id:ident : $kind:ident {
                    key = $key:literal,
                    label = $label:literal,
                    default = $default:expr,
                    $(min = $min:expr, max = $max:expr, step = $step:expr,)?
                    $(variants = $variants:expr,)?
                    $(presets = $presets:expr,)?
                    apply = $apply:path,
                };
            )*
        }
    )*) => {
        pub const SETTINGS_VERSION: u32 = $version;
        pub const PAGE_COUNT: usize = 0 $(+ { let _ = stringify!($page); 1 })*;
        //* Nested repetition keeps the flat count derived from the same catalog, so adding a
        //* setting to a page cannot desynchronise SETTINGS_COUNT from SETTINGS_PAGES.
        pub const SETTINGS_COUNT: usize = 0 $(+ {
            let _ = stringify!($page);
            0 $(+ { let _ = stringify!($id); 1 })*
        })*;
        $(
            $(
                pub const $id: SettingId = SettingId($key);
            )*
        )*
        pub static SETTINGS_PAGES: &[SettingPage] = &[
            $(
                SettingPage {
                    id: $page_index,
                    label: $page_label,
                    descriptors: &[
                        $(
                            SettingDescriptor {
                                id: $id,
                                page: $page_index,
                                label: $label,
                                kind: settings_schema!(@kind $kind $(, min = $min, max = $max, step = $step)? $(, variants = $variants)? $(, presets = $presets)?),
                                default: $default,
                                persist: true,
                                sim_affecting: false,
                                apply: $apply,
                            },
                        )*
                    ],
                },
            )*
        ];
    };
}

pub static RESOLUTION_PRESETS: &[ResolutionPreset] = &[
    ResolutionPreset { width: 320, height: 200 },
    ResolutionPreset { width: 640, height: 400 },
    ResolutionPreset { width: 960, height: 600 },
    ResolutionPreset { width: 1280, height: 800 },
    ResolutionPreset { width: 1600, height: 1000 },
    ResolutionPreset { width: 1920, height: 1080 },
];
pub static ASPECT_VARIANTS: &[EnumVariant] = &[
    EnumVariant { id: "vanilla", label: "VANILLA" },
    EnumVariant { id: "wide", label: "WIDE" },
];
pub static DETAIL_VARIANTS: &[EnumVariant] = &[
    EnumVariant { id: "high", label: "HIGH" },
    EnumVariant { id: "low", label: "LOW" },
];

settings_schema! {
    version = 1;
    page VIDEO, "VIDEO", 0 {
        VIDEO_RESOLUTION: Resolution {
            key = "video.resolution",
            label = "RESOLUTION",
            default = SettingValue::Resolution(ResolutionPreset { width: 320, height: 200 }),
            presets = RESOLUTION_PRESETS,
            apply = apply_video,
        };
        VIDEO_ASPECT: Enum {
            key = "video.aspect",
            label = "ASPECT",
            default = SettingValue::Int(0),
            variants = ASPECT_VARIANTS,
            apply = apply_video,
        };
        VIDEO_FOV: IntRange {
            key = "video.fov",
            label = "FOV",
            default = SettingValue::Int(90),
            min = 60,
            max = 120,
            step = 5,
            apply = apply_video,
        };
        VIDEO_GAMMA: IntRange {
            key = "video.gamma",
            label = "GAMMA",
            default = SettingValue::Int(0),
            min = 0,
            max = 4,
            step = 1,
            apply = apply_video,
        };
    }
    page GAMEPLAY, "GAMEPLAY", 1 {
        GAMEPLAY_MESSAGES: Bool {
            key = "gameplay.messages",
            label = "MESSAGES",
            default = SettingValue::Bool(true),
            apply = apply_gameplay,
        };
        GAMEPLAY_SCREEN_SIZE: IntRange {
            key = "gameplay.screen_size",
            label = "SCREEN SIZE",
            default = SettingValue::Int(7),
            min = 0,
            max = 8,
            step = 1,
            apply = apply_gameplay,
        };
        GAMEPLAY_DETAIL: Enum {
            key = "gameplay.detail",
            label = "DETAIL",
            default = SettingValue::Int(0),
            variants = DETAIL_VARIANTS,
            apply = apply_gameplay,
        };
        GAMEPLAY_SHOW_ENDOOM: Bool {
            key = "gameplay.show_endoom",
            label = "ENDOOM",
            default = SettingValue::Bool(true),
            apply = apply_gameplay,
        };
        GAMEPLAY_VANILLA_SAVEGAME_LIMIT: Bool {
            key = "gameplay.vanilla_savegame_limit",
            label = "SAVEGAME LIMIT",
            default = SettingValue::Bool(true),
            apply = apply_gameplay,
        };
        GAMEPLAY_VANILLA_DEMO_LIMIT: Bool {
            key = "gameplay.vanilla_demo_limit",
            label = "DEMO LIMIT",
            default = SettingValue::Bool(true),
            apply = apply_gameplay,
        };
    }
    page AUDIO, "AUDIO", 2 {
        AUDIO_SFX_VOLUME: IntRange {
            key = "audio.sfx_volume",
            label = "SFX VOLUME",
            default = SettingValue::Int(8),
            min = 0,
            max = 15,
            step = 1,
            apply = apply_audio,
        };
        AUDIO_MUSIC_VOLUME: IntRange {
            key = "audio.music_volume",
            label = "MUSIC VOLUME",
            default = SettingValue::Int(8),
            min = 0,
            max = 15,
            step = 1,
            apply = apply_audio,
        };
        AUDIO_CHANNELS: IntRange {
            key = "audio.channels",
            label = "CHANNELS",
            default = SettingValue::Int(8),
            min = 1,
            max = 8,
            step = 1,
            apply = apply_audio,
        };
    }
    page CONTROLS, "CONTROLS", 3 {
        CONTROLS_MOUSE_SENSITIVITY: IntRange {
            key = "controls.mouse_sensitivity",
            label = "MOUSE SENSITIVITY",
            default = SettingValue::Int(5),
            min = 0,
            max = 9,
            step = 1,
            apply = apply_controls,
        };
    }
}

pub fn descriptor_at(flat: usize) -> Option<&'static SettingDescriptor> {
    SETTINGS_PAGES
        .iter()
        .flat_map(|page| page.descriptors.iter())
        .nth(flat)
}

pub fn setting_count() -> usize {
    SETTINGS_COUNT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_pages_are_well_formed() {
        let mut ids = std::collections::HashSet::new();
        let mut total = 0;
        for (pi, page) in SETTINGS_PAGES.iter().enumerate() {
            assert_eq!(page.id, pi);
            assert!(!page.label.is_empty());
            assert!(!page.descriptors.is_empty());
            for d in page.descriptors {
                assert_eq!(d.page, pi);
                assert!(ids.insert(d.id));
                assert!(!d.label.is_empty());
                assert!(!d.sim_affecting);
                assert!(d.persist);
                total += 1;
            }
        }
        assert_eq!(total, 14);
    }

    #[test]
    fn flat_lookup_matches_page_order_and_count() {
        assert_eq!(SETTINGS_VERSION, 1);
        assert_eq!(PAGE_COUNT, 4);
        assert_eq!(SETTINGS_COUNT, 14);
        assert_eq!(setting_count(), 14);
        assert_eq!(descriptor_at(0).map(|d| d.id), Some(VIDEO_RESOLUTION));
        assert_eq!(descriptor_at(13).map(|d| d.id), Some(CONTROLS_MOUSE_SENSITIVITY));
        assert!(descriptor_at(14).is_none());

        let fov = descriptor_at(2).expect("FOV descriptor");
        assert!(matches!(fov.kind, SettingKind::IntRange { step: 5, .. }));
        let screen_size = descriptor_at(5).expect("screen size descriptor");
        assert_eq!(screen_size.default, SettingValue::Int(7));
        assert!(matches!(screen_size.kind, SettingKind::IntRange { min: 0, max: 8, .. }));
        let detail = descriptor_at(6).expect("detail descriptor");
        assert_eq!(detail.default, SettingValue::Int(0));
        match detail.kind {
            SettingKind::Enum { variants } => {
                assert_eq!(variants, DETAIL_VARIANTS);
                assert_eq!(variants.iter().map(|v| v.id).collect::<Vec<_>>(), ["high", "low"]);
                assert_eq!(variants.iter().map(|v| v.label).collect::<Vec<_>>(), ["HIGH", "LOW"]);
            }
            _ => panic!("GAMEPLAY_DETAIL must be an enum"),
        }
        assert_eq!(GAMEPLAY_SHOW_ENDOOM, SettingId("gameplay.show_endoom"));
        assert_eq!(descriptor_at(7).map(|d| d.id), Some(GAMEPLAY_SHOW_ENDOOM));
        assert_eq!(
            RESOLUTION_PRESETS.iter().map(|p| (p.width, p.height)).collect::<Vec<_>>(),
            [(320, 200), (640, 400), (960, 600), (1280, 800), (1600, 1000), (1920, 1080)]
        );
    }
}
