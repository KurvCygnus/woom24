//! Web settings persistence: `localStorage` store and no-op video control.
//!
//! The engine owns serialisation; this adapter moves the text blob into one
//! fixed `localStorage` key. A tiny storage seam keeps the key and error
//! contract testable on the host, where no DOM (and no `web-sys` import) is
//! available.

use std::cell::RefCell;

use room::doom::settings::apply::VideoControl;
use room::doom::settings::store::SettingsStore;
use room::doom::video_cfg::VideoConfig;

pub const STORAGE_KEY: &str = "woom24.settings.v1";

/// Host-testable seam over the two `Storage` operations the store needs.
trait StorageAccess
{
    fn get_item(&self, key: &str) -> Result<Option<String>, ()>;
    fn set_item(&self, key: &str, text: &str) -> Result<(), ()>;
}

fn load_from(storage: Option<&dyn StorageAccess>) -> Result<Option<String>, String>
{
    let storage = storage.ok_or_else(|| "localStorage unavailable".to_string())?;
    storage.
        get_item(STORAGE_KEY).
        map_err(|_| "localStorage read failed".to_string())
}

fn save_to(storage: Option<&dyn StorageAccess>, text: &str) -> Result<(), String>
{
    let storage = storage.ok_or_else(|| "localStorage unavailable".to_string())?;
    storage.
        set_item(STORAGE_KEY, text).
        map_err(|_| "localStorage write failed".to_string())
}

struct BrowserStorage(web_sys::Storage);

impl StorageAccess for BrowserStorage
{
    fn get_item(&self, key: &str) -> Result<Option<String>, ()>
    {
        self.0.get_item(key).map_err(|_| ())
    }

    fn set_item(&self, key: &str, text: &str) -> Result<(), ()>
    {
        self.0.set_item(key, text).map_err(|_| ())
    }
}

fn current_storage() -> Option<BrowserStorage>
{
    #[cfg(target_arch = "wasm32")]
    {
        let window = web_sys::window()?;
        window.local_storage().ok().flatten().map(BrowserStorage)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// Read through `Storage`, falling back to the in-memory mirror when the DOM
/// is absent or `get_item` throws. A successful read refreshes the mirror.
fn load_with_fallback(
    storage: Option<&dyn StorageAccess>,
    mirror: &RefCell<Option<String>>,
) -> Result<Option<String>, String>
{
    match storage
    {
        Some(storage) => match load_from(Some(storage))
        {
            Ok(value) =>
            {
                *mirror.borrow_mut() = value.clone();
                Ok(value)
            }
            Err(error) =>
            {
                eprintln!("warning: {error}; using in-memory settings");
                Ok(mirror.borrow().clone())
            }
        },
        None => Ok(mirror.borrow().clone()),
    }
}

/// Always mirror the text first: a `set_item` exception must still leave the
/// current settings available in memory for the rest of this session.
fn save_with_fallback(
    storage: Option<&dyn StorageAccess>,
    mirror: &RefCell<Option<String>>,
    text: &str,
) -> Result<(), String>
{
    *mirror.borrow_mut() = Some(text.to_string());
    if let Some(storage) = storage
    {
        if let Err(error) = save_to(Some(storage), text)
        {
            eprintln!("warning: {error}; keeping settings in memory only");
        }
    }
    Ok(())
}

/// `localStorage`-backed settings store, registered once at boot.
pub struct LocalStorageStore
{
    mirror: RefCell<Option<String>>,
}

impl LocalStorageStore
{
    pub fn new() -> Self
    {
        Self {
            mirror: RefCell::new(None),
        }
    }
}

impl Default for LocalStorageStore
{
    fn default() -> Self
    {
        Self::new()
    }
}

impl SettingsStore for LocalStorageStore
{
    fn load(&self) -> Result<Option<String>, String>
    {
        let storage = current_storage();
        load_with_fallback(
            storage.as_ref().map(|s| s as &dyn StorageAccess),
            &self.mirror,
        )
    }

    fn save(&self, text: &str) -> Result<(), String>
    {
        let storage = current_storage();
        save_with_fallback(
            storage.as_ref().map(|s| s as &dyn StorageAccess),
            &self.mirror,
            text,
        )
    }

    fn is_persistent(&self) -> bool
    {
        current_storage().is_some()
    }
}

/// The presenters already follow raster dimension changes, so no explicit
/// canvas resize is needed here yet.
pub struct WebVideoControl;

impl VideoControl for WebVideoControl
{
    fn apply(&self, _cfg: VideoConfig) -> Result<(), String>
    {
        Ok(())
    }
}

/// Install both adapters into the engine registries. Called once from the
/// boot pipeline, never per frame.
pub fn register()
{
    room::doom::settings::store::set_store(Box::new(LocalStorageStore::new()));
    room::doom::settings::apply::set_video_control(Box::new(WebVideoControl));
}

#[cfg(test)]
mod tests
{
    use room::doom::video_cfg::AspectMode;

    use super::*;

    struct FakeStorage
    {
        value: Option<String>,
        get_error: bool,
        set_error: bool,
        last_key: RefCell<Option<String>>,
        last_value: RefCell<Option<String>>,
    }

    impl FakeStorage
    {
        fn with_value(value: Option<&str>) -> Self
        {
            Self
            {
                value: value.map(str::to_string),
                get_error: false,
                set_error: false,
                last_key: RefCell::new(None),
                last_value: RefCell::new(None),
            }
        }
    }

    impl StorageAccess for FakeStorage
    {
        fn get_item(&self, key: &str) -> Result<Option<String>, ()>
        {
            *self.last_key.borrow_mut() = Some(key.to_string());
            if self.get_error
            {
                return Err(());
            }
            Ok(self.value.clone())
        }

        fn set_item(&self, key: &str, text: &str) -> Result<(), ()>
        {
            *self.last_key.borrow_mut() = Some(key.to_string());
            *self.last_value.borrow_mut() = Some(text.to_string());
            if self.set_error
            {
                return Err(());
            }
            Ok(())
        }
    }

    #[test]
    fn load_from_absent_storage_reports_unavailable()
    {
        assert_eq!(load_from(None), Err("localStorage unavailable".to_string()));
    }

    #[test]
    fn load_from_missing_key_returns_none()
    {
        let storage = FakeStorage::with_value(None);
        assert_eq!(load_from(Some(&storage)), Ok(None));
        assert_eq!(*storage.last_key.borrow(), Some(STORAGE_KEY.to_string()));
    }

    #[test]
    fn load_from_present_key_returns_text()
    {
        let storage = FakeStorage::with_value(Some("woom24-settings 1\nvideo.fov=100\n"));
        assert_eq!(
            load_from(Some(&storage)),
            Ok(Some("woom24-settings 1\nvideo.fov=100\n".to_string()))
        );
        assert_eq!(*storage.last_key.borrow(), Some(STORAGE_KEY.to_string()));
    }

    #[test]
    fn load_from_read_exception_maps_to_error()
    {
        let mut storage = FakeStorage::with_value(None);
        storage.get_error = true;
        assert_eq!(load_from(Some(&storage)), Err("localStorage read failed".to_string()));
    }

    #[test]
    fn save_to_absent_storage_reports_unavailable()
    {
        assert_eq!(save_to(None, "version=1\n"), Err("localStorage unavailable".to_string()));
    }

    #[test]
    fn save_to_writes_text_under_fixed_key()
    {
        let storage = FakeStorage::with_value(None);
        assert_eq!(save_to(Some(&storage), "woom24-settings 1\n"), Ok(()));
        assert_eq!(*storage.last_key.borrow(), Some(STORAGE_KEY.to_string()));
        assert_eq!(*storage.last_value.borrow(), Some("woom24-settings 1\n".to_string()));
    }

    #[test]
    fn save_to_write_exception_maps_to_error()
    {
        let mut storage = FakeStorage::with_value(None);
        storage.set_error = true;
        assert_eq!(save_to(Some(&storage), "version=1\n"), Err("localStorage write failed".to_string()));
    }

    #[test]
    fn load_with_fallback_uses_mirror_on_read_exception()
    {
        let mut storage = FakeStorage::with_value(None);
        storage.get_error = true;
        let mirror = RefCell::new(Some("version=1\nvideo.fov=100\n".to_string()));

        assert_eq!(
            load_with_fallback(Some(&storage), &mirror),
            Ok(Some("version=1\nvideo.fov=100\n".to_string()))
        );
    }

    #[test]
    fn load_with_fallback_uses_mirror_without_storage()
    {
        let mirror = RefCell::new(Some("version=1\n".to_string()));
        assert_eq!(load_with_fallback(None, &mirror), Ok(Some("version=1\n".to_string())));
    }

    #[test]
    fn load_with_fallback_tracks_successful_read()
    {
        let storage = FakeStorage::with_value(Some("version=1\n"));
        let mirror = RefCell::new(None);
        assert_eq!(
            load_with_fallback(Some(&storage), &mirror),
            Ok(Some("version=1\n".to_string()))
        );
        assert_eq!(*mirror.borrow(), Some("version=1\n".to_string()));
    }

    #[test]
    fn save_with_fallback_mirrors_on_write_exception()
    {
        let mut storage = FakeStorage::with_value(None);
        storage.set_error = true;
        let mirror = RefCell::new(None);

        assert!(save_with_fallback(Some(&storage), &mirror, "version=1\n").is_ok());
        assert_eq!(*mirror.borrow(), Some("version=1\n".to_string()));
        assert_eq!(*storage.last_value.borrow(), Some("version=1\n".to_string()));
    }

    #[test]
    fn save_with_fallback_mirrors_without_storage()
    {
        let mirror = RefCell::new(None);
        assert!(save_with_fallback(None, &mirror, "version=1\n").is_ok());
        assert_eq!(*mirror.borrow(), Some("version=1\n".to_string()));
    }

    #[test]
    fn local_storage_store_is_persistent_only_with_storage()
    {
        let store = LocalStorageStore::new();
        assert_eq!(SettingsStore::is_persistent(&store), cfg!(target_arch = "wasm32"));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn local_storage_store_without_dom_uses_memory_mirror()
    {
        // Host has no DOM: the store keeps the text in memory and reports that
        // persistence is unavailable, never trapping through a web-sys import.
        let store = LocalStorageStore::new();
        assert!(!SettingsStore::is_persistent(&store));
        assert_eq!(SettingsStore::load(&store), Ok(None));
        SettingsStore::save(&store, "version=1\n").unwrap();
        assert_eq!(SettingsStore::load(&store), Ok(Some("version=1\n".to_string())));
    }

    #[test]
    fn web_video_control_apply_is_noop()
    {
        let control = WebVideoControl;
        let cfg = VideoConfig::new(320, 200, AspectMode::VanillaStretch, 90);
        assert!(VideoControl::apply(&control, cfg).is_ok());
    }

    #[test]
    fn register_installs_store_and_video_control()
    {
        register();
        assert!(room::doom::settings::store::store_set());
        assert!(room::doom::settings::apply::video_control_set());
        room::doom::settings::apply::clear_video_control();
    }
}
