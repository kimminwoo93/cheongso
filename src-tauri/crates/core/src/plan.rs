//! 변경 계획. 스캔 결과로 만들어지고, 미리보기에서 편집되며, 실행의 유일한 근거가 된다.
//!
//! 계획의 원본은 코어가 가진다. UI는 계획 ID와 편집만 보낸다. (FR-0000-01/02)

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::error::CoreError;
use crate::guard::{self, DirectoryStatus};
use crate::hash_cache::HashCache;
use crate::job::Job;
use crate::model::{Directory, Preset, Removal};
use crate::scan;
use crate::tasks::dedupe::{self, DuplicateGroup};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub created_ms: i64,
    pub directories: Vec<DirectoryPlan>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryPlan {
    pub directory_id: String,
    pub alias: String,
    pub path: PathBuf,
    /// 이 디렉터리를 건너뛴 사유. 건너뛰지 않았으면 `None`.
    pub skipped: Option<SkipDirectory>,
    /// 미리보기에서 디렉터리 단위로 제외할 수 있다.
    pub included: bool,
    pub dedupe: Option<DedupePlan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipDirectory {
    NoPreset,
    Unavailable,
    /// 프리셋에 실행할 작업이 켜져 있지 않다.
    NoTasks,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupePlan {
    pub removal: Removal,
    pub groups: Vec<DuplicateGroup>,
}

/// 미리보기에서 사용자가 계획에 가하는 편집.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanEdit {
    /// 디렉터리 전체를 실행에서 제외하거나 다시 포함한다.
    Directory {
        directory_id: String,
        included: bool,
    },
    /// 중복 그룹 하나를 제외하거나 다시 포함한다.
    Group {
        directory_id: String,
        group_id: String,
        included: bool,
    },
    /// 중복 그룹에서 남길 파일을 바꾼다.
    Keep {
        directory_id: String,
        group_id: String,
        keep: Vec<PathBuf>,
    },
}

/// 계획을 만들 디렉터리 하나와 거기에 적용할 프리셋.
pub struct Target {
    pub directory: Directory,
    pub preset: Option<Preset>,
}

/// 디렉터리들을 스캔해 계획을 만든다. 파일을 변경하지 않는다.
pub fn create(targets: &[Target], cache: &HashCache, job: &Job) -> Result<Plan, CoreError> {
    let mut directories = Vec::new();
    for target in targets {
        job.check()?;
        directories.push(plan_directory(target, cache, job)?);
    }
    cache.save();
    Ok(Plan {
        id: Uuid::new_v4().to_string(),
        created_ms: scan::now_ms(),
        directories,
    })
}

fn plan_directory(
    target: &Target,
    cache: &HashCache,
    job: &Job,
) -> Result<DirectoryPlan, CoreError> {
    let directory = &target.directory;
    let mut plan = DirectoryPlan {
        directory_id: directory.id.clone(),
        alias: directory.alias.clone(),
        path: directory.path.clone(),
        skipped: None,
        included: true,
        dedupe: None,
    };
    let skip = |mut plan: DirectoryPlan, reason| {
        plan.skipped = Some(reason);
        plan.included = false;
        Ok(plan)
    };
    let Some(preset) = &target.preset else {
        return skip(plan, SkipDirectory::NoPreset);
    };
    if guard::status(&directory.path) != DirectoryStatus::Ok {
        return skip(plan, SkipDirectory::Unavailable);
    }
    let Some(settings) = &preset.dedupe else {
        return skip(plan, SkipDirectory::NoTasks);
    };

    // 보관 폴더에 들어 있는 파일은 다시 대상으로 삼지 않는다.
    let mut skip_dirs = Vec::new();
    if let Removal::Archive { folder } = &settings.removal {
        skip_dirs.extend(archive_roots(&directory.path, folder));
    }
    if let Some(versions) = &preset.versions {
        skip_dirs.extend(archive_roots(&directory.path, &versions.archive_folder));
    }

    let files = scan::collect(
        &directory.path,
        directory.include_subdirs,
        &skip_dirs,
        job,
        &directory.alias,
    )?;
    let groups = dedupe::find(
        &files,
        settings,
        &directory.path,
        cache,
        job,
        &directory.alias,
    )?;
    plan.dedupe = Some(DedupePlan {
        removal: settings.removal.clone(),
        groups,
    });
    Ok(plan)
}

/// 보관 폴더의 최상위 폴더. `_보관/2026` 이면 `<root>/_보관` 전체를 건너뛴다.
///
/// 디스크의 실제 이름과 비교할 때 유니코드 정규화와 대소문자를 무시한다. macOS가 만든
/// NFD 이름이나 대소문자만 다른 폴더를 놓치면, 이미 보관한 사본이 다시 중복으로 잡혀
/// 원본이 제거 대상이 되기 때문이다. (NFR-0000-07)
fn archive_roots(root: &Path, folder: &str) -> Vec<PathBuf> {
    let fold = |name: &str| name.nfc().collect::<String>().to_lowercase();
    let first = folder.split(['/', '\\']).next().unwrap_or(folder);
    let wanted = fold(first);
    let mut roots = vec![root.join(first)];
    if let Ok(entries) = std::fs::read_dir(root) {
        roots.extend(
            entries
                .flatten()
                .filter(|entry| fold(&entry.file_name().to_string_lossy()) == wanted)
                .map(|entry| entry.path()),
        );
    }
    roots
}

impl Plan {
    pub fn apply(&mut self, edit: PlanEdit) -> Result<(), CoreError> {
        match edit {
            PlanEdit::Directory {
                directory_id,
                included,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                if directory.skipped.is_some() {
                    return Err(CoreError::InvalidEdit);
                }
                directory.included = included;
            }
            PlanEdit::Group {
                directory_id,
                group_id,
                included,
            } => self.group_mut(&directory_id, &group_id)?.included = included,
            PlanEdit::Keep {
                directory_id,
                group_id,
                keep,
            } => {
                let group = self.group_mut(&directory_id, &group_id)?;
                // 그룹마다 최소 하나는 남아야 하고, 그룹에 없는 경로는 받지 않는다. (FR-0004-13)
                let all_members = keep
                    .iter()
                    .all(|k| group.files.iter().any(|f| &f.path == k));
                if keep.is_empty() || !all_members {
                    return Err(CoreError::InvalidEdit);
                }
                group.keep = group
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .filter(|path| keep.contains(path))
                    .collect();
            }
        }
        Ok(())
    }

    fn directory_mut(&mut self, directory_id: &str) -> Result<&mut DirectoryPlan, CoreError> {
        self.directories
            .iter_mut()
            .find(|d| d.directory_id == directory_id)
            .ok_or(CoreError::InvalidEdit)
    }

    fn group_mut(
        &mut self,
        directory_id: &str,
        group_id: &str,
    ) -> Result<&mut DuplicateGroup, CoreError> {
        self.directory_mut(directory_id)?
            .dedupe
            .as_mut()
            .and_then(|dedupe| dedupe.groups.iter_mut().find(|g| g.id == group_id))
            .ok_or(CoreError::InvalidEdit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset;
    use std::fs;
    use tempfile::TempDir;

    fn target(root: &std::path::Path, preset: Option<Preset>) -> Target {
        Target {
            directory: Directory {
                id: "d1".into(),
                path: root.to_path_buf(),
                alias: "테스트".into(),
                preset_id: preset.as_ref().map(|p| p.id.clone()),
                include_subdirs: true,
            },
            preset,
        }
    }

    fn downloads_preset() -> Preset {
        preset::built_ins().remove(0)
    }

    fn make(target: Target) -> Plan {
        create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap()
    }

    fn duplicated() -> TempDir {
        let temp = TempDir::new().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(temp.path().join(name), "duplicate").unwrap();
        }
        fs::write(temp.path().join("unique.txt"), "unique").unwrap();
        temp
    }

    #[test]
    fn creating_a_plan_finds_groups_and_changes_nothing() {
        let temp = duplicated();
        let before: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();

        let plan = make(target(temp.path(), Some(downloads_preset())));

        let directory = &plan.directories[0];
        assert_eq!((directory.skipped, directory.included), (None, true));
        let dedupe = directory.dedupe.as_ref().unwrap();
        assert_eq!(dedupe.removal, Removal::Trash);
        assert_eq!(dedupe.groups.len(), 1);
        assert_eq!(dedupe.groups[0].files.len(), 3);
        let after: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn directories_that_cannot_run_are_skipped_with_a_reason() {
        let temp = duplicated();
        let skipped = |target| {
            let plan = make(target);
            assert!(!plan.directories[0].included);
            assert!(plan.directories[0].dedupe.is_none());
            plan.directories[0].skipped
        };

        assert_eq!(
            skipped(target(temp.path(), None)),
            Some(SkipDirectory::NoPreset)
        );
        assert_eq!(
            skipped(target(&temp.path().join("gone"), Some(downloads_preset()))),
            Some(SkipDirectory::Unavailable)
        );
        let versions_only = preset::built_ins().remove(1);
        assert_eq!(
            skipped(target(temp.path(), Some(versions_only))),
            Some(SkipDirectory::NoTasks)
        );
    }

    #[test]
    fn files_in_the_archive_folder_are_not_scanned_again() {
        let temp = duplicated();
        fs::create_dir_all(temp.path().join("_중복")).unwrap();
        fs::write(temp.path().join("_중복/old.txt"), "duplicate").unwrap();
        let mut preset = downloads_preset();
        preset.dedupe.as_mut().unwrap().removal = Removal::Archive {
            folder: "_중복".into(),
        };

        let plan = make(target(temp.path(), Some(preset)));

        let groups = &plan.directories[0].dedupe.as_ref().unwrap().groups;
        assert_eq!(groups[0].files.len(), 3);
    }

    #[test]
    fn the_archive_folder_is_recognised_despite_case_and_unicode_form() {
        for on_disk in ["_DUP", "_du\u{0301}p"] {
            let temp = duplicated();
            // 파일 시스템이 이름을 바꿔 저장해도(정규화) 건너뛰어야 한다.
            fs::create_dir_all(temp.path().join(on_disk)).unwrap();
            fs::write(temp.path().join(on_disk).join("old.txt"), "duplicate").unwrap();
            let mut preset = downloads_preset();
            let folder = if on_disk == "_DUP" {
                "_dup"
            } else {
                "_d\u{FA}p"
            };
            preset.dedupe.as_mut().unwrap().removal = Removal::Archive {
                folder: folder.into(),
            };

            let plan = make(target(temp.path(), Some(preset)));

            let groups = &plan.directories[0].dedupe.as_ref().unwrap().groups;
            assert_eq!(groups[0].files.len(), 3, "{on_disk}");
        }
    }

    #[test]
    fn edits_exclude_groups_and_change_the_kept_file() {
        let temp = duplicated();
        let mut plan = make(target(temp.path(), Some(downloads_preset())));
        let group = plan.directories[0].dedupe.as_ref().unwrap().groups[0].clone();
        let edit = |kind: &str, extra: serde_json::Value| -> PlanEdit {
            let mut value = serde_json::json!({
                "kind": kind, "directoryId": "d1", "groupId": group.id,
            });
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value(value).unwrap()
        };
        let current = |plan: &Plan| plan.directories[0].dedupe.as_ref().unwrap().groups[0].clone();

        plan.apply(edit("group", serde_json::json!({"included": false})))
            .unwrap();
        assert!(!current(&plan).included);

        let two = vec![group.files[2].path.clone(), group.files[0].path.clone()];
        plan.apply(edit("keep", serde_json::json!({"keep": two})))
            .unwrap();
        // 남길 파일은 그룹의 파일 순서로 정리된다.
        assert_eq!(
            current(&plan).keep,
            vec![group.files[0].path.clone(), group.files[2].path.clone()]
        );
        assert_eq!(current(&plan).removals().count(), 1);

        plan.apply(edit("directory", serde_json::json!({"included": false})))
            .unwrap();
        assert!(!plan.directories[0].included);
    }

    #[test]
    fn a_group_can_never_lose_every_file() {
        let temp = duplicated();
        let mut plan = make(target(temp.path(), Some(downloads_preset())));
        let group = plan.directories[0].dedupe.as_ref().unwrap().groups[0].clone();
        let keep = |keep: Vec<PathBuf>| PlanEdit::Keep {
            directory_id: "d1".into(),
            group_id: group.id.clone(),
            keep,
        };

        assert_eq!(plan.apply(keep(vec![])), Err(CoreError::InvalidEdit));
        let outsider = temp.path().join("unique.txt");
        assert_eq!(
            plan.apply(keep(vec![outsider])),
            Err(CoreError::InvalidEdit)
        );
        assert_eq!(
            plan.directories[0].dedupe.as_ref().unwrap().groups[0].keep,
            group.keep
        );
    }

    #[test]
    fn edits_for_unknown_targets_or_skipped_directories_are_rejected() {
        let temp = duplicated();
        let mut plan = make(target(temp.path(), None));
        let include = PlanEdit::Directory {
            directory_id: "d1".into(),
            included: true,
        };
        assert_eq!(plan.apply(include), Err(CoreError::InvalidEdit));
        let unknown = PlanEdit::Group {
            directory_id: "nope".into(),
            group_id: "g".into(),
            included: false,
        };
        assert_eq!(plan.apply(unknown), Err(CoreError::InvalidEdit));
    }
}
