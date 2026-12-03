//! 앱 데이터의 저장과 읽기. JSON 파일, 임시 파일에 쓴 뒤 rename으로 교체. (ADR-0002)

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreError;
use crate::model::{Directory, Preset};

pub const FORMAT_VERSION: u32 = 1;
pub const PRESET_FILE_KIND: &str = "cheongso-preset";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DirectoriesFile {
    format_version: u32,
    directories: Vec<Directory>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresetsFile {
    format_version: u32,
    presets: Vec<Preset>,
}

/// 내보낸 프리셋 파일. (FR-0002-26)
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresetExport {
    format_version: u32,
    kind: String,
    preset: Preset,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn load_directories(&self) -> Result<Vec<Directory>, CoreError> {
        let file: Option<DirectoriesFile> = read(&self.dir.join("directories.json"))?;
        Ok(file.map(|f| f.directories).unwrap_or_default())
    }

    pub fn save_directories(&self, directories: &[Directory]) -> Result<(), CoreError> {
        let file = DirectoriesFile {
            format_version: FORMAT_VERSION,
            directories: directories.to_vec(),
        };
        write(&self.dir.join("directories.json"), &file)
    }

    pub fn load_presets(&self) -> Result<Vec<Preset>, CoreError> {
        let file: Option<PresetsFile> = read(&self.dir.join("presets.json"))?;
        Ok(file.map(|f| f.presets).unwrap_or_default())
    }

    pub fn save_presets(&self, presets: &[Preset]) -> Result<(), CoreError> {
        let file = PresetsFile {
            format_version: FORMAT_VERSION,
            presets: presets.to_vec(),
        };
        write(&self.dir.join("presets.json"), &file)
    }
}

pub fn export_preset(preset: &Preset, destination: &Path) -> Result<(), CoreError> {
    let file = PresetExport {
        format_version: FORMAT_VERSION,
        kind: PRESET_FILE_KIND.into(),
        preset: preset.clone(),
    };
    write(destination, &file)
}

pub fn import_preset(source: &Path) -> Result<Preset, CoreError> {
    let not_a_preset = |detail: String| CoreError::InvalidPresetFile { detail };
    let text = fs::read_to_string(source).map_err(|e| not_a_preset(e.to_string()))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| not_a_preset(e.to_string()))?;
    if value["kind"] != PRESET_FILE_KIND {
        return Err(not_a_preset("kind".into()));
    }
    check_version(&value)?;
    let file: PresetExport =
        serde_json::from_value(value).map_err(|e| not_a_preset(e.to_string()))?;
    Ok(file.preset)
}

/// 파일이 없으면 `None`. 읽을 수 없거나 형식이 맞지 않으면 오류다.
/// 손상된 파일을 빈 데이터로 취급하면 다음 저장 때 덮어써 버리므로 오류로 알린다.
pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, CoreError> {
    let name = path.display().to_string();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(CoreError::storage(&name, e)),
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| CoreError::storage(&name, e))?;
    check_version(&value)?;
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| CoreError::storage(&name, e))
}

fn check_version(value: &Value) -> Result<(), CoreError> {
    match value["formatVersion"].as_u64() {
        Some(found) if found <= FORMAT_VERSION as u64 && found >= 1 => Ok(()),
        Some(found) => Err(CoreError::UnsupportedFormat {
            found: found as u32,
        }),
        None => Err(CoreError::UnsupportedFormat { found: 0 }),
    }
}

pub(crate) fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    let name = path.display().to_string();
    let fail = |e: std::io::Error| CoreError::storage(&name, e);
    let json = serde_json::to_vec_pretty(value).map_err(|e| CoreError::storage(&name, e))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut file = fs::File::create(&temporary).map_err(fail)?;
    file.write_all(&json).map_err(fail)?;
    file.sync_all().map_err(fail)?;
    drop(file);
    fs::rename(&temporary, path).map_err(fail)
}
