//! Portable native settings store: a text file beside the executable.
//!
//! The engine owns serialisation and parsing; this adapter only moves text
//! between memory and a local file. No `%APPDATA%`, registry, or installer
//! path is involved.

use std::io::Write;
use std::path::{Path, PathBuf};

use room::doom::settings::store::SettingsStore;

/// Remove `-config <path>` from `args`, returning the configured path.
///
/// A trailing `-config` without a value is removed too: the caller falls back
/// to the default path, and the flag never reaches the engine's argv.
pub fn take_config_arg(args: &mut Vec<String>) -> Option<PathBuf>
{
    let index = args.iter().position(|arg| arg == "-config")?;

    //* A following flag is not a path: treat it as a missing value so the
    //* next engine switch stays in argv and the default config path applies.
    let value = args
        .get(index + 1)
        .filter(|next| !next.starts_with('-'))
        .cloned();
    if value.is_some()
    {
        args.drain(index..index + 2);
    }
    else
    {
        args.remove(index);
    }
    value.map(PathBuf::from)
}

/// A `[SettingsStore]` backed by one text file at `path`.
pub struct FileSettingsStore
{
    path: PathBuf,
}

impl FileSettingsStore
{
    pub fn new(path: PathBuf) -> Self
    {
        Self { path }
    }

    /// `woom24.cfg` beside the executable, with a current-directory fallback
    /// when the executable path is unavailable (tests).
    pub fn default_path() -> PathBuf
    {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("woom24.cfg")
    }
}

/// Write to a sibling temp file, then atomically rename it into place.
///
/// The rename is injected so the fallback path is testable without locking or
/// corrupting a real user config; production passes `std::fs::rename`.
fn save_with<R>(path: &Path, temp_path: &Path, text: &str, rename: R) -> Result<(), String>
where
    R: Fn(&Path, &Path) -> std::io::Result<()>,
{
    //* Write-then-rename keeps the live file either old or new: a crash
    //* mid-write leaves only the sibling temp file, never a half config.
    let mut file = std::fs::File::create(temp_path).map_err(|error| {
        format!(
            "failed to create settings temp file {}: {error}",
            temp_path.display()
        )
    })?;

    file.write_all(text.as_bytes()).map_err(|error| {
        format!(
            "failed to write settings temp file {}: {error}",
            temp_path.display()
        )
    })?;
    file.sync_all().map_err(|error| {
        format!(
            "failed to sync settings temp file {}: {error}",
            temp_path.display()
        )
    })?;
    drop(file);

    match rename(temp_path, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            //* Some filesystems reject rename-over-existing (locked files, exotic mounts).
            //* A direct truncate write loses the atomicity guarantee but keeps the setting.
            eprintln!(
                "warning: atomic settings rename failed ({error}); writing {} directly",
                path.display()
            );
            let mut direct = std::fs::File::create(path).map_err(|error| {
                format!("failed to write settings file {}: {error}", path.display())
            })?;
            direct.write_all(text.as_bytes()).map_err(|error| {
                format!("failed to write settings file {}: {error}", path.display())
            })?;
            direct
                .sync_all()
                .map_err(|error| format!("failed to sync settings file {}: {error}", path.display()))
        }
    }
}

impl SettingsStore for FileSettingsStore
{
    fn load(&self) -> Result<Option<String>, String>
    {
        if !self.path.exists()
        {
            return Ok(None);
        }
        std::fs::read_to_string(&self.path)
            .map(Some)
            .map_err(|error| {
                format!(
                    "failed to read settings file {}: {error}",
                    self.path.display()
                )
            })
    }

    fn save(&self, text: &str) -> Result<(), String>
    {
        save_with(
            &self.path,
            &self.path.with_extension("cfg.tmp"),
            text,
            |from, to| std::fs::rename(from, to),
        )
    }

    fn is_persistent(&self) -> bool
    {
        true
    }

    fn quarantine_corrupt(&self) -> Result<(), String>
    {
        let bad_path = self.path.with_extension("cfg.bad");
        if bad_path == self.path
        {
            return Err(format!(
                "refusing to quarantine {} onto itself",
                self.path.display()
            ));
        }
        if bad_path.exists()
        {
            std::fs::remove_file(&bad_path).map_err(|error| {
                format!(
                    "failed to clear old quarantine file {}: {error}",
                    bad_path.display()
                )
            })?;
        }
        if !self.path.exists()
        {
            return Ok(());
        }
        std::fs::rename(&self.path, &bad_path).map_err(|error| {
            let message = format!(
                "failed to quarantine corrupt settings file {}: {error}",
                self.path.display()
            );
            eprintln!("warning: {message}");
            message
        })
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    fn arg_list(list: &[&str]) -> Vec<String>
    {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// One isolated directory per test; `--test-threads=1` avoids cross-test
    /// interference, and the tag keeps directories distinct if that changes.
    fn scratch_dir(tag: &str) -> PathBuf
    {
        let dir = std::env::temp_dir().join(format!(
            "woom24-settings-store-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn clean_dir(dir: &Path)
    {
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_arg_is_consumed_with_its_value()
    {
        let mut args = vec![
            "room".into(),
            "-config".into(),
            "x.cfg".into(),
            "-iwad".into(),
            "d.wad".into(),
        ];
        let path = take_config_arg(&mut args).unwrap();
        assert_eq!(path, PathBuf::from("x.cfg"));
        assert_eq!(args, vec!["room", "-iwad", "d.wad"]);
    }

    #[test]
    fn config_arg_without_value_is_removed()
    {
        let mut args = arg_list(&["room", "-config", "-iwad", "d.wad"]);
        assert_eq!(take_config_arg(&mut args), None);
        assert_eq!(args, arg_list(&["room", "-iwad", "d.wad"]));
    }

    #[test]
    fn config_arg_absent_leaves_args_untouched()
    {
        let mut args = arg_list(&["room", "-iwad", "d.wad"]);
        assert_eq!(take_config_arg(&mut args), None);
        assert_eq!(args, arg_list(&["room", "-iwad", "d.wad"]));
    }

    #[test]
    fn load_missing_file_is_none()
    {
        let dir = scratch_dir("missing");
        let store = FileSettingsStore::new(dir.join("woom24.cfg"));
        assert_eq!(SettingsStore::load(&store).unwrap(), None);
        assert!(SettingsStore::is_persistent(&store));
        clean_dir(&dir);
    }

    #[test]
    fn save_is_atomic_and_round_trips_text()
    {
        let dir = scratch_dir("roundtrip");
        let path = dir.join("woom24.cfg");
        let store = FileSettingsStore::new(path.clone());
        let text = "version=1\nvideo.fov=100\n";

        SettingsStore::save(&store, text).unwrap();
        assert!(!path.with_extension("cfg.tmp").exists());
        assert_eq!(SettingsStore::load(&store).unwrap(), Some(text.to_string()));

        //* A second save replaces the existing file through the same rename.
        let updated = "version=1\nvideo.fov=110\n";
        SettingsStore::save(&store, updated).unwrap();
        assert_eq!(SettingsStore::load(&store).unwrap(), Some(updated.to_string()));
        clean_dir(&dir);
    }

    #[test]
    fn default_path_ends_in_woom24_cfg()
    {
        let path = FileSettingsStore::default_path();
        assert_eq!(path.file_name().unwrap(), "woom24.cfg");
    }

    #[test]
    fn quarantine_corrupt_renames_to_bad_sibling()
    {
        let dir = scratch_dir("quarantine");
        let path = dir.join("woom24.cfg");
        std::fs::write(&path, "version=999\n").unwrap();
        let store = FileSettingsStore::new(path.clone());

        SettingsStore::quarantine_corrupt(&store).unwrap();

        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("woom24.cfg.bad")).unwrap(),
            "version=999\n"
        );
        clean_dir(&dir);
    }

    #[test]
    fn save_falls_back_to_direct_write_when_rename_fails()
    {
        let dir = scratch_dir("fallback");
        let path = dir.join("woom24.cfg");
        let temp = path.with_extension("cfg.tmp");
        let text = "version=1\nvideo.fov=115\n";

        let result = super::save_with(&path, &temp, text, |_from, _to| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated rename failure",
            ))
        });

        assert!(result.is_ok());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        clean_dir(&dir);
    }
}
