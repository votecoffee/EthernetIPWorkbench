use crate::{
    capture, eds,
    explicit::{Class3Size, SavedReadOptions, SavedReadSizes, UnconnectedPacketLimit},
    integration,
    model::Settings,
    scanner::Schedule,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub directory: String,
    pub capacity: usize,
    pub rotate_bytes: u64,
    pub rotate_seconds: u64,
    pub gui_capture_seconds: u64,
    pub schedule: Schedule,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_reconnect: bool,
    #[serde(skip_serializing_if = "integration::Options::is_disabled")]
    pub integration: integration::Options,
    #[serde(skip_serializing_if = "Class3Size::is_default")]
    pub cip_class3_size: Class3Size,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cip_class3_reply_size: Option<Class3Size>,
    #[serde(skip_serializing_if = "UnconnectedPacketLimit::is_default")]
    pub cip_unconnected_packet_limit: UnconnectedPacketLimit,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cip_split_on_size_rejection: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cip_reads: Vec<crate::explicit::SavedRead>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operator: Option<crate::operator::Panel>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            directory: "captures".into(),
            capacity: 32_768,
            rotate_bytes: 0,
            rotate_seconds: 0,
            gui_capture_seconds: 0,
            schedule: Schedule::Deadline,
            auto_reconnect: false,
            integration: integration::Options::default(),
            cip_class3_size: Class3Size::default(),
            cip_class3_reply_size: None,
            cip_unconnected_packet_limit: UnconnectedPacketLimit::default(),
            cip_split_on_size_rejection: false,
            cip_reads: Vec::new(),
            operator: None,
        }
    }
}

impl Preferences {
    pub fn class3_reply_size_for_reads(&self) -> Class3Size {
        self.cip_class3_reply_size.unwrap_or(self.cip_class3_size)
    }

    pub fn saved_read_sizes(&self) -> SavedReadSizes {
        SavedReadSizes {
            class3: self.cip_class3_size,
            unconnected: self.cip_unconnected_packet_limit,
        }
    }

    pub fn saved_read_options(&self) -> SavedReadOptions {
        SavedReadOptions {
            sizes: self.saved_read_sizes(),
            split_on_size_rejection: self.cip_split_on_size_rejection,
        }
    }

    pub fn capture_options(&self, directory: PathBuf) -> capture::Options {
        capture::Options {
            directory,
            capacity: self.capacity,
            rotate_bytes: self.rotate_bytes,
            rotate_seconds: self.rotate_seconds,
            duration_seconds: 0,
        }
    }
}

pub fn load_profile(path: &Path) -> Result<(Settings, Option<Preferences>), String> {
    let profile = load_named_profile(path)?;
    Ok((profile.settings, profile.preferences))
}

pub struct NamedProfile {
    pub settings: Settings,
    pub preferences: Option<Preferences>,
    pub eds_profile: Option<eds::Profile>,
}

pub fn load_named_profile(path: &Path) -> Result<NamedProfile, String> {
    let read = || -> Result<_, Box<dyn std::error::Error>> {
        let mut table: toml::Table = toml::from_str(&fs::read_to_string(path)?)?;
        let preferences: Option<Preferences> =
            table.remove("app").map(toml::Value::try_into).transpose()?;
        let eds_profile = table
            .remove("eds_profile")
            .map(toml::Value::try_into)
            .transpose()?;
        if let Some(app) = &preferences {
            crate::explicit::validate_saved_reads(&app.cip_reads)?;
        }
        let settings = toml::Value::Table(table).try_into()?;
        if let Some(panel) = preferences.as_ref().and_then(|app| app.operator.as_ref()) {
            panel.validate(&settings)?;
        }
        Ok(NamedProfile {
            settings,
            preferences,
            eds_profile,
        })
    };
    read().map_err(|error| format!("{}: {error}", path.display()))
}

pub fn profile_text(settings: &Settings, preferences: &Preferences) -> Result<String, String> {
    profile_text_with_eds(settings, preferences, None)
}

pub fn profile_text_with_eds(
    settings: &Settings,
    preferences: &Preferences,
    eds_profile: Option<&eds::Profile>,
) -> Result<String, String> {
    settings.validate()?;
    if let Some(panel) = &preferences.operator {
        panel.validate(settings)?;
    }
    preferences.integration.validate_for(settings)?;
    crate::explicit::validate_saved_reads(&preferences.cip_reads)?;
    if preferences.directory.trim().is_empty() {
        return Err("Enter a capture directory".into());
    }
    if !(1..=1_000_000).contains(&preferences.capacity) {
        return Err("Capture capacity must be between 1 and 1,000,000 samples".into());
    }
    if preferences.gui_capture_seconds > capture::MAX_CAPTURE_SECONDS {
        return Err(format!(
            "GUI capture duration must be 0–{} seconds",
            capture::MAX_CAPTURE_SECONDS
        ));
    }
    let encode = || -> Result<_, toml::ser::Error> {
        let mut value = toml::Value::try_from(settings)?;
        let table = value.as_table_mut().unwrap();
        table.insert("app".into(), toml::Value::try_from(preferences)?);
        if let Some(profile) = eds_profile {
            table.insert("eds_profile".into(), toml::Value::try_from(profile)?);
        }
        toml::to_string_pretty(&value)
    };
    encode().map_err(|error| error.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub settings: Settings,
    pub preferences: Preferences,
    pub device: String,
    pub local: String,
    pub eds_path: String,
    pub profile_path: String,
    pub eds_profiles: Vec<eds::Profile>,
    pub selected_eds: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedDevice {
    pub name: String,
    pub setup: Session,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub selected_device: usize,
    pub devices: Vec<NamedDevice>,
}

impl Workspace {
    pub fn path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(|path| {
                PathBuf::from(path)
                    .join("EIPMaster")
                    .join("last-session.toml")
            })
    }

    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let table: toml::Table = toml::from_str(&text).map_err(io::Error::other)?;
        let workspace: Self = if table.contains_key("devices") {
            table.try_into().map_err(io::Error::other)?
        } else {
            Self {
                selected_device: 0,
                devices: vec![NamedDevice {
                    name: "Device 1".into(),
                    setup: table.try_into().map_err(io::Error::other)?,
                }],
            }
        };
        if workspace.selected_device >= workspace.devices.len() {
            return Err(io::Error::other("Invalid saved device selection"));
        }
        for device in &workspace.devices {
            if device
                .setup
                .selected_eds
                .is_some_and(|index| index >= device.setup.eds_profiles.len())
            {
                return Err(io::Error::other(format!(
                    "Invalid saved EDS selection for {}",
                    device.name
                )));
            }
        }
        Ok(Some(workspace))
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        replace(path, &text)
    }
}

pub fn write_new(path: &Path, text: &str) -> io::Result<()> {
    write_new_bytes(path, text.as_bytes())
}

pub(crate) fn write_new_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let mut id = [0; 8];
    getrandom::fill(&mut id).map_err(|error| io::Error::other(error.to_string()))?;
    let temporary = path.with_file_name(format!(".eipmaster-{:016x}.tmp", u64::from_le_bytes(id)));
    write_new(&temporary, text)?;
    let result = fs::rename(&temporary, path);
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
