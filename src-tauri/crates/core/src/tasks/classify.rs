//! 규칙에 따라 파일을 하위 폴더로 나눈다. (PRD-0005)
//!
//! 대상은 디렉터리 최상위의 파일뿐이다. 하위 폴더 안의 파일과 폴더 자체는 옮기지 않으므로,
//! 한 번 분류한 파일이 다음 실행에서 다시 옮겨지지 않는다. (FR-0005-20/21/22)

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;

use chrono::{Datelike, Local, TimeZone};
use regex::Regex;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::capture;
use crate::error::CoreError;
use crate::job::{Job, Progress, Stage};
use crate::lang::{self, Language, Variable};
use crate::model::{
    ClassifyRule, ClassifySettings, Condition, DateSource, NameMatch, OnConflict, Removal,
    Unmatched,
};
use crate::name;
use crate::preset;
use crate::scan::{self, FileEntry};
use crate::tasks::dedupe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    /// 대상 폴더에 같은 이름이 있어 번호를 붙였다.
    Renamed,
    /// 대상 폴더에 같은 이름이 있어 옮기지 않는다.
    Skipped,
    /// 대상 폴더의 같은 이름 파일과 내용까지 같다. 옮기지 않고 중복으로 처리한다. (FR-0005-24)
    Duplicate,
    /// 대상 폴더 경로에 같은 이름의 파일이나 링크가 있어 폴더로 쓸 수 없다. 옮기지 않는다.
    Blocked,
}

/// 내용 비교 결과: (옮길 파일, 대상 경로) → 내용이 같으면 대상 파일.
/// 계획을 편집할 때마다 큰 파일을 다시 읽지 않도록 계획이 들고 다닌다.
pub type Comparisons = HashMap<(PathBuf, PathBuf), Option<FileEntry>>;

/// 파일에서 읽은 촬영 날짜. 없는 것도 적어 둔다. 계획을 편집할 때마다 파일을 다시 열지
/// 않도록 계획이 들고 다닌다. (FR-0005-12)
pub type Captures = HashMap<PathBuf, Option<capture::Date>>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifyMove {
    pub id: String,
    pub file: FileEntry,
    /// 일치한 규칙. 규칙에 걸리지 않아 "기타" 폴더로 가는 파일은 `None`.
    pub rule_id: Option<String>,
    /// 대상 폴더. 디렉터리 기준 상대 경로이고 `/`로 구분한다.
    pub folder: String,
    /// 대상 폴더에서의 파일명. 충돌 처리까지 반영했다.
    pub name: String,
    pub conflict: Option<Conflict>,
    /// 미리보기에서 사용자가 대상 폴더를 바꿨다. (FR-0005-26)
    pub custom_folder: bool,
    pub included: bool,
    /// `conflict`가 `Duplicate`일 때, 대상 폴더에 이미 있는 같은 내용의 파일.
    #[serde(skip)]
    pub duplicate_of: Option<FileEntry>,
}

impl ClassifyMove {
    /// 실행할 항목인가. 옮길 수 없는 충돌은 포함 여부와 무관하게 실행하지 않는다.
    pub fn is_active(&self) -> bool {
        let unmovable = matches!(self.conflict, Some(Conflict::Skipped | Conflict::Blocked));
        self.included && !unmovable
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifyPlan {
    pub moves: Vec<ClassifyMove>,
    /// 실행하면 새로 만들어질 폴더.
    pub new_folders: Vec<String>,
    /// 어떤 규칙에도 걸리지 않아 그대로 남는 파일 수.
    pub unmatched_count: u64,
    /// 최근에 수정되어 건너뛴 파일 수. (FR-0005-27)
    pub recent_count: u64,
    /// 내용이 같은 파일을 처리하는 방식. 프리셋에 중복 제거가 꺼져 있으면 `None`이고,
    /// 그때는 내용을 비교하지 않는다.
    pub duplicates: Option<Removal>,
    #[serde(skip)]
    on_conflict: OnConflict,
    #[serde(skip)]
    compared: Comparisons,
    #[serde(skip)]
    captured: Captures,
}

impl ClassifyPlan {
    /// 지금까지 읽은 촬영 날짜를 꺼낸다. 계획을 다시 만들 때 넘겨 재사용한다.
    pub fn take_captures(&mut self) -> Captures {
        std::mem::take(&mut self.captured)
    }

    /// 지금까지의 내용 비교 결과를 꺼낸다. 계획을 다시 만들 때 넘겨 재사용한다.
    pub fn take_comparisons(&mut self) -> Comparisons {
        std::mem::take(&mut self.compared)
    }
}

/// 미리보기에서 사용자가 항목에 가한 편집. 계획을 다시 만들 때 유지한다.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Override {
    pub included: Option<bool>,
    pub folder: Option<String>,
}

/// 이전 계획에서 이어받는 것: 사용자의 편집과, 이미 해 둔 내용 비교.
#[derive(Debug, Default)]
pub struct Carried {
    pub overrides: HashMap<PathBuf, Override>,
    pub compared: Comparisons,
    pub captured: Captures,
    /// 진행 상황에 보일 디렉터리 이름.
    pub directory: String,
    /// 범주에 들지 않거나 확장자가 없는 파일의 폴더 이름에 쓸 언어. (FR-0008-10)
    pub language: Language,
}

/// 분류 계획을 만든다. `files` 중 `root` 바로 아래의 파일만 대상이다.
pub fn plan<'a>(
    files: impl IntoIterator<Item = &'a FileEntry>,
    root: &Path,
    settings: &ClassifySettings,
    duplicates: Option<&Removal>,
    carried: Carried,
    now_ms: i64,
    job: &Job,
) -> Result<ClassifyPlan, CoreError> {
    let recent_after = now_ms - i64::from(settings.skip_recent_minutes) * 60_000;
    let mut plan = ClassifyPlan {
        moves: Vec::new(),
        new_folders: Vec::new(),
        unmatched_count: 0,
        recent_count: 0,
        duplicates: duplicates.cloned(),
        on_conflict: settings.on_conflict,
        compared: carried.compared,
        captured: carried.captured,
    };
    let mut top_level: Vec<&FileEntry> = files
        .into_iter()
        .filter(|file| file.path.parent() == Some(root))
        .collect();
    top_level.sort_by(|a, b| a.name.cmp(&b.name));

    let patterns = compile_patterns(settings);
    let total = top_level.len() as u64;
    for (index, file) in top_level.into_iter().enumerate() {
        if settings.skip_recent_minutes > 0 && file.modified_ms > recent_after {
            plan.recent_count += 1;
            continue;
        }
        let edit = carried.overrides.get(&file.path);
        let matched = settings
            .rules
            .iter()
            .find(|rule| matches(rule, file, settings, &patterns, now_ms));
        let template = match (matched, &settings.unmatched) {
            (Some(rule), _) => Some(rule.target.as_str()),
            (None, Unmatched::Move { folder }) => Some(folder.as_str()),
            (None, Unmatched::Leave) => None,
        };
        let custom = edit.and_then(|e| e.folder.clone());
        let folder = match &custom {
            Some(folder) => Some(folder.clone()),
            None => match template {
                Some(template) => {
                    // 촬영 날짜를 읽느라 오래 걸릴 수 있다. 어디까지 봤는지 알린다.
                    job.check()?;
                    if settings.date_source == DateSource::Captured {
                        job.report(
                            Progress::new(Stage::Scan, &carried.directory)
                                .count(index as u64, total)
                                .current(&file.name),
                        );
                    }
                    resolve_folder(
                        template,
                        file,
                        settings,
                        carried.language,
                        &mut plan.captured,
                    )
                }
                None => None,
            },
        };
        let Some(folder) = folder else {
            plan.unmatched_count += 1;
            continue;
        };
        plan.moves.push(ClassifyMove {
            id: blake3::hash(file.path.to_string_lossy().as_bytes()).to_hex()[..16].to_string(),
            file: file.clone(),
            rule_id: matched.map(|rule| rule.id.clone()),
            folder,
            name: file.name.clone(),
            conflict: None,
            custom_folder: custom.is_some(),
            included: edit.and_then(|e| e.included).unwrap_or(true),
            duplicate_of: None,
        });
    }
    plan.resolve(root, job)?;
    Ok(plan)
}

impl ClassifyPlan {
    /// 대상 폴더의 이름 충돌을 풀고 새로 만들 폴더를 계산한다. 항목의 대상 폴더가 바뀌면 다시 부른다.
    pub fn resolve(&mut self, root: &Path, job: &Job) -> Result<(), CoreError> {
        // 이 계획의 앞선 항목이 차지할 경로. 대소문자·정규화 차이를 무시한다.
        let mut taken: HashSet<String> = HashSet::new();
        let fold = |path: &Path| {
            path.to_string_lossy()
                .nfc()
                .collect::<String>()
                .to_lowercase()
        };
        let on_disk = |path: &Path| fs::symlink_metadata(path).is_ok();

        for item in &mut self.moves {
            job.check()?;
            item.name = item.file.name.clone();
            item.conflict = None;
            item.duplicate_of = None;
            let dir = folder_path(root, &item.folder);
            let target = dir.join(&item.name);
            // 대상 폴더까지의 경로가 실제 폴더가 아니면 옮길 수 없다. 링크를 따라가 디렉터리
            // 밖의 파일과 비교하거나 그리로 옮기는 일도 여기서 막는다.
            if !is_plain_folder_path(root, &item.folder) {
                item.conflict = Some(Conflict::Blocked);
                continue;
            }
            // 제외한 항목은 자리를 차지하지 않는다.
            if !item.included {
                continue;
            }
            if on_disk(&target) || taken.contains(&fold(&target)) {
                let existing = match &self.duplicates {
                    None => None,
                    Some(_) => {
                        let key = (item.file.path.clone(), target.clone());
                        match self.compared.get(&key) {
                            Some(known) => known.clone(),
                            None => {
                                let found = same_content(&item.file, &target, job)?;
                                self.compared.insert(key, found.clone());
                                found
                            }
                        }
                    }
                };
                if let Some(existing) = existing {
                    item.conflict = Some(Conflict::Duplicate);
                    item.duplicate_of = Some(existing);
                    continue;
                }
                match self.on_conflict {
                    OnConflict::Skip => {
                        item.conflict = Some(Conflict::Skipped);
                        continue;
                    }
                    OnConflict::Rename => {
                        let free = name::available(&dir, &item.name, |path| {
                            on_disk(path) || taken.contains(&fold(path))
                        });
                        item.name = free
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| item.name.clone());
                        item.conflict = Some(Conflict::Renamed);
                    }
                }
            }
            taken.insert(fold(&dir.join(&item.name)));
        }

        let mut new_folders = BTreeSet::new();
        for item in self.moves.iter().filter(|m| m.is_active()) {
            if item.conflict == Some(Conflict::Duplicate) {
                continue;
            }
            let mut folder = String::new();
            for part in item.folder.split('/') {
                if !folder.is_empty() {
                    folder.push('/');
                }
                folder.push_str(part);
                if !on_disk(&folder_path(root, &folder)) {
                    new_folders.insert(folder.clone());
                }
            }
        }
        self.new_folders = new_folders.into_iter().collect();
        Ok(())
    }
}

/// `root`에서 `folder`까지의 각 단계가 실제 폴더이거나 아직 없는가.
/// 파일이나 심볼릭 링크가 끼어 있으면 `false`다.
pub fn is_plain_folder_path(root: &Path, folder: &str) -> bool {
    let mut path = root.to_path_buf();
    folder
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .all(|part| {
            path.push(part);
            fs::symlink_metadata(&path).map_or(true, |metadata| metadata.is_dir())
        })
}

/// 상대 폴더 경로를 실제 경로로 바꾼다.
pub fn folder_path(root: &Path, folder: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(folder.split(['/', '\\']).filter(|part| !part.is_empty()));
    path
}

/// 사용자가 입력한 대상 폴더를 검증하고 `/`로 구분한 형태로 돌려준다. (FR-0005-10)
pub fn clean_folder(text: &str) -> Option<String> {
    let folder = text.trim().trim_end_matches(['/', '\\']).replace('\\', "/");
    preset::check_relative_folder(&folder, false).ok()?;
    Some(folder)
}

/// `target`에 있는 파일이 `file`과 내용까지 같으면 그 파일을 돌려준다.
/// 크기가 다르면 내용을 읽지 않는다. (NFR-0005-02)
fn same_content(
    file: &FileEntry,
    target: &Path,
    job: &Job,
) -> Result<Option<FileEntry>, CoreError> {
    let Ok(metadata) = fs::symlink_metadata(target) else {
        return Ok(None);
    };
    if !metadata.is_file() || metadata.len() != file.size {
        return Ok(None);
    }
    let unused = AtomicU64::new(0);
    let ours = dedupe::hash_file(&file.path, None, job, &unused)?;
    let theirs = dedupe::hash_file(target, None, job, &unused)?;
    if ours.is_none() || ours != theirs {
        return Ok(None);
    }
    let Ok(modified) = metadata.modified() else {
        return Ok(None);
    };
    Ok(Some(FileEntry {
        path: target.to_path_buf(),
        name: file.name.clone(),
        size: metadata.len(),
        modified_ms: scan::millis(modified),
        created_ms: metadata.created().ok().map(scan::millis),
    }))
}

/// 대소문자와 정규화 차이를 무시한 비교용 형태. (FR-0005-07)
fn fold(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

fn extension_of(file: &FileEntry) -> Option<String> {
    name::split(&file.name).1.map(fold)
}

fn in_list(extension: Option<&str>, list: &[String]) -> bool {
    extension.is_some_and(|ext| {
        list.iter()
            .any(|item| fold(item.trim_start_matches('.')) == ext)
    })
}

fn category_of<'a>(extension: Option<&str>, settings: &'a ClassifySettings) -> Option<&'a str> {
    settings
        .categories
        .iter()
        .find(|category| in_list(extension, &category.extensions))
        .map(|category| category.name.as_str())
}

/// 이름 조건의 정규식을 한 번만 읽어 둔다. 파일마다 다시 읽으면 느리다.
fn compile_patterns(settings: &ClassifySettings) -> HashMap<&str, Regex> {
    let mut patterns = HashMap::new();
    let texts = settings
        .rules
        .iter()
        .flat_map(|rule| &rule.conditions)
        .filter_map(|condition| match condition {
            Condition::Name {
                mode: NameMatch::Regex,
                text,
            } => Some(text.as_str()),
            _ => None,
        });
    for text in texts {
        if !patterns.contains_key(text)
            && let Some(pattern) = preset::name_pattern(text)
        {
            patterns.insert(text, pattern);
        }
    }
    patterns
}

/// 규칙의 조건을 모두 만족하는가. (FR-0005-01/02/03)
fn matches(
    rule: &ClassifyRule,
    file: &FileEntry,
    settings: &ClassifySettings,
    patterns: &HashMap<&str, Regex>,
    now_ms: i64,
) -> bool {
    let extension = extension_of(file);
    let extension = extension.as_deref();
    rule.conditions.iter().all(|condition| match condition {
        Condition::Category { name } => category_of(extension, settings) == Some(name.as_str()),
        Condition::Extension { any_of } => in_list(extension, any_of),
        // 이름 조건은 확장자를 뺀 이름에 건다. 확장자는 확장자 조건으로 다룬다.
        // 읽을 수 없는 정규식은 어떤 파일과도 맞지 않는다. 저장할 때 걸러지지만, 손으로
        // 고친 프리셋 파일 때문에 파일이 엉뚱한 곳으로 가는 일은 없어야 한다.
        Condition::Name {
            mode: NameMatch::Regex,
            text,
        } => patterns
            .get(text.as_str())
            // 스캔이 이름을 합친 형태(NFC)로 읽어 둔다.
            .is_some_and(|pattern| pattern.is_match(name::split(&file.name).0)),
        Condition::Name { mode, text } => {
            let stem = fold(name::split(&file.name).0);
            let text = fold(text);
            match mode {
                NameMatch::Contains => stem.contains(&text),
                NameMatch::StartsWith => stem.starts_with(&text),
                NameMatch::EndsWith => stem.ends_with(&text),
                NameMatch::Regex => unreachable!("handled above"),
            }
        }
        Condition::ModifiedBefore { days } => {
            file.modified_ms < now_ms - i64::from(*days) * 86_400_000
        }
        Condition::Size {
            min_bytes,
            max_bytes,
        } => {
            min_bytes.is_none_or(|min| file.size >= min)
                && max_bytes.is_none_or(|max| file.size <= max)
        }
    })
}

/// 대상 폴더의 변수를 채운다. 결과가 폴더 이름으로 쓸 수 없으면 `None`. (FR-0005-11/13)
fn resolve_folder(
    template: &str,
    file: &FileEntry,
    settings: &ClassifySettings,
    language: Language,
    captured: &mut Captures,
) -> Option<String> {
    let extension = extension_of(file);
    let date_ms = match settings.date_source {
        DateSource::Modified | DateSource::Captured => file.modified_ms,
        DateSource::Created => file.created_ms.unwrap_or(file.modified_ms),
    };
    // 파일은 날짜 변수를 쓰는 폴더로 갈 때만 연다. (NFR-0005-02)
    let uses_date = lang::variables_in(template)
        .iter()
        .any(|v| matches!(v, Variable::Year | Variable::Month | Variable::Day));
    let taken = if uses_date && settings.date_source == DateSource::Captured {
        *captured
            .entry(file.path.clone())
            .or_insert_with(|| capture::date(&file.path))
    } else {
        None
    };
    let (year, month, day) = match taken {
        Some(date) => date,
        None => {
            let date = Local.timestamp_millis_opt(date_ms).earliest()?;
            (date.year(), date.month(), date.day())
        }
    };
    let folder = lang::fill_variables(template, |variable| match variable {
        Variable::Year => format!("{year:04}"),
        Variable::Month => format!("{month:02}"),
        Variable::Day => format!("{day:02}"),
        Variable::Extension => extension
            .clone()
            .unwrap_or_else(|| language.no_extension().to_string()),
        Variable::Category => category_of(extension.as_deref(), settings)
            .unwrap_or(language.other_category())
            .to_string(),
    });
    clean_folder(&folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;
    use crate::tasks::versions::tests::{at, write};
    use tempfile::TempDir;

    fn rule(id: &str, conditions: Vec<Condition>, target: &str) -> ClassifyRule {
        ClassifyRule {
            id: id.into(),
            conditions,
            target: target.into(),
        }
    }

    fn category(name: &str) -> Condition {
        Condition::Category { name: name.into() }
    }

    /// 기본 프리셋의 분류 설정: 범주마다 같은 이름의 폴더로.
    fn defaults() -> ClassifySettings {
        preset::built_ins(crate::Language::Ko)
            .remove(0)
            .classify
            .unwrap()
    }

    fn with_rules(rules: Vec<ClassifyRule>) -> ClassifySettings {
        ClassifySettings {
            rules,
            ..preset::default_classify(crate::Language::Ko)
        }
    }

    fn carried(overrides: &HashMap<PathBuf, Override>) -> Carried {
        Carried {
            overrides: overrides.clone(),
            language: crate::Language::Ko,
            ..Carried::default()
        }
    }

    struct Planned {
        plan: ClassifyPlan,
    }

    impl Planned {
        /// (파일명, 대상 폴더/이름) 목록.
        fn targets(&self) -> Vec<(String, String)> {
            self.plan
                .moves
                .iter()
                .map(|m| (m.file.name.clone(), format!("{}/{}", m.folder, m.name)))
                .collect()
        }

        fn target_of(&self, name: &str) -> Option<String> {
            self.targets()
                .into_iter()
                .find(|t| t.0 == name)
                .map(|t| t.1)
        }
    }

    fn planned(root: &Path, settings: &ClassifySettings) -> Planned {
        planned_with(root, settings, None, &HashMap::new())
    }

    fn planned_with(
        root: &Path,
        settings: &ClassifySettings,
        duplicates: Option<&Removal>,
        overrides: &HashMap<PathBuf, Override>,
    ) -> Planned {
        let job = Job::silent();
        let files = scan::collect(root, true, &[], &job, "t").unwrap();
        let now = at(12, 31);
        let plan = plan(
            &files,
            root,
            settings,
            duplicates,
            carried(overrides),
            now,
            &job,
        )
        .unwrap();
        Planned { plan }
    }

    #[test]
    fn default_rules_sort_files_into_category_folders() {
        let temp = TempDir::new().unwrap();
        for name in ["a.pdf", "b.jpg", "c.zip", "A.PDF.bak", "메모"] {
            write(temp.path(), name, 11, 1);
        }

        let result = planned(temp.path(), &defaults());

        assert_eq!(result.target_of("a.pdf").as_deref(), Some("문서/a.pdf"));
        assert_eq!(result.target_of("b.jpg").as_deref(), Some("이미지/b.jpg"));
        assert_eq!(
            result.target_of("c.zip").as_deref(),
            Some("압축 파일/c.zip")
        );
        // 규칙에 걸리지 않는 파일은 그대로 둔다.
        assert_eq!(result.target_of("메모"), None);
        assert_eq!(result.plan.unmatched_count, 2);
        assert_eq!(result.plan.new_folders, ["문서", "압축 파일", "이미지"]);
        assert!(
            result
                .plan
                .moves
                .iter()
                .all(|m| m.included && m.conflict.is_none())
        );
    }

    #[test]
    fn extensions_match_regardless_of_case() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "A.PDF", 11, 1);
        write(temp.path(), "b.Jpg", 11, 1);
        let result = planned(temp.path(), &defaults());
        assert_eq!(result.target_of("A.PDF").as_deref(), Some("문서/A.PDF"));
        assert_eq!(result.target_of("b.Jpg").as_deref(), Some("이미지/b.Jpg"));
    }

    #[test]
    fn only_the_first_matching_rule_applies() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "invoice-12.pdf", 11, 1);
        let by_name = rule(
            "r1",
            vec![Condition::Name {
                mode: NameMatch::Contains,
                text: "Invoice".into(),
            }],
            "청구서",
        );
        let by_kind = rule("r2", vec![category("문서")], "문서");

        let first = planned(
            temp.path(),
            &with_rules(vec![by_name.clone(), by_kind.clone()]),
        );
        assert_eq!(
            first.target_of("invoice-12.pdf").as_deref(),
            Some("청구서/invoice-12.pdf")
        );
        assert_eq!(first.plan.moves[0].rule_id.as_deref(), Some("r1"));

        // 순서를 바꾸면 대상 폴더가 바뀐다.
        let swapped = planned(temp.path(), &with_rules(vec![by_kind, by_name]));
        assert_eq!(
            swapped.target_of("invoice-12.pdf").as_deref(),
            Some("문서/invoice-12.pdf")
        );
    }

    #[test]
    fn conditions_in_one_rule_are_combined_with_and() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "scan_old.pdf", 10, 1);
        write(temp.path(), "scan_new.pdf", 12, 30);
        write(temp.path(), "scan_old.jpg", 10, 1);
        write(temp.path(), "report_old.pdf", 10, 1);
        let old_scans = rule(
            "r1",
            vec![
                Condition::Extension {
                    any_of: vec![".PDF".into()],
                },
                Condition::Name {
                    mode: NameMatch::StartsWith,
                    text: "scan".into(),
                },
                Condition::ModifiedBefore { days: 30 },
            ],
            "오래된 스캔",
        );

        let result = planned(temp.path(), &with_rules(vec![old_scans]));

        assert_eq!(
            result.targets(),
            [("scan_old.pdf".into(), "오래된 스캔/scan_old.pdf".into())]
        );
        assert_eq!(result.plan.unmatched_count, 3);
    }

    #[test]
    fn name_and_size_conditions() {
        let temp = TempDir::new().unwrap();
        fs::write(temp.path().join("big_final.bin"), vec![0u8; 2000]).unwrap();
        fs::write(temp.path().join("small_final.bin"), vec![0u8; 10]).unwrap();
        let big = rule(
            "r1",
            vec![
                Condition::Size {
                    min_bytes: Some(1000),
                    max_bytes: None,
                },
                Condition::Name {
                    mode: NameMatch::EndsWith,
                    text: "_FINAL".into(),
                },
            ],
            "큰 파일",
        );
        let result = planned(temp.path(), &with_rules(vec![big]));
        assert_eq!(
            result.targets(),
            [("big_final.bin".into(), "큰 파일/big_final.bin".into())]
        );
    }

    fn pattern(text: &str) -> Condition {
        Condition::Name {
            mode: NameMatch::Regex,
            text: text.into(),
        }
    }

    #[test]
    fn a_name_can_be_matched_with_a_regular_expression() {
        let temp = TempDir::new().unwrap();
        for name in [
            "IMG_0012.jpg",
            "img_7.JPG",
            "my IMG_0012 copy.jpg",
            "스캔 2026-11.pdf",
            "notes.txt",
        ] {
            write(temp.path(), name, 11, 1);
        }
        // 한글 이름이 자모로 풀려 저장돼 있어도 맞아야 한다.
        let decomposed: String = "영수증-3.pdf".nfd().collect();
        write(temp.path(), &decomposed, 11, 1);

        let plan = planned(
            temp.path(),
            &with_rules(vec![
                // 이름 전체에 맞춘다. 대소문자는 가리지 않고 확장자는 보지 않는다.
                rule("r1", vec![pattern(r"^img_\d{4}$")], "카메라"),
                // 일부에만 맞아도 된다.
                rule("r2", vec![pattern(r"\d{4}-\d{2}")], "날짜"),
                rule("r3", vec![pattern("^영수증")], "영수증"),
            ]),
        );

        assert_eq!(
            plan.target_of("IMG_0012.jpg").as_deref(),
            Some("카메라/IMG_0012.jpg")
        );
        assert_eq!(plan.target_of("img_7.JPG"), None);
        assert_eq!(plan.target_of("my IMG_0012 copy.jpg"), None);
        assert_eq!(
            plan.target_of("스캔 2026-11.pdf").as_deref(),
            Some("날짜/스캔 2026-11.pdf")
        );
        // 스캔이 이름을 합친 형태로 읽으므로 계획에도 그 형태로 나온다.
        assert_eq!(
            plan.target_of("영수증-3.pdf").as_deref(),
            Some("영수증/영수증-3.pdf")
        );
        assert_eq!(plan.target_of("notes.txt"), None);
    }

    #[test]
    fn an_unreadable_pattern_matches_nothing() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a(1).pdf", 11, 1);
        let long = "a".repeat(201);

        for broken in ["a(", "(?=a)", long.as_str()] {
            let plan = planned(
                temp.path(),
                &with_rules(vec![rule("r1", vec![pattern(broken)], "어딘가")]),
            );
            assert_eq!(plan.target_of("a(1).pdf"), None, "{broken}");
        }
    }

    #[test]
    fn folder_variables_are_filled_from_the_file() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "IMG_1.JPG", 12, 3);
        write(temp.path(), "notes.xyz", 3, 9);
        write(temp.path(), "README", 3, 9);
        let by_date = rule("r1", vec![category("이미지")], "{범주}/{연도}/{월}/{일}");
        let by_kind = rule(
            "r2",
            vec![Condition::Size {
                min_bytes: Some(0),
                max_bytes: None,
            }],
            "{범주}/{확장자}",
        );
        let mut settings = with_rules(vec![by_date, by_kind]);
        settings.categories = preset::default_categories(crate::Language::Ko);

        let result = planned(temp.path(), &settings);

        assert_eq!(
            result.target_of("IMG_1.JPG").as_deref(),
            Some("이미지/2026/12/03/IMG_1.JPG")
        );
        assert_eq!(
            result.target_of("notes.xyz").as_deref(),
            Some("기타/xyz/notes.xyz")
        );
        assert_eq!(
            result.target_of("README").as_deref(),
            Some("기타/확장자 없음/README")
        );
        assert!(
            result
                .plan
                .new_folders
                .contains(&"이미지/2026/12".to_string())
        );
    }

    /// 내용을 `bytes`로 쓰고 수정 시각을 2026년 `month`월 `day`일로 맞춘다.
    fn write_bytes(root: &Path, name: &str, bytes: &[u8], month: u32, day: u32) {
        let path = root.join(name);
        fs::write(&path, bytes).unwrap();
        let modified =
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(at(month, day) as u64);
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[test]
    fn photos_and_videos_are_filed_by_the_day_they_were_taken() {
        use crate::capture::tests::{jpeg, mp4};
        let temp = TempDir::new().unwrap();
        let recorded = Local
            .with_ymd_and_hms(2022, 3, 9, 12, 0, 0)
            .unwrap()
            .timestamp();
        // 모두 2026-12-03에 수정됐다. 복사하거나 내려받으면 이렇게 된다.
        write_bytes(temp.path(), "여행.jpg", &jpeg("2021:07:04 09:30:00"), 12, 3);
        write_bytes(temp.path(), "영상.mp4", &mp4(recorded), 12, 3);
        // 촬영 일시가 없는 사진과 사진이 아닌 파일은 수정 시각을 쓴다.
        write_bytes(temp.path(), "화면.png", b"not really a png", 12, 3);
        write_bytes(temp.path(), "메모.txt", &jpeg("2021:07:04 09:30:00"), 12, 3);
        let mut settings = with_rules(vec![rule(
            "r1",
            vec![Condition::Size {
                min_bytes: Some(0),
                max_bytes: None,
            }],
            "{연도}/{월}/{일}",
        )]);

        // 기준이 수정 시각이면 파일을 열지 않는다.
        let by_modified = planned(temp.path(), &settings);
        assert_eq!(
            by_modified.target_of("여행.jpg").as_deref(),
            Some("2026/12/03/여행.jpg")
        );

        settings.date_source = DateSource::Captured;
        let mut by_capture = planned(temp.path(), &settings);
        assert_eq!(
            by_capture.target_of("여행.jpg").as_deref(),
            Some("2021/07/04/여행.jpg")
        );
        assert_eq!(
            by_capture.target_of("영상.mp4").as_deref(),
            Some("2022/03/09/영상.mp4")
        );
        assert_eq!(
            by_capture.target_of("화면.png").as_deref(),
            Some("2026/12/03/화면.png")
        );
        assert_eq!(
            by_capture.target_of("메모.txt").as_deref(),
            Some("2026/12/03/메모.txt")
        );

        // 읽은 날짜는 계획이 들고 다녀서, 다시 계획할 때 파일을 열지 않는다.
        let captured = by_capture.plan.take_captures();
        assert_eq!(captured.len(), 4);
        fs::remove_file(temp.path().join("여행.jpg")).unwrap();
        let job = Job::silent();
        let files: Vec<FileEntry> = by_capture
            .plan
            .moves
            .iter()
            .map(|m| m.file.clone())
            .collect();
        let again = plan(
            &files,
            temp.path(),
            &settings,
            None,
            Carried {
                captured,
                language: crate::Language::Ko,
                ..Carried::default()
            },
            at(12, 31),
            &job,
        )
        .unwrap();
        assert_eq!(
            again
                .moves
                .iter()
                .find(|m| m.name == "여행.jpg")
                .unwrap()
                .folder,
            "2021/07/04"
        );
    }

    #[test]
    fn a_folder_without_date_variables_does_not_open_the_file() {
        use crate::capture::tests::jpeg;
        let temp = TempDir::new().unwrap();
        write_bytes(temp.path(), "여행.jpg", &jpeg("2021:07:04 09:30:00"), 12, 3);
        let mut settings = with_rules(vec![rule("r1", vec![category("이미지")], "사진")]);
        settings.categories = preset::default_categories(crate::Language::Ko);
        settings.date_source = DateSource::Captured;

        let mut result = planned(temp.path(), &settings);

        assert_eq!(
            result.target_of("여행.jpg").as_deref(),
            Some("사진/여행.jpg")
        );
        assert!(result.plan.take_captures().is_empty());
    }

    #[test]
    fn unmatched_files_can_be_sent_to_a_folder() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.pdf", 11, 1);
        write(temp.path(), "메모", 11, 1);
        let mut settings = defaults();
        settings.unmatched = Unmatched::Move {
            folder: "기타".into(),
        };

        let result = planned(temp.path(), &settings);

        assert_eq!(result.target_of("메모").as_deref(), Some("기타/메모"));
        assert_eq!(
            result
                .plan
                .moves
                .iter()
                .find(|m| m.file.name == "메모")
                .unwrap()
                .rule_id,
            None
        );
        assert_eq!(result.plan.unmatched_count, 0);
    }

    #[test]
    fn only_top_level_files_are_classified() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.pdf", 11, 1);
        write(temp.path(), "문서/already.pdf", 11, 1);
        write(temp.path(), "프로젝트/deep/b.pdf", 11, 1);

        let result = planned(temp.path(), &defaults());

        assert_eq!(result.targets(), [("a.pdf".into(), "문서/a.pdf".into())]);
        // 이미 있는 폴더는 새로 만들 폴더가 아니다.
        assert!(result.plan.new_folders.is_empty());
    }

    #[test]
    fn a_taken_name_gets_a_number_and_planned_moves_do_not_collide() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.pdf", 11, 1);
        write(temp.path(), "문서/a.pdf", 11, 2);
        write(temp.path(), "문서/a (2).pdf", 11, 2);
        // 대소문자만 다른 두 이름이 같은 폴더로 간다.
        let files = [
            FileEntry {
                path: temp.path().join("a.pdf"),
                name: "a.pdf".into(),
                size: 5,
                modified_ms: at(11, 1),
                created_ms: None,
            },
            FileEntry {
                path: temp.path().join("B.pdf"),
                name: "B.pdf".into(),
                size: 5,
                modified_ms: at(11, 1),
                created_ms: None,
            },
            FileEntry {
                path: temp.path().join("b.pdf"),
                name: "b.pdf".into(),
                size: 5,
                modified_ms: at(11, 1),
                created_ms: None,
            },
        ];
        let job = Job::silent();
        let plan = plan(
            &files,
            temp.path(),
            &defaults(),
            None,
            carried(&HashMap::new()),
            at(12, 1),
            &job,
        )
        .unwrap();

        let names: Vec<(&str, Option<Conflict>)> = plan
            .moves
            .iter()
            .map(|m| (m.name.as_str(), m.conflict))
            .collect();
        assert_eq!(
            names,
            [
                ("B.pdf", None),
                ("a (3).pdf", Some(Conflict::Renamed)),
                ("b (2).pdf", Some(Conflict::Renamed)),
            ]
        );
    }

    #[test]
    fn conflicts_are_skipped_when_the_preset_says_so() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.pdf", 11, 1);
        write(temp.path(), "문서/a.pdf", 11, 2);
        let mut settings = defaults();
        settings.on_conflict = OnConflict::Skip;

        let result = planned(temp.path(), &settings);

        let item = &result.plan.moves[0];
        assert_eq!(item.conflict, Some(Conflict::Skipped));
        assert!(!item.is_active());
        assert_eq!(item.name, "a.pdf");
    }

    #[test]
    fn a_same_named_file_with_identical_content_is_a_duplicate() {
        let temp = TempDir::new().unwrap();
        fs::create_dir_all(temp.path().join("문서")).unwrap();
        fs::write(temp.path().join("a.pdf"), "same bytes").unwrap();
        fs::write(temp.path().join("문서/a.pdf"), "same bytes").unwrap();
        fs::write(temp.path().join("b.pdf"), "one content").unwrap();
        fs::write(temp.path().join("문서/b.pdf"), "two content").unwrap();

        let result = planned_with(
            temp.path(),
            &defaults(),
            Some(&Removal::Trash),
            &HashMap::new(),
        );

        let a = &result.plan.moves[0];
        assert_eq!(a.conflict, Some(Conflict::Duplicate));
        assert_eq!(
            a.duplicate_of.as_ref().unwrap().path,
            temp.path().join("문서/a.pdf")
        );
        // 크기만 같고 내용이 다르면 이름을 바꿔 옮긴다.
        let b = &result.plan.moves[1];
        assert_eq!(
            (b.conflict, b.name.as_str()),
            (Some(Conflict::Renamed), "b (2).pdf")
        );

        // 프리셋에 중복 제거가 없으면 내용을 비교하지 않는다.
        let without = planned(temp.path(), &defaults());
        assert_eq!(without.plan.moves[0].conflict, Some(Conflict::Renamed));
    }

    #[test]
    fn recently_modified_files_are_left_alone_when_asked() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "old.pdf", 12, 1);
        write(temp.path(), "working.pdf", 12, 31);
        let mut settings = defaults();
        settings.skip_recent_minutes = 30;

        // 기준 시각은 12-31 정오다. working.pdf는 방금 수정됐다.
        let files = scan::collect(temp.path(), false, &[], &Job::silent(), "t").unwrap();
        let now = at(12, 31) + 60_000;
        let plan = plan(
            &files,
            temp.path(),
            &settings,
            None,
            carried(&HashMap::new()),
            now,
            &Job::silent(),
        )
        .unwrap();

        assert_eq!(plan.moves.len(), 1);
        assert_eq!(plan.moves[0].file.name, "old.pdf");
        assert_eq!((plan.recent_count, plan.unmatched_count), (1, 0));
    }

    #[test]
    fn overrides_change_the_folder_and_keep_exclusions() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.pdf", 11, 1);
        write(temp.path(), "b.pdf", 11, 1);
        write(temp.path(), "메모", 11, 1);
        let overrides = HashMap::from([
            (
                temp.path().join("a.pdf"),
                Override {
                    included: None,
                    folder: Some("계약/2026".into()),
                },
            ),
            (
                temp.path().join("b.pdf"),
                Override {
                    included: Some(false),
                    folder: None,
                },
            ),
            // 규칙에 걸리지 않은 파일도 직접 폴더를 정하면 옮긴다.
            (
                temp.path().join("메모"),
                Override {
                    included: None,
                    folder: Some("메모장".into()),
                },
            ),
        ]);

        let result = planned_with(temp.path(), &defaults(), None, &overrides);

        assert_eq!(
            result.target_of("a.pdf").as_deref(),
            Some("계약/2026/a.pdf")
        );
        assert!(result.plan.moves[0].custom_folder);
        assert!(!result.plan.moves[1].included);
        assert_eq!(result.target_of("메모").as_deref(), Some("메모장/메모"));
        // 제외한 항목만 가는 폴더는 만들지 않는다.
        assert_eq!(result.plan.new_folders, ["계약", "계약/2026", "메모장"]);
    }

    #[test]
    fn folders_that_would_leave_the_directory_are_rejected() {
        for bad in ["../밖", "/tmp/x", "a/../b", "", "con", "a<b"] {
            assert_eq!(clean_folder(bad), None, "{bad}");
        }
        assert_eq!(clean_folder(" 문서\\2026/ ").as_deref(), Some("문서/2026"));

        // 범주 이름이 폴더로 쓸 수 없으면 그 파일은 옮기지 않는다.
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.zzz", 11, 1);
        let mut settings = with_rules(vec![rule("r1", vec![category("..")], "{범주}")]);
        settings.categories = vec![Category {
            name: "..".into(),
            extensions: vec!["zzz".into()],
        }];
        let result = planned(temp.path(), &settings);
        assert!(result.plan.moves.is_empty());
        assert_eq!(result.plan.unmatched_count, 1);
    }

    #[test]
    fn a_target_folder_that_is_a_file_blocks_the_move() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "기타", 11, 1);
        write(temp.path(), "x.zzz", 11, 1);
        let mut settings = defaults();
        settings.unmatched = Unmatched::Move {
            folder: "기타".into(),
        };

        let result = planned(temp.path(), &settings);

        assert!(
            result
                .plan
                .moves
                .iter()
                .all(|m| m.conflict == Some(Conflict::Blocked))
        );
        assert!(result.plan.moves.iter().all(|m| !m.is_active()));
        assert!(result.plan.new_folders.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_target_folder_is_never_compared_or_used() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("dir");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("a.pdf"), "same bytes").unwrap();
        fs::write(outside.join("a.pdf"), "same bytes").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("문서")).unwrap();

        let result = planned_with(&root, &defaults(), Some(&Removal::Trash), &HashMap::new());

        let item = &result.plan.moves[0];
        assert_eq!(item.conflict, Some(Conflict::Blocked));
        assert_eq!(item.duplicate_of, None);
        assert!(!item.is_active());
    }

    #[test]
    fn content_comparisons_are_remembered_between_resolves() {
        let temp = TempDir::new().unwrap();
        fs::create_dir_all(temp.path().join("문서")).unwrap();
        fs::write(temp.path().join("a.pdf"), "same bytes").unwrap();
        fs::write(temp.path().join("문서/a.pdf"), "same bytes").unwrap();
        let mut result = planned_with(
            temp.path(),
            &defaults(),
            Some(&Removal::Trash),
            &HashMap::new(),
        );
        assert_eq!(result.plan.moves[0].conflict, Some(Conflict::Duplicate));

        // 취소된 작업으로 다시 풀어도 통과한다 = 파일을 다시 읽지 않았다.
        let cancelled = Job::silent();
        cancelled.cancel();
        let before = result.plan.moves.clone();
        let again = result.plan.resolve(temp.path(), &cancelled);
        assert_eq!(again, Err(CoreError::Cancelled));
        assert_eq!(result.plan.compared.len(), 1);
        result.plan.resolve(temp.path(), &Job::silent()).unwrap();
        assert_eq!(result.plan.moves, before);
    }

    #[test]
    fn an_excluded_move_does_not_take_a_name() {
        let temp = TempDir::new().unwrap();
        let file = |name: &str| FileEntry {
            path: temp.path().join(name),
            name: name.into(),
            size: 1,
            modified_ms: at(11, 1),
            created_ms: None,
        };
        let files = [file("B.pdf"), file("b.pdf")];
        let overrides = HashMap::from([(
            temp.path().join("B.pdf"),
            Override {
                included: Some(false),
                folder: None,
            },
        )]);
        let job = Job::silent();
        let plan = plan(
            &files,
            temp.path(),
            &defaults(),
            None,
            carried(&overrides),
            at(12, 1),
            &job,
        )
        .unwrap();
        assert_eq!(
            (plan.moves[1].name.as_str(), plan.moves[1].conflict),
            ("b.pdf", None)
        );
    }

    /// 영어에서는 폴더 이름이 영어로 만들어지고, 변수는 어느 표기로 적어도 같다. (FR-0008-07/09/10)
    #[test]
    fn english_names_are_used_for_folders_when_the_language_is_english() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "IMG_1.JPG", 3, 1);
        write(temp.path(), "notes.xyz", 3, 1);
        write(temp.path(), "README", 3, 1);
        let everything = || {
            vec![Condition::Size {
                min_bytes: Some(0),
                max_bytes: None,
            }]
        };
        let plan_in = |language: Language, target: &str| {
            let settings = ClassifySettings {
                rules: vec![rule("r", everything(), target)],
                ..preset::default_classify(language)
            };
            let job = Job::silent();
            let files = scan::collect(temp.path(), true, &[], &job, "t").unwrap();
            let carried = Carried {
                language,
                ..Carried::default()
            };
            let plan = plan(
                &files,
                temp.path(),
                &settings,
                None,
                carried,
                at(12, 31),
                &job,
            )
            .unwrap();
            Planned { plan }
        };

        for target in ["{category}/{ext}", "{범주}/{확장자}", "{category}/{확장자}"] {
            let english = plan_in(Language::En, target);
            assert_eq!(
                english.target_of("IMG_1.JPG").as_deref(),
                Some("Images/jpg/IMG_1.JPG"),
                "{target}"
            );
            assert_eq!(
                english.target_of("notes.xyz").as_deref(),
                Some("Other/xyz/notes.xyz")
            );
            assert_eq!(
                english.target_of("README").as_deref(),
                Some("Other/No extension/README")
            );

            let korean = plan_in(Language::Ko, target);
            assert_eq!(
                korean.target_of("IMG_1.JPG").as_deref(),
                Some("이미지/jpg/IMG_1.JPG")
            );
            assert_eq!(
                korean.target_of("README").as_deref(),
                Some("기타/확장자 없음/README")
            );
        }

        // 날짜 변수도 두 표기가 같은 폴더가 된다.
        let by_year = |target: &str| plan_in(Language::En, target).target_of("README");
        assert!(by_year("{year}/{month}").is_some());
        assert_eq!(by_year("{year}/{month}"), by_year("{연도}/{월}"));
    }
}
