//! 승인된 계획을 파일 시스템에 적용한다. (FR-0000-01/03/06/07)
//!
//! 변경마다 실행 직전에 전제 조건을 다시 확인하고, 결과를 저널에 기록한다.
//! 항목 하나가 실패해도 나머지는 계속 진행한다.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::error::CoreError;
use crate::history::{
    Action, History, JournalEntry, Outcome, Run, RunDirectory, RunSummary, RunWriter, SkipReason,
    Task, move_file,
};
use crate::job::{Job, Progress, Stage};
use crate::model::Removal;
use crate::name;
use crate::plan::{DirectoryPlan, Plan, SkipDirectory};
use crate::scan::FileEntry;
use crate::tasks::classify::{self, ClassifyMove};

/// OS 휴지통으로 보내는 동작. 테스트에서는 가짜 구현으로 바꾼다.
pub trait Trasher: Send + Sync {
    fn trash(&self, path: &Path) -> std::io::Result<()>;
}

pub struct SystemTrash;

impl Trasher for SystemTrash {
    fn trash(&self, path: &Path) -> std::io::Result<()> {
        trash::delete(path).map_err(|e| std::io::Error::other(e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub run: Run,
    /// 건너뛰었거나 실패한 항목.
    pub problems: Vec<JournalEntry>,
    /// 처리하지 못하고 건너뛴 디렉터리와 사유. (FR-0006-02)
    pub skipped: Vec<SkippedDirectory>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedDirectory {
    pub directory_id: String,
    pub alias: String,
    pub reason: SkipDirectory,
}

/// 계획에서 실행 대상인 디렉터리.
fn active(plan: &Plan) -> impl Iterator<Item = &DirectoryPlan> {
    plan.directories
        .iter()
        .filter(|d| d.included && d.skipped.is_none())
}

/// 계획이 실행하면 수행할 변경의 수: 제거할 파일과 이름을 바꿀 최신본.
pub fn count_changes(plan: &Plan) -> u64 {
    active(plan)
        .map(|directory| {
            let duplicates = directory
                .duplicate_groups()
                .map(|(_, group)| group.removals().count());
            let versions = directory
                .version_groups()
                .map(|(_, group)| group.removals().count() + usize::from(group.rename().is_some()));
            let moves = directory.moves().count();
            (duplicates.chain(versions).sum::<usize>() + moves) as u64
        })
        .sum::<u64>()
        + plan.cross_removals().count() as u64
}

pub fn run(
    plan: &Plan,
    history: &History,
    trasher: &dyn Trasher,
    job: &Job,
) -> Result<RunReport, CoreError> {
    let directories = active(plan)
        .map(|d| RunDirectory {
            directory_id: d.directory_id.clone(),
            alias: d.alias.clone(),
            path: d.path.clone(),
            summary: RunSummary::default(),
            tasks: Vec::new(),
        })
        .collect();
    let skipped = plan
        .directories
        .iter()
        .filter_map(|d| {
            Some(SkippedDirectory {
                directory_id: d.directory_id.clone(),
                alias: d.alias.clone(),
                reason: d.skipped?,
            })
        })
        .collect();
    let mut writer = history.begin(directories)?;
    let mut problems = Vec::new();
    let applied = apply(plan, &mut writer, trasher, job, &mut problems);
    // 저널을 쓰지 못해 중단됐더라도 실행은 끝난 것으로 남긴다.
    let finished = writer.finish(matches!(applied, Ok(true)));
    applied?;
    Ok(RunReport {
        run: finished?,
        problems,
        skipped,
    })
}

/// 실행 하나가 진행되는 동안의 상태.
struct Runner<'a, 'h> {
    writer: &'a mut RunWriter<'h>,
    trasher: &'a dyn Trasher,
    job: &'a Job,
    problems: &'a mut Vec<JournalEntry>,
    done: u64,
    total: u64,
}

/// 제거 대상을 어디로 보내는가.
enum Disposal<'a> {
    Trash,
    /// 보관 폴더로 옮긴다. `name`은 보관 폴더에서 쓸 파일명이다.
    Archive {
        folder: &'a str,
        name: &'a str,
    },
}

impl<'a> Disposal<'a> {
    fn new(removal: &'a Removal, name: &'a str) -> Self {
        match removal {
            Removal::Trash => Self::Trash,
            Removal::Archive { folder } => Self::Archive { folder, name },
        }
    }
}

/// 계획의 변경을 차례로 수행한다. 취소로 멈췄으면 `true`.
///
/// 디렉터리마다 중복 제거 → 파일 최신화 → 자동 분류 순으로 한다. (PRD-0006 Q1)
fn apply(
    plan: &Plan,
    writer: &mut RunWriter<'_>,
    trasher: &dyn Trasher,
    job: &Job,
    problems: &mut Vec<JournalEntry>,
) -> Result<bool, CoreError> {
    let mut runner = Runner {
        writer,
        trasher,
        job,
        problems,
        done: 0,
        total: count_changes(plan),
    };
    // 디렉터리 사이의 중복이 있으면 모든 디렉터리의 중복 제거를 먼저 하고, 이어서 디렉터리
    // 사이의 중복을 치운다. 남기기로 한 파일이 다른 작업으로 옮겨지거나 이름이 바뀌기
    // 전이어야 그 파일이 온전한지 확인할 수 있다. (FR-0004-06)
    let cross_first = plan.cross.is_some();
    if cross_first {
        for directory in active(plan) {
            if runner.dedupe(directory)? {
                return Ok(true);
            }
        }
        for (directory, removal, group, file) in plan.cross_removals() {
            // 남길 파일이 치울 파일과 같은 파일이면 사본이 아니다. 같은 네트워크 공유를 다른
            // 이름으로 등록한 경우처럼, 경로만으로는 같은 파일인지 알 수 없을 때가 있다.
            // 확인하지 못하면 같은 파일로 본다.
            let independent =
                |kept: &Path| !same_file::is_same_file(kept, &file.entry.path).unwrap_or(true);
            let keep_intact = group.files.iter().any(|f| {
                group.keep.contains(&f.entry.path)
                    && f.entry.is_intact()
                    && independent(&f.entry.path)
            });
            let disposal = Disposal::new(removal, &file.entry.name);
            if runner.remove(directory, Task::Dedupe, disposal, &file.entry, keep_intact)? {
                return Ok(true);
            }
        }
    }

    for directory in active(plan) {
        if !cross_first && runner.dedupe(directory)? {
            return Ok(true);
        }

        for (removal, group) in directory.version_groups() {
            // 최신본이 사라졌거나 바뀌었으면 구버전을 치우지 않는다.
            let keep_intact = group
                .files
                .iter()
                .any(|f| group.keep.contains(&f.entry.path) && f.entry.is_intact());
            for file in group.removals() {
                let disposal = Disposal::new(removal, &file.archived_name);
                if runner.remove(
                    directory,
                    Task::Versions,
                    disposal,
                    &file.entry,
                    keep_intact,
                )? {
                    return Ok(true);
                }
            }
            if let Some((file, new_name)) = group.rename() {
                if job.is_cancelled() {
                    return Ok(true);
                }
                runner.rename(directory, &file.entry, new_name)?;
            }
        }

        for (plan, item) in directory.moves() {
            let stopped = match (&item.duplicate_of, &plan.duplicates) {
                // 대상 폴더에 내용이 같은 파일이 있다. 옮기지 않고 중복으로 치운다. (FR-0005-24)
                // 대상 폴더가 링크로 바뀌었으면 그 너머의 파일을 근거로 치우지 않는다.
                (Some(existing), Some(removal))
                    if classify::is_plain_folder_path(&directory.path, &item.folder) =>
                {
                    let disposal = Disposal::new(removal, &item.file.name);
                    let intact = existing.is_intact();
                    runner.remove(directory, Task::Classify, disposal, &item.file, intact)?
                }
                _ => runner.relocate(directory, item)?,
            };
            if stopped {
                return Ok(true);
            }
        }
    }
    job.report_now(Progress::new(Stage::Execute, "").count(runner.done, runner.total));
    Ok(false)
}

fn failed(error: impl ToString) -> Outcome {
    Outcome::Failed {
        detail: error.to_string(),
    }
}

/// 스캔 이후 파일이 사라졌거나 바뀌었으면 그 사유. (FR-0004-21)
fn changed_since_scan(file: &FileEntry) -> Option<SkipReason> {
    if fs::symlink_metadata(&file.path).is_err() {
        Some(SkipReason::Missing)
    } else if !file.is_intact() {
        Some(SkipReason::Changed)
    } else {
        None
    }
}

impl Runner<'_, '_> {
    /// 디렉터리 하나의 중복 제거를 수행한다. 취소로 멈췄으면 `true`.
    fn dedupe(&mut self, directory: &DirectoryPlan) -> Result<bool, CoreError> {
        for (removal, group) in directory.duplicate_groups() {
            // 남기기로 한 파일이 하나도 온전하지 않으면 이 그룹에서는 아무것도 제거하지 않는다.
            let keep_intact = group
                .files
                .iter()
                .any(|f| group.keep.contains(&f.path) && f.is_intact());
            for file in group.removals() {
                let disposal = Disposal::new(removal, &file.name);
                if self.remove(directory, Task::Dedupe, disposal, file, keep_intact)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// 제거 대상 하나를 처리한다. 취소되어 처리하지 않았으면 `true`.
    fn remove(
        &mut self,
        directory: &DirectoryPlan,
        task: Task,
        disposal: Disposal<'_>,
        file: &FileEntry,
        keep_intact: bool,
    ) -> Result<bool, CoreError> {
        // 취소는 파일 하나의 처리 사이에서만 확인한다. (FR-0006-21)
        if self.job.is_cancelled() {
            return Ok(true);
        }
        self.job.report(
            Progress::new(Stage::Execute, &directory.alias)
                .task(task)
                .count(self.done, self.total)
                .current(&file.name),
        );
        let entry = self.dispose(directory, task, disposal, file, keep_intact)?;
        if entry.result != Outcome::Done {
            self.problems.push(entry);
        }
        self.done += 1;
        Ok(false)
    }

    /// 파일을 건드리기 전에 의도를 저널에 먼저 남긴다. (NFR-0000-03)
    fn dispose(
        &mut self,
        directory: &DirectoryPlan,
        task: Task,
        disposal: Disposal<'_>,
        file: &FileEntry,
        keep_intact: bool,
    ) -> Result<JournalEntry, CoreError> {
        let writer = &mut *self.writer;
        let id = &directory.directory_id;
        let trash = || Action::Trash {
            path: file.path.clone(),
        };
        let skipped = |reason| Outcome::Skipped { reason };

        // 계획은 코어가 만들지만, 등록한 디렉터리 밖의 파일은 어떤 경우에도 건드리지 않는다.
        let Ok(relative) = file.path.strip_prefix(&directory.path) else {
            let outcome = failed("outside the registered directory");
            return writer.record(id, task, trash(), outcome, file.size);
        };
        let precondition = if keep_intact {
            changed_since_scan(file)
        } else {
            Some(SkipReason::KeepChanged)
        };

        match disposal {
            Disposal::Trash => {
                if let Some(reason) = precondition {
                    return writer.record(id, task, trash(), skipped(reason), file.size);
                }
                let pending = writer.begin(id, task, trash(), file.size)?;
                let outcome = match self.trasher.trash(&file.path) {
                    Ok(()) => Outcome::Done,
                    Err(e) => failed(e),
                };
                writer.complete(pending, outcome)
            }
            Disposal::Archive { folder, name } => {
                // 보관 폴더 안에서 원래의 하위 경로를 유지한다.
                let mut target_dir = directory.path.clone();
                target_dir.extend(folder.split(['/', '\\']));
                // 빈 경로를 붙이면 끝에 구분자가 생겨, 보관 폴더가 링크일 때 링크를 따라가게 된다.
                if let Some(parent) = relative.parent().filter(|p| !p.as_os_str().is_empty()) {
                    target_dir.push(parent);
                }
                let exists = |path: &Path| fs::symlink_metadata(path).is_ok();
                let to = name::available(&target_dir, name, exists);
                let action = Action::Move {
                    from: file.path.clone(),
                    to: to.clone(),
                };
                if let Some(reason) = precondition {
                    return writer.record(id, task, action, skipped(reason), file.size);
                }
                if let Err(e) = create_dirs(writer, id, task, &directory.path, &target_dir) {
                    return writer.record(id, task, action, failed(e), file.size);
                }
                let pending = writer.begin(id, task, action, file.size)?;
                let outcome = move_file(&file.path, &to);
                writer.complete(pending, outcome)
            }
        }
    }

    /// 분류 항목 하나를 대상 폴더로 옮긴다. 취소되어 처리하지 않았으면 `true`.
    fn relocate(
        &mut self,
        directory: &DirectoryPlan,
        item: &ClassifyMove,
    ) -> Result<bool, CoreError> {
        if self.job.is_cancelled() {
            return Ok(true);
        }
        let file = &item.file;
        self.job.report(
            Progress::new(Stage::Execute, &directory.alias)
                .task(Task::Classify)
                .count(self.done, self.total)
                .current(&file.name),
        );
        let writer = &mut *self.writer;
        let id = &directory.directory_id;
        let target_dir = classify::folder_path(&directory.path, &item.folder);
        let to = target_dir.join(&item.name);
        let action = Action::Move {
            from: file.path.clone(),
            to: to.clone(),
        };
        // 대상 폴더는 계획을 만들 때 검증했지만, 디렉터리 밖으로 나가는 경로는 여기서도 막는다.
        let inside = file.path.starts_with(&directory.path)
            && classify::clean_folder(&item.folder).is_some();
        let entry = if !inside {
            let outcome = failed("outside the registered directory");
            writer.record(id, Task::Classify, action, outcome, file.size)?
        } else if let Some(reason) = changed_since_scan(file) {
            let outcome = Outcome::Skipped { reason };
            writer.record(id, Task::Classify, action, outcome, file.size)?
        } else if let Err(e) = create_dirs(writer, id, Task::Classify, &directory.path, &target_dir)
        {
            writer.record(id, Task::Classify, action, failed(e), file.size)?
        } else {
            let pending = writer.begin(id, Task::Classify, action, file.size)?;
            let outcome = move_file(&file.path, &to);
            writer.complete(pending, outcome)?
        };
        if entry.result != Outcome::Done {
            self.problems.push(entry);
        }
        self.done += 1;
        Ok(false)
    }

    /// 남긴 최신본의 이름에서 버전 표기를 뗀다. 같은 이름의 파일이 있으면 바꾸지 않는다. (FR-0003-22)
    fn rename(
        &mut self,
        directory: &DirectoryPlan,
        file: &FileEntry,
        new_name: &str,
    ) -> Result<(), CoreError> {
        let id = &directory.directory_id;
        let action = Action::Move {
            from: file.path.clone(),
            to: file.path.with_file_name(new_name),
        };
        let entry = if !file.path.starts_with(&directory.path) {
            let outcome = failed("outside the registered directory");
            self.writer.record(id, Task::Versions, action, outcome, 0)?
        } else if let Some(reason) = changed_since_scan(file) {
            let outcome = Outcome::Skipped { reason };
            self.writer.record(id, Task::Versions, action, outcome, 0)?
        } else {
            let to = file.path.with_file_name(new_name);
            let pending = self.writer.begin(id, Task::Versions, action, 0)?;
            let outcome = move_file(&file.path, &to);
            self.writer.complete(pending, outcome)?
        };
        if entry.result != Outcome::Done {
            self.problems.push(entry);
        }
        self.done += 1;
        Ok(())
    }
}

/// `root` 아래에서 `target`까지 없는 폴더를 위에서부터 만들고, 만든 폴더를 저널에 남긴다.
/// 되돌릴 때 이 실행이 만든 빈 폴더만 지우기 위해서다.
///
/// 경로 중간에 심볼릭 링크가 있으면 거부한다. 링크를 따라가면 등록한 디렉터리 밖으로
/// 파일이 옮겨질 수 있기 때문이다.
fn create_dirs(
    writer: &mut RunWriter<'_>,
    directory_id: &str,
    task: Task,
    root: &Path,
    target: &Path,
) -> std::io::Result<()> {
    let mut dirs: Vec<&Path> = target
        .ancestors()
        .take_while(|dir| *dir != root && dir.starts_with(root))
        .collect();
    dirs.reverse();
    for dir in dirs {
        match fs::symlink_metadata(dir) {
            Ok(metadata) if metadata.is_dir() => continue,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "the target folder is a link or a file",
                ));
            }
            Err(_) => {}
        }
        let journal = |e: CoreError| std::io::Error::other(e.to_string());
        let action = Action::CreateDir {
            path: dir.to_path_buf(),
        };
        let pending = writer
            .begin(directory_id, task, action, 0)
            .map_err(journal)?;
        let outcome = match fs::create_dir(dir) {
            Ok(()) => Outcome::Done,
            Err(e) => failed(&e),
        };
        let created = outcome == Outcome::Done;
        writer.complete(pending, outcome).map_err(journal)?;
        if !created {
            return Err(std::io::Error::other("could not create the archive folder"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;
    use crate::hash_cache::HashCache;
    use crate::model::Directory;
    use crate::plan::{self, PlanEdit, PlanPreset, SkipDirectory, Target};
    use crate::preset;
    use crate::settings::Retention;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;

    /// 휴지통 대신 임시 폴더로 옮기는 가짜.
    struct FakeTrash {
        bin: PathBuf,
        trashed: Mutex<Vec<PathBuf>>,
        fail_on: Option<&'static str>,
    }

    impl Trasher for FakeTrash {
        fn trash(&self, path: &Path) -> std::io::Result<()> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if self.fail_on == Some(name.as_str()) {
                return Err(std::io::Error::other("file is in use"));
            }
            let mut trashed = self.trashed.lock().unwrap();
            fs::rename(path, self.bin.join(format!("{}-{name}", trashed.len())))?;
            trashed.push(path.to_path_buf());
            Ok(())
        }
    }

    struct Sandbox {
        temp: TempDir,
        root: PathBuf,
        history: History,
        trash: FakeTrash,
    }

    impl Sandbox {
        /// `dir/`에 내용이 같은 a.txt, b.txt, sub/c.txt 와 다른 내용의 unique.txt 를 둔다.
        fn new() -> Self {
            let temp = TempDir::new().unwrap();
            let root = fs::canonicalize(temp.path()).unwrap().join("dir");
            fs::create_dir_all(root.join("sub")).unwrap();
            fs::create_dir_all(temp.path().join("bin")).unwrap();
            for name in ["a.txt", "b.txt", "sub/c.txt"] {
                fs::write(root.join(name), "duplicate content").unwrap();
            }
            fs::write(root.join("unique.txt"), "unique").unwrap();
            Self {
                history: History::new(temp.path().join("history")),
                trash: FakeTrash {
                    bin: temp.path().join("bin"),
                    trashed: Mutex::new(Vec::new()),
                    fail_on: None,
                },
                root,
                temp,
            }
        }

        fn plan(&self, removal: Removal) -> Plan {
            let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
            preset.classify = None;
            preset.dedupe.as_mut().unwrap().removal = removal;
            let target = Target {
                language: crate::Language::Ko,
                directory: Directory {
                    id: "d1".into(),
                    path: self.root.clone(),
                    alias: "테스트".into(),
                    preset_id: Some(preset.id.clone()),
                    include_subdirs: true,
                },
                preset: Some(preset),
            };
            plan::create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap()
        }

        fn run(&self, plan: &Plan) -> RunReport {
            run(plan, &self.history, &self.trash, &Job::silent()).unwrap()
        }

        fn exists(&self, relative: &str) -> bool {
            self.root.join(relative).exists()
        }

        fn files(&self) -> Vec<String> {
            let mut found = Vec::new();
            let mut pending = vec![self.root.clone()];
            while let Some(dir) = pending.pop() {
                for entry in fs::read_dir(dir).unwrap().flatten() {
                    if entry.file_type().unwrap().is_dir() {
                        pending.push(entry.path());
                    } else {
                        let relative = entry.path().strip_prefix(&self.root).unwrap().to_path_buf();
                        found.push(relative.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            found.sort();
            found
        }
    }

    fn archive() -> Removal {
        Removal::Archive {
            folder: "_중복".into(),
        }
    }

    fn summary(report: &RunReport) -> RunSummary {
        report.run.directories[0].summary
    }

    #[test]
    fn trashes_every_duplicate_except_the_kept_file() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        assert_eq!(count_changes(&plan), 2);

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a.txt", "unique.txt"]);
        assert_eq!(sandbox.trash.trashed.lock().unwrap().len(), 2);
        assert!(report.problems.is_empty());
        assert_eq!(
            summary(&report),
            RunSummary {
                done: 2,
                skipped: 0,
                failed: 0,
                reclaimed_bytes: 34
            }
        );
        assert!(report.run.finished_ms.is_some());
        assert_eq!((report.run.trashed, report.run.undoable), (2, 0));
    }

    #[test]
    fn the_run_is_recorded_in_history() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        let runs = sandbox.history.runs().unwrap();
        assert_eq!(runs, vec![report.run.clone()]);
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seq, 1);
        assert_eq!(
            entries[0].action,
            Action::Trash {
                path: sandbox.root.join("b.txt")
            }
        );
        assert_eq!(entries[0].result, Outcome::Done);

        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].run_id, report.run.id);
        assert_eq!(last["d1"].summary.done, 2);
        assert_eq!(last["d1"].undone, crate::history::Undone::No);
        assert_eq!(sandbox.history.entries("nope"), Err(CoreError::RunNotFound));
    }

    #[test]
    fn excluded_groups_and_directories_are_left_untouched() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();

        let mut plan = sandbox.plan(Removal::Trash);
        let group_id = plan.directories[0].dedupe.as_ref().unwrap().groups[0]
            .id
            .clone();
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            task: Task::Dedupe,
            group_id,
            included: false,
        })
        .unwrap();
        assert_eq!(summary(&sandbox.run(&plan)).done, 0);
        assert_eq!(sandbox.files(), before);

        let mut plan = sandbox.plan(Removal::Trash);
        plan.apply(PlanEdit::Directory {
            directory_id: "d1".into(),
            included: false,
        })
        .unwrap();
        assert!(sandbox.run(&plan).run.directories.is_empty());
        assert_eq!(sandbox.files(), before);
    }

    #[test]
    fn a_file_changed_after_the_scan_is_skipped() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        fs::write(sandbox.root.join("b.txt"), "edited after the scan").unwrap();
        fs::remove_file(sandbox.root.join("sub/c.txt")).unwrap();

        let report = sandbox.run(&plan);

        assert!(sandbox.exists("b.txt"));
        assert_eq!(summary(&report).skipped, 2);
        let reasons: Vec<_> = report.problems.iter().map(|p| p.result.clone()).collect();
        assert_eq!(
            reasons,
            [
                Outcome::Skipped {
                    reason: SkipReason::Changed
                },
                Outcome::Skipped {
                    reason: SkipReason::Missing
                }
            ]
        );
    }

    #[test]
    fn nothing_is_removed_when_the_kept_file_is_no_longer_intact() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        fs::write(sandbox.root.join("a.txt"), "the kept file changed").unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            ["a.txt", "b.txt", "sub/c.txt", "unique.txt"]
        );
        assert_eq!(summary(&report).skipped, 2);
        assert!(report.problems.iter().all(|p| p.result
            == Outcome::Skipped {
                reason: SkipReason::KeepChanged
            }));
    }

    #[test]
    fn a_failed_item_does_not_stop_the_rest() {
        let mut sandbox = Sandbox::new();
        sandbox.trash.fail_on = Some("b.txt");

        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        assert_eq!(sandbox.files(), ["a.txt", "b.txt", "unique.txt"]);
        let result = summary(&report);
        assert_eq!((result.done, result.failed), (1, 1));
        assert_eq!(
            report.problems[0].result,
            Outcome::Failed {
                detail: "file is in use".into()
            }
        );
    }

    #[test]
    fn archiving_moves_duplicates_and_keeps_their_subfolders() {
        let sandbox = Sandbox::new();

        let report = sandbox.run(&sandbox.plan(archive()));

        assert_eq!(
            sandbox.files(),
            ["_중복/b.txt", "_중복/sub/c.txt", "a.txt", "unique.txt"]
        );
        let result = summary(&report);
        assert_eq!((result.done, result.reclaimed_bytes), (2, 0));
        assert_eq!((report.run.undoable, report.run.trashed), (2, 0));
        assert!(sandbox.trash.trashed.lock().unwrap().is_empty());
    }

    #[test]
    fn archiving_never_overwrites_an_existing_file() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(archive());
        fs::create_dir_all(sandbox.root.join("_중복")).unwrap();
        fs::write(sandbox.root.join("_중복/b.txt"), "already here").unwrap();

        sandbox.run(&plan);

        assert!(sandbox.exists("_중복/b (2).txt"));
        let untouched = fs::read_to_string(sandbox.root.join("_중복/b.txt")).unwrap();
        assert_eq!(untouched, "already here");
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_folder_that_is_a_link_is_never_followed() {
        let sandbox = Sandbox::new();
        let outside = sandbox.temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, sandbox.root.join("_중복")).unwrap();
        let plan = sandbox.plan(archive());

        let report = sandbox.run(&plan);

        assert_eq!(summary(&report).failed, 2);
        assert!(sandbox.exists("b.txt") && sandbox.exists("sub/c.txt"));
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn a_change_interrupted_before_its_result_was_recorded_can_still_be_undone() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.plan(archive()));
        // 결과 줄을 지워, 이동 직후 앱이 죽은 상황을 만든다.
        let journal = sandbox
            .temp
            .path()
            .join("history")
            .join(format!("{}.jsonl", report.run.id));
        let text = fs::read_to_string(&journal).unwrap();
        let pending_only: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("\"pending\""))
            .collect();
        assert_eq!(pending_only.len() * 2, text.lines().count());
        fs::write(&journal, pending_only.join("\n")).unwrap();

        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.result == Outcome::Pending));
        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 2);
        assert_eq!(sandbox.files(), before);
        assert!(!sandbox.exists("_중복"));
    }

    #[test]
    fn undo_restores_archived_files_and_removes_the_folders_it_created() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.plan(archive()));

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(sandbox.files(), before);
        assert!(!sandbox.exists("_중복"));
        assert_eq!(undone.restored, 2);
        assert!(undone.problems.is_empty());
        assert_eq!(undone.run.undoable, 0);
        assert!(undone.run.undone_ms.is_some());
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.undone));

        // 이미 되돌린 실행을 다시 되돌려도 아무 일도 일어나지 않는다.
        let again = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        assert_eq!(again.restored, 0);
        assert_eq!(sandbox.files(), before);
    }

    #[test]
    fn undo_keeps_an_archive_folder_that_already_existed() {
        let sandbox = Sandbox::new();
        fs::create_dir_all(sandbox.root.join("_중복")).unwrap();
        let report = sandbox.run(&sandbox.plan(archive()));

        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert!(sandbox.exists("_중복"));
        assert!(!sandbox.exists("_중복/sub"));
    }

    #[test]
    fn undo_does_not_overwrite_a_file_that_took_the_original_place() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(archive()));
        fs::write(sandbox.root.join("b.txt"), "a new file").unwrap();

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 1);
        assert_eq!(
            undone.problems,
            vec![crate::history::UndoProblem {
                path: sandbox.root.join("b.txt"),
                result: Outcome::Skipped {
                    reason: SkipReason::TargetExists
                }
            }]
        );
        assert_eq!(
            fs::read_to_string(sandbox.root.join("b.txt")).unwrap(),
            "a new file"
        );
        assert!(sandbox.exists("_중복/b.txt"));
        assert_eq!(undone.run.undoable, 1);
        // 디렉터리 리스트는 다 되돌리지 못했다고 알린다.
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].undone, crate::history::Undone::Partly);
    }

    #[test]
    fn a_lost_journal_does_not_break_the_last_run_summary() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(archive()));
        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].undone, crate::history::Undone::All);
        // 화면이 받는 값의 표기를 고정한다.
        assert_eq!(
            serde_json::to_value(&last["d1"]).unwrap()["undone"],
            serde_json::json!("all")
        );

        // 저널이 없어지면 되돌렸는지 알 수 없다. 목록은 그대로 나오고 표시만 빠진다.
        for entry in fs::read_dir(sandbox.root.with_file_name("history")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "jsonl") {
                fs::remove_file(path).unwrap();
            }
        }
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].run_id, report.run.id);
        assert_eq!(last["d1"].undone, crate::history::Undone::No);
    }

    #[test]
    fn trashed_files_are_not_restored_by_undo() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 0);
        assert_eq!(undone.run.trashed, 2);
        assert_eq!(sandbox.files(), ["a.txt", "unique.txt"]);
        // 되돌아온 것이 없으니 되돌렸다고 표시하지 않는다.
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].undone, crate::history::Undone::No);
    }

    /// 파일 하나를 휴지통으로 보낸 직후 작업을 취소한다.
    struct CancellingTrash<'a> {
        inner: &'a FakeTrash,
        cancelled: Arc<AtomicBool>,
    }

    impl Trasher for CancellingTrash<'_> {
        fn trash(&self, path: &Path) -> std::io::Result<()> {
            self.inner.trash(path)?;
            self.cancelled.store(true, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn cancelling_stops_between_files_and_keeps_what_was_done() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        let cancelled = Arc::new(AtomicBool::new(false));
        let trasher = CancellingTrash {
            inner: &sandbox.trash,
            cancelled: cancelled.clone(),
        };
        let job = Job::new(cancelled, Box::new(|_| {}));

        let report = run(&plan, &sandbox.history, &trasher, &job).unwrap();

        assert!(report.run.cancelled);
        assert!(report.run.finished_ms.is_some());
        assert_eq!(summary(&report).done, 1);
        assert_eq!(sandbox.files(), ["a.txt", "sub/c.txt", "unique.txt"]);
        assert_eq!(sandbox.history.entries(&report.run.id).unwrap().len(), 1);
    }

    #[test]
    fn a_job_cancelled_before_it_starts_changes_nothing() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        let job = Job::silent();
        job.cancel();

        let report = run(&plan, &sandbox.history, &sandbox.trash, &job).unwrap();

        assert!(report.run.cancelled);
        assert_eq!(summary(&report).done, 0);
        assert_eq!(sandbox.files().len(), 4);
        assert_eq!(sandbox.history.runs().unwrap().len(), 1);
    }

    #[test]
    fn a_truncated_last_journal_line_is_ignored() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));
        let journal = sandbox
            .temp
            .path()
            .join("history")
            .join(format!("{}.jsonl", report.run.id));
        let mut text = fs::read_to_string(&journal).unwrap();
        text.push_str("{\"seq\":3,\"directoryId\":\"d1\",\"tas");
        fs::write(&journal, text).unwrap();

        assert_eq!(sandbox.history.entries(&report.run.id).unwrap().len(), 2);
    }

    #[test]
    fn old_runs_beyond_the_retention_window_are_pruned() {
        let sandbox = Sandbox::new();
        let empty = Plan {
            language: crate::Language::Ko,
            id: "p".into(),
            created_ms: 0,
            directories: Vec::new(),
            overlaps: Vec::new(),
            cross: None,
        };
        let ids: Vec<String> = (0..102).map(|_| sandbox.run(&empty).run.id).collect();
        let history_dir = sandbox.temp.path().join("history");
        let journals = || {
            fs::read_dir(&history_dir)
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
                .count()
        };
        assert_eq!(journals(), 102);

        // 모든 실행을 40일 전 것으로 바꾼다. 가장 오래된 순서가 유지되도록 간격을 둔다.
        let index = history_dir.join("index.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&index).unwrap()).unwrap();
        let old = crate::scan::now_ms() - 40 * 86_400_000;
        for (offset, run) in value["runs"].as_array_mut().unwrap().iter_mut().enumerate() {
            run["startedMs"] = (old + offset as i64).into();
        }
        fs::write(&index, value.to_string()).unwrap();

        sandbox.history.prune().unwrap();

        let remaining = sandbox.history.runs().unwrap();
        assert_eq!(remaining.len(), 100);
        assert_eq!(journals(), 100);
        assert!(!remaining.iter().any(|r| r.id == ids[0] || r.id == ids[1]));
    }

    #[test]
    fn the_retention_setting_decides_what_is_pruned() {
        let sandbox = Sandbox::new();
        let empty = Plan {
            language: crate::Language::Ko,
            id: "p".into(),
            created_ms: 0,
            directories: Vec::new(),
            overlaps: Vec::new(),
            cross: None,
        };
        for _ in 0..5 {
            sandbox.run(&empty);
        }
        let history_dir = sandbox.temp.path().join("history");
        // 실행을 10일 전, 9일 전, … 것으로 바꾼다.
        let index = history_dir.join("index.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&index).unwrap()).unwrap();
        let now = crate::scan::now_ms();
        for (offset, run) in value["runs"].as_array_mut().unwrap().iter_mut().enumerate() {
            run["startedMs"] = (now - (10 - offset as i64) * 86_400_000).into();
        }
        fs::write(&index, value.to_string()).unwrap();
        let with = |days, min_runs| {
            History::new(history_dir.clone()).with_retention(Retention { days, min_runs })
        };

        // 기간이 넉넉하면 남는다.
        with(30, 0).prune().unwrap();
        assert_eq!(sandbox.history.runs().unwrap().len(), 5);
        // 기간이 지났어도 최근 몇 건은 남긴다.
        with(1, 4).prune().unwrap();
        assert_eq!(sandbox.history.runs().unwrap().len(), 4);
        // 8일 안의 실행은 둘뿐이다(7일 전, 6일 전).
        with(8, 0).prune().unwrap();
        assert_eq!(sandbox.history.runs().unwrap().len(), 2);
    }

    /// 실행 하나를 `days_ago`일 전에 시작한 것으로 바꾼다.
    fn age_runs(history_dir: &Path, days_ago: i64) {
        let index = history_dir.join("index.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&index).unwrap()).unwrap();
        let old = crate::scan::now_ms() - days_ago * 86_400_000;
        for run in value["runs"].as_array_mut().unwrap() {
            run["startedMs"] = old.into();
        }
        fs::write(&index, value.to_string()).unwrap();
    }

    fn empty_plan() -> Plan {
        Plan {
            language: crate::Language::Ko,
            id: "p".into(),
            created_ms: 0,
            directories: Vec::new(),
            overlaps: Vec::new(),
            cross: None,
        }
    }

    #[test]
    fn unreadable_settings_prune_nothing() {
        let sandbox = Sandbox::new();
        sandbox.run(&empty_plan());
        let history_dir = sandbox.temp.path().join("history");
        age_runs(&history_dir, 5000);

        History::new(history_dir.clone())
            .with_retention(Retention::KEEP_ALL)
            .prune()
            .unwrap();
        assert_eq!(sandbox.history.runs().unwrap().len(), 1);

        // 같은 이력을 기본 설정으로 정리하면 지워진다.
        History::new(history_dir)
            .with_retention(Retention {
                days: 30,
                min_runs: 0,
            })
            .prune()
            .unwrap();
        assert!(sandbox.history.runs().unwrap().is_empty());
    }

    #[test]
    fn the_run_that_just_finished_is_never_pruned() {
        let sandbox = Sandbox::new();
        let history = History::new(sandbox.temp.path().join("history")).with_retention(Retention {
            days: 1,
            min_runs: 0,
        });
        let old = history.begin(Vec::new()).unwrap().finish(false).unwrap();
        let writer = history.begin(Vec::new()).unwrap();
        // 두 실행 모두 보존 기간보다 오래전에 시작한 것이 된다. 오래 걸린 실행과 같다.
        age_runs(&sandbox.temp.path().join("history"), 3);

        let finished = writer.finish(false).unwrap();

        let left: Vec<String> = history.runs().unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(left, vec![finished.id.clone()]);
        assert!(history.entries(&finished.id).is_ok());
        assert_eq!(history.entries(&old.id), Err(CoreError::RunNotFound));
    }

    #[test]
    fn clearing_history_also_removes_journals_missing_from_the_list() {
        let sandbox = Sandbox::new();
        let history_dir = sandbox.temp.path().join("history");
        sandbox.run(&empty_plan());
        fs::write(history_dir.join("orphan.jsonl"), "{}\n").unwrap();
        // 목록이 손상돼 있어도 지울 수 있다.
        fs::write(history_dir.join("index.json"), "{ broken").unwrap();

        assert_eq!(sandbox.history.clear().unwrap(), 2);

        assert!(sandbox.history.runs().unwrap().is_empty());
        let journals = fs::read_dir(&history_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .count();
        assert_eq!(journals, 0);
    }

    #[test]
    fn clearing_history_forgets_runs_but_leaves_files_alone() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Archive {
            folder: "_중복".into(),
        }));
        let archived = sandbox.root.join("_중복");
        let before = fs::read_dir(&archived).unwrap().count();
        assert!(before > 0);

        assert_eq!(sandbox.history.clear().unwrap(), 1);

        assert!(sandbox.history.runs().unwrap().is_empty());
        assert_eq!(
            sandbox.history.entries(&report.run.id),
            Err(CoreError::RunNotFound)
        );
        let left: Vec<_> = fs::read_dir(sandbox.temp.path().join("history"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .collect();
        assert!(left.is_empty());
        assert_eq!(fs::read_dir(&archived).unwrap().count(), before);
        assert_eq!(sandbox.history.clear().unwrap(), 0);
    }

    // ---- 파일 최신화 (PRD-0003) ----

    use crate::model::{VersionRemoval, VersionSettings};
    use crate::tasks::versions::tests::write as write_at;

    impl Sandbox {
        /// 중복 파일 없이 빈 디렉터리로 시작한다.
        fn empty() -> Self {
            let sandbox = Self::new();
            fs::remove_dir_all(&sandbox.root).unwrap();
            fs::create_dir_all(&sandbox.root).unwrap();
            sandbox
        }

        /// a_v1(11-12), a_v2(11-20), a_v3(11-28)
        fn with_versions() -> Self {
            let sandbox = Self::empty();
            write_at(&sandbox.root, "a_v1.txt", 11, 12);
            write_at(&sandbox.root, "a_v2.txt", 11, 20);
            write_at(&sandbox.root, "a_v3.txt", 11, 28);
            sandbox
        }

        fn versions_plan(&self, change: impl FnOnce(&mut VersionSettings)) -> Plan {
            let mut preset = preset::built_ins(crate::Language::Ko).remove(1);
            change(preset.versions.as_mut().unwrap());
            let target = Target {
                language: crate::Language::Ko,
                directory: Directory {
                    id: "d1".into(),
                    path: self.root.clone(),
                    alias: "테스트".into(),
                    preset_id: Some(preset.id.clone()),
                    include_subdirs: true,
                },
                preset: Some(preset),
            };
            plan::create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap()
        }
    }

    #[test]
    fn old_versions_move_to_the_archive_with_their_modified_date() {
        let sandbox = Sandbox::with_versions();
        let plan = sandbox.versions_plan(|_| {});
        assert_eq!(count_changes(&plan), 2);

        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            [
                "_이전 버전/a_v1_20261112.txt",
                "_이전 버전/a_v2_20261120.txt",
                "a_v3.txt"
            ]
        );
        assert!(report.problems.is_empty());
        assert_eq!((summary(&report).done, report.run.undoable), (2, 2));
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.task == Task::Versions));
    }

    #[test]
    fn undo_brings_old_versions_back_under_their_original_names() {
        let sandbox = Sandbox::with_versions();
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.versions_plan(|_| {}));

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 2);
        assert_eq!(sandbox.files(), before);
        assert!(!sandbox.exists("_이전 버전"));
    }

    #[test]
    fn versions_in_subfolders_keep_their_folder_inside_the_archive() {
        let sandbox = Sandbox::empty();
        write_at(&sandbox.root, "sub/b_v1.txt", 11, 1);
        write_at(&sandbox.root, "sub/b_v2.txt", 11, 2);

        sandbox.run(&sandbox.versions_plan(|_| {}));

        assert_eq!(
            sandbox.files(),
            ["_이전 버전/sub/b_v1_20261101.txt", "sub/b_v2.txt"]
        );
    }

    #[test]
    fn an_archived_name_that_is_taken_gets_a_number() {
        let sandbox = Sandbox::with_versions();
        let plan = sandbox.versions_plan(|_| {});
        write_at(&sandbox.root, "_이전 버전/a_v1_20261112.txt", 1, 1);

        sandbox.run(&plan);

        assert!(sandbox.exists("_이전 버전/a_v1_20261112 (2).txt"));
        let untouched = fs::read_to_string(sandbox.root.join("_이전 버전/a_v1_20261112.txt"));
        assert_eq!(untouched.unwrap(), "_이전 버전/a_v1_20261112.txt");
    }

    #[test]
    fn old_versions_stay_when_the_latest_changed_after_the_scan() {
        let sandbox = Sandbox::with_versions();
        let plan = sandbox.versions_plan(|_| {});
        fs::remove_file(sandbox.root.join("a_v3.txt")).unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a_v1.txt", "a_v2.txt"]);
        assert_eq!(summary(&report).skipped, 2);
        assert!(report.problems.iter().all(|p| p.result
            == Outcome::Skipped {
                reason: SkipReason::KeepChanged
            }));
    }

    #[test]
    fn groups_that_need_review_are_not_executed_by_default() {
        let sandbox = Sandbox::empty();
        write_at(&sandbox.root, "c_v1.txt", 11, 15);
        write_at(&sandbox.root, "c_v2.txt", 11, 10);
        let plan = sandbox.versions_plan(|_| {});
        assert_eq!(count_changes(&plan), 0);

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["c_v1.txt", "c_v2.txt"]);
        assert_eq!(summary(&report).done, 0);
    }

    #[test]
    fn old_versions_can_go_to_the_trash_instead() {
        let sandbox = Sandbox::with_versions();
        let plan = sandbox.versions_plan(|settings| settings.removal = VersionRemoval::Trash);

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a_v3.txt"]);
        assert_eq!((report.run.trashed, report.run.undoable), (2, 0));
    }

    #[test]
    fn the_latest_can_lose_its_marker_and_undo_restores_everything() {
        let sandbox = Sandbox::empty();
        write_at(&sandbox.root, "보고서.txt", 11, 1);
        write_at(&sandbox.root, "보고서_v2.txt", 11, 9);
        let before = sandbox.files();
        let plan = sandbox.versions_plan(|settings| settings.strip_marker_from_latest = true);

        let report = sandbox.run(&plan);

        // 원본이 보관 폴더로 간 뒤 최신본이 그 이름을 받는다.
        assert_eq!(
            sandbox.files(),
            ["_이전 버전/보고서_20261101.txt", "보고서.txt"]
        );
        let latest = fs::read_to_string(sandbox.root.join("보고서.txt")).unwrap();
        assert_eq!(latest, "보고서_v2.txt");
        assert!(report.problems.is_empty());
        assert_eq!(report.run.undoable, 2);

        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        assert_eq!(sandbox.files(), before);
    }

    #[test]
    fn the_latest_keeps_its_name_when_the_plain_name_is_taken() {
        let sandbox = Sandbox::with_versions();
        let plan = sandbox.versions_plan(|settings| settings.strip_marker_from_latest = true);
        // 스캔 뒤에 같은 이름의 파일이 생겼다.
        fs::write(sandbox.root.join("a.txt"), "someone else").unwrap();

        let report = sandbox.run(&plan);

        assert!(sandbox.exists("a_v3.txt"));
        assert_eq!(
            fs::read_to_string(sandbox.root.join("a.txt")).unwrap(),
            "someone else"
        );
        assert_eq!(
            report.problems.last().unwrap().result,
            Outcome::Skipped {
                reason: SkipReason::TargetExists
            }
        );
    }

    #[test]
    fn dedupe_runs_before_versions_in_the_same_directory() {
        let sandbox = Sandbox::empty();
        fs::write(sandbox.root.join("보고서.pdf"), "same").unwrap();
        fs::write(sandbox.root.join("보고서 (1).pdf"), "same").unwrap();
        write_at(&sandbox.root, "메모_v1.txt", 11, 1);
        write_at(&sandbox.root, "메모_v2.txt", 11, 2);
        let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
        preset.classify = None;
        preset.versions = preset::built_ins(crate::Language::Ko).remove(1).versions;
        let target = Target {
            language: crate::Language::Ko,
            directory: Directory {
                id: "d1".into(),
                path: sandbox.root.clone(),
                alias: "테스트".into(),
                preset_id: Some(preset.id.clone()),
                include_subdirs: true,
            },
            preset: Some(preset),
        };
        let plan = plan::create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            [
                "_이전 버전/메모_v1_20261101.txt",
                "메모_v2.txt",
                "보고서.pdf"
            ]
        );
        let tasks: Vec<Task> = sandbox
            .history
            .entries(&report.run.id)
            .unwrap()
            .iter()
            .filter(|e| !matches!(e.action, Action::CreateDir { .. }))
            .map(|e| e.task)
            .collect();
        assert_eq!(tasks, [Task::Dedupe, Task::Versions]);
        assert_eq!((report.run.trashed, report.run.undoable), (1, 1));
    }

    // ---- 자동 분류 (PRD-0005) ----

    use crate::model::{ClassifyRule, Condition, OnConflict, Preset};

    impl Sandbox {
        /// 기본 "다운로드 정리" 프리셋(중복 제거 + 종류별 분류)을 고쳐 계획을 만든다.
        fn classify_plan(&self, change: impl FnOnce(&mut Preset)) -> Plan {
            let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
            change(&mut preset);
            let target = Target {
                language: crate::Language::Ko,
                directory: Directory {
                    id: "d1".into(),
                    path: self.root.clone(),
                    alias: "테스트".into(),
                    preset_id: Some(preset.id.clone()),
                    include_subdirs: false,
                },
                preset: Some(preset),
            };
            plan::create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap()
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    #[test]
    fn files_move_into_their_category_folders_and_a_second_run_finds_nothing() {
        let sandbox = Sandbox::empty();
        for name in ["a.pdf", "b.jpg", "c.zip", "메모"] {
            sandbox.write(name, name);
        }
        sandbox.write("기존 폴더/안.pdf", "inside");

        let plan = sandbox.classify_plan(|_| {});
        assert_eq!(count_changes(&plan), 3);
        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            [
                "기존 폴더/안.pdf",
                "메모",
                "문서/a.pdf",
                "압축 파일/c.zip",
                "이미지/b.jpg"
            ]
        );
        assert!(report.problems.is_empty());
        assert_eq!((summary(&report).done, report.run.undoable), (3, 3));
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.task == Task::Classify));

        // 같은 디렉터리에 다시 실행하면 할 일이 없다. (FR-0005-22)
        assert_eq!(count_changes(&sandbox.classify_plan(|_| {})), 0);
    }

    #[test]
    fn undo_puts_classified_files_back_and_removes_the_new_folders() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "a");
        sandbox.write("b.jpg", "b");
        sandbox.write("문서/이미 있던.pdf", "x");
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.classify_plan(|_| {}));

        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(sandbox.files(), before);
        // 이 실행이 만든 폴더만 지운다.
        assert!(!sandbox.exists("이미지"));
        assert!(sandbox.exists("문서"));
    }

    #[test]
    fn a_same_named_file_in_the_target_is_never_overwritten() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "new one");
        sandbox.write("문서/a.pdf", "old one");

        sandbox.run(&sandbox.classify_plan(|_| {}));

        assert_eq!(sandbox.files(), ["문서/a (2).pdf", "문서/a.pdf"]);
        let read = |name: &str| fs::read_to_string(sandbox.root.join(name)).unwrap();
        assert_eq!(read("문서/a.pdf"), "old one");
        assert_eq!(read("문서/a (2).pdf"), "new one");
    }

    #[test]
    fn a_conflict_is_left_in_place_when_the_preset_skips_conflicts() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "new one");
        sandbox.write("문서/a.pdf", "old one");
        let plan = sandbox.classify_plan(|preset| {
            preset.classify.as_mut().unwrap().on_conflict = OnConflict::Skip;
        });

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a.pdf", "문서/a.pdf"]);
        assert_eq!(summary(&report).done, 0);
    }

    #[test]
    fn an_identical_file_already_in_the_target_is_handled_as_a_duplicate() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "same bytes");
        sandbox.write("문서/a.pdf", "same bytes");

        let report = sandbox.run(&sandbox.classify_plan(|_| {}));

        // 옮기지 않고 프리셋의 중복 처리 방식(휴지통)을 따른다.
        assert_eq!(sandbox.files(), ["문서/a.pdf"]);
        assert_eq!(sandbox.trash.trashed.lock().unwrap().len(), 1);
        assert_eq!((report.run.trashed, report.run.undoable), (1, 0));
    }

    #[test]
    fn the_duplicate_stays_when_the_copy_in_the_target_changed() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "same bytes");
        sandbox.write("문서/a.pdf", "same bytes");
        let plan = sandbox.classify_plan(|_| {});
        sandbox.write("문서/a.pdf", "edited later");

        let report = sandbox.run(&plan);

        assert!(sandbox.exists("a.pdf"));
        assert_eq!(
            report.problems[0].result,
            Outcome::Skipped {
                reason: SkipReason::KeepChanged
            }
        );
    }

    #[test]
    fn date_variables_use_the_modified_date() {
        let sandbox = Sandbox::empty();
        write_at(&sandbox.root, "IMG_1.jpg", 12, 3);
        let plan = sandbox.classify_plan(|preset| {
            let classify = preset.classify.as_mut().unwrap();
            classify.rules = vec![ClassifyRule {
                id: "r1".into(),
                conditions: vec![Condition::Category {
                    name: "이미지".into(),
                }],
                target: "{연도}/{월}".into(),
            }];
        });

        sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["2026/12/IMG_1.jpg"]);
    }

    #[test]
    fn a_file_changed_after_the_scan_is_not_moved() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "a");
        sandbox.write("b.pdf", "b");
        let plan = sandbox.classify_plan(|_| {});
        sandbox.write("a.pdf", "edited after the scan");
        fs::remove_file(sandbox.root.join("b.pdf")).unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a.pdf"]);
        assert_eq!(summary(&report).skipped, 2);
    }

    #[test]
    fn excluded_and_retargeted_moves_are_respected() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "a");
        sandbox.write("b.pdf", "b");
        let mut plan = sandbox.classify_plan(|_| {});
        let id = |plan: &Plan, name: &str| {
            let moves = &plan.directories[0].classify.as_ref().unwrap().moves;
            moves
                .iter()
                .find(|m| m.file.name == name)
                .unwrap()
                .id
                .clone()
        };
        plan.apply(PlanEdit::Move {
            directory_id: "d1".into(),
            move_id: id(&plan, "a.pdf"),
            included: false,
        })
        .unwrap();
        plan.apply(PlanEdit::Target {
            directory_id: "d1".into(),
            move_id: id(&plan, "b.pdf"),
            folder: "계약/2026".into(),
        })
        .unwrap();

        sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a.pdf", "계약/2026/b.pdf"]);
    }

    #[test]
    fn all_three_tasks_run_in_order_in_one_directory() {
        let sandbox = Sandbox::empty();
        sandbox.write("x.pdf", "same");
        sandbox.write("x (1).pdf", "same");
        write_at(&sandbox.root, "보고서_v1.pdf", 11, 1);
        write_at(&sandbox.root, "보고서_v2.pdf", 11, 2);
        let plan = sandbox.classify_plan(|preset| {
            preset.versions = preset::built_ins(crate::Language::Ko).remove(1).versions;
        });

        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            [
                "_이전 버전/보고서_v1_20261101.pdf",
                "문서/x.pdf",
                "문서/보고서_v2.pdf"
            ]
        );
        assert!(report.problems.is_empty());
        let mut tasks: Vec<Task> = sandbox
            .history
            .entries(&report.run.id)
            .unwrap()
            .iter()
            .filter(|e| !matches!(e.action, Action::CreateDir { .. }))
            .map(|e| e.task)
            .collect();
        tasks.dedup();
        assert_eq!(tasks, [Task::Dedupe, Task::Versions, Task::Classify]);
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_behind_a_linked_folder_is_not_grounds_for_removal() {
        let sandbox = Sandbox::empty();
        let outside = sandbox.temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("a.pdf"), "same bytes").unwrap();
        sandbox.write("a.pdf", "same bytes");
        std::os::unix::fs::symlink(&outside, sandbox.root.join("문서")).unwrap();

        let plan = sandbox.classify_plan(|_| {});
        assert_eq!(count_changes(&plan), 0);
        let report = sandbox.run(&plan);

        assert!(sandbox.exists("a.pdf"));
        assert!(sandbox.trash.trashed.lock().unwrap().is_empty());
        assert_eq!(summary(&report).done, 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_target_folder_replaced_by_a_link_after_the_scan_stops_the_duplicate_removal() {
        let sandbox = Sandbox::empty();
        sandbox.write("a.pdf", "same bytes");
        sandbox.write("문서/a.pdf", "same bytes");
        let plan = sandbox.classify_plan(|_| {});
        // 스캔 뒤에 대상 폴더가 같은 파일을 담은 바깥 폴더의 링크로 바뀌었다.
        let outside = sandbox.temp.path().join("outside");
        fs::rename(sandbox.root.join("문서"), &outside).unwrap();
        std::os::unix::fs::symlink(&outside, sandbox.root.join("문서")).unwrap();

        let report = sandbox.run(&plan);

        assert!(sandbox.exists("a.pdf"));
        assert!(sandbox.trash.trashed.lock().unwrap().is_empty());
        assert_eq!(summary(&report).failed, 1);
    }

    /// 디렉터리 세 개: 중복이 있는 `dir`(d1), 버전이 있는 `work`(d2), 사라진 경로(d3).
    fn batch(sandbox: &Sandbox) -> Plan {
        let work = sandbox.root.with_file_name("work");
        fs::create_dir_all(&work).unwrap();
        write_at(&work, "a_v1.txt", 11, 12);
        write_at(&work, "a_v2.txt", 11, 20);
        let mut dedupe = preset::built_ins(crate::Language::Ko).remove(0);
        dedupe.classify = None;
        let versions = preset::built_ins(crate::Language::Ko).remove(1);
        let target = |id: &str, path: PathBuf, preset: &Preset| Target {
            language: crate::Language::Ko,
            directory: Directory {
                id: id.into(),
                path,
                alias: id.into(),
                preset_id: Some(preset.id.clone()),
                include_subdirs: true,
            },
            preset: Some(preset.clone()),
        };
        let targets = [
            target("d1", sandbox.root.clone(), &dedupe),
            target("d2", work, &versions),
            target("d3", sandbox.root.with_file_name("gone"), &dedupe),
        ];
        plan::create(&targets, &HashCache::in_memory(), &Job::silent()).unwrap()
    }

    #[test]
    fn a_batch_handles_each_directory_with_its_own_preset() {
        let sandbox = Sandbox::new();
        let plan = batch(&sandbox);

        let report = sandbox.run(&plan);

        // d1은 중복 제거, d2는 파일 최신화. 사라진 d3는 사유와 함께 건너뛴다. (FR-0006-02)
        assert_eq!(sandbox.files(), ["a.txt", "unique.txt"]);
        let work = sandbox.root.with_file_name("work");
        assert!(work.join("_이전 버전/a_v1_20261112.txt").exists());
        assert!(work.join("a_v2.txt").exists());
        assert_eq!(
            report.skipped,
            [SkippedDirectory {
                directory_id: "d3".into(),
                alias: "d3".into(),
                reason: SkipDirectory::Unavailable,
            }]
        );
        let per_task: Vec<(&str, Task, u64)> = report
            .run
            .directories
            .iter()
            .flat_map(|d| {
                d.tasks
                    .iter()
                    .map(|t| (d.directory_id.as_str(), t.task, t.summary.done))
            })
            .collect();
        assert_eq!(
            per_task,
            [("d1", Task::Dedupe, 2), ("d2", Task::Versions, 1)]
        );
    }

    #[test]
    fn the_report_counts_match_the_journal() {
        let mut sandbox = Sandbox::new();
        sandbox.trash.fail_on = Some("b.txt");
        let plan = batch(&sandbox);

        let report = sandbox.run(&plan);

        let entries = sandbox.history.entries(&report.run.id).unwrap();
        let changes = entries
            .iter()
            .filter(|e| !matches!(e.action, Action::CreateDir { .. }));
        let done = changes
            .clone()
            .filter(|e| e.result == Outcome::Done)
            .count() as u64;
        let failed = changes.filter(|e| e.result != Outcome::Done).count() as u64;
        let total = |pick: fn(&RunSummary) -> u64| -> u64 {
            report
                .run
                .directories
                .iter()
                .map(|d| pick(&d.summary))
                .sum()
        };
        assert_eq!((done, failed), (2, 1));
        assert_eq!(total(|s| s.done), done);
        assert_eq!(total(|s| s.failed), failed);
        assert_eq!(report.problems.len() as u64, failed);
        for directory in &report.run.directories {
            let by_task: u64 = directory.tasks.iter().map(|t| t.summary.done).sum();
            assert_eq!(by_task, directory.summary.done);
        }
    }

    #[test]
    fn a_batch_can_be_undone_one_directory_at_a_time() {
        let sandbox = Sandbox::new();
        let work = sandbox.root.with_file_name("work");
        let mut plan = batch(&sandbox);
        plan.directories[0].dedupe.as_mut().unwrap().removal = archive();
        let report = sandbox.run(&plan);
        assert!(sandbox.exists("_중복/b.txt"));

        let job = Job::silent();
        let undone = sandbox
            .history
            .undo(&report.run.id, Some("d2"), &job)
            .unwrap();

        // d2만 되돌아오고 d1의 변경은 그대로다. (FR-0006-24)
        assert_eq!(undone.restored, 1);
        assert!(work.join("a_v1.txt").exists());
        assert!(!work.join("_이전 버전").exists());
        assert!(sandbox.exists("_중복/b.txt"));
        // 마지막 실행 요약도 되돌린 디렉터리만 되돌렸다고 알린다.
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d2"].undone, crate::history::Undone::All);
        assert_eq!(last["d1"].undone, crate::history::Undone::No);

        sandbox.history.undo(&report.run.id, None, &job).unwrap();
        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].undone, crate::history::Undone::All);
        assert_eq!(
            sandbox.files(),
            ["a.txt", "b.txt", "sub/c.txt", "unique.txt"]
        );
    }

    #[test]
    fn an_excluded_directory_or_task_is_left_untouched() {
        let sandbox = Sandbox::new();
        let work = sandbox.root.with_file_name("work");
        let mut plan = batch(&sandbox);
        plan.apply(PlanEdit::Directory {
            directory_id: "d1".into(),
            included: false,
        })
        .unwrap();
        plan.apply(PlanEdit::Task {
            directory_id: "d2".into(),
            task: Task::Versions,
            included: false,
        })
        .unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(count_changes(&plan), 0);
        assert_eq!(
            sandbox.files(),
            ["a.txt", "b.txt", "sub/c.txt", "unique.txt"]
        );
        assert!(work.join("a_v1.txt").exists());
        assert_eq!(report.run.directories.len(), 1);
        assert_eq!(summary(&report), RunSummary::default());
    }

    #[test]
    fn a_batch_cancelled_midway_can_be_undone_completely() {
        let sandbox = Sandbox::new();
        let work = sandbox.root.with_file_name("work");
        let mut plan = batch(&sandbox);
        plan.directories[0].dedupe.as_mut().unwrap().removal = archive();
        // 첫 진행 보고 뒤(파일 하나를 처리한 뒤)에 취소한다.
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let seen = AtomicBool::new(false);
        let job = Job::unthrottled(
            cancelled,
            Box::new(move |progress| {
                if progress.stage == Stage::Execute && seen.swap(true, Ordering::Relaxed) {
                    flag.store(true, Ordering::Relaxed);
                }
            }),
        );

        let report = run(&plan, &sandbox.history, &sandbox.trash, &job).unwrap();

        assert!(report.run.cancelled);
        assert!(work.join("a_v1.txt").exists(), "d2 must not have started");
        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        assert_eq!(
            sandbox.files(),
            ["a.txt", "b.txt", "sub/c.txt", "unique.txt"]
        );
    }

    #[test]
    fn progress_names_the_directory_and_the_task() {
        let sandbox = Sandbox::new();
        let plan = batch(&sandbox);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let job = Job::new(
            Arc::new(AtomicBool::new(false)),
            Box::new(move |progress| sink.lock().unwrap().push(progress)),
        );

        run(&plan, &sandbox.history, &sandbox.trash, &job).unwrap();

        let seen = seen.lock().unwrap();
        let first = &seen[0];
        assert_eq!(
            (first.directory.as_str(), first.task),
            ("d1", Some(Task::Dedupe))
        );
        assert_eq!((first.done, first.total), (0, 3));
        let last = seen.last().unwrap();
        assert_eq!((last.done, last.total), (3, 3));
    }

    /// `one`(d1)과 `two`(d2). 두 곳에 같은 내용의 파일이 있고, d2 안에도 사본이 하나 더 있다.
    struct Pair {
        sandbox: Sandbox,
        one: PathBuf,
        two: PathBuf,
    }

    impl Pair {
        fn new() -> Self {
            let sandbox = Sandbox::empty();
            let one = sandbox.root.with_file_name("one");
            let two = sandbox.root.with_file_name("two");
            for (dir, name, content) in [
                (&one, "사진.jpg", "photo"),
                (&one, "혼자.txt", "only here"),
                (&two, "사진 사본.jpg", "photo"),
                (&two, "사진 사본 (1).jpg", "photo"),
                (&two, "다른.txt", "only there"),
            ] {
                fs::create_dir_all(dir).unwrap();
                fs::write(dir.join(name), content).unwrap();
            }
            Self { sandbox, one, two }
        }

        fn targets(&self, change: impl Fn(&mut Preset)) -> Vec<Target> {
            let mut preset = preset::built_ins(crate::Language::Ko).remove(0);
            preset.classify = None;
            change(&mut preset);
            [("d1", &self.one), ("d2", &self.two)]
                .into_iter()
                .map(|(id, path)| Target {
                    language: crate::Language::Ko,
                    directory: Directory {
                        id: id.into(),
                        path: path.clone(),
                        alias: id.into(),
                        preset_id: Some(preset.id.clone()),
                        include_subdirs: true,
                    },
                    preset: Some(preset.clone()),
                })
                .collect()
        }

        fn plan(&self, change: impl Fn(&mut Preset)) -> Plan {
            let cache = HashCache::in_memory();
            let job = Job::silent();
            let mut plan = plan::create(&self.targets(change), &cache, &job).unwrap();
            plan.find_cross(&cache, &job).unwrap();
            plan
        }

        fn names(dir: &Path) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn swapping_a_preset_replans_only_that_directory_for_this_run() {
        let pair = Pair::new();
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = pair.plan(|_| {});
        assert!(plan.cross.is_some());
        let first = plan.directories[0].clone();
        let linked = plan.directories[1].preset.clone().unwrap();
        assert!(!linked.temporary);
        plan.apply(PlanEdit::Directory {
            directory_id: "d2".into(),
            included: false,
        })
        .unwrap();

        // 파일 최신화만 하는 프리셋으로 바꾼다.
        let mut target = pair.targets(|_| {}).remove(1);
        let mut other = preset::built_ins(crate::Language::Ko).remove(1);
        other.dedupe = None;
        other.classify = None;
        target.preset = Some(other.clone());
        plan.swap_preset(&target, &cache, &job).unwrap();

        let second = &plan.directories[1];
        assert_eq!(
            second.preset,
            Some(PlanPreset {
                id: other.id.clone(),
                name: other.name.clone(),
                temporary: true,
            })
        );
        assert!(second.dedupe.is_none());
        assert!(second.versions.is_some());
        // 빼 둔 디렉터리는 빠진 채로 있고, 디렉터리 사이의 중복은 다시 찾아야 한다.
        assert!(!second.included);
        assert!(plan.cross.is_none());
        assert_eq!(plan.directories[0].dedupe, first.dedupe);
        assert_eq!(plan.directories[0].preset, first.preset);

        // 연결된 프리셋으로 돌아오면 임시가 아니다.
        let back = pair.targets(|_| {}).remove(1);
        plan.swap_preset(&back, &cache, &job).unwrap();
        assert_eq!(plan.directories[1].preset, Some(linked));
        assert!(plan.directories[1].dedupe.is_some());
    }

    #[test]
    fn a_refused_or_cancelled_swap_leaves_the_plan_as_it_was() {
        let pair = Pair::new();
        let cache = HashCache::in_memory();
        let mut plan = pair.plan(|_| {});
        let before = plan.clone();

        let mut stranger = pair.targets(|_| {}).remove(1);
        stranger.directory.id = "d9".into();
        assert_eq!(
            plan.swap_preset(&stranger, &cache, &Job::silent()),
            Err(CoreError::InvalidEdit)
        );

        let mut without = pair.targets(|_| {}).remove(1);
        without.preset = None;
        assert_eq!(
            plan.swap_preset(&without, &cache, &Job::silent()),
            Err(CoreError::PresetNotFound)
        );

        let cancelled = Job::new(Arc::new(AtomicBool::new(true)), Box::new(|_| {}));
        assert_eq!(
            plan.swap_preset(&pair.targets(|_| {}).remove(1), &cache, &cancelled),
            Err(CoreError::Cancelled)
        );

        assert_eq!(plan, before);
    }

    #[test]
    fn swapping_to_a_preset_without_tasks_skips_the_directory() {
        let pair = Pair::new();
        let mut plan = pair.plan(|_| {});
        let mut target = pair.targets(|_| {}).remove(1);
        let mut empty = preset::built_ins(crate::Language::Ko).remove(0);
        empty.id = "empty".into();
        empty.dedupe = None;
        empty.versions = None;
        empty.classify = None;
        target.preset = Some(empty);

        plan.swap_preset(&target, &HashCache::in_memory(), &Job::silent())
            .unwrap();

        let second = &plan.directories[1];
        assert_eq!(second.skipped, Some(SkipDirectory::NoTasks));
        assert!(!second.included);
        assert_eq!(second.preset.as_ref().map(|p| p.temporary), Some(true));
    }

    #[test]
    fn a_directory_skipped_for_having_no_tasks_runs_again_after_a_swap() {
        let pair = Pair::new();
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = pair.plan(|_| {});
        let mut empty = preset::built_ins(crate::Language::Ko).remove(0);
        empty.dedupe = None;
        empty.versions = None;
        empty.classify = None;
        let mut target = pair.targets(|_| {}).remove(1);
        target.preset = Some(empty);
        plan.swap_preset(&target, &cache, &job).unwrap();
        assert!(!plan.directories[1].included);

        plan.swap_preset(&pair.targets(|_| {}).remove(1), &cache, &job)
            .unwrap();

        assert_eq!(plan.directories[1].skipped, None);
        assert!(plan.directories[1].included);
    }

    #[test]
    fn a_swap_that_cannot_read_the_directory_keeps_the_current_plan() {
        let pair = Pair::new();
        let mut plan = pair.plan(|_| {});
        let before = plan.clone();
        let mut target = pair.targets(|_| {}).remove(1);
        let moved = pair.two.with_file_name("moved");
        fs::rename(&pair.two, &moved).unwrap();
        target.preset = Some(preset::built_ins(crate::Language::Ko).remove(1));

        let swapped = plan.swap_preset(&target, &HashCache::in_memory(), &Job::silent());

        assert!(matches!(
            swapped,
            Err(CoreError::DirectoryUnavailable { .. })
        ));
        assert_eq!(plan, before);
    }

    #[test]
    fn a_swap_discards_cross_removals_planned_in_other_directories() {
        let pair = Pair::new();
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = pair.plan(|_| {});
        // 디렉터리 사이의 중복으로 두 번째 디렉터리에서 치울 파일이 있다.
        let doomed: Vec<PathBuf> = plan
            .cross_removals()
            .map(|(_, _, _, file)| file.entry.path.clone())
            .collect();
        assert!(!doomed.is_empty());

        // 첫 번째 디렉터리의 프리셋을 바꾼다. 두 번째 디렉터리는 그대로인데도 치울 파일이 없어진다.
        let mut target = pair.targets(|_| {}).remove(0);
        let mut other = preset::built_ins(crate::Language::Ko).remove(1);
        other.dedupe = None;
        other.classify = None;
        target.preset = Some(other);
        plan.swap_preset(&target, &cache, &job).unwrap();

        assert_eq!(plan.cross_removals().count(), 0);
        // 찾은 결과를 버렸으므로 그 파일들은 실행해도 남는다.
        pair.sandbox.run(&plan);
        assert!(doomed.iter().all(|path| path.exists()));
    }

    #[test]
    fn duplicates_across_directories_keep_the_copy_in_the_first_directory() {
        let pair = Pair::new();
        let plan = pair.plan(|_| {});

        let groups = &plan.cross.as_ref().unwrap().groups;
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].keep, [pair.one.join("사진.jpg")]);
        // d2 안의 사본 하나는 d2의 중복 제거가, 남은 하나는 디렉터리 사이의 중복이 치운다.
        assert_eq!(groups[0].files.len(), 2);
        assert_eq!(count_changes(&plan), 2);

        let report = pair.sandbox.run(&plan);

        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(Pair::names(&pair.one), ["사진.jpg", "혼자.txt"]);
        assert_eq!(Pair::names(&pair.two), ["다른.txt"]);
        // 치운 파일은 그 파일이 있던 디렉터리의 변경으로 기록한다.
        let d2 = &report.run.directories[1];
        assert_eq!((d2.directory_id.as_str(), d2.summary.done), ("d2", 2));
        assert_eq!(report.run.directories[0].summary.done, 0);
    }

    #[test]
    fn cross_duplicates_go_to_the_archive_of_their_own_directory_and_come_back() {
        let pair = Pair::new();
        let plan = pair.plan(|preset| preset.dedupe.as_mut().unwrap().removal = archive());

        let report = pair.sandbox.run(&plan);

        assert_eq!(Pair::names(&pair.one), ["사진.jpg", "혼자.txt"]);
        assert_eq!(Pair::names(&pair.two), ["_중복", "다른.txt"]);
        assert_eq!(Pair::names(&pair.two.join("_중복")).len(), 2);

        pair.sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        assert_eq!(
            Pair::names(&pair.two),
            ["다른.txt", "사진 사본 (1).jpg", "사진 사본.jpg"]
        );
    }

    #[test]
    fn a_cross_duplicate_stays_when_the_kept_copy_changed() {
        let pair = Pair::new();
        let plan = pair.plan(|_| {});
        fs::write(pair.one.join("사진.jpg"), "edited after the scan").unwrap();

        let report = pair.sandbox.run(&plan);

        // d2 안의 사본 하나는 d2에 남는 파일을 근거로 치운다. 그 남는 파일은 치우지 않는다.
        assert_eq!(Pair::names(&pair.two).len(), 2);
        assert_eq!(report.problems.len(), 1);
        assert_eq!(
            report.problems[0].result,
            Outcome::Skipped {
                reason: SkipReason::KeepChanged
            }
        );
    }

    #[test]
    fn the_kept_copy_can_be_moved_to_the_other_directory() {
        let pair = Pair::new();
        let mut plan = pair.plan(|_| {});
        let group = plan.cross.as_ref().unwrap().groups[0].clone();
        let other = group.removals().next().unwrap().entry.path.clone();
        plan.apply(PlanEdit::CrossKeep {
            group_id: group.id.clone(),
            keep: vec![other.clone()],
        })
        .unwrap();

        pair.sandbox.run(&plan);

        assert_eq!(Pair::names(&pair.one), ["혼자.txt"]);
        assert!(other.exists());

        let nothing = PlanEdit::CrossKeep {
            group_id: group.id,
            keep: Vec::new(),
        };
        assert_eq!(plan.apply(nothing), Err(CoreError::InvalidEdit));
    }

    #[test]
    fn an_excluded_cross_group_changes_nothing() {
        let pair = Pair::new();
        let mut plan = pair.plan(|_| {});
        let group_id = plan.cross.as_ref().unwrap().groups[0].id.clone();
        plan.apply(PlanEdit::CrossGroup {
            group_id,
            included: false,
        })
        .unwrap();

        pair.sandbox.run(&plan);

        // d2 안의 중복 제거만 수행된다.
        assert_eq!(Pair::names(&pair.one), ["사진.jpg", "혼자.txt"]);
        assert_eq!(Pair::names(&pair.two).len(), 2);
    }

    #[test]
    fn editing_dedupe_inside_a_directory_discards_the_cross_result() {
        let pair = Pair::new();
        for edit in [
            PlanEdit::Directory {
                directory_id: "d1".into(),
                included: false,
            },
            PlanEdit::Task {
                directory_id: "d2".into(),
                task: Task::Dedupe,
                included: false,
            },
        ] {
            let mut plan = pair.plan(|_| {});
            plan.apply(edit).unwrap();
            assert_eq!(plan.cross, None);
            assert_eq!(plan.cross_removals().count(), 0);
        }
        let mut plan = pair.plan(|_| {});
        let group_id = plan.directories[1].dedupe.as_ref().unwrap().groups[0]
            .id
            .clone();
        plan.apply(PlanEdit::Group {
            directory_id: "d2".into(),
            task: Task::Dedupe,
            group_id,
            included: false,
        })
        .unwrap();
        assert_eq!(plan.cross, None);
    }

    #[test]
    fn a_file_seen_through_two_nested_directories_is_not_its_own_duplicate() {
        let pair = Pair::new();
        let mut targets = pair.targets(|_| {});
        // d2를 d1 안의 폴더로 바꾼다. d1은 하위 폴더까지 다루므로 같은 파일을 둘 다 본다.
        let inner = pair.one.join("안");
        fs::create_dir(&inner).unwrap();
        fs::write(inner.join("메모.txt"), "nested once").unwrap();
        targets[1].directory.path = inner;
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = plan::create(&targets, &cache, &job).unwrap();

        plan.find_cross(&cache, &job).unwrap();

        assert_eq!(plan.cross.as_ref().unwrap().groups, []);
        assert_eq!(count_changes(&plan), 0);
    }

    #[test]
    fn files_removed_as_cross_duplicates_are_not_planned_by_later_tasks() {
        let pair = Pair::new();
        fs::write(pair.two.join("보고서.pdf"), "report").unwrap();
        fs::write(pair.one.join("보고서 원본.pdf"), "report").unwrap();
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut targets = pair.targets(|preset| {
            *preset = preset::built_ins(crate::Language::Ko).remove(0);
        });
        for target in &mut targets {
            target.directory.include_subdirs = false;
        }
        let mut plan = plan::create(&targets, &cache, &job).unwrap();
        let moving = |plan: &Plan| -> Vec<String> {
            plan.directories[1]
                .moves()
                .map(|(_, item)| item.file.name.clone())
                .collect()
        };
        assert!(moving(&plan).contains(&"보고서.pdf".to_string()));

        plan.find_cross(&cache, &job).unwrap();

        assert!(!moving(&plan).contains(&"보고서.pdf".to_string()));
    }

    #[test]
    fn cross_duplicates_need_two_directories_with_dedupe() {
        let sandbox = Sandbox::new();
        let mut plan = sandbox.plan(Removal::Trash);

        let result = plan.find_cross(&HashCache::in_memory(), &Job::silent());

        assert_eq!(result, Err(CoreError::InvalidEdit));
        assert_eq!(plan.cross, None);
    }

    #[test]
    fn a_copy_in_another_directorys_archive_is_never_the_one_to_keep() {
        let pair = Pair::new();
        // d1이 d2의 보관 폴더다. 거기에 예전에 보관한 사본이 있고, d2에 원본이 살아 있다.
        let archive_dir = pair.two.join("_중복");
        fs::create_dir(&archive_dir).unwrap();
        fs::write(archive_dir.join("원본.bin"), "precious").unwrap();
        fs::write(pair.two.join("원본.bin"), "precious").unwrap();
        let mut targets =
            pair.targets(|preset| preset.dedupe.as_mut().unwrap().removal = archive());
        targets[0].directory.path = archive_dir;
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = plan::create(&targets, &cache, &job).unwrap();

        plan.find_cross(&cache, &job).unwrap();
        pair.sandbox.run(&plan);

        assert_eq!(plan.cross.as_ref().unwrap().groups, []);
        assert!(pair.two.join("원본.bin").exists());
    }

    #[test]
    fn a_file_the_outer_directory_already_removes_is_not_planned_twice() {
        let pair = Pair::new();
        // d2를 d1 안의 폴더로 둔다. d1의 중복 제거가 안쪽 사본을 치운다.
        let inner = pair.one.join("안");
        fs::create_dir(&inner).unwrap();
        fs::write(inner.join("사진 복사.jpg"), "photo").unwrap();
        let mut targets = pair.targets(|_| {});
        targets[1].directory.path = inner;
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let mut plan = plan::create(&targets, &cache, &job).unwrap();
        assert_eq!(count_changes(&plan), 1);

        plan.find_cross(&cache, &job).unwrap();

        assert_eq!(plan.cross.as_ref().unwrap().groups, []);
        assert_eq!(count_changes(&plan), 1);
        assert!(pair.sandbox.run(&plan).problems.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_file_that_is_the_same_file_as_the_removal_does_not_count_as_a_copy() {
        let pair = Pair::new();
        let kept = pair.one.join("문서.txt");
        let other = pair.two.join("문서.txt");
        for path in [&kept, &other] {
            fs::write(path, "the only content").unwrap();
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
            )
            .unwrap();
        }
        let plan = pair.plan(|_| {});
        assert_eq!(plan.cross.as_ref().unwrap().groups.len(), 2);
        // 스캔 뒤에 두 경로가 한 파일을 가리키게 된다. 크기와 수정 시각은 그대로다.
        fs::remove_file(&other).unwrap();
        fs::hard_link(&kept, &other).unwrap();

        let report = pair.sandbox.run(&plan);

        assert!(kept.exists() && other.exists());
        assert!(report.problems.iter().any(|entry| {
            entry.result
                == Outcome::Skipped {
                    reason: SkipReason::KeepChanged,
                }
        }));
    }

    #[test]
    fn a_failed_edit_still_discards_the_cross_result() {
        let pair = Pair::new();
        let mut plan = pair.plan(|_| {});

        let unknown_group = PlanEdit::Group {
            directory_id: "d2".into(),
            task: Task::Dedupe,
            group_id: "nope".into(),
            included: false,
        };

        assert_eq!(plan.apply(unknown_group), Err(CoreError::InvalidEdit));
        assert_eq!(plan.cross, None);
    }

    /// 계획을 만든 뒤 언어 설정이 바뀌어도, 고치거나 프리셋을 바꿔 다시 계산한 결과는
    /// 계획을 만들 때의 언어로 나온다. (FR-0008-14)
    #[test]
    fn a_plan_keeps_the_language_it_was_made_in() {
        let sandbox = Sandbox::empty();
        fs::write(sandbox.root.join("메모.txt"), "memo").unwrap();
        fs::write(sandbox.root.join("README"), "readme").unwrap();
        let sorting = |language: Language, name: &str| {
            let mut preset = preset::built_ins(language).remove(0);
            preset.id = name.into();
            preset.dedupe = None;
            let classify = preset.classify.as_mut().unwrap();
            classify.rules = vec![ClassifyRule {
                id: "r".into(),
                conditions: vec![Condition::Size {
                    min_bytes: Some(0),
                    max_bytes: None,
                }],
                target: "{category}/{ext}".into(),
            }];
            preset
        };
        let target = |language: Language, preset: Preset| Target {
            language,
            directory: Directory {
                id: "d1".into(),
                path: sandbox.root.clone(),
                alias: "d1".into(),
                preset_id: Some(preset.id.clone()),
                include_subdirs: false,
            },
            preset: Some(preset),
        };
        let folders = |plan: &Plan| {
            let mut folders: Vec<String> = plan.directories[0]
                .classify
                .as_ref()
                .unwrap()
                .moves
                .iter()
                .map(|m| m.folder.clone())
                .collect();
            folders.sort();
            folders
        };
        let cache = HashCache::in_memory();
        let job = Job::silent();
        let korean = ["기타/확장자 없음", "문서/txt"];

        let first = target(Language::Ko, sorting(Language::Ko, "p1"));
        let mut plan = plan::create(&[first], &cache, &job).unwrap();
        assert_eq!(plan.language, Language::Ko);
        assert_eq!(folders(&plan), korean);

        // 고쳐서 다시 계산해도 그대로다.
        let move_id = plan.directories[0].classify.as_ref().unwrap().moves[0]
            .id
            .clone();
        for included in [false, true] {
            plan.apply(PlanEdit::Move {
                directory_id: "d1".into(),
                move_id: move_id.clone(),
                included,
            })
            .unwrap();
        }
        assert_eq!(folders(&plan), korean);

        // 언어를 영어로 바꾼 뒤에 온 요청. 범주 이름은 프리셋에 든 대로, 대체 이름은 계획의 언어로.
        let swapped = target(Language::En, sorting(Language::Ko, "p2"));
        plan.swap_preset(&swapped, &cache, &job).unwrap();
        assert_eq!(plan.language, Language::Ko);
        assert_eq!(folders(&plan), korean);

        // 새로 만든 계획은 새 언어를 따른다.
        let fresh = target(Language::En, sorting(Language::En, "p3"));
        let plan = plan::create(&[fresh], &cache, &job).unwrap();
        assert_eq!(folders(&plan), ["Documents/txt", "Other/No extension"]);
    }
}
