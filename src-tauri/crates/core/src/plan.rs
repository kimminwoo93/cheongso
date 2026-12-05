//! 변경 계획. 스캔 결과로 만들어지고, 미리보기에서 편집되며, 실행의 유일한 근거가 된다.
//!
//! 계획의 원본은 코어가 가진다. UI는 계획 ID와 편집만 보낸다. (FR-0000-01/02)

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::error::CoreError;
use crate::guard::{self, DirectoryStatus, Policy};
use crate::hash_cache::HashCache;
use crate::history::Task;
use crate::job::Job;
use crate::lang::Language;
use crate::model::{
    ClassifySettings, DedupeKeep, DedupeSettings, Directory, Preset, Removal, VersionRemoval,
    VersionSettings,
};
use crate::preset;
use crate::scan::{self, FileEntry};
use crate::tasks::classify::{
    self, Captures, Carried, ClassifyMove, ClassifyPlan, Comparisons, Override,
};
use crate::tasks::dedupe::{self, DuplicateGroup};
use crate::tasks::versions::{self, VersionGroup};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub created_ms: i64,
    pub directories: Vec<DirectoryPlan>,
    /// 함께 정리하는 디렉터리 가운데 한쪽이 다른 쪽을 포함하는 쌍. (FR-0006-06)
    pub overlaps: Vec<Overlap>,
    /// 디렉터리 사이의 중복. 사용자가 찾으라고 했을 때만 있다. (FR-0004-06)
    pub cross: Option<CrossPlan>,
    /// 계획을 만들 때의 언어. 프리셋을 바꿔 다시 살펴볼 때도 이 언어를 쓴다. (FR-0008-14)
    #[serde(skip)]
    pub language: Language,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossPlan {
    pub groups: Vec<CrossGroup>,
}

/// 서로 다른 디렉터리에 있는, 내용이 같은 파일들.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGroup {
    pub id: String,
    pub size: u64,
    pub files: Vec<CrossFile>,
    /// 남길 파일의 경로. 항상 하나 이상이다.
    pub keep: Vec<PathBuf>,
    pub included: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossFile {
    /// 이 파일을 다루는 디렉터리. 제거할 때 그 디렉터리의 중복 처리 방식을 따른다.
    pub directory_id: String,
    #[serde(flatten)]
    pub entry: FileEntry,
}

impl CrossGroup {
    pub fn removals(&self) -> impl Iterator<Item = &CrossFile> {
        self.files
            .iter()
            .filter(|f| !self.keep.contains(&f.entry.path))
    }
}

/// `outer`가 하위 폴더까지 다루는데 `inner`가 그 안에 있다. 같은 파일이 두 계획에 들어간다.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overlap {
    pub outer: String,
    pub inner: String,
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
    /// 이 계획을 만든 프리셋. 프리셋 없이 건너뛴 디렉터리에는 없다.
    pub preset: Option<PlanPreset>,
    /// 이번 실행에서만 끈 작업. 프리셋은 바뀌지 않는다. (FR-0006-05/11)
    pub excluded_tasks: Vec<Task>,
    pub dedupe: Option<DedupePlan>,
    pub versions: Option<VersionPlan>,
    pub classify: Option<ClassifyPlan>,
    /// 디렉터리 사이의 중복으로 이 디렉터리에서 치우기로 한 파일. 뒤 작업의 대상에서 뺀다.
    #[serde(skip)]
    cross_removed: HashSet<PathBuf>,
    /// 하위 폴더까지 다루는가. 포함 관계 경고에 쓴다.
    #[serde(skip)]
    include_subdirs: bool,
    /// 앞 작업의 편집에 맞춰 뒤 작업을 다시 계산하는 데 쓰는 스캔 결과. UI로 보내지 않는다.
    #[serde(skip)]
    context: Option<Context>,
}

/// 계획에 쓴 프리셋.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreset {
    pub id: String,
    pub name: String,
    /// 디렉터리에 연결된 프리셋이 아니라 이번 실행에만 쓰는 프리셋이다. (FR-0006-05)
    pub temporary: bool,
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
    /// 중복으로 다루는 가장 작은 크기. 프리셋의 중복 제거 설정을 따른다.
    min_dedupe_bytes: u64,
    /// 이 디렉터리의 보관 폴더들. 스캔에서 건너뛴다.
    archive_roots: Vec<PathBuf>,
    /// 계획을 만들 때의 언어.
    language: Language,
    /// 사용자가 버전 그룹에 한 편집. 그룹 ID로 찾는다. 계획을 다시 계산해도 남는다.
    version_edits: HashMap<String, VersionEdit>,
    /// 사용자가 분류 항목에 한 편집. 파일 경로로 찾는다. 항목이 계획에서 빠졌다가
    /// 다시 들어와도 남는다.
    overrides: HashMap<PathBuf, Override>,
}

/// 사용자가 버전 그룹에 한 편집과, 그때 그룹에 있던 파일.
#[derive(Debug, Clone, PartialEq, Default)]
struct VersionEdit {
    included: Option<bool>,
    keep: Option<Vec<PathBuf>>,
    members: Vec<PathBuf>,
}

impl VersionEdit {
    /// 다시 계산한 그룹에 편집을 입힌다.
    ///
    /// 그룹의 파일 구성이 편집할 때와 같으면 그대로 적용한다. 달라졌으면 사용자가 보지
    /// 못한 구성이므로 파일을 덜 치우는 쪽으로만 적용한다: 제외는 유지하고, 남기기로 한
    /// 파일은 기본으로 남는 파일에 더한다. 포함하겠다는 결정은 적용하지 않는다.
    fn apply(&self, group: &mut VersionGroup) {
        let members: Vec<PathBuf> = group.files.iter().map(|f| f.entry.path.clone()).collect();
        let unchanged = members == self.members;
        match self.included {
            Some(false) => group.included = false,
            Some(true) if unchanged => group.included = true,
            _ => {}
        }
        if let Some(keep) = &self.keep {
            let kept: Vec<PathBuf> = members
                .into_iter()
                .filter(|path| keep.contains(path) || (!unchanged && group.keep.contains(path)))
                .collect();
            if !kept.is_empty() {
                group.keep = kept;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipDirectory {
    NoPreset,
    /// 프리셋의 설정이 잘못됐다. 저장할 때 걸러지므로 앱 밖에서 고친 프리셋에서만 생긴다.
    /// 잘못된 규칙을 빼고 실행하면 파일이 엉뚱한 폴더로 갈 수 있어서 통째로 건너뛴다.
    InvalidPreset,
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
    /// 디렉터리 사이의 중복 그룹 하나를 제외하거나 다시 포함한다. (FR-0004-06)
    CrossGroup { group_id: String, included: bool },
    /// 디렉터리 사이의 중복 그룹에서 남길 파일을 바꾼다.
    CrossKeep {
        group_id: String,
        keep: Vec<PathBuf>,
    },
    /// 작업 하나를 통째로 제외하거나 다시 포함한다. (FR-0006-11)
    Task {
        directory_id: String,
        task: Task,
        included: bool,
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
    /// 계획이 만들어 내는 폴더 이름의 언어. 계획에 남아, 만든 뒤에 설정을 바꿔도
    /// 미리보기에 보인 이름 그대로 실행한다. (FR-0008-10/14)
    pub language: Language,
}

/// 디렉터리들을 스캔해 계획을 만든다. 파일을 변경하지 않는다.
///
/// 디렉터리들은 동시에 스캔한다. (NFR-0006-01) 결과의 순서는 `targets`의 순서다.
pub fn create(targets: &[Target], cache: &HashCache, job: &Job) -> Result<Plan, CoreError> {
    let directories = targets
        .par_iter()
        .map(|target| {
            job.check()?;
            plan_or_skip(target, cache, job)
        })
        .collect::<Result<Vec<_>, _>>();
    cache.save();
    let directories = directories?;
    Ok(Plan {
        id: Uuid::new_v4().to_string(),
        created_ms: scan::now_ms(),
        overlaps: overlaps(&directories),
        directories,
        cross: None,
        language: targets
            .first()
            .map(|target| target.language)
            .unwrap_or_default(),
    })
}

/// 스캔하다 읽지 못하게 된 디렉터리 하나가 나머지를 막지 않게 한다. (FR-0006-22)
fn plan_or_skip(target: &Target, cache: &HashCache, job: &Job) -> Result<DirectoryPlan, CoreError> {
    match plan_directory(target, cache, job) {
        Err(CoreError::Cancelled) => Err(CoreError::Cancelled),
        Err(_) => Ok(DirectoryPlan {
            preset: target.preset.as_ref().map(|preset| PlanPreset {
                id: preset.id.clone(),
                name: preset.name.clone(),
                temporary: false,
            }),
            ..DirectoryPlan::skipped(&target.directory, SkipDirectory::Unavailable)
        }),
        planned => planned,
    }
}

/// 실행 대상 디렉터리들 사이의 포함 관계. 바깥쪽이 하위 폴더를 다루지 않으면 겹치지 않는다.
fn overlaps(plans: &[DirectoryPlan]) -> Vec<Overlap> {
    let policy = Policy::for_current_os();
    let runnable: Vec<&DirectoryPlan> =
        plans.iter().filter(|plan| plan.skipped.is_none()).collect();
    let mut found = Vec::new();
    for outer in runnable.iter().filter(|d| d.include_subdirs) {
        let outer_key = policy.key(&outer.path);
        for inner in &runnable {
            let inner_key = policy.key(&inner.path);
            if inner_key.len() > outer_key.len() && inner_key.starts_with(&outer_key) {
                found.push(Overlap {
                    outer: outer.directory_id.clone(),
                    inner: inner.directory_id.clone(),
                });
            }
        }
    }
    found
}

fn plan_directory(
    target: &Target,
    cache: &HashCache,
    job: &Job,
) -> Result<DirectoryPlan, CoreError> {
    let directory = &target.directory;
    let mut plan = DirectoryPlan::blank(directory);
    let skip = |_: DirectoryPlan, reason| Ok(DirectoryPlan::skipped(directory, reason));
    let Some(preset) = &target.preset else {
        return skip(plan, SkipDirectory::NoPreset);
    };
    let used = Some(PlanPreset {
        id: preset.id.clone(),
        name: preset.name.clone(),
        temporary: false,
    });
    let skip = |plan, reason| {
        skip(plan, reason).map(|skipped| DirectoryPlan {
            preset: used.clone(),
            ..skipped
        })
    };
    if preset::validate(preset).is_err() {
        return skip(plan, SkipDirectory::InvalidPreset);
    }
    if guard::status(&directory.path) != DirectoryStatus::Ok {
        return skip(plan, SkipDirectory::Unavailable);
    }
    if preset.dedupe.is_none() && preset.versions.is_none() && preset.classify.is_none() {
        return skip(plan, SkipDirectory::NoTasks);
    }
    plan.preset = used.clone();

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
        min_dedupe_bytes: preset.dedupe.as_ref().map_or(0, |d| d.min_size_bytes),
        archive_roots: skip_dirs,
        language: target.language,
        version_edits: HashMap::new(),
        overrides: HashMap::new(),
    });
    plan.plan_versions();
    plan.plan_classify(job)?;
    Ok(plan)
}

impl DirectoryPlan {
    fn blank(directory: &Directory) -> Self {
        Self {
            directory_id: directory.id.clone(),
            alias: directory.alias.clone(),
            path: directory.path.clone(),
            skipped: None,
            included: true,
            preset: None,
            excluded_tasks: Vec::new(),
            dedupe: None,
            versions: None,
            classify: None,
            cross_removed: HashSet::new(),
            include_subdirs: directory.include_subdirs,
            context: None,
        }
    }

    fn skipped(directory: &Directory, reason: SkipDirectory) -> Self {
        Self {
            skipped: Some(reason),
            included: false,
            ..Self::blank(directory)
        }
    }

    /// 디렉터리 사이의 중복 탐지에 참여하면 그 스캔 결과: 실행에 포함되어 있고 중복 제거가
    /// 켜져 있어야 한다.
    fn cross_context(&self) -> Option<&Context> {
        let joins = self.included && self.skipped.is_none() && self.dedupe.is_some();
        self.context
            .as_ref()
            .filter(|_| joins && self.runs(Task::Dedupe))
    }

    /// 이번 실행에서 이 작업을 수행하는가.
    pub fn runs(&self, task: Task) -> bool {
        !self.excluded_tasks.contains(&task)
    }

    /// 실행할 중복 그룹과 그 처리 방식.
    pub fn duplicate_groups(&self) -> impl Iterator<Item = (&Removal, &DuplicateGroup)> {
        self.dedupe
            .iter()
            .filter(|_| self.runs(Task::Dedupe))
            .flat_map(|plan| plan.groups.iter().map(move |group| (&plan.removal, group)))
            .filter(|(_, group)| group.included)
    }

    /// 실행할 버전 그룹과 그 처리 방식.
    pub fn version_groups(&self) -> impl Iterator<Item = (&Removal, &VersionGroup)> {
        self.versions
            .iter()
            .filter(|_| self.runs(Task::Versions))
            .flat_map(|plan| plan.groups.iter().map(move |group| (&plan.removal, group)))
            .filter(|(_, group)| group.included)
    }

    /// 실행할 분류 항목.
    pub fn moves(&self) -> impl Iterator<Item = (&ClassifyPlan, &ClassifyMove)> {
        self.classify
            .iter()
            .filter(|_| self.runs(Task::Classify))
            .flat_map(|plan| plan.moves.iter().map(move |item| (plan, item)))
            .filter(|(_, item)| item.is_active())
    }

    /// 파일 최신화 계획을 (다시) 만든다. 중복 제거가 제거하기로 한 파일은 이미 없는 것으로
    /// 보고 뺀다. (FR-0006-04, PRD-0004 Q3: 중복 제거 먼저 → 파일 최신화)
    ///
    /// 다시 만들 때 사용자가 한 편집을 다시 입힌다. ([`VersionEdit::apply`])
    fn plan_versions(&mut self) {
        let Some(context) = &self.context else {
            return;
        };
        let Some(settings) = &context.versions else {
            return;
        };
        let removed: HashSet<&Path> = self
            .duplicate_groups()
            .flat_map(|(_, group)| group.removals())
            .map(|file| file.path.as_path())
            .chain(self.cross_removed.iter().map(PathBuf::as_path))
            .collect();
        let remaining = context
            .files
            .iter()
            .filter(|file| !removed.contains(file.path.as_path()));
        let mut groups = versions::find(remaining, settings);

        for group in &mut groups {
            if let Some(edit) = context.version_edits.get(&group.id) {
                edit.apply(group);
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
    /// 그 파일이 앞 작업의 대상이 되어 계획에서 빠졌다가 돌아와도 마찬가지다.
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
        // 이미 읽은 촬영 날짜도 다시 읽지 않는다.
        let captured = self
            .classify
            .as_mut()
            .map(ClassifyPlan::take_captures)
            .unwrap_or_default();
        let result = self.classify_with(&context, compared, captured, job);
        self.context = Some(context);
        self.classify = result?;
        Ok(())
    }

    fn classify_with(
        &self,
        context: &Context,
        compared: Comparisons,
        captured: Captures,
        job: &Job,
    ) -> Result<Option<ClassifyPlan>, CoreError> {
        let Some(settings) = &context.classify else {
            return Ok(None);
        };
        let duplicates = self
            .duplicate_groups()
            .flat_map(|(_, group)| group.removals())
            .map(|file| file.path.as_path());
        let versions = self
            .version_groups()
            .flat_map(|(_, group)| {
                // 이름이 바뀔 최신본은 실행 시점에 경로가 달라지므로 이번에는 분류하지 않는다.
                let renamed = group.rename().map(|(file, _)| file);
                group.removals().chain(renamed)
            })
            .map(|file| file.entry.path.as_path());
        let handled: HashSet<&Path> = duplicates
            .chain(versions)
            .chain(self.cross_removed.iter().map(PathBuf::as_path))
            .collect();
        let remaining = context
            .files
            .iter()
            .filter(|file| !handled.contains(file.path.as_path()));

        // 이번 실행에서 중복 제거를 껐으면 분류도 내용이 같다는 이유로 파일을 치우지 않는다.
        let duplicates = context
            .duplicates
            .as_ref()
            .filter(|_| self.runs(Task::Dedupe));
        classify::plan(
            remaining,
            &context.root,
            settings,
            duplicates,
            Carried {
                overrides: context.overrides.clone(),
                compared,
                captured,
                directory: self.alias.clone(),
                language: context.language,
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
        // 디렉터리 안의 중복 제거가 달라지면 디렉터리 사이의 중복은 근거가 달라진다.
        // 낡은 결과로 파일을 치우지 않도록 버리고, 사용자가 다시 찾게 한다. 편집이 도중에
        // 실패해도 버린다.
        let stales_cross = matches!(
            &edit,
            PlanEdit::Directory { .. }
                | PlanEdit::Group {
                    task: Task::Dedupe,
                    ..
                }
                | PlanEdit::Keep {
                    task: Task::Dedupe,
                    ..
                }
                | PlanEdit::Task {
                    task: Task::Dedupe,
                    ..
                }
        );
        let known = self
            .directory_of(&edit)
            .is_none_or(|id| self.directories.iter().any(|d| d.directory_id == id));
        let dropped = stales_cross && known && self.cross.take().is_some();
        let applied = self.edit(edit);
        if dropped {
            self.sync_cross()?;
        }
        applied
    }

    /// 편집이 가리키는 디렉터리.
    fn directory_of<'a>(&self, edit: &'a PlanEdit) -> Option<&'a str> {
        match edit {
            PlanEdit::Directory { directory_id, .. }
            | PlanEdit::Group { directory_id, .. }
            | PlanEdit::Keep { directory_id, .. }
            | PlanEdit::Task { directory_id, .. }
            | PlanEdit::Move { directory_id, .. }
            | PlanEdit::Target { directory_id, .. } => Some(directory_id),
            PlanEdit::CrossGroup { .. } | PlanEdit::CrossKeep { .. } => None,
        }
    }

    fn edit(&mut self, edit: PlanEdit) -> Result<(), CoreError> {
        match edit {
            PlanEdit::CrossGroup { group_id, included } => {
                self.cross_mut(&group_id)?.included = included;
                self.sync_cross()?;
            }
            PlanEdit::CrossKeep { group_id, keep } => {
                let group = self.cross_mut(&group_id)?;
                let members = group.files.iter().map(|f| &f.entry.path);
                group.keep = checked_keep(members, keep)?;
                self.sync_cross()?;
            }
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
                    Task::Versions => {
                        directory.version_mut(&group_id)?.included = included;
                        directory.remember_version(&group_id)?.included = Some(included);
                    }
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
                        let kept = group.keep.clone();
                        directory.remember_version(&group_id)?.keep = Some(kept);
                    }
                    Task::Classify => return Err(CoreError::InvalidEdit),
                }
                directory.plan_classify(&Job::silent())?;
            }
            PlanEdit::Task {
                directory_id,
                task,
                included,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                let planned = match task {
                    Task::Dedupe => directory.dedupe.is_some(),
                    Task::Versions => directory.versions.is_some(),
                    Task::Classify => directory.classify.is_some(),
                };
                if !planned {
                    return Err(CoreError::InvalidEdit);
                }
                directory
                    .excluded_tasks
                    .retain(|excluded| *excluded != task);
                if !included {
                    directory.excluded_tasks.push(task);
                }
                // 앞 작업을 끄면 그 작업이 치우려던 파일이 뒤 작업의 대상으로 돌아온다.
                if task == Task::Dedupe {
                    directory.plan_versions();
                }
                if task != Task::Classify {
                    directory.plan_classify(&Job::silent())?;
                }
            }
            PlanEdit::Move {
                directory_id,
                move_id,
                included,
            } => {
                let directory = self.directory_mut(&directory_id)?;
                directory.move_mut(&move_id)?.included = included;
                directory.remember_move(&move_id)?.included = Some(included);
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
                item.folder = folder.clone();
                item.custom_folder = true;
                directory.remember_move(&move_id)?.folder = Some(folder);
                directory.resolve_classify()?;
            }
        }
        Ok(())
    }

    fn cross_mut(&mut self, group_id: &str) -> Result<&mut CrossGroup, CoreError> {
        self.cross
            .as_mut()
            .and_then(|plan| plan.groups.iter_mut().find(|g| g.id == group_id))
            .ok_or(CoreError::InvalidEdit)
    }

    /// 디렉터리 하나를 다른 프리셋으로 다시 살펴본다. 저장된 연결은 바꾸지 않는다. (FR-0006-05)
    ///
    /// 그 디렉터리에 한 편집과 작업 끄기는 사라진다. 디렉터리 사이의 중복을 찾은 결과도
    /// 버린다. 취소하면 계획은 그대로다.
    pub fn swap_preset(
        &mut self,
        target: &Target,
        cache: &HashCache,
        job: &Job,
    ) -> Result<(), CoreError> {
        let index = self
            .directories
            .iter()
            .position(|directory| directory.directory_id == target.directory.id)
            .ok_or(CoreError::InvalidEdit)?;
        if target.preset.is_none() {
            return Err(CoreError::PresetNotFound);
        }
        // 그 사이 언어 설정이 바뀌었어도 이 계획의 다른 디렉터리와 같은 언어로 만든다.
        let target = &Target {
            directory: target.directory.clone(),
            preset: target.preset.clone(),
            language: self.language,
        };
        let planned = plan_or_skip(target, cache, job);
        cache.save();
        let mut planned = planned?;
        // 읽지 못했으면 지금의 계획을 그대로 둔다. 잠깐 끊긴 디스크 때문에 고쳐 둔 계획을
        // 잃지 않게 한다.
        if planned.skipped == Some(SkipDirectory::Unavailable) {
            return Err(CoreError::DirectoryUnavailable {
                detail: target.directory.path.display().to_string(),
            });
        }
        let linked = target.directory.preset_id.as_deref();
        if let Some(preset) = &mut planned.preset {
            preset.temporary = linked != Some(preset.id.as_str());
        }
        // 사용자가 실행에서 빼 둔 디렉터리는 프리셋을 바꿔도 빠져 있다. 건너뛰어서 빠져
        // 있던 디렉터리는 사용자가 뺀 것이 아니므로 다시 넣는다.
        let old = &self.directories[index];
        if old.skipped.is_none() {
            planned.included &= old.included;
        }
        // 끝까지 성공했을 때만 계획을 바꾼다.
        let mut next = self.clone();
        next.directories[index] = planned;
        next.overlaps = overlaps(&next.directories);
        next.cross = None;
        next.sync_cross()?;
        *self = next;
        Ok(())
    }

    /// 디렉터리 사이의 중복을 찾는다. 파일을 변경하지 않는다. (FR-0004-06)
    ///
    /// 대상은 실행에 포함되어 있고 중복 제거가 켜진 디렉터리들이다. 각 디렉터리 안의
    /// 중복 제거가 치우고 남길 파일끼리 비교한다. 기본으로 계획의 앞쪽 디렉터리에 있는
    /// 파일을 남긴다.
    pub fn find_cross(&mut self, cache: &HashCache, job: &Job) -> Result<(), CoreError> {
        // 어느 디렉터리든 그 안의 중복 제거가 치울 파일은 비교하지 않는다. 포함 관계인
        // 디렉터리에서는 바깥 디렉터리가 치우는 파일이 안쪽 디렉터리에도 보인다.
        let removed: HashSet<&Path> = self
            .directories
            .iter()
            .filter(|directory| directory.cross_context().is_some())
            .flat_map(|directory| directory.duplicate_groups())
            .flat_map(|(_, group)| group.removals())
            .map(|file| file.path.as_path())
            .collect();
        // 다른 디렉터리의 보관 폴더가 대상 디렉터리로 등록되어 있을 수 있다. 보관된 사본을
        // 남기고 원본을 치우는 일이 없도록, 보관 폴더 안의 파일은 비교하지 않는다. (FR-0003-21)
        let archives: Vec<&Path> = self
            .directories
            .iter()
            .filter_map(|directory| directory.context.as_ref())
            .flat_map(|context| context.archive_roots.iter().map(PathBuf::as_path))
            .collect();
        let mut owner: HashMap<PathBuf, usize> = HashMap::new();
        let mut files = Vec::new();
        let mut joined = 0;
        for (index, directory) in self.directories.iter().enumerate() {
            let Some(context) = directory.cross_context() else {
                continue;
            };
            joined += 1;
            for file in &context.files {
                // 포함 관계인 디렉터리들에는 같은 파일이 두 번 들어 있다. 한 번만 넣지 않으면
                // 파일이 자기 자신의 중복으로 잡힌다.
                if file.size >= context.min_dedupe_bytes
                    && !removed.contains(file.path.as_path())
                    && !archives.iter().any(|root| file.path.starts_with(root))
                    && !owner.contains_key(&file.path)
                {
                    owner.insert(file.path.clone(), index);
                    files.push(file.clone());
                }
            }
        }
        if joined < 2 {
            return Err(CoreError::InvalidEdit);
        }

        let settings = DedupeSettings {
            keep: DedupeKeep::Oldest,
            min_size_bytes: 0,
            removal: Removal::Trash,
        };
        let found = dedupe::find(&files, &settings, Path::new(""), cache, job, "")?;
        cache.save();
        let groups = found
            .into_iter()
            .filter_map(|group| {
                let first = group.files.iter().map(|f| owner[&f.path]).min()?;
                let keep: Vec<PathBuf> = group
                    .files
                    .iter()
                    .filter(|f| owner[&f.path] == first)
                    .map(|f| f.path.clone())
                    .collect();
                // 모두 한 디렉터리에 있으면 그 디렉터리의 중복 제거가 다룰 일이다.
                if keep.len() == group.files.len() {
                    return None;
                }
                let files = group
                    .files
                    .into_iter()
                    .map(|entry| CrossFile {
                        directory_id: self.directories[owner[&entry.path]].directory_id.clone(),
                        entry,
                    })
                    .collect();
                Some(CrossGroup {
                    id: group.id,
                    size: group.size,
                    files,
                    keep,
                    included: true,
                })
            })
            .collect();
        self.cross = Some(CrossPlan { groups });
        self.sync_cross()
    }

    /// 디렉터리 사이의 중복으로 치울 파일과, 그 파일을 다루는 디렉터리·처리 방식.
    /// 그룹마다 남기기로 한 파일이 온전한지 실행 직전에 확인할 수 있게 그룹도 함께 준다.
    pub fn cross_removals(
        &self,
    ) -> impl Iterator<Item = (&DirectoryPlan, &Removal, &CrossGroup, &CrossFile)> {
        self.cross
            .iter()
            .flat_map(|plan| plan.groups.iter().filter(|group| group.included))
            .flat_map(|group| group.removals().map(move |file| (group, file)))
            .filter_map(|(group, file)| {
                let directory = self
                    .directories
                    .iter()
                    .find(|d| d.directory_id == file.directory_id)?;
                directory.cross_context()?;
                let removal = &directory.dedupe.as_ref()?.removal;
                Some((directory, removal, group, file))
            })
    }

    /// 디렉터리 사이의 중복이 바뀐 뒤, 치울 파일을 각 디렉터리의 뒤 작업에서 뺀다.
    fn sync_cross(&mut self) -> Result<(), CoreError> {
        let mut removed: HashMap<String, HashSet<PathBuf>> = HashMap::new();
        for (directory, _, _, file) in self.cross_removals() {
            removed
                .entry(directory.directory_id.clone())
                .or_default()
                .insert(file.entry.path.clone());
        }
        for directory in &mut self.directories {
            let now = removed.remove(&directory.directory_id).unwrap_or_default();
            if now != directory.cross_removed {
                directory.cross_removed = now;
                directory.plan_versions();
                directory.plan_classify(&Job::silent())?;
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

    /// 버전 그룹에 대한 사용자의 편집을 적어 둘 자리. 지금의 파일 구성을 함께 적는다.
    fn remember_version(&mut self, group_id: &str) -> Result<&mut VersionEdit, CoreError> {
        let members = self
            .version_mut(group_id)?
            .files
            .iter()
            .map(|f| f.entry.path.clone())
            .collect();
        let context = self.context.as_mut().ok_or(CoreError::InvalidEdit)?;
        let edit = context
            .version_edits
            .entry(group_id.to_string())
            .or_default();
        edit.members = members;
        Ok(edit)
    }

    /// 분류 항목에 대한 사용자의 편집을 적어 둘 자리.
    fn remember_move(&mut self, move_id: &str) -> Result<&mut Override, CoreError> {
        let path = self.move_mut(move_id)?.file.path.clone();
        let context = self.context.as_mut().ok_or(CoreError::InvalidEdit)?;
        Ok(context.overrides.entry(path).or_default())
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
            language: crate::Language::Ko,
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
        let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
        preset.classify = None;
        preset
    }

    fn classify_preset() -> Preset {
        let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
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

        // 앱 밖에서 고쳐 읽을 수 없게 된 규칙을 빼고 실행하면, 그 규칙이 받던 파일이
        // 다음 규칙이나 미분류 폴더로 간다. 그래서 디렉터리를 통째로 건너뛴다.
        let mut broken = downloads_preset();
        broken.classify = Some(crate::model::ClassifySettings {
            rules: vec![crate::model::ClassifyRule {
                id: "r1".into(),
                conditions: vec![crate::model::Condition::Name {
                    mode: crate::model::NameMatch::Regex,
                    text: "a(".into(),
                }],
                target: "어딘가".into(),
            }],
            unmatched: crate::model::Unmatched::Move {
                folder: "기타".into(),
            },
            ..preset::default_classify(crate::Language::Ko)
        });
        assert_eq!(
            skipped(target(temp.path(), Some(broken))),
            Some(SkipDirectory::InvalidPreset)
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
        preset::built_ins(crate::Language::Ko).remove(1)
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
        let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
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
        let mut plan = make(target(
            temp.path(),
            Some(preset::built_ins(crate::Language::Ko).remove(0)),
        ));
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

    fn turn(plan: &mut Plan, task: Task, included: bool) -> Result<(), CoreError> {
        plan.apply(PlanEdit::Task {
            directory_id: "d1".into(),
            task,
            included,
        })
    }

    #[test]
    fn turning_a_task_off_gives_its_files_back_to_the_later_tasks() {
        let temp = TempDir::new().unwrap();
        // 내용이 같고 수정 시각이 하루 차이 나는 두 파일. 시각을 고정해야 버전 판단이 일정하다.
        for (name, day) in [("x.pdf", 1), ("x (1).pdf", 2)] {
            let path = temp.path().join(name);
            fs::write(&path, "same").unwrap();
            let modified = std::time::UNIX_EPOCH
                + std::time::Duration::from_millis(versions::tests::at(10, day) as u64);
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(modified).unwrap();
        }
        write(temp.path(), "보고서_v1.pdf", 11, 1);
        write(temp.path(), "보고서_v2.pdf", 11, 2);
        let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
        preset.versions = versions_preset().versions;
        let mut plan = make(target(temp.path(), Some(preset)));
        let names = |plan: &Plan| -> Vec<String> {
            let mut names: Vec<String> = plan.directories[0]
                .moves()
                .map(|(_, item)| item.file.name.clone())
                .collect();
            names.sort();
            names
        };

        turn(&mut plan, Task::Dedupe, false).unwrap();
        assert_eq!(plan.directories[0].duplicate_groups().count(), 0);
        // 중복 제거를 끄면 두 파일이 버전 그룹이 된다. x.pdf 는 구버전으로 보관되고
        // x (1).pdf 가 분류 대상이 된다.
        assert_eq!(names(&plan), ["x (1).pdf", "보고서_v2.pdf"]);

        turn(&mut plan, Task::Versions, false).unwrap();
        assert_eq!(
            names(&plan),
            ["x (1).pdf", "x.pdf", "보고서_v1.pdf", "보고서_v2.pdf"]
        );

        turn(&mut plan, Task::Classify, false).unwrap();
        assert_eq!(names(&plan), [] as [&str; 0]);
        assert_eq!(crate::execute::count_changes(&plan), 0);

        // 다시 켜면 처음 계획으로 돌아온다.
        for task in [Task::Dedupe, Task::Versions, Task::Classify] {
            turn(&mut plan, task, true).unwrap();
        }
        assert_eq!(names(&plan), ["x.pdf", "보고서_v2.pdf"]);
        assert!(plan.directories[0].excluded_tasks.is_empty());
    }

    #[test]
    fn a_task_the_preset_does_not_have_cannot_be_toggled() {
        let temp = duplicated();
        let mut plan = make(target(temp.path(), Some(downloads_preset())));

        assert_eq!(
            turn(&mut plan, Task::Classify, false),
            Err(CoreError::InvalidEdit)
        );
    }

    fn named(id: &str, root: &std::path::Path, include_subdirs: bool) -> Target {
        let mut made = target(root, Some(downloads_preset()));
        made.directory.id = id.into();
        made.directory.include_subdirs = include_subdirs;
        made
    }

    #[test]
    fn directories_are_planned_in_the_order_given() {
        let temps: Vec<TempDir> = (0..6).map(|_| duplicated()).collect();
        let targets: Vec<Target> = temps
            .iter()
            .enumerate()
            .map(|(index, temp)| named(&format!("d{index}"), temp.path(), true))
            .collect();

        let plan = create(&targets, &HashCache::in_memory(), &Job::silent()).unwrap();

        let ids: Vec<&str> = plan
            .directories
            .iter()
            .map(|d| d.directory_id.as_str())
            .collect();
        assert_eq!(ids, ["d0", "d1", "d2", "d3", "d4", "d5"]);
        assert!(plan.directories.iter().all(|d| d.dedupe.is_some()));
        assert!(plan.overlaps.is_empty());
    }

    #[test]
    fn a_directory_inside_another_selected_directory_is_reported() {
        let temp = duplicated();
        let inner = temp.path().join("inner");
        fs::create_dir(&inner).unwrap();
        let other = duplicated();
        let plan_for = |outer_subdirs| {
            let targets = [
                named("outer", temp.path(), outer_subdirs),
                named("inner", &inner, true),
                named("other", other.path(), true),
            ];
            create(&targets, &HashCache::in_memory(), &Job::silent()).unwrap()
        };

        assert_eq!(
            plan_for(true).overlaps,
            [Overlap {
                outer: "outer".into(),
                inner: "inner".into()
            }]
        );
        // 바깥쪽이 하위 폴더를 다루지 않으면 같은 파일을 두 번 다루지 않는다.
        assert!(plan_for(false).overlaps.is_empty());
    }

    #[test]
    fn a_cancelled_scan_makes_no_plan() {
        let temp = duplicated();
        let job = Job::silent();
        job.cancel();

        let result = create(
            &[target(temp.path(), Some(downloads_preset()))],
            &HashCache::in_memory(),
            &job,
        );

        assert_eq!(result.unwrap_err(), CoreError::Cancelled);
    }

    /// 내용과 수정 시각을 정해 파일을 만든다.
    fn write_content(root: &std::path::Path, name: &str, content: &str, day: u32) {
        let path = root.join(name);
        fs::write(&path, content).unwrap();
        let modified = std::time::UNIX_EPOCH
            + std::time::Duration::from_millis(versions::tests::at(10, day) as u64);
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
    }

    /// 보고서.pdf 와 보고서 (1).pdf 는 내용이 같고, 보고서 (2).pdf 는 더 새로운 버전이다.
    fn copies_and_a_newer_version() -> (TempDir, Plan) {
        let temp = TempDir::new().unwrap();
        write_content(temp.path(), "보고서.pdf", "same", 1);
        write_content(temp.path(), "보고서 (1).pdf", "same", 2);
        write_content(temp.path(), "보고서 (2).pdf", "newer", 3);
        let mut preset = downloads_preset();
        preset.versions = versions_preset().versions;
        let plan = make(target(temp.path(), Some(preset)));
        (temp, plan)
    }

    #[test]
    fn an_excluded_version_group_stays_excluded_when_dedupe_is_toggled() {
        let (_temp, mut plan) = copies_and_a_newer_version();
        let group_id = version_groups(&plan)[0].id.clone();
        assert_eq!(version_groups(&plan)[0].files.len(), 2);
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id,
            included: false,
        })
        .unwrap();

        // 중복 제거를 끄면 그룹의 파일이 셋이 되고, 다시 켜면 둘로 돌아온다.
        turn(&mut plan, Task::Dedupe, false).unwrap();
        assert_eq!(version_groups(&plan)[0].files.len(), 3);
        assert!(!version_groups(&plan)[0].included);
        turn(&mut plan, Task::Dedupe, true).unwrap();

        assert_eq!(version_groups(&plan)[0].files.len(), 2);
        assert!(!version_groups(&plan)[0].included);
        assert_eq!(plan.directories[0].version_groups().count(), 0);
    }

    #[test]
    fn a_file_the_user_chose_to_keep_stays_kept_when_the_group_changes() {
        let (temp, mut plan) = copies_and_a_newer_version();
        let group_id = version_groups(&plan)[0].id.clone();
        let both = vec![
            temp.path().join("보고서.pdf"),
            temp.path().join("보고서 (2).pdf"),
        ];
        plan.apply(PlanEdit::Keep {
            directory_id: "d1".into(),
            task: Task::Versions,
            group_id,
            keep: both.clone(),
        })
        .unwrap();

        turn(&mut plan, Task::Dedupe, false).unwrap();
        // 구성이 달라진 그룹에서도 남기기로 한 파일은 치우지 않는다.
        let kept = &version_groups(&plan)[0].keep;
        assert!(both.iter().all(|path| kept.contains(path)), "{kept:?}");

        turn(&mut plan, Task::Dedupe, true).unwrap();
        assert_eq!(version_names(&version_groups(&plan)[0]).len(), 2);
        assert_eq!(version_groups(&plan)[0].keep.len(), 2);
        assert_eq!(crate::execute::count_changes(&plan), 1, "only the copy");
    }

    #[test]
    fn an_excluded_move_stays_excluded_after_leaving_and_rejoining_the_plan() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "보고서_v1.pdf", 11, 1);
        write(temp.path(), "보고서_v2.pdf", 11, 2);
        let mut preset = classify_preset();
        preset.versions = versions_preset().versions;
        let mut plan = make(target(temp.path(), Some(preset)));
        let included =
            |plan: &Plan, name: &str| moves(plan).into_iter().find(|m| m.0 == name).map(|m| m.2);

        // 최신화를 꺼야 구버전이 분류 대상이 된다. 그 항목을 제외한다.
        turn(&mut plan, Task::Versions, false).unwrap();
        plan.apply(PlanEdit::Move {
            directory_id: "d1".into(),
            move_id: move_id(&plan, "보고서_v1.pdf"),
            included: false,
        })
        .unwrap();
        turn(&mut plan, Task::Versions, true).unwrap();
        assert_eq!(included(&plan, "보고서_v1.pdf"), None);

        turn(&mut plan, Task::Versions, false).unwrap();
        assert_eq!(included(&plan, "보고서_v1.pdf"), Some(false));
    }

    #[test]
    fn classify_removes_no_duplicates_while_dedupe_is_switched_off() {
        let temp = TempDir::new().unwrap();
        fs::create_dir(temp.path().join("문서")).unwrap();
        fs::write(temp.path().join("문서/a.pdf"), "same").unwrap();
        fs::write(temp.path().join("a.pdf"), "same").unwrap();
        fs::write(temp.path().join("b.pdf"), "twin").unwrap();
        fs::write(temp.path().join("b (1).pdf"), "twin").unwrap();
        let mut made = target(
            temp.path(),
            Some(preset::built_ins(crate::Language::Ko).remove(0)),
        );
        made.directory.include_subdirs = false;
        let mut plan = make(made);
        let conflict = |plan: &Plan| {
            let classify = plan.directories[0].classify.as_ref().unwrap();
            let item = classify.moves.iter().find(|m| m.file.name == "a.pdf");
            (item.unwrap().conflict, classify.duplicates.is_some())
        };
        assert_eq!(conflict(&plan), (Some(classify::Conflict::Duplicate), true));

        turn(&mut plan, Task::Dedupe, false).unwrap();

        // 같은 이름이 있으니 일반 충돌로 다룬다. 내용이 같다는 이유로 치우지 않는다.
        assert_eq!(conflict(&plan), (Some(classify::Conflict::Renamed), false));
    }
}
