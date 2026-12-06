//! 대상 디렉터리와 프리셋의 관리. (PRD-0002)
//!
//! 변경은 먼저 디스크에 저장하고, 저장에 성공한 뒤에 메모리 상태를 바꾼다.

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::error::CoreError;
use crate::guard::{self, Policy, Rejection, Relation};
use crate::lang::Language;
use crate::model::{Category, Directory, DirectoryEdit, DirectoryStats, DirectoryView, Preset};
use crate::plan::Target;
use crate::preset;
use crate::scan;
use crate::store::{self, Store};

pub struct Library {
    store: Store,
    policy: Policy,
    directories: Vec<Directory>,
    /// 사용자 프리셋. 기본 제공 프리셋은 저장하지 않는다.
    presets: Vec<Preset>,
    /// 기본 제공 프리셋과 계획의 폴더 이름에 쓸 언어. 설정을 읽은 쪽이 알려 준다. (PRD-0008)
    language: Language,
}

impl Library {
    /// 앱 데이터 디렉터리에서 상태를 읽어 연다. 디렉터리가 없으면 빈 상태로 시작한다.
    pub fn open(data_dir: impl Into<PathBuf>, policy: Policy) -> Result<Self, CoreError> {
        let store = Store::new(data_dir.into());
        let presets = store.load_presets()?;
        let mut directories = store.load_directories()?;
        for directory in &mut directories {
            let known =
                |id: &String| preset::is_built_in(id) || presets.iter().any(|p| &p.id == id);
            if !directory.preset_id.as_ref().is_some_and(known) {
                directory.preset_id = None;
            }
        }
        Ok(Self {
            store,
            policy,
            directories,
            presets,
            language: Language::default(),
        })
    }

    /// 언어를 바꾼다. 이미 만든 계획에는 영향이 없다.
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    pub fn language(&self) -> Language {
        self.language
    }

    // ── 디렉터리 ────────────────────────────────────────────────

    pub fn directories(&self) -> Vec<DirectoryView> {
        self.directories
            .iter()
            .map(|directory| DirectoryView {
                status: guard::status(&directory.path),
                directory: directory.clone(),
                last_run: None,
            })
            .collect()
    }

    /// 디렉터리를 등록한다. 이미 등록된 디렉터리와 포함 관계면 `allow_overlap`이 있어야 한다.
    pub fn add_directory(
        &mut self,
        path: &Path,
        allow_overlap: bool,
    ) -> Result<Directory, CoreError> {
        let rejected = |reason| CoreError::Rejected { reason };
        let path = self.policy.check(path).map_err(rejected)?;

        let mut overlapping = Vec::new();
        for existing in &self.directories {
            match self.policy.relation(&path, &existing.path) {
                Relation::Same => return Err(rejected(Rejection::AlreadyRegistered)),
                Relation::Nested => overlapping.push(existing.path.display().to_string()),
                Relation::Unrelated => {}
            }
        }
        if !overlapping.is_empty() && !allow_overlap {
            return Err(CoreError::Overlaps { paths: overlapping });
        }

        let alias = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let directory = Directory {
            id: Uuid::new_v4().to_string(),
            path,
            alias,
            preset_id: None,
            include_subdirs: false,
        };
        let mut next = self.directories.clone();
        next.push(directory.clone());
        self.commit_directories(next)?;
        Ok(directory)
    }

    pub fn update_directory(
        &mut self,
        id: &str,
        edit: DirectoryEdit,
    ) -> Result<Directory, CoreError> {
        let alias = edit.alias.trim();
        if alias.is_empty() {
            return Err(CoreError::InvalidAlias);
        }
        if let Some(preset_id) = &edit.preset_id {
            self.preset(preset_id)?;
        }
        let mut next = self.directories.clone();
        let directory = next
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or(CoreError::DirectoryNotFound)?;
        directory.alias = alias.to_string();
        directory.preset_id = edit.preset_id;
        directory.include_subdirs = edit.include_subdirs;
        let updated = directory.clone();
        self.commit_directories(next)?;
        Ok(updated)
    }

    /// 리스트에서만 제거한다. 실제 폴더와 파일은 건드리지 않는다. (FR-0002-07)
    pub fn remove_directory(&mut self, id: &str) -> Result<(), CoreError> {
        let mut next = self.directories.clone();
        let before = next.len();
        next.retain(|d| d.id != id);
        if next.len() == before {
            return Err(CoreError::DirectoryNotFound);
        }
        self.commit_directories(next)
    }

    pub fn directory(&self, id: &str) -> Result<&Directory, CoreError> {
        self.directories
            .iter()
            .find(|d| d.id == id)
            .ok_or(CoreError::DirectoryNotFound)
    }

    pub fn directory_stats(&self, id: &str) -> Result<DirectoryStats, CoreError> {
        let directory = self.directory(id)?;
        stats_of(&directory.path, directory.include_subdirs)
    }

    /// 계획을 만들 대상. 디렉터리마다 연결된 프리셋을 함께 돌려준다.
    pub fn targets(&self, ids: &[String]) -> Result<Vec<Target>, CoreError> {
        // 같은 디렉터리가 두 번 들어오면 한 번만 다룬다. 계획의 편집은 디렉터리 ID로 찾기 때문이다.
        let mut seen = std::collections::HashSet::new();
        ids.iter()
            .filter(|id| seen.insert(id.as_str()))
            .map(|id| {
                let directory = self.directory(id)?.clone();
                let preset = directory
                    .preset_id
                    .as_deref()
                    .and_then(|preset_id| self.preset(preset_id).ok());
                Ok(Target {
                    directory,
                    preset,
                    language: self.language,
                })
            })
            .collect()
    }

    /// 저장하지 않은 프리셋으로 디렉터리 하나를 살펴볼 대상. 프리셋은 저장할 때와 같은
    /// 기준으로 확인하지만 저장하지는 않는다. (FR-0002-27)
    pub fn preview_target(
        &self,
        directory_id: &str,
        mut preset: Preset,
    ) -> Result<Target, CoreError> {
        let directory = self.directory(directory_id)?.clone();
        preset::normalize(&mut preset);
        preset::validate(&preset)?;
        Ok(Target {
            directory,
            preset: Some(preset),
            language: self.language,
        })
    }

    /// 내용 보기에 필요한 것: 디렉터리의 경로와 종류 판단에 쓸 범주. (PRD-0007)
    /// 연결된 프리셋의 범주를 쓰고, 없으면 기본 범주를 쓴다.
    pub fn browse_context(&self, id: &str) -> Result<(PathBuf, Vec<Category>), CoreError> {
        let directory = self.directory(id)?;
        let categories = directory
            .preset_id
            .as_deref()
            .and_then(|preset_id| self.preset(preset_id).ok())
            .and_then(|preset| preset.classify)
            .map(|classify| classify.categories)
            .unwrap_or_else(|| preset::default_categories(self.language));
        Ok((directory.path.clone(), categories))
    }

    /// 아직 등록하지 않은 추천 디렉터리 (다운로드, 바탕화면). (PRD-0002 Q4)
    pub fn suggestions(&self) -> Vec<PathBuf> {
        let Some(home) = &self.policy.home else {
            return Vec::new();
        };
        ["Downloads", "Desktop"]
            .iter()
            .filter_map(|name| self.policy.check(&home.join(name)).ok())
            .filter(|path| {
                self.directories
                    .iter()
                    .all(|d| self.policy.relation(path, &d.path) == Relation::Unrelated)
            })
            .collect()
    }

    // ── 프리셋 ──────────────────────────────────────────────────

    /// 기본 제공 프리셋 뒤에 사용자 프리셋을 이어 돌려준다.
    pub fn presets(&self) -> Vec<Preset> {
        let mut all = preset::built_ins(self.language);
        all.extend(self.presets.iter().cloned());
        all
    }

    pub fn preset(&self, id: &str) -> Result<Preset, CoreError> {
        self.preset_in(id, self.language)
    }

    /// 기본 제공 프리셋을 `language`로 만들어 찾는다. 이미 만든 계획에 프리셋을 바꿔 넣을 때
    /// 그 계획의 언어를 쓴다. (FR-0008-14)
    pub fn preset_in(&self, id: &str, language: Language) -> Result<Preset, CoreError> {
        let mut all = preset::built_ins(language);
        all.extend(self.presets.iter().cloned());
        all.into_iter()
            .find(|p| p.id == id)
            .ok_or(CoreError::PresetNotFound)
    }

    /// ID가 비어 있으면 새로 만들고, 있으면 그 프리셋을 고친다.
    pub fn save_preset(&mut self, mut preset: Preset) -> Result<Preset, CoreError> {
        if preset::is_built_in(&preset.id) {
            return Err(CoreError::BuiltInReadOnly);
        }
        preset.built_in = false;
        preset::normalize(&mut preset);
        preset::validate(&preset)?;

        let mut next = self.presets.clone();
        if preset.id.is_empty() {
            preset.id = Uuid::new_v4().to_string();
            next.push(preset.clone());
        } else {
            let slot = next
                .iter_mut()
                .find(|p| p.id == preset.id)
                .ok_or(CoreError::PresetNotFound)?;
            *slot = preset.clone();
        }
        self.commit_presets(next)?;
        Ok(preset)
    }

    /// 기본 제공 프리셋을 포함해 어떤 프리셋이든 복제한다.
    pub fn duplicate_preset(&mut self, id: &str, name: &str) -> Result<Preset, CoreError> {
        let mut copy = self.preset(id)?;
        copy.id = String::new();
        copy.name = name.to_string();
        if let Some(classify) = &mut copy.classify {
            for rule in &mut classify.rules {
                rule.id = String::new();
            }
        }
        self.save_preset(copy)
    }

    /// 프리셋을 삭제하고, 연결이 끊긴 디렉터리의 ID를 돌려준다. (FR-0002-23)
    pub fn delete_preset(&mut self, id: &str) -> Result<Vec<String>, CoreError> {
        if preset::is_built_in(id) {
            return Err(CoreError::BuiltInReadOnly);
        }
        let mut next_presets = self.presets.clone();
        let before = next_presets.len();
        next_presets.retain(|p| p.id != id);
        if next_presets.len() == before {
            return Err(CoreError::PresetNotFound);
        }

        let mut next_directories = self.directories.clone();
        let mut unlinked = Vec::new();
        for directory in &mut next_directories {
            if directory.preset_id.as_deref() == Some(id) {
                directory.preset_id = None;
                unlinked.push(directory.id.clone());
            }
        }
        // 디렉터리를 먼저 저장한다. 중간에 실패해도 없는 프리셋을 가리키는 디렉터리가 남지 않는다.
        if !unlinked.is_empty() {
            self.commit_directories(next_directories)?;
        }
        self.commit_presets(next_presets)?;
        Ok(unlinked)
    }

    pub fn export_preset(&self, id: &str, destination: &Path) -> Result<(), CoreError> {
        store::export_preset(&self.preset(id)?, destination)
    }

    /// 프리셋 파일을 검사해 새 프리셋으로 추가한다.
    pub fn import_preset(&mut self, source: &Path) -> Result<Preset, CoreError> {
        let mut preset = store::import_preset(source)?;
        preset.id = String::new();
        self.save_preset(preset)
    }

    fn commit_directories(&mut self, next: Vec<Directory>) -> Result<(), CoreError> {
        self.store.save_directories(&next)?;
        self.directories = next;
        Ok(())
    }

    fn commit_presets(&mut self, next: Vec<Preset>) -> Result<(), CoreError> {
        self.store.save_presets(&next)?;
        self.presets = next;
        Ok(())
    }
}

/// 파일 수와 용량을 센다. 오래 걸릴 수 있어 잠금 밖에서 부를 수 있게 분리했다.
pub fn stats_of(path: &Path, include_subdirs: bool) -> Result<DirectoryStats, CoreError> {
    scan::stats(path, include_subdirs).map_err(|e| CoreError::DirectoryUnavailable {
        detail: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::DirectoryStatus;
    use crate::model::{ClassifyRule, Condition};
    use crate::preset::{BUILT_IN_DOWNLOADS, InvalidReason};
    use std::fs;
    use tempfile::TempDir;

    struct Sandbox {
        _temp: TempDir,
        root: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            let temp = TempDir::new().unwrap();
            // 앱이 경로를 다루는 모양 그대로 둔다. Windows의 `\\?\` 접두어를 뗀다.
            let root = crate::guard::simplify(fs::canonicalize(temp.path()).unwrap());
            for dir in ["home/Downloads/sub", "home/Desktop", "home/work", "System"] {
                fs::create_dir_all(root.join(dir)).unwrap();
            }
            Self { _temp: temp, root }
        }

        /// `relative`는 `/`로 적는다. 글자로 비교해도 맞도록 OS의 구분자로 잇는다.
        fn path(&self, relative: &str) -> PathBuf {
            relative
                .split('/')
                .fold(self.root.clone(), |path, part| path.join(part))
        }

        fn open(&self) -> Library {
            let policy = Policy {
                home: Some(self.path("home")),
                forbidden_trees: vec![self.path("System")],
                forbidden_exact: Vec::new(),
                case_insensitive: true,
            };
            Library::open(self.path("data"), policy).unwrap()
        }
    }

    fn edit(alias: &str, preset_id: Option<&str>) -> DirectoryEdit {
        DirectoryEdit {
            alias: alias.into(),
            preset_id: preset_id.map(String::from),
            include_subdirs: false,
        }
    }

    fn user_preset(library: &mut Library, name: &str) -> Preset {
        library.duplicate_preset(BUILT_IN_DOWNLOADS, name).unwrap()
    }

    #[test]
    fn added_directory_survives_a_restart() {
        let sandbox = Sandbox::new();
        let added = sandbox
            .open()
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();
        assert_eq!(added.alias, "Downloads");
        assert_eq!(added.preset_id, None);
        assert!(!added.include_subdirs);

        let reopened = sandbox.open().directories();
        assert_eq!(reopened.len(), 1);
        assert_eq!(reopened[0].directory, added);
        assert_eq!(reopened[0].status, DirectoryStatus::Ok);
    }

    #[test]
    fn system_and_home_directories_are_rejected_with_a_reason() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let cases = [
            ("home", Rejection::HomeDirectory),
            ("System", Rejection::SystemDirectory),
            ("home/nope", Rejection::NotFound),
        ];
        for (dir, reason) in cases {
            assert_eq!(
                library.add_directory(&sandbox.path(dir), false),
                Err(CoreError::Rejected { reason }),
                "{dir}"
            );
        }
        assert!(library.directories().is_empty());
    }

    #[test]
    fn the_same_directory_cannot_be_added_twice() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        library
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();
        let again = sandbox.path("home/work/../Downloads");
        assert_eq!(
            library.add_directory(&again, true),
            Err(CoreError::Rejected {
                reason: Rejection::AlreadyRegistered
            })
        );
    }

    #[test]
    fn nested_directories_need_explicit_confirmation() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let parent = sandbox.path("home/Downloads");
        let child = sandbox.path("home/Downloads/sub");
        library.add_directory(&parent, false).unwrap();

        assert_eq!(
            library.add_directory(&child, false),
            Err(CoreError::Overlaps {
                paths: vec![parent.display().to_string()]
            })
        );
        assert_eq!(library.directories().len(), 1);

        library.add_directory(&child, true).unwrap();
        assert_eq!(library.directories().len(), 2);
    }

    #[test]
    fn a_directory_deleted_outside_the_app_is_reported_as_missing() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let added = library
            .add_directory(&sandbox.path("home/work"), false)
            .unwrap();
        fs::remove_dir_all(sandbox.path("home/work")).unwrap();

        assert_eq!(library.directories()[0].status, DirectoryStatus::Missing);
        assert!(matches!(
            library.directory_stats(&added.id),
            Err(CoreError::DirectoryUnavailable { .. })
        ));
    }

    #[test]
    fn removing_a_directory_leaves_its_files_alone() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let file = sandbox.path("home/Downloads/keep.txt");
        fs::write(&file, "data").unwrap();
        let added = library
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();

        library.remove_directory(&added.id).unwrap();

        assert!(library.directories().is_empty());
        assert!(sandbox.open().directories().is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "data");
        assert_eq!(
            library.remove_directory(&added.id),
            Err(CoreError::DirectoryNotFound)
        );
    }

    #[test]
    fn update_changes_alias_preset_and_subdirectory_setting() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let added = library
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();

        let updated = library
            .update_directory(
                &added.id,
                DirectoryEdit {
                    alias: "  다운로드 ".into(),
                    preset_id: Some(BUILT_IN_DOWNLOADS.into()),
                    include_subdirs: true,
                },
            )
            .unwrap();

        assert_eq!(updated.alias, "다운로드");
        assert_eq!(updated.preset_id.as_deref(), Some(BUILT_IN_DOWNLOADS));
        assert!(updated.include_subdirs);
        assert_eq!(sandbox.open().directories()[0].directory, updated);

        assert_eq!(
            library.update_directory(&added.id, edit(" ", None)),
            Err(CoreError::InvalidAlias)
        );
        assert_eq!(
            library.update_directory(&added.id, edit("x", Some("no-such-preset"))),
            Err(CoreError::PresetNotFound)
        );
        assert_eq!(library.directory(&added.id).unwrap(), &updated);
    }

    #[test]
    fn stats_follow_the_subdirectory_setting() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        fs::write(sandbox.path("home/Downloads/a.txt"), "123").unwrap();
        fs::write(sandbox.path("home/Downloads/sub/b.txt"), "12345").unwrap();
        let added = library
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();
        assert_eq!(
            library.directory_stats(&added.id),
            Ok(DirectoryStats { files: 1, bytes: 3 })
        );

        let mut with_subdirs = edit("d", None);
        with_subdirs.include_subdirs = true;
        library.update_directory(&added.id, with_subdirs).unwrap();
        assert_eq!(
            library.directory_stats(&added.id),
            Ok(DirectoryStats { files: 2, bytes: 8 })
        );
    }

    #[test]
    fn suggestions_offer_unregistered_downloads_and_desktop() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        assert_eq!(
            library.suggestions(),
            vec![sandbox.path("home/Downloads"), sandbox.path("home/Desktop")]
        );
        library
            .add_directory(&sandbox.path("home/Downloads"), false)
            .unwrap();
        assert_eq!(library.suggestions(), vec![sandbox.path("home/Desktop")]);
    }

    #[test]
    fn built_in_presets_are_listed_first_and_cannot_be_changed() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let presets = library.presets();
        assert_eq!(presets.len(), 2);
        assert!(presets.iter().all(|p| p.built_in));

        let mut tampered = presets[0].clone();
        tampered.name = "바꿈".into();
        assert_eq!(
            library.save_preset(tampered),
            Err(CoreError::BuiltInReadOnly)
        );
        assert_eq!(
            library.delete_preset(BUILT_IN_DOWNLOADS),
            Err(CoreError::BuiltInReadOnly)
        );
    }

    #[test]
    fn duplicating_a_built_in_makes_an_editable_copy() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let original = library.preset(BUILT_IN_DOWNLOADS).unwrap();

        let copy = user_preset(&mut library, "내 프리셋");

        assert!(!copy.built_in);
        assert_ne!(copy.id, original.id);
        assert_eq!(copy.name, "내 프리셋");
        assert_eq!(copy.dedupe, original.dedupe);
        let (copied, source) = (copy.classify.unwrap(), original.classify.unwrap());
        assert_eq!(copied.rules.len(), source.rules.len());
        assert_ne!(copied.rules[0].id, source.rules[0].id);
        assert_eq!(sandbox.open().presets().len(), 3);
    }

    #[test]
    fn editing_a_preset_applies_to_every_linked_directory() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let mut preset = user_preset(&mut library, "공유 프리셋");
        let mut linked = Vec::new();
        for dir in ["home/Downloads", "home/work"] {
            let added = library.add_directory(&sandbox.path(dir), false).unwrap();
            library
                .update_directory(&added.id, edit(dir, Some(&preset.id)))
                .unwrap();
            linked.push(added.id);
        }

        preset.dedupe = None;
        preset.description = "수정됨".into();
        library.save_preset(preset.clone()).unwrap();

        let reopened = sandbox.open();
        for id in &linked {
            let preset_id = reopened.directory(id).unwrap().preset_id.clone().unwrap();
            let resolved = reopened.preset(&preset_id).unwrap();
            assert_eq!(resolved.dedupe, None);
            assert_eq!(resolved.description, "수정됨");
        }
    }

    #[test]
    fn deleting_a_preset_unlinks_its_directories() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let preset = user_preset(&mut library, "지울 프리셋");
        let added = library
            .add_directory(&sandbox.path("home/work"), false)
            .unwrap();
        library
            .update_directory(&added.id, edit("work", Some(&preset.id)))
            .unwrap();

        let unlinked = library.delete_preset(&preset.id).unwrap();

        assert_eq!(unlinked, vec![added.id.clone()]);
        assert_eq!(library.directory(&added.id).unwrap().preset_id, None);
        let reopened = sandbox.open();
        assert_eq!(reopened.directory(&added.id).unwrap().preset_id, None);
        assert_eq!(reopened.presets().len(), 2);
        assert_eq!(
            library.delete_preset(&preset.id),
            Err(CoreError::PresetNotFound)
        );
    }

    #[test]
    fn invalid_presets_are_not_saved() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let mut preset = user_preset(&mut library, "프리셋");
        preset.classify.as_mut().unwrap().rules.push(ClassifyRule {
            id: String::new(),
            conditions: vec![Condition::Extension {
                any_of: vec!["pdf".into()],
            }],
            target: "../밖으로".into(),
        });

        let result = library.save_preset(preset.clone());

        assert_eq!(
            result,
            Err(CoreError::InvalidPreset {
                field: "classify.rules[6].target".into(),
                reason: InvalidReason::EscapesDirectory
            })
        );
        let stored = sandbox.open().preset(&preset.id).unwrap();
        assert_eq!(stored.classify.unwrap().rules.len(), 6);
    }

    #[test]
    fn saving_an_unknown_id_fails_instead_of_creating() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let mut preset = user_preset(&mut library, "프리셋");
        preset.id = "ghost".into();
        assert_eq!(library.save_preset(preset), Err(CoreError::PresetNotFound));
    }

    #[test]
    fn exported_preset_imports_with_the_same_settings() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let original = user_preset(&mut library, "내보낼 프리셋");
        let file = sandbox.path("home/Desktop/preset.json");

        library.export_preset(&original.id, &file).unwrap();
        let imported = library.import_preset(&file).unwrap();

        assert_ne!(imported.id, original.id);
        assert_eq!(
            Preset {
                id: original.id.clone(),
                ..imported
            },
            original
        );
        assert_eq!(library.presets().len(), 4);
    }

    #[test]
    fn importing_rejects_files_that_are_not_presets() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let file = sandbox.path("home/Desktop/x.json");

        fs::write(&file, "not json").unwrap();
        assert!(matches!(
            library.import_preset(&file),
            Err(CoreError::InvalidPresetFile { .. })
        ));

        fs::write(&file, r#"{"formatVersion":1,"kind":"other","preset":{}}"#).unwrap();
        assert!(matches!(
            library.import_preset(&file),
            Err(CoreError::InvalidPresetFile { .. })
        ));

        let future = r#"{"formatVersion":99,"kind":"cheongso-preset","preset":{}}"#;
        fs::write(&file, future).unwrap();
        assert_eq!(
            library.import_preset(&file),
            Err(CoreError::UnsupportedFormat { found: 99 })
        );

        let escaping = r#"{"formatVersion":1,"kind":"cheongso-preset","preset":{
            "name":"나쁜 프리셋","dedupe":null,"classify":null,
            "versions":{"markers":{"copyNumber":true,"versionSuffix":true,"copyLabel":true,
            "dateSuffix":false,"statusSuffix":[]},"keepPrevious":0,
            "archiveFolder":"../../밖","removal":"archive","stripMarkerFromLatest":false}}}"#;
        fs::write(&file, escaping).unwrap();
        assert!(matches!(
            library.import_preset(&file),
            Err(CoreError::InvalidPreset { .. })
        ));
        assert_eq!(library.presets().len(), 2);
    }

    #[test]
    fn an_imported_preset_never_becomes_built_in() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let file = sandbox.path("home/Desktop/builtin.json");
        library.export_preset(BUILT_IN_DOWNLOADS, &file).unwrap();

        let imported = library.import_preset(&file).unwrap();

        assert!(!imported.built_in);
        assert_ne!(imported.id, BUILT_IN_DOWNLOADS);
    }

    #[test]
    fn a_corrupted_data_file_is_an_error_and_is_not_overwritten() {
        let sandbox = Sandbox::new();
        sandbox
            .open()
            .add_directory(&sandbox.path("home/work"), false)
            .unwrap();
        let file = sandbox.path("data/directories.json");
        fs::write(&file, "{ broken").unwrap();

        let policy = Policy::default();
        assert!(matches!(
            Library::open(sandbox.path("data"), policy).err(),
            Some(CoreError::Storage { .. })
        ));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ broken");
    }

    #[test]
    fn a_directory_pointing_at_a_vanished_preset_loads_without_one() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let preset = user_preset(&mut library, "사라질 프리셋");
        let added = library
            .add_directory(&sandbox.path("home/work"), false)
            .unwrap();
        library
            .update_directory(&added.id, edit("work", Some(&preset.id)))
            .unwrap();
        fs::remove_file(sandbox.path("data/presets.json")).unwrap();

        let reopened = sandbox.open();
        assert_eq!(reopened.directory(&added.id).unwrap().preset_id, None);
    }

    #[test]
    fn a_preview_target_checks_the_draft_but_saves_nothing() {
        let sandbox = Sandbox::new();
        let mut library = sandbox.open();
        let directory = library
            .add_directory(&sandbox.path("home/work"), false)
            .unwrap();
        let saved = library.presets();
        let mut draft = preset::built_ins(crate::Language::Ko).remove(0);
        draft.id = String::new();
        draft.name = "  초안  ".into();

        let target = library
            .preview_target(&directory.id, draft.clone())
            .unwrap();

        assert_eq!(target.directory.id, directory.id);
        assert_eq!(target.preset.unwrap().name, "초안");
        assert_eq!(library.presets(), saved);
        assert_eq!(
            library.directory(&directory.id).unwrap().preset_id,
            directory.preset_id
        );

        draft.name = "   ".into();
        assert!(matches!(
            library.preview_target(&directory.id, draft.clone()),
            Err(CoreError::InvalidPreset { .. })
        ));
        assert_eq!(
            library
                .preview_target(
                    "없는 디렉터리",
                    preset::built_ins(crate::Language::Ko).remove(0)
                )
                .err(),
            Some(CoreError::DirectoryNotFound)
        );
    }

    /// 기본 제공 프리셋과 새 계획의 언어는 알려 준 언어를 따른다. 사용자 프리셋은 그대로다.
    /// (FR-0008-07/08)
    #[test]
    fn the_language_changes_built_in_presets_but_not_saved_ones() {
        let temp = TempDir::new().unwrap();
        let mut library = Library::open(temp.path().join("data"), Policy::default()).unwrap();
        assert_eq!(library.language(), Language::En);
        assert_eq!(library.presets()[0].name, "Downloads cleanup");

        library.set_language(Language::Ko);
        let copied = library
            .duplicate_preset(preset::BUILT_IN_DOWNLOADS, "내 정리")
            .unwrap();
        assert_eq!(library.presets()[0].name, "다운로드 정리");

        library.set_language(Language::En);
        let presets = library.presets();
        assert_eq!(presets[0].name, "Downloads cleanup");
        let kept = presets.iter().find(|p| p.id == copied.id).unwrap();
        assert_eq!(kept, &copied);
        let categories = &kept.classify.as_ref().unwrap().categories;
        assert_eq!(categories[0].name, "문서");
    }

    /// 이미 만든 계획에 넣을 프리셋은 계획의 언어로 찾는다. (FR-0008-14)
    #[test]
    fn a_built_in_preset_can_be_read_in_a_given_language() {
        let temp = TempDir::new().unwrap();
        let mut library = Library::open(temp.path().join("data"), Policy::default()).unwrap();
        library.set_language(Language::En);

        let korean = library
            .preset_in(preset::BUILT_IN_DOWNLOADS, Language::Ko)
            .unwrap();
        assert_eq!(korean.name, "다운로드 정리");
        assert_eq!(
            library.preset(preset::BUILT_IN_DOWNLOADS).unwrap().name,
            "Downloads cleanup"
        );
        assert_eq!(
            library.preset_in("없는 프리셋", Language::Ko),
            Err(CoreError::PresetNotFound)
        );
    }
}
