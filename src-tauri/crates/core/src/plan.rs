//! 변경 계획. 스캔 결과로 만들어지고, 미리보기에서 편집되며, 실행의 유일한 근거가 된다.
//!
//! 계획의 원본은 코어가 가진다. UI는 계획 ID와 편집만 보낸다. (FR-0000-01/02)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::error::CoreError;
use crate::guard::{self, DirectoryStatus};
use crate::hash_cache::HashCache;
use crate::history::Task;
use crate::job::Job;
use crate::model::{DedupeSettings, Directory, Preset, Removal, VersionRemoval, VersionSettings};
use crate::scan::{self, FileEntry};
use crate::tasks::dedupe::{self, DuplicateGroup};
use crate::tasks::versions::{self, VersionGroup};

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
    pub versions: Option<VersionPlan>,
    /// 앞 작업의 편집에 맞춰 뒤 작업을 다시 계산하는 데 쓰는 스캔 결과. UI로 보내지 않는다.
    #[serde(skip)]
    context: Option<Context>,
}

#[derive(Debug, Clone, PartialEq)]
struct Context {
    files: Vec<FileEntry>,
    versions: Option<VersionSettings>,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionPlan {
    pub removal: Removal,
    pub groups: Vec<VersionGroup>,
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
    /// 그룹 하나를 제외하거나 다시 포함한다.
    Group {
        directory_id: String,
        task: Task,
        group_id: String,
        included: bool,
    },
    /// 그룹에서 남길 파일을 바꾼다.
    Keep {
        directory_id: String,
        task: Task,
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
        versions: None,
        context: None,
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
    if preset.dedupe.is_none() && preset.versions.is_none() {
        return skip(plan, SkipDirectory::NoTasks);
    }

    // 보관 폴더에 들어 있는 파일은 다시 대상으로 삼지 않는다. (FR-0003-21)
    let mut skip_dirs = Vec::new();
    if let Some(DedupeSettings {
        removal: Removal::Archive { folder },
        ..
    }) = &preset.dedupe
    {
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
    if let Some(settings) = &preset.dedupe {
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
    }
    plan.context = Some(Context {
        files,
        versions: preset.versions.clone(),
    });
    plan.plan_versions();
    Ok(plan)
}

impl DirectoryPlan {
    /// 파일 최신화 계획을 (다시) 만든다. 중복 제거가 제거하기로 한 파일은 이미 없는 것으로
    /// 보고 뺀다. (FR-0006-04, PRD-0004 Q3: 중복 제거 먼저 → 파일 최신화)
    ///
    /// 다시 만들 때, 파일 구성이 그대로인 그룹은 사용자가 한 편집을 유지한다.
    fn plan_versions(&mut self) {
        let Some(context) = &self.context else {
            return;
        };
        let Some(settings) = &context.versions else {
            return;
        };
        let removed: HashSet<&Path> = self
            .dedupe
            .iter()
            .flat_map(|dedupe| dedupe.groups.iter().filter(|g| g.included))
            .flat_map(|group| group.removals())
            .map(|file| file.path.as_path())
            .collect();
        let remaining = context
            .files
            .iter()
            .filter(|file| !removed.contains(file.path.as_path()));
        let mut groups = versions::find(remaining, settings);

        let previous = self.versions.take().map(|v| v.groups).unwrap_or_default();
        let paths = |g: &VersionGroup| {
            g.files
                .iter()
                .map(|f| f.entry.path.clone())
                .collect::<Vec<_>>()
        };
        for group in &mut groups {
            if let Some(old) = previous
                .iter()
                .find(|old| old.id == group.id && paths(old) == paths(group))
            {
                group.included = old.included;
                group.keep = old.keep.clone();
            }
        }
        self.versions = Some(VersionPlan {
            removal: match settings.removal {
                VersionRemoval::Trash => Removal::Trash,
                VersionRemoval::Archive => Removal::Archive {
                    folder: settings.archive_folder.clone(),
                },
            },
            groups,
        });
    }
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
                task,
                group_id,
                included,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                match task {
                    Task::Dedupe => directory.duplicate_mut(&group_id)?.included = included,
                    Task::Versions => directory.version_mut(&group_id)?.included = included,
                }
                if task == Task::Dedupe {
                    directory.plan_versions();
                }
            }
            PlanEdit::Keep {
                directory_id,
                task,
                group_id,
                keep,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                match task {
                    Task::Dedupe => {
                        let group = directory.duplicate_mut(&group_id)?;
                        let members = group.files.iter().map(|f| &f.path);
                        group.keep = checked_keep(members, keep)?;
                        directory.plan_versions();
                    }
                    Task::Versions => {
                        let group = directory.version_mut(&group_id)?;
                        let members = group.files.iter().map(|f| &f.entry.path);
                        group.keep = checked_keep(members, keep)?;
                    }
                }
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
}

impl DirectoryPlan {
    fn duplicate_mut(&mut self, group_id: &str) -> Result<&mut DuplicateGroup, CoreError> {
        self.dedupe
            .as_mut()
            .and_then(|plan| plan.groups.iter_mut().find(|g| g.id == group_id))
            .ok_or(CoreError::InvalidEdit)
    }

    fn version_mut(&mut self, group_id: &str) -> Result<&mut VersionGroup, CoreError> {
        self.versions
            .as_mut()
            .and_then(|plan| plan.groups.iter_mut().find(|g| g.id == group_id))
            .ok_or(CoreError::InvalidEdit)
    }
}

/// 남길 파일 목록을 검증하고 그룹의 파일 순서로 정리한다.
/// 그룹마다 최소 하나는 남아야 하고, 그룹에 없는 경로는 받지 않는다. (FR-0004-13, FR-0003-12)
fn checked_keep<'a>(
    members: impl Iterator<Item = &'a PathBuf>,
    keep: Vec<PathBuf>,
) -> Result<Vec<PathBuf>, CoreError> {
    let members: Vec<&PathBuf> = members.collect();
    if keep.is_empty() || !keep.iter().all(|path| members.contains(&path)) {
        return Err(CoreError::InvalidEdit);
    }
    Ok(members
        .into_iter()
        .filter(|path| keep.contains(path))
        .cloned()
        .collect())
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
        let mut classify_only = downloads_preset();
        classify_only.dedupe = None;
        classify_only.versions = None;
        assert_eq!(
            skipped(target(temp.path(), Some(classify_only))),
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
                "kind": kind, "directoryId": "d1", "task": "dedupe", "groupId": group.id,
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
            task: Task::Dedupe,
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
            task: Task::Dedupe,
            group_id: "g".into(),
            included: false,
        };
        assert_eq!(plan.apply(unknown), Err(CoreError::InvalidEdit));
    }

    use crate::tasks::versions::tests::write;

    fn versions_preset() -> Preset {
        preset::built_ins().remove(1)
    }

    fn both_preset() -> Preset {
        let mut preset = downloads_preset();
        preset.versions = versions_preset().versions;
        preset
    }

    fn version_groups(plan: &Plan) -> &[VersionGroup] {
        &plan.directories[0].versions.as_ref().unwrap().groups
    }

    fn version_names(group: &VersionGroup) -> Vec<&str> {
        group.files.iter().map(|f| f.entry.name.as_str()).collect()
    }

    #[test]
    fn a_versions_preset_plans_old_versions_for_the_archive_folder() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 12);
        write(temp.path(), "a_v2.txt", 11, 20);
        write(temp.path(), "a_v3.txt", 11, 28);

        let plan = make(target(temp.path(), Some(versions_preset())));

        let directory = &plan.directories[0];
        assert_eq!(directory.skipped, None);
        assert!(directory.dedupe.is_none());
        let versions = directory.versions.as_ref().unwrap();
        assert_eq!(
            versions.removal,
            Removal::Archive {
                folder: "_이전 버전".into()
            }
        );
        assert_eq!(
            version_names(&versions.groups[0]),
            ["a_v1.txt", "a_v2.txt", "a_v3.txt"]
        );
    }

    #[test]
    fn archived_versions_are_not_picked_up_by_the_next_scan() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v3.txt", 11, 28);
        write(temp.path(), "_이전 버전/a_v1_20261112.txt", 11, 12);
        write(temp.path(), "_이전 버전/a_v2_20261120.txt", 11, 20);

        let plan = make(target(temp.path(), Some(versions_preset())));

        assert!(version_groups(&plan).is_empty());
    }

    #[test]
    fn files_that_dedupe_removes_do_not_appear_as_versions() {
        let temp = TempDir::new().unwrap();
        // (1)은 원본과 내용이 같아 중복 제거가 가져간다. (2)는 내용이 다른 새 버전이다.
        fs::write(temp.path().join("보고서.pdf"), "same").unwrap();
        fs::write(temp.path().join("보고서 (1).pdf"), "same").unwrap();
        fs::write(temp.path().join("보고서 (2).pdf"), "newer content").unwrap();

        let mut plan = make(target(temp.path(), Some(both_preset())));

        let duplicate = plan.directories[0].dedupe.as_ref().unwrap().groups[0].clone();
        assert_eq!(duplicate.files.len(), 2);
        assert_eq!(version_groups(&plan).len(), 1);
        assert_eq!(version_groups(&plan)[0].files.len(), 2);
        assert!(!version_names(&version_groups(&plan)[0]).contains(&"보고서 (1).pdf"));

        // 중복 그룹을 제외하면 그 파일이 버전 그룹에 다시 나타난다.
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Dedupe,
            group_id: duplicate.id,
            included: false,
        })
        .unwrap();
        assert_eq!(version_groups(&plan)[0].files.len(), 3);
    }

    #[test]
    fn version_edits_survive_a_recalculation_that_leaves_the_group_unchanged() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("x.bin"), "dup").unwrap();
        fs::write(temp.path().join("y.bin"), "dup").unwrap();
        write(temp.path(), "a_v1.txt", 11, 1);
        write(temp.path(), "a_v2.txt", 11, 2);
        let mut plan = make(target(temp.path(), Some(both_preset())));
        let group = version_groups(&plan)[0].clone();
        let both = group
            .files
            .iter()
            .map(|f| f.entry.path.clone())
            .collect::<Vec<_>>();

        plan.apply(PlanEdit::Keep {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id: group.id.clone(),
            keep: both.clone(),
        })
        .unwrap();
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id: group.id.clone(),
            included: false,
        })
        .unwrap();
        let duplicate_id = plan.directories[0].dedupe.as_ref().unwrap().groups[0]
            .id
            .clone();
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Dedupe,
            group_id: duplicate_id,
            included: false,
        })
        .unwrap();

        assert_eq!(version_groups(&plan)[0].keep, both);
        assert!(!version_groups(&plan)[0].included);
    }

    #[test]
    fn a_version_group_can_never_lose_every_file() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 1);
        write(temp.path(), "a_v2.txt", 11, 2);
        let mut plan = make(target(temp.path(), Some(versions_preset())));
        let group_id = version_groups(&plan)[0].id.clone();
        let keep = |keep| PlanEdit::Keep {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id: group_id.clone(),
            keep,
        };

        assert_eq!(plan.apply(keep(vec![])), Err(CoreError::InvalidEdit));
        let outsider = temp.path().join("other.txt");
        assert_eq!(
            plan.apply(keep(vec![outsider])),
            Err(CoreError::InvalidEdit)
        );
        // 중복 제거 그룹의 ID로는 찾을 수 없다.
        let wrong_task = PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Dedupe,
            group_id: group_id.clone(),
            included: false,
        };
        assert_eq!(plan.apply(wrong_task), Err(CoreError::InvalidEdit));
    }
}
