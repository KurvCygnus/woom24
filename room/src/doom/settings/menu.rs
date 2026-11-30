//! Engine-rendered settings hub and schema-generated pages.
//!
//! The hub is a new five-item menu, not a repurposed `OptionsMenu`. Its four
//! navigation items open pages in `SETTINGS_PAGES` order; `END GAME` reuses the
//! existing `m_menu::end_game` confirmation flow. Page items are built at boot
//! because the frozen `menuitem_t` layout has no per-setting field.

use std::ffi::c_int;
use std::ptr;

use super::schema::{PAGE_COUNT, SETTINGS_PAGES, SettingDescriptor, SettingKind, SettingValue};
use super::Settings;
use crate::doom::m_menu::types::{menuitem_t, menu_t};
use crate::doom::m_menu::{
    MainDef, draw_text_line, end_game, open_menu, selected_item,
};

/// Upper bound on a page's item array; the schema currently peaks at six.
pub const MAX_PAGE_ITEMS: usize = 8;

//* `m_menu::consts::LINEHEIGHT` is `pub(super)`; this module needs the same 16-pixel row pitch.
const ROW_HEIGHT: c_int = 16;

const HUB_LABELS: [&str; 5] = ["VIDEO", "GAMEPLAY", "AUDIO", "CONTROLS", "END GAME"];

const EMPTY_ITEM: menuitem_t = menuitem_t {
    status: 0,
    name: [0; 10],
    routine: None,
    alphaKey: 0,
};

const EMPTY_MENU: menu_t = menu_t {
    numitems: 0,
    prevMenu: ptr::null_mut(),
    menuitems: ptr::null_mut(),
    routine: None,
    x: 0,
    y: 0,
    lastOn: 0,
};

static mut PAGE_ITEMS: [[menuitem_t; MAX_PAGE_ITEMS]; PAGE_COUNT] =
    [[EMPTY_ITEM; MAX_PAGE_ITEMS]; PAGE_COUNT];
static mut PAGE_MENUS: [menu_t; PAGE_COUNT] = [EMPTY_MENU; PAGE_COUNT];
static mut ACTIVE_PAGE: usize = 0;

const fn hub_item(routine: extern "C" fn(c_int)) -> menuitem_t {
    menuitem_t {
        status: 1,
        name: [0; 10],
        routine: Some(routine),
        alphaKey: 0,
    }
}

/// The hub's first four items dispatch by their index, which matches page order.
#[allow(non_upper_case_globals)] // ! Matches the frozen m_menu static naming (MainDef, OptionsMenu).
static mut SettingsHub: [menuitem_t; 5] = [
    hub_item(hub_page_item),
    hub_item(hub_page_item),
    hub_item(hub_page_item),
    hub_item(hub_page_item),
    hub_item(end_game),
];

#[allow(non_upper_case_globals)] // ! Matches the frozen m_menu static naming (MainDef, OptionsMenu).
static mut SettingsHubDef: menu_t = menu_t {
    numitems: 5,
    prevMenu: ptr::null_mut(),
    menuitems: ptr::null_mut(),
    routine: Some(draw_hub),
    x: 60,
    y: 50,
    lastOn: 0,
};

/// Wire page item arrays, page descriptors, and hub parent links.
///
/// Called once from `m_menu::lifecycle::init`, after the legacy menu wiring.
pub fn init() {
    unsafe {
        for (p, page) in SETTINGS_PAGES.iter().enumerate() {
            assert!(
                page.descriptors.len() <= MAX_PAGE_ITEMS,
                "settings page {} exceeds MAX_PAGE_ITEMS",
                page.id
            );

            PAGE_MENUS[p].numitems = page.descriptors.len() as i16;
            PAGE_MENUS[p].prevMenu = &raw mut SettingsHubDef;
            PAGE_MENUS[p].menuitems = ptr::addr_of_mut!(PAGE_ITEMS[p][0]);
            PAGE_MENUS[p].routine = Some(draw_page);
            PAGE_MENUS[p].x = 60;
            PAGE_MENUS[p].y = 37;
            PAGE_MENUS[p].lastOn = 0;

            for (i, _) in page.descriptors.iter().enumerate() {
                PAGE_ITEMS[p][i].status = 2;
                PAGE_ITEMS[p][i].name = [0; 10];
                PAGE_ITEMS[p][i].routine = Some(setting_item);
                PAGE_ITEMS[p][i].alphaKey = 0;
            }
        }

        //* The plan lists these hub pointers as static initialisers; Rust forbids raw-pointer
        //* cross-references between statics, so both are wired here like the legacy menus.
        SettingsHubDef.prevMenu = &raw mut MainDef;
        SettingsHubDef.menuitems = ptr::addr_of_mut!(SettingsHub[0]);
        ACTIVE_PAGE = 0;
    }
}

/// Open the hub from the main menu's OPTIONS entry.
pub fn open_hub() {
    open_menu(ptr::addr_of_mut!(SettingsHubDef));
}

/// Open a schema page by index; out-of-range indices are ignored.
pub fn open_page(page: usize) {
    if page >= PAGE_COUNT {
        return;
    }
    unsafe {
        ACTIVE_PAGE = page;
        open_menu(&raw mut PAGE_MENUS[page]);
    }
}

extern "C" fn hub_page_item(choice: c_int) {
    open_page(choice as usize);
}

pub extern "C" fn draw_hub() {
    unsafe {
        draw_text_line(108, 15, "SETTINGS");
        for (i, label) in HUB_LABELS.iter().enumerate() {
            draw_text_line(
                SettingsHubDef.x as c_int,
                SettingsHubDef.y as c_int + ROW_HEIGHT * i as c_int,
                label,
            );
        }
    }
}

pub extern "C" fn draw_page() {
    let Some(page) = SETTINGS_PAGES.get(unsafe { ACTIVE_PAGE }) else {
        return;
    };
    unsafe {
        draw_text_line(108, 15, page.label);
        for (i, descriptor) in page.descriptors.iter().enumerate() {
            let y = PAGE_MENUS[ACTIVE_PAGE].y as c_int + ROW_HEIGHT * i as c_int;
            let x = PAGE_MENUS[ACTIVE_PAGE].x as c_int;
            let value = super::get(descriptor.id).unwrap_or(descriptor.default);
            draw_text_line(x, y, descriptor.label);
            draw_text_line(x + 160, y, &display_value(descriptor, value));
        }
    }
}

/// Menu-side presentation: `format_value` is the persisted wire form, so bools
/// and enum indices get human-readable labels only at the draw boundary.
fn display_value(descriptor: &SettingDescriptor, value: SettingValue) -> String {
    match (descriptor.kind, value) {
        (SettingKind::Bool, SettingValue::Bool(on)) => {
            if on {
                "ON".to_string()
            } else {
                "OFF".to_string()
            }
        }
        (SettingKind::Enum { variants }, SettingValue::Int(index)) => variants
            .get(index as usize)
            .map(|variant| variant.label.to_string())
            .unwrap_or_else(|| Settings::format_value(descriptor, value)),
        _ => Settings::format_value(descriptor, value),
    }
}

/// Adjust the highlighted setting on the active page.
///
/// The generic responder calls a `status = 2` routine with `0` for left and
/// `1` for right/confirm, so `choice` maps to a step direction.
pub extern "C" fn setting_item(choice: c_int) {
    let Some(page) = SETTINGS_PAGES.get(unsafe { ACTIVE_PAGE }) else {
        return;
    };
    let Some(descriptor) = page.descriptors.get(selected_item() as usize) else {
        return;
    };
    let direction = if choice == 0 { -1 } else { 1 };
    if let Err(error) = super::adjust(descriptor.id, direction) {
        eprintln!("[settings] cannot change {}: {}", descriptor.id.0, error);
        return;
    }
    //* The store is registered by the shell at boot; a headless core run has none.
    if super::store::store_set() {
        if let Err(error) = super::save() {
            eprintln!("[settings] cannot save: {}", error);
        }
    }
}

/// Main-menu OPTIONS callback: opens the settings hub.
pub(crate) extern "C" fn settings_item(_choice: c_int) {
    open_hub();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doom::settings::schema::{
        GAMEPLAY_MESSAGES, ResolutionPreset, SettingId, VIDEO_ASPECT, VIDEO_FOV,
        VIDEO_RESOLUTION,
    };
    use crate::doom::settings::store::{MemorySettingsStore, store_set};
    use crate::doom::settings::store as settings_store;
    use crate::doom::settings::{get, load_values, save};
    use crate::doom::m_menu::set_selected_item;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    fn descriptor(id: SettingId) -> &'static SettingDescriptor {
        SETTINGS_PAGES
            .iter()
            .flat_map(|page| page.descriptors)
            .find(|descriptor| descriptor.id == id)
            .expect("settings descriptor")
    }

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        ENGINE_STATICS_TEST_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    //* Video apply reallocates the framebuffer through the zone allocator.
    fn arm_zone() {
        static ZONE: std::sync::Once = std::sync::Once::new();
        ZONE.call_once(|| unsafe { crate::doom::z_zone::Z_Init() });
    }

    #[test]
    fn pages_have_items_in_descriptor_order() {
        let _guard = lock();
        init();
        assert_eq!(unsafe { SettingsHubDef.numitems }, 5);
        for (p, page) in SETTINGS_PAGES.iter().enumerate() {
            assert_eq!(
                unsafe { PAGE_MENUS[p].numitems } as usize,
                page.descriptors.len()
            );
            for (i, _) in page.descriptors.iter().enumerate() {
                let item = unsafe { ptr::addr_of!(PAGE_ITEMS[p][i]) };
                assert_eq!(unsafe { (*item).status }, 2);
                assert_eq!(unsafe { (*item).name }, [0; 10]);
                assert_eq!(
                    unsafe { (*item).routine },
                    Some(setting_item as extern "C" fn(c_int))
                );
                assert_eq!(unsafe { (*item).alphaKey }, 0);
            }
        }
    }

    #[test]
    fn hub_and_pages_wire_parent_links() {
        let _guard = lock();
        init();
        unsafe {
            assert_eq!(SettingsHubDef.prevMenu, ptr::addr_of_mut!(MainDef));
            assert_eq!(SettingsHubDef.menuitems, ptr::addr_of_mut!(SettingsHub[0]));
            assert_eq!(SettingsHubDef.routine, Some(draw_hub as extern "C" fn()));
            for p in 0..PAGE_COUNT {
                assert_eq!(PAGE_MENUS[p].prevMenu, ptr::addr_of_mut!(SettingsHubDef));
                assert_eq!(
                    PAGE_MENUS[p].menuitems,
                    ptr::addr_of_mut!(PAGE_ITEMS[p][0])
                );
                assert_eq!(PAGE_MENUS[p].routine, Some(draw_page as extern "C" fn()));
            }
        }
    }

    #[test]
    fn setting_item_changes_bool_enum_and_range() {
        let _guard = lock();
        arm_zone();
        init();
        let saved_item = selected_item();
        let saved_menu = unsafe { crate::doom::m_menu::currentMenu };
        let saved_page = unsafe { ACTIVE_PAGE };

        settings_store::set_store(Box::new(MemorySettingsStore::new()));
        save().expect("settings snapshot");
        assert!(store_set());

        open_page(1);
        set_selected_item(0);
        assert_eq!(get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(true)));
        setting_item(1);
        assert_eq!(get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(false)));
        setting_item(0);
        assert_eq!(get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(true)));

        open_page(0);
        set_selected_item(1);
        assert_eq!(get(VIDEO_ASPECT), Some(SettingValue::Int(0)));
        setting_item(1);
        assert_eq!(get(VIDEO_ASPECT), Some(SettingValue::Int(1)));
        setting_item(0);
        assert_eq!(get(VIDEO_ASPECT), Some(SettingValue::Int(0)));

        set_selected_item(2);
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(90)));
        setting_item(1);
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(95)));
        setting_item(0);
        assert_eq!(get(VIDEO_FOV), Some(SettingValue::Int(90)));

        load_values().expect("settings restore");
        settings_store::set_store(Box::new(MemorySettingsStore::new()));
        unsafe {
            crate::doom::m_menu::currentMenu = saved_menu;
            ACTIVE_PAGE = saved_page;
        }
        set_selected_item(saved_item);
    }

    #[test]
    fn display_value_uses_menu_labels() {
        assert_eq!(
            display_value(descriptor(GAMEPLAY_MESSAGES), SettingValue::Bool(true)),
            "ON"
        );
        assert_eq!(
            display_value(descriptor(GAMEPLAY_MESSAGES), SettingValue::Bool(false)),
            "OFF"
        );
        assert_eq!(
            display_value(descriptor(VIDEO_ASPECT), SettingValue::Int(1)),
            "WIDE"
        );
        assert_eq!(
            display_value(descriptor(VIDEO_FOV), SettingValue::Int(90)),
            "90"
        );
        assert_eq!(
            display_value(
                descriptor(VIDEO_RESOLUTION),
                SettingValue::Resolution(ResolutionPreset {
                    width: 320,
                    height: 200
                })
            ),
            "320x200"
        );
    }
}
