//! 저장되고 UI와 주고받는 데이터 타입. docs/design/data-model.md와 맞춘다.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::guard::DirectoryStatus;
use crate::history::LastRun;

/// 사용자가 등록한 정리 대상 디렉터리.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    pub id: String,
    pub path: PathBuf,
    pub alias: String,
    pub preset_id: Option<String>,
    #[serde(default)]
    pub include_subdirs: bool,
}

/// 디렉터리와 조회 시점의 접근 상태.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryView {
    #[serde(flatten)]
    pub directory: Directory,
    pub status: DirectoryStatus,
    /// 마지막으로 끝난 실행. 커맨드 계층이 실행 이력에서 채운다. (FR-0002-05)
    pub last_run: Option<LastRun>,
}

/// 사용자가 고칠 수 있는 디렉터리 항목.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEdit {
    pub alias: String,
    pub preset_id: Option<String>,
    pub include_subdirs: bool,
}

/// 어떤 작업을 어떤 설정으로 할지의 묶음. 작업은 설정이 있으면 켜진 것이다.
/// 실행 순서는 중복 제거 → 파일 최신화 → 자동 분류로 고정이다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub built_in: bool,
    pub dedupe: Option<DedupeSettings>,
    pub versions: Option<VersionSettings>,
    pub classify: Option<ClassifySettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeSettings {
    pub keep: DedupeKeep,
    pub min_size_bytes: u64,
    pub removal: Removal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DedupeKeep {
    Oldest,
    Newest,
    ShortestName,
    ShallowestPath,
}

/// 제거 대상의 처리 방식. 영구 삭제는 없다. (FR-0000-03)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Removal {
    Trash,
    Archive { folder: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionSettings {
    pub markers: VersionMarkers,
    pub keep_previous: u32,
    pub archive_folder: String,
    pub removal: VersionRemoval,
    pub strip_marker_from_latest: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionMarkers {
    pub copy_number: bool,
    pub version_suffix: bool,
    pub copy_label: bool,
    pub date_suffix: bool,
    /// 비어 있으면 상태 접미사를 인식하지 않는다.
    pub status_suffix: Vec<String>,
    /// 사용자가 정한 표기. 이름 끝에 맞춰 보는 정규식이다. (FR-0003-07)
    /// 이 항목이 생기기 전에 저장한 프리셋에는 없다.
    #[serde(default)]
    pub custom: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VersionRemoval {
    Archive,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifySettings {
    /// 위에서부터 처음 일치한 규칙 하나만 적용한다.
    pub rules: Vec<ClassifyRule>,
    pub categories: Vec<Category>,
    pub unmatched: Unmatched,
    pub on_conflict: OnConflict,
    pub date_source: DateSource,
    /// 0이면 꺼짐.
    pub skip_recent_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifyRule {
    #[serde(default)]
    pub id: String,
    /// 모두 만족해야 한다(AND).
    pub conditions: Vec<Condition>,
    /// 대상 디렉터리 기준 상대 경로. 변수를 쓸 수 있다.
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Condition {
    Category {
        name: String,
    },
    Extension {
        any_of: Vec<String>,
    },
    Name {
        #[serde(rename = "match")]
        mode: NameMatch,
        text: String,
    },
    ModifiedBefore {
        days: u32,
    },
    Size {
        min_bytes: Option<u64>,
        max_bytes: Option<u64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NameMatch {
    Contains,
    StartsWith,
    EndsWith,
    /// 정규식. 이름의 일부에만 맞아도 되고 대소문자를 가리지 않는다. (FR-0005-04)
    Regex,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Unmatched {
    Leave,
    Move { folder: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnConflict {
    Rename,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DateSource {
    Modified,
    Created,
    /// 사진·동영상에 적힌 촬영 일시. 없으면 수정 시각. (FR-0005-12)
    Captured,
}

/// 디렉터리의 파일 수와 총 용량.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryStats {
    pub files: u64,
    pub bytes: u64,
}
