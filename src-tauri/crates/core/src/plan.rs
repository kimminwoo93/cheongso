//! 변경 계획. 스캔 결과로 만들어지고, 미리보기에서 편집되며, 실행의 유일한 근거가 된다.
//!
//! 계획의 원본은 코어가 가진다. UI는 계획 ID와 편집만 보낸다. (FR-0000-01/02)

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::error::CoreError;
use crate::guard::{self, DirectoryStatus};
use crate::hash_cache::HashCache;
use crate::history::Task;
use crate::job::Job;
use crate::model::{
    ClassifySettings, DedupeSettings, Directory, Preset, Removal, VersionRemoval, VersionSettings,
};
use crate::scan::{self, FileEntry};
use crate::tasks::classify::{self, Carried, ClassifyMove, ClassifyPlan, Comparisons, Override};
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
    pub classify: Option<ClassifyPlan>,
    /// 앞 작업의 편집에 맞춰 뒤 작업을 다시 계산하는 데 쓰는 스캔 결과. UI로 보내지 않는다.
    #[serde(skip)]
    context: Option<Context>,
}

#[derive(Debug, Clone, PartialEq)]
struct Context {
    root: PathBuf,
    /// 스캔한 시각. 다시 계산해도 "최근 수정", "N일 이전" 판단이 달라지지 않게 고정한다.
    now_ms: i64,
    files: Vec<FileEntry>,
    versions: Option<VersionSettings>,
    classify: Option<ClassifySettings>,
    /// 분류 중 만난 같은 내용의 파일을 처리하는 방식. 프리셋의 중복 제거 설정을 따른다.
    duplicates: Option<Removal>,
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
    /// 분류 항목 하나를 제외하거나 다시 포함한다. (FR-0005-26)
    Move {
        directory_id: String,
        move_id: String,
        included: bool,
    },
    /// 분류 항목 하나의 대상 폴더를 바꾼다. (FR-0005-26)
    Target {
        directory_id: String,
        move_id: String,
        folder: String,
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
        classify: None,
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
    if preset.dedupe.is_none() && preset.versions.is_none() && preset.classify.is_none() {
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
        root: directory.path.clone(),
        now_ms: scan::now_ms(),
        files,
        versions: preset.versions.clone(),
        classify: preset.classify.clone(),
        duplicates: preset.dedupe.as_ref().map(|dedupe| dedupe.removal.clone()),
    });
    plan.plan_versions();
    plan.plan_classify(job)?;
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

    /// 자동 분류 계획을 (다시) 만든다. 앞선 작업이 치우거나 이름을 바꿀 파일은 대상에서 뺀다.
    /// (FR-0006-04: 중복 제거 → 파일 최신화 → 자동 분류)
    ///
    /// 다시 만들 때, 사용자가 제외했거나 대상 폴더를 바꾼 항목은 그대로 유지한다.
    fn plan_classify(&mut self, job: &Job) -> Result<(), CoreError> {
        let Some(context) = self.context.take() else {
            return Ok(());
        };
        // 이미 비교한 내용은 다시 읽지 않는다.
        let compared = self
            .classify
            .as_mut()
            .map(ClassifyPlan::take_comparisons)
            .unwrap_or_default();
        let result = self.classify_with(&context, compared, job);
        self.context = Some(context);
        self.classify = result?;
        Ok(())
    }

    fn classify_with(
        &self,
        context: &Context,
        compared: Comparisons,
        job: &Job,
    ) -> Result<Option<ClassifyPlan>, CoreError> {
        let Some(settings) = &context.classify else {
            return Ok(None);
        };
        let duplicates = self
            .dedupe
            .iter()
            .flat_map(|plan| plan.groups.iter().filter(|g| g.included))
            .flat_map(|group| group.removals())
            .map(|file| file.path.as_path());
        let versions = self
            .versions
            .iter()
            .flat_map(|plan| plan.groups.iter().filter(|g| g.included))
            .flat_map(|group| {
                // 이름이 바뀔 최신본은 실행 시점에 경로가 달라지므로 이번에는 분류하지 않는다.
                let renamed = group.rename().map(|(file, _)| file);
                group.removals().chain(renamed)
            })
            .map(|file| file.entry.path.as_path());
        let handled: HashSet<&Path> = duplicates.chain(versions).collect();
        let remaining = context
            .files
            .iter()
            .filter(|file| !handled.contains(file.path.as_path()));

        let overrides: HashMap<PathBuf, Override> = self
            .classify
            .iter()
            .flat_map(|plan| &plan.moves)
            .map(|item| {
                let edit = Override {
                    included: Some(item.included),
                    folder: item.custom_folder.then(|| item.folder.clone()),
                };
                (item.file.path.clone(), edit)
            })
            .collect();
        classify::plan(
            remaining,
            &context.root,
            settings,
            context.duplicates.as_ref(),
            Carried {
                overrides,
                compared,
            },
            context.now_ms,
            job,
        )
        .map(Some)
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
                    Task::Classify => return Err(CoreError::InvalidEdit),
                }
                if task == Task::Dedupe {
                    directory.plan_versions();
                }
                directory.plan_classify(&Job::silent())?;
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
                    Task::Classify => return Err(CoreError::InvalidEdit),
                }
                directory.plan_classify(&Job::silent())?;
            }
            PlanEdit::Move {
                directory_id,
                move_id,
                included,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                directory.move_mut(&move_id)?.included = included;
                directory.resolve_classify()?;
            }
            PlanEdit::Target {
                directory_id,
                move_id,
                folder,
            } => {
                // 대상 디렉터리를 벗어나는 경로는 받지 않는다. (FR-0005-10)
                let folder = classify::clean_folder(&folder).ok_or(CoreError::InvalidEdit)?;
                let directory = self.directory_mut(&directory_id)?;
                let item = directory.move_mut(&move_id)?;
                item.folder = folder;
                item.custom_folder = true;
                directory.resolve_classify()?;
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

    fn move_mut(&mut self, move_id: &str) -> Result<&mut ClassifyMove, CoreError> {
        self.classify
            .as_mut()
            .and_then(|plan| plan.moves.iter_mut().find(|m| m.id == move_id))
            .ok_or(CoreError::InvalidEdit)
    }

    /// 분류 항목이 바뀐 뒤 이름 충돌과 새 폴더 목록을 다시 계산한다.
    fn resolve_classify(&mut self) -> Result<(), CoreError> {
        match (&mut self.classify, &self.context) {
            (Some(plan), Some(context)) => plan.resolve(&context.root, &Job::silent()),
            _ => Ok(()),
        }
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

    /// 기본 "다운로드 정리"에서 분류를 끈 것. 중복 제거만 본다.
    fn downloads_preset() -> Preset {
        let mut preset = preset::built_ins().remove(0);
        preset.classify = None;
        preset
    }

    fn classify_preset() -> Preset {
        let mut preset = preset::built_ins().remove(0);
        preset.dedupe = None;
        preset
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
        let mut nothing = downloads_preset();
        nothing.dedupe = None;
        assert_eq!(
            skipped(target(temp.path(), Some(nothing))),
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

    fn moves(plan: &Plan) -> Vec<(String, String, bool)> {
        plan.directories[0]
            .classify
            .as_ref()
            .unwrap()
            .moves
            .iter()
            .map(|m| {
                (
                    m.file.name.clone(),
                    format!("{}/{}", m.folder, m.name),
                    m.is_active(),
                )
            })
            .collect()
    }

    fn move_id(plan: &Plan, name: &str) -> String {
        let classify = plan.directories[0].classify.as_ref().unwrap();
        classify
            .moves
            .iter()
            .find(|m| m.file.name == name)
            .unwrap()
            .id
            .clone()
    }

    #[test]
    fn a_classify_preset_plans_moves_into_category_folders() {
        let temp = TempDir::new().unwrap();
        for name in ["a.pdf", "b.jpg", "c.zip"] {
            fs::write(temp.path().join(name), name).unwrap();
        }
        fs::create_dir_all(temp.path().join("기존 폴더")).unwrap();

        let plan = make(target(temp.path(), Some(classify_preset())));

        assert_eq!(
            moves(&plan),
            [
                ("a.pdf".into(), "문서/a.pdf".into(), true),
                ("b.jpg".into(), "이미지/b.jpg".into(), true),
                ("c.zip".into(), "압축 파일/c.zip".into(), true),
            ]
        );
        assert!(plan.directories[0].dedupe.is_none());
    }

    #[test]
    fn files_handled_by_earlier_tasks_are_not_classified() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("x.pdf"), "same").unwrap();
        fs::write(temp.path().join("x (1).pdf"), "same").unwrap();
        write(temp.path(), "보고서_v1.pdf", 11, 1);
        write(temp.path(), "보고서_v2.pdf", 11, 2);
        let mut preset = preset::built_ins().remove(0);
        preset.versions = versions_preset().versions;

        let mut plan = make(target(temp.path(), Some(preset)));

        // 중복 제거가 가져간 x (1).pdf, 최신화가 보관할 보고서_v1.pdf 는 분류하지 않는다.
        let names: Vec<String> = moves(&plan).into_iter().map(|m| m.0).collect();
        assert_eq!(names, ["x.pdf", "보고서_v2.pdf"]);

        // 버전 그룹을 제외하면 두 버전 모두 분류 대상이 된다.
        let group_id = version_groups(&plan)[0].id.clone();
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id,
            included: false,
        })
        .unwrap();
        let names: Vec<String> = moves(&plan).into_iter().map(|m| m.0).collect();
        assert_eq!(names, ["x.pdf", "보고서_v1.pdf", "보고서_v2.pdf"]);
    }

    #[test]
    fn a_move_can_be_excluded_or_sent_to_another_folder() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("a.pdf"), "a").unwrap();
        fs::write(temp.path().join("b.pdf"), "b").unwrap();
        let mut plan = make(target(temp.path(), Some(classify_preset())));

        plan.apply(PlanEdit::Move {
            directory_id: "d1".into(),
            move_id: move_id(&plan, "a.pdf"),
            included: false,
        })
        .unwrap();
        plan.apply(PlanEdit::Target {
            directory_id: "d1".into(),
            move_id: move_id(&plan, "b.pdf"),
            folder: "계약\\2026/".into(),
        })
        .unwrap();

        assert_eq!(
            moves(&plan),
            [
                ("a.pdf".into(), "문서/a.pdf".into(), false),
                ("b.pdf".into(), "계약/2026/b.pdf".into(), true),
            ]
        );
        let classify = plan.directories[0].classify.as_ref().unwrap();
        assert_eq!(classify.new_folders, ["계약", "계약/2026"]);
    }

    #[test]
    fn classify_edits_survive_a_recalculation() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("a.pdf"), "a").unwrap();
        fs::write(temp.path().join("x.bin"), "dup").unwrap();
        fs::write(temp.path().join("y.bin"), "dup").unwrap();
        let mut plan = make(target(temp.path(), Some(preset::built_ins().remove(0))));
        plan.apply(PlanEdit::Target {
            directory_id: "d1".into(),
            move_id: move_id(&plan, "a.pdf"),
            folder: "따로".into(),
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

        assert!(moves(&plan).contains(&("a.pdf".into(), "따로/a.pdf".into(), true)));
    }

    #[test]
    fn a_target_folder_outside_the_directory_is_rejected() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("a.pdf"), "a").unwrap();
        let mut plan = make(target(temp.path(), Some(classify_preset())));
        let id = move_id(&plan, "a.pdf");
        let target = |folder: &str| PlanEdit::Target {
            directory_id: "d1".into(),
            move_id: id.clone(),
            folder: folder.into(),
        };

        for bad in ["../밖", "/tmp", "", "a/../../b"] {
            assert_eq!(
                plan.apply(target(bad)),
                Err(CoreError::InvalidEdit),
                "{bad}"
            );
        }
        assert_eq!(moves(&plan)[0].1, "문서/a.pdf");
        let unknown = PlanEdit::Move {
            directory_id: "d1".into(),
            move_id: "nope".into(),
            included: false,
        };
        assert_eq!(plan.apply(unknown), Err(CoreError::InvalidEdit));
    }
}
