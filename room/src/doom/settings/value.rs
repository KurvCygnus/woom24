//! Runtime settings values: validation, adjustment, and apply dispatch.

use super::schema::{
    descriptor_at, setting_count, ResolutionPreset, SettingDescriptor, SettingId, SettingKind,
    SettingValue,
};

pub const MAX_SETTINGS: usize = 32;

pub struct Settings {
    values: [SettingValue; MAX_SETTINGS],
    len: usize,
    unknown: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl Settings {
    pub fn new() -> Self {
        let len = setting_count();
        assert!(len <= MAX_SETTINGS, "settings catalog exceeds MAX_SETTINGS");
        let mut values = [SettingValue::Bool(false); MAX_SETTINGS];
        for (slot, value) in values.iter_mut().enumerate().take(len) {
            *value = descriptor_at(slot).expect("settings descriptor").default;
        }
        Self {
            values,
            len,
            unknown: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, id: SettingId) -> Option<SettingValue> {
        let index = index_of(id)?;
        Some(self.values[index])
    }

    pub fn set(&mut self, id: SettingId, value: SettingValue) -> Result<(), String> {
        let index = index_of(id).ok_or_else(|| format!("unknown setting {}", id.0))?;
        let descriptor = descriptor_at(index).expect("settings descriptor");
        let next = Settings::validate_value(descriptor, value)?;
        let old = self.values[index];
        self.values[index] = next;
        //* Apply runs after the store is updated so an apply function reads the candidate value;
        //* a failure restores the previous value, keeping store and engine state in step.
        if let Err(error) = self.apply_one(descriptor) {
            self.values[index] = old;
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn set_without_apply(
        &mut self,
        id: SettingId,
        value: SettingValue,
    ) -> Result<(), String> {
        let index = index_of(id).ok_or_else(|| format!("unknown setting {}", id.0))?;
        let descriptor = descriptor_at(index).expect("settings descriptor");
        self.values[index] = Settings::validate_value(descriptor, value)?;
        Ok(())
    }

    pub(crate) fn unknown_lines(&self) -> &[String] {
        &self.unknown
    }

    pub(crate) fn push_unknown(&mut self, line: String) {
        self.unknown.push(line);
    }

    pub fn adjust(&mut self, id: SettingId, direction: i32) -> Result<(), String> {
        let index = index_of(id).ok_or_else(|| format!("unknown setting {}", id.0))?;
        let descriptor = descriptor_at(index).expect("settings descriptor");
        let current = self.values[index];
        let next = match descriptor.kind {
            //* Bool is two-state: either menu direction toggles it.
            SettingKind::Bool => SettingValue::Bool(!as_bool(current)?),
            SettingKind::IntRange { min, max, step } => {
                //* `direction` counts steps; a large magnitude therefore saturates at the bound
                //* instead of wrapping, which is the contract the menu's +/- input relies on.
                let candidate = as_int(current)?
                    .saturating_add(direction.saturating_mul(step))
                    .clamp(min, max);
                SettingValue::Int(candidate)
            }
            SettingKind::Enum { variants } => {
                if variants.is_empty() {
                    return Err(format!("setting {} has no enum variants", id.0));
                }
                let width = variants.len() as i32;
                let candidate = (as_int(current)? + direction.signum()).rem_euclid(width);
                SettingValue::Int(candidate)
            }
            SettingKind::Resolution { presets } => {
                if presets.is_empty() {
                    return Err(format!("setting {} has no resolution presets", id.0));
                }
                let width = presets.len() as i32;
                let candidate = (as_resolution_index(current, presets)? as i32 + direction.signum())
                    .rem_euclid(width);
                SettingValue::Resolution(presets[candidate as usize])
            }
        };
        self.set(id, next)
    }

    pub fn apply_all(&self) -> Result<(), String> {
        for index in 0..self.len {
            let descriptor = descriptor_at(index).expect("settings descriptor");
            self.apply_one(descriptor)?;
        }
        Ok(())
    }

    fn apply_one(&self, descriptor: &SettingDescriptor) -> Result<(), String> {
        (descriptor.apply)(self)
    }

    pub fn validate_value(
        descriptor: &SettingDescriptor,
        value: SettingValue,
    ) -> Result<SettingValue, String> {
        match (descriptor.kind, value) {
            (SettingKind::Bool, SettingValue::Bool(_)) => Ok(value),
            (
                SettingKind::IntRange { min, max, step },
                SettingValue::Int(number),
            ) => {
                if !(min..=max).contains(&number) {
                    return Err(format!(
                        "{} out of range: {} (expected {}..={})",
                        descriptor.id.0, number, min, max
                    ));
                }
                if step != 0 && (number - min) % step != 0 {
                    return Err(format!(
                        "{} off step: {} (step {} from {})",
                        descriptor.id.0, number, step, min
                    ));
                }
                Ok(value)
            }
            (SettingKind::Enum { variants }, SettingValue::Int(index)) => {
                if index < 0 || index as usize >= variants.len() {
                    return Err(format!(
                        "{} enum index out of range: {} ({} variants)",
                        descriptor.id.0,
                        index,
                        variants.len()
                    ));
                }
                Ok(value)
            }
            (
                SettingKind::Resolution { presets },
                SettingValue::Resolution(resolution),
            ) => {
                if !presets.contains(&resolution) {
                    return Err(format!(
                        "{} resolution not in presets: {}x{}",
                        descriptor.id.0, resolution.width, resolution.height
                    ));
                }
                Ok(value)
            }
            _ => Err(format!(
                "{} wrong value variant for {:?}",
                descriptor.id.0, descriptor.kind
            )),
        }
    }

    pub fn format_value(_descriptor: &SettingDescriptor, value: SettingValue) -> String {
        match value {
            SettingValue::Bool(true) => "1".to_string(),
            SettingValue::Bool(false) => "0".to_string(),
            SettingValue::Int(number) => number.to_string(),
            SettingValue::Resolution(resolution) => {
                format!("{}x{}", resolution.width, resolution.height)
            }
        }
    }

    pub fn parse_value(descriptor: &SettingDescriptor, text: &str) -> Result<SettingValue, String> {
        let trimmed = text.trim();
        let value = match descriptor.kind {
            SettingKind::Bool => {
                let flag = if trimmed.eq_ignore_ascii_case("1")
                    || trimmed.eq_ignore_ascii_case("on")
                    || trimmed.eq_ignore_ascii_case("true")
                    || trimmed.eq_ignore_ascii_case("yes")
                {
                    true
                } else if trimmed.eq_ignore_ascii_case("0")
                    || trimmed.eq_ignore_ascii_case("off")
                    || trimmed.eq_ignore_ascii_case("false")
                    || trimmed.eq_ignore_ascii_case("no")
                {
                    false
                } else {
                    return Err(format!("invalid bool for {}: {}", descriptor.id.0, text));
                };
                SettingValue::Bool(flag)
            }
            SettingKind::IntRange { .. } => {
                let number = trimmed.parse::<i32>().map_err(|_| {
                    format!("invalid int for {}: {}", descriptor.id.0, text)
                })?;
                SettingValue::Int(number)
            }
            SettingKind::Enum { variants } => {
                let index = if let Ok(number) = trimmed.parse::<i32>() {
                    number
                } else if let Some(position) = variants
                    .iter()
                    .position(|variant| variant.id.eq_ignore_ascii_case(trimmed))
                {
                    position as i32
                } else {
                    return Err(format!("invalid enum for {}: {}", descriptor.id.0, text));
                };
                SettingValue::Int(index)
            }
            SettingKind::Resolution { .. } => {
                let (width_text, height_text) = trimmed.split_once('x').ok_or_else(|| {
                    format!("invalid resolution for {}: {}", descriptor.id.0, text)
                })?;
                let width = width_text.trim().parse::<u32>().map_err(|_| {
                    format!("invalid resolution for {}: {}", descriptor.id.0, text)
                })?;
                let height = height_text.trim().parse::<u32>().map_err(|_| {
                    format!("invalid resolution for {}: {}", descriptor.id.0, text)
                })?;
                SettingValue::Resolution(ResolutionPreset { width, height })
            }
        };
        Settings::validate_value(descriptor, value)
    }

    pub fn values_snapshot(&self) -> (Vec<SettingValue>, usize) {
        (self.values[..self.len].to_vec(), self.len)
    }
}

fn as_bool(value: SettingValue) -> Result<bool, String> {
    match value {
        SettingValue::Bool(flag) => Ok(flag),
        _ => Err(format!("expected bool, got {:?}", value)),
    }
}

fn as_int(value: SettingValue) -> Result<i32, String> {
    match value {
        SettingValue::Int(number) => Ok(number),
        _ => Err(format!("expected int, got {:?}", value)),
    }
}

fn as_resolution_index(
    value: SettingValue,
    presets: &[ResolutionPreset],
) -> Result<usize, String> {
    let resolution = match value {
        SettingValue::Resolution(resolution) => resolution,
        _ => return Err(format!("expected resolution, got {:?}", value)),
    };
    presets
        .iter()
        .position(|preset| *preset == resolution)
        .ok_or_else(|| format!("resolution {}x{} not in presets", resolution.width, resolution.height))
}

pub fn index_of(id: SettingId) -> Option<usize> {
    (0..setting_count()).find(|&flat| descriptor_at(flat).map(|descriptor| descriptor.id) == Some(id))
}

pub fn index_of_key(key: &str) -> Option<usize> {
    (0..setting_count()).find(|&flat| descriptor_at(flat).map(|descriptor| descriptor.id.0) == Some(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doom::settings::schema::{
        GAMEPLAY_MESSAGES, VIDEO_ASPECT, VIDEO_FOV, VIDEO_RESOLUTION,
    };
    use crate::doom::settings::text;

    #[test]
    fn defaults_round_trip_through_text() {
        let s = Settings::new();
        let text = text::serialize(&s);
        let mut parsed = Settings::new();
        text::parse(&text, &mut parsed).unwrap();
        assert_eq!(s.values_snapshot(), parsed.values_snapshot());
    }

    #[test]
    fn unknown_keys_are_preserved() {
        let mut s = Settings::new();
        text::parse("version=1\nfuture.setting=on\nvideo.fov=100\n", &mut s).unwrap();
        assert_eq!(s.get(VIDEO_FOV), Some(SettingValue::Int(100)));
        assert!(text::serialize(&s).contains("future.setting=on"));
    }

    #[test]
    fn bad_values_are_rejected_without_mutation() {
        let mut s = Settings::new();
        assert!(s.set(VIDEO_FOV, SettingValue::Int(10)).is_err());
        assert_eq!(s.get(VIDEO_FOV), Some(SettingValue::Int(90)));
    }

    #[test]
    fn adjust_wraps_enum_and_clamps_ranges() {
        let mut s = Settings::new();
        s.adjust(VIDEO_ASPECT, 1).unwrap();
        assert_eq!(s.get(VIDEO_ASPECT), Some(SettingValue::Int(1)));
        s.adjust(VIDEO_ASPECT, 1).unwrap();
        assert_eq!(s.get(VIDEO_ASPECT), Some(SettingValue::Int(0)));
        s.adjust(VIDEO_FOV, 1000).unwrap();
        assert_eq!(s.get(VIDEO_FOV), Some(SettingValue::Int(120)));
    }

    #[test]
    fn adjust_toggles_bool() {
        let mut s = Settings::new();
        assert_eq!(s.get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(true)));
        s.adjust(GAMEPLAY_MESSAGES, 1).unwrap();
        assert_eq!(s.get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(false)));
        s.adjust(GAMEPLAY_MESSAGES, 0).unwrap();
        assert_eq!(s.get(GAMEPLAY_MESSAGES), Some(SettingValue::Bool(true)));
    }

    #[test]
    fn resolution_adjust_wraps_presets() {
        let mut s = Settings::new();
        s.adjust(VIDEO_RESOLUTION, 1).unwrap();
        assert_eq!(
            s.get(VIDEO_RESOLUTION),
            Some(SettingValue::Resolution(ResolutionPreset {
                width: 640,
                height: 400
            }))
        );
        s.adjust(VIDEO_RESOLUTION, -1).unwrap();
        assert_eq!(
            s.get(VIDEO_RESOLUTION),
            Some(SettingValue::Resolution(ResolutionPreset {
                width: 320,
                height: 200
            }))
        );
    }

    #[test]
    fn validation_rejects_wrong_variant_and_off_step() {
        let descriptor = descriptor_at(2).expect("FOV descriptor");
        assert!(Settings::validate_value(descriptor, SettingValue::Bool(true)).is_err());
        assert!(Settings::validate_value(descriptor, SettingValue::Int(91)).is_err());
        assert!(Settings::validate_value(descriptor, SettingValue::Int(95)).is_ok());
    }
}
