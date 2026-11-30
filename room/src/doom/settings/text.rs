//! Versioned, line-oriented text format for persisted settings.

use super::schema::{descriptor_at, setting_count, SETTINGS_VERSION};
use super::value::{index_of_key, Settings};

pub fn serialize(settings: &Settings) -> String {
    let mut output = format!("version={}\n", SETTINGS_VERSION);
    for index in 0..setting_count() {
        let descriptor = descriptor_at(index).expect("settings descriptor");
        let value = settings.get(descriptor.id).expect("stored setting value");
        output.push_str(&format!(
            "{}={}\n",
            descriptor.id.0,
            Settings::format_value(descriptor, value)
        ));
    }
    for line in settings.unknown_lines() {
        output.push_str(line);
        if !line.ends_with('\n') {
            output.push('\n');
        }
    }
    output
}

pub fn parse(text: &str, settings: &mut Settings) -> Result<(), String> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        //* The spec's `woom24-settings <n>` header is accepted alongside the plan's `version=<n>`
        //* so a downgrade can still read a newer build's file.
        if let Some(rest) = line.strip_prefix("woom24-settings") {
            check_version(rest.trim().parse::<u32>().map_err(|_| {
                format!("invalid settings version: {}", rest.trim())
            })?)?;
            continue;
        }
        let Some((key, value_text)) = line.split_once('=') else {
            settings.push_unknown(raw.to_string());
            continue;
        };
        let key = key.trim();
        let value_text = value_text.trim();
        if key == "version" {
            check_version(value_text.parse::<u32>().map_err(|_| {
                format!("invalid settings version: {}", value_text)
            })?)?;
            continue;
        }
        match index_of_key(key) {
            Some(index) => {
                let descriptor = descriptor_at(index).expect("settings descriptor");
                let value = Settings::parse_value(descriptor, value_text)?;
                settings.set_without_apply(descriptor.id, value)?;
            }
            None => settings.push_unknown(raw.to_string()),
        }
    }
    Ok(())
}

fn check_version(version: u32) -> Result<(), String> {
    if version == SETTINGS_VERSION {
        Ok(())
    } else {
        Err(format!(
            "unsupported settings version: {} (expected {})",
            version, SETTINGS_VERSION
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doom::settings::schema::{SettingValue, VIDEO_ASPECT, VIDEO_FOV};

    #[test]
    fn serialize_starts_with_version_and_covers_all_descriptors() {
        let serialized = serialize(&Settings::new());
        let lines: Vec<&str> = serialized.lines().collect();
        assert_eq!(lines.first(), Some(&"version=1"));
        assert_eq!(lines.len(), setting_count() + 1);
        assert!(lines.contains(&"video.fov=90"));
        assert!(lines.contains(&"gameplay.messages=1"));
    }

    #[test]
    fn parse_ignores_comments_and_blank_lines() {
        let mut settings = Settings::new();
        parse(
            "# settings\n\nversion=1\n  video.fov = 100  \n# tail\n",
            &mut settings,
        )
        .unwrap();
        assert_eq!(settings.get(VIDEO_FOV), Some(SettingValue::Int(100)));
    }

    #[test]
    fn parse_rejects_unknown_version() {
        let mut settings = Settings::new();
        assert!(parse("version=2\n", &mut settings).is_err());
    }

    #[test]
    fn parse_rejects_malformed_known_value() {
        let mut settings = Settings::new();
        assert!(parse("version=1\nvideo.fov=abc\n", &mut settings).is_err());
        assert_eq!(settings.get(VIDEO_FOV), Some(SettingValue::Int(90)));
        assert!(parse("version=1\nvideo.aspect=9\n", &mut settings).is_err());
        assert_eq!(settings.get(VIDEO_ASPECT), Some(SettingValue::Int(0)));
    }

    #[test]
    fn parse_accepts_spec_style_header_and_symbolic_values() {
        let mut settings = Settings::new();
        parse(
            "woom24-settings 1\nvideo.aspect=wide\ngameplay.messages=false\n",
            &mut settings,
        )
        .unwrap();
        assert_eq!(settings.get(VIDEO_ASPECT), Some(SettingValue::Int(1)));
    }
}
