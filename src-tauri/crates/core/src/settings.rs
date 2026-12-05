//! 앱 전체에 적용되는 설정. (SCR-06)

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::lang::Language;
use crate::store;

/// 실행 이력을 얼마나 남길지. 기간 안의 실행과 최근 `min_runs`건을 모두 남긴다. (PRD-0000 Q3)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retention {
    pub days: u32,
    pub min_runs: u32,
}

impl Retention {
    pub const MAX_DAYS: u32 = 3650;
    pub const MAX_MIN_RUNS: u32 = 10_000;

    /// 아무것도 지우지 않는다. 설정을 읽지 못했을 때 쓴다.
    pub const KEEP_ALL: Self = Self {
        days: u32::MAX,
        min_runs: u32::MAX,
    };
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            days: 30,
            min_runs: 100,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub history_retention: Retention,
    /// 미리보기 없이 바로 실행하는 "빠른 실행"을 쓸 수 있게 한다. 기본은 꺼짐. (FR-0006-14)
    pub quick_run: bool,
    /// 화면과 알림, 기본 제공 프리셋이 쓰는 언어. 기본은 영어. (PRD-0008)
    pub language: Language,
}

/// 저장 형식. 항목이 빠졌거나 모르는 항목이 있으면 읽지 않는다.
/// 그런 파일을 기본값으로 읽으면 사용자가 늘려 둔 보존 기간이 조용히 줄어든다.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsFile {
    format_version: u32,
    history_retention: Retention,
    /// 이 항목이 생기기 전에 저장한 파일에는 없다. 없으면 꺼진 것으로 읽는다.
    #[serde(default)]
    quick_run: bool,
    /// 이 항목이 생기기 전에 저장한 파일에는 없다. 없으면 영어로 읽는다. (FR-0008-02)
    #[serde(default)]
    language: Language,
}

impl Settings {
    /// 저장된 설정이 없으면 기본값이다. 범위를 벗어난 값이 들어 있으면 오류다.
    pub fn load(data_dir: &Path) -> Result<Self, CoreError> {
        let file: Option<SettingsFile> = store::read(&data_dir.join("settings.json"))?;
        let Some(file) = file else {
            return Ok(Self::default());
        };
        let settings = Self {
            history_retention: file.history_retention,
            quick_run: file.quick_run,
            language: file.language,
        };
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), CoreError> {
        self.validate()?;
        let file = SettingsFile {
            format_version: store::FORMAT_VERSION,
            history_retention: self.history_retention,
            quick_run: self.quick_run,
            language: self.language,
        };
        store::write(&data_dir.join("settings.json"), &file)
    }

    fn validate(&self) -> Result<(), CoreError> {
        let Retention { days, min_runs } = self.history_retention;
        if (1..=Retention::MAX_DAYS).contains(&days) && min_runs <= Retention::MAX_MIN_RUNS {
            Ok(())
        } else {
            Err(CoreError::InvalidSettings)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn retention(days: u32, min_runs: u32) -> Settings {
        Settings {
            history_retention: Retention { days, min_runs },
            quick_run: false,
            language: Language::En,
        }
    }

    #[test]
    fn missing_settings_are_the_defaults() {
        let temp = TempDir::new().unwrap();

        let settings = Settings::load(temp.path()).unwrap();

        assert_eq!(settings, retention(30, 100));
    }

    #[test]
    fn saved_settings_are_read_back() {
        let temp = TempDir::new().unwrap();

        retention(7, 0).save(temp.path()).unwrap();

        assert_eq!(Settings::load(temp.path()).unwrap(), retention(7, 0));
    }

    #[test]
    fn out_of_range_settings_are_refused_and_not_saved() {
        let temp = TempDir::new().unwrap();
        retention(7, 5).save(temp.path()).unwrap();

        for bad in [retention(0, 5), retention(3651, 5), retention(7, 10_001)] {
            assert_eq!(bad.save(temp.path()), Err(CoreError::InvalidSettings));
        }

        assert_eq!(Settings::load(temp.path()).unwrap(), retention(7, 5));
    }

    #[test]
    fn damaged_settings_are_an_error_not_the_defaults() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("settings.json"), "{ not json").unwrap();

        assert!(matches!(
            Settings::load(temp.path()),
            Err(CoreError::Storage { .. })
        ));
    }

    #[test]
    fn out_of_range_values_in_the_file_are_an_error() {
        let temp = TempDir::new().unwrap();
        for retention in [r#"{"days":0,"minRuns":0}"#, r#"{"days":7,"minRuns":10001}"#] {
            let text = format!(r#"{{"formatVersion":1,"historyRetention":{retention}}}"#);
            fs::write(temp.path().join("settings.json"), text).unwrap();

            assert_eq!(Settings::load(temp.path()), Err(CoreError::InvalidSettings));
        }
    }

    #[test]
    fn a_file_with_missing_or_misspelled_keys_is_an_error_not_the_defaults() {
        let temp = TempDir::new().unwrap();
        for text in [
            r#"{"formatVersion":1}"#,
            r#"{"formatVersion":1,"history_retention":{"days":3650,"minRuns":10000}}"#,
            r#"{"formatVersion":1,"historyRetention":{"days":3650}}"#,
            r#"{"formatVersion":1,"historyRetention":{"days":30,"minRuns":100},"extra":1}"#,
        ] {
            fs::write(temp.path().join("settings.json"), text).unwrap();

            assert!(
                matches!(Settings::load(temp.path()), Err(CoreError::Storage { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn quick_run_is_off_until_turned_on_and_older_files_still_load() {
        let temp = TempDir::new().unwrap();
        assert!(!Settings::load(temp.path()).unwrap().quick_run);

        // 이 항목이 생기기 전에 저장한 파일.
        fs::write(
            temp.path().join("settings.json"),
            r#"{"formatVersion":1,"historyRetention":{"days":90,"minRuns":5}}"#,
        )
        .unwrap();
        let loaded = Settings::load(temp.path()).unwrap();
        assert_eq!(loaded, retention(90, 5));

        let on = Settings {
            quick_run: true,
            ..loaded
        };
        on.save(temp.path()).unwrap();
        assert_eq!(Settings::load(temp.path()).unwrap(), on);
    }

    #[test]
    fn the_language_is_english_until_chosen_and_older_files_still_load() {
        let temp = TempDir::new().unwrap();
        assert_eq!(Settings::load(temp.path()).unwrap().language, Language::En);

        // 이 항목이 생기기 전에 저장한 파일. 다른 설정은 그대로 읽힌다. (FR-0008-02, NFR-0008-02)
        fs::write(
            temp.path().join("settings.json"),
            r#"{"formatVersion":1,"historyRetention":{"days":90,"minRuns":5},"quickRun":true}"#,
        )
        .unwrap();
        let loaded = Settings::load(temp.path()).unwrap();
        assert_eq!(loaded.language, Language::En);
        assert_eq!(
            loaded.history_retention,
            Retention {
                days: 90,
                min_runs: 5
            }
        );
        assert!(loaded.quick_run);

        let korean = Settings {
            language: Language::Ko,
            ..loaded
        };
        korean.save(temp.path()).unwrap();
        assert_eq!(Settings::load(temp.path()).unwrap(), korean);
        let saved = fs::read_to_string(temp.path().join("settings.json")).unwrap();
        assert!(saved.contains(r#""language":"ko""#) || saved.contains(r#""language": "ko""#));
    }

    #[test]
    fn an_unknown_language_is_not_read_as_the_default() {
        let temp = TempDir::new().unwrap();
        fs::write(
            temp.path().join("settings.json"),
            r#"{"formatVersion":1,"historyRetention":{"days":90,"minRuns":5},"language":"fr"}"#,
        )
        .unwrap();
        assert!(Settings::load(temp.path()).is_err());
    }
}
