//! 코어의 오류. UI가 문구를 정할 수 있도록 코드와 부가 정보로 직렬화한다.

use serde::Serialize;

use crate::guard::Rejection;
use crate::preset::InvalidReason;

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize)]
#[serde(
    tag = "code",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CoreError {
    /// 대상 디렉터리로 등록할 수 없는 경로.
    #[error("directory cannot be registered: {reason:?}")]
    Rejected { reason: Rejection },
    /// 이미 등록된 디렉터리와 포함 관계. 사용자 확인 후 다시 요청해야 한다.
    #[error("directory overlaps registered directories: {paths:?}")]
    Overlaps { paths: Vec<String> },
    #[error("directory not found")]
    DirectoryNotFound,
    /// 등록은 되어 있지만 지금은 읽을 수 없다.
    #[error("directory is unavailable: {detail}")]
    DirectoryUnavailable { detail: String },
    /// 등록한 디렉터리 밖을 가리키는 경로. (FR-0007-06)
    #[error("path is outside the registered directory")]
    OutsideDirectory,
    #[error("preset not found")]
    PresetNotFound,
    /// 미리보기 계획이 없다. 이미 실행했거나 폐기했다.
    #[error("plan not found")]
    PlanNotFound,
    #[error("run not found")]
    RunNotFound,
    /// 계획에 적용할 수 없는 편집. (예: 그룹의 파일을 모두 제거 대상으로 지정)
    #[error("invalid plan edit")]
    InvalidEdit,
    /// 다른 스캔이나 실행이 진행 중이다. (NFR-0006-02)
    #[error("another job is running")]
    Busy,
    #[error("cancelled")]
    Cancelled,
    #[error("built-in presets are read-only")]
    BuiltInReadOnly,
    #[error("alias must not be empty")]
    InvalidAlias,
    #[error("invalid preset field {field}: {reason:?}")]
    InvalidPreset {
        field: String,
        reason: InvalidReason,
    },
    /// 범위를 벗어난 앱 설정.
    #[error("invalid settings")]
    InvalidSettings,
    #[error("not a preset file: {detail}")]
    InvalidPresetFile { detail: String },
    #[error("unsupported format version {found}")]
    UnsupportedFormat { found: u32 },
    #[error("storage error: {detail}")]
    Storage { detail: String },
}

impl CoreError {
    pub(crate) fn storage(context: &str, error: impl std::fmt::Display) -> Self {
        Self::Storage {
            detail: format!("{context}: {error}"),
        }
    }
}
