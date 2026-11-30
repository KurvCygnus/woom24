//! Storage boundary: the engine moves text, shells decide where it lives.

use std::cell::RefCell;

pub trait SettingsStore {
    fn load(&self) -> Result<Option<String>, String>;
    fn save(&self, text: &str) -> Result<(), String>;
    fn is_persistent(&self) -> bool;

    /// Best-effort quarantine of text that failed to parse. Stores without a
    /// filesystem (memory, web) keep the default no-op.
    fn quarantine_corrupt(&self) -> Result<(), String> {
        Ok(())
    }
}

pub struct MemorySettingsStore {
    text: RefCell<Option<String>>,
}

impl Default for MemorySettingsStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySettingsStore {
    pub fn new() -> Self {
        Self {
            text: RefCell::new(None),
        }
    }
}

impl SettingsStore for MemorySettingsStore {
    fn load(&self) -> Result<Option<String>, String> {
        Ok(self.text.borrow().clone())
    }

    fn save(&self, text: &str) -> Result<(), String> {
        *self.text.borrow_mut() = Some(text.to_string());
        Ok(())
    }

    fn is_persistent(&self) -> bool {
        false
    }
}

static mut STORE: Option<Box<dyn SettingsStore>> = None;

pub fn set_store(store: Box<dyn SettingsStore>) {
    // SAFETY: the engine registers one store at boot and all settings access stays on the main
    // thread; tests run serially. No reference to STORE escapes this call.
    unsafe {
        STORE = Some(store);
    }
}

pub fn store_set() -> bool {
    // SAFETY: raw-pointer access avoids materialising a reference to the static slot. The registry
    // is observed from the engine's single main thread with serial tests.
    unsafe { (*std::ptr::addr_of!(STORE)).is_some() }
}

pub fn load_text() -> Result<Option<String>, String> {
    // SAFETY: the borrow lives only for this call; the store is registered once at boot and never
    // replaced while a settings call is in flight.
    unsafe {
        match (*std::ptr::addr_of!(STORE)).as_ref() {
            Some(store) => store.load(),
            None => Ok(None),
        }
    }
}

pub fn save_text(text: &str) -> Result<(), String> {
    // SAFETY: the borrow lives only for this call; no concurrent registry access is possible on
    // the main thread.
    unsafe {
        match (*std::ptr::addr_of!(STORE)).as_ref() {
            Some(store) => store.save(text),
            None => Err("no settings store registered".to_string()),
        }
    }
}

pub fn quarantine_text() -> Result<(), String> {
    // SAFETY: the borrow lives only for this call; no concurrent registry access is possible on
    // the main thread.
    unsafe {
        match (*std::ptr::addr_of!(STORE)).as_ref() {
            Some(store) => store.quarantine_corrupt(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[derive(Default)]
    struct QuarantineSpy {
        calls: RefCell<u32>,
        fail: bool,
    }

    impl SettingsStore for Rc<QuarantineSpy> {
        fn load(&self) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn save(&self, _text: &str) -> Result<(), String> {
            Ok(())
        }

        fn is_persistent(&self) -> bool {
            false
        }

        fn quarantine_corrupt(&self) -> Result<(), String> {
            *self.calls.borrow_mut() += 1;
            if self.fail {
                Err("quarantine denied".to_string())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn memory_store_round_trip_and_registry() {
        let store = MemorySettingsStore::new();
        assert!(!SettingsStore::is_persistent(&store));
        assert_eq!(SettingsStore::load(&store).unwrap(), None);

        set_store(Box::new(store));
        assert!(store_set());
        assert_eq!(load_text().unwrap(), None);
        save_text("version=1\n").unwrap();
        assert_eq!(load_text().unwrap(), Some("version=1\n".to_string()));

        //* Leave a clean registered store for other serial tests in this binary.
        set_store(Box::new(MemorySettingsStore::new()));
    }

    #[test]
    fn quarantine_text_forwards_to_registered_store() {
        let spy = Rc::new(QuarantineSpy::default());
        set_store(Box::new(Rc::clone(&spy)));
        assert!(quarantine_text().is_ok());
        assert_eq!(*spy.calls.borrow(), 1);

        let failing = Rc::new(QuarantineSpy {
            fail: true,
            ..Default::default()
        });
        set_store(Box::new(Rc::clone(&failing)));
        assert_eq!(quarantine_text(), Err("quarantine denied".to_string()));
        assert_eq!(*failing.calls.borrow(), 1);

        set_store(Box::new(MemorySettingsStore::new()));
    }
}
