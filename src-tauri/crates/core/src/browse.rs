//! 등록한 디렉터리의 내용 보기. 읽기 전용이다. (PRD-0007)

use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::error::CoreError;
use crate::model::Category;
use crate::scan::{self, Exclusion};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_folder: bool,
    /// 소문자 확장자. 폴더이거나 확장자가 없으면 `None`.
    pub extension: Option<String>,
    /// 확장자가 속한 범주. 폴더이거나 어느 범주에도 없으면 `None`.
    pub category: Option<String>,
    /// 파일 크기. 폴더는 계산하지 않는다. (NFR-0007-03)
    pub size: Option<u64>,
    /// 수정 시각 (유닉스 시각, 밀리초).
    pub modified_ms: Option<i64>,
    /// 정리 대상에서 제외되는 사유. (FR-0007-07)
    pub excluded: Option<Exclusion>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// 등록한 디렉터리 기준 현재 위치. 최상위면 비어 있다.
    pub location: Vec<String>,
    pub entries: Vec<Entry>,
}

/// 등록한 디렉터리(`root`) 안의 경로를 실제 경로로 바꾼다.
/// `..`이나 심볼릭 링크로 `root`를 벗어나면 거부한다. (FR-0007-06)
pub fn resolve(root: &Path, location: &[String]) -> Result<PathBuf, CoreError> {
    let plain = |part: &String| {
        !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\\'])
    };
    if !location.iter().all(plain) {
        return Err(CoreError::OutsideDirectory);
    }
    let root = fs::canonicalize(root).map_err(unavailable)?;
    let mut target = root.clone();
    target.extend(location);
    let resolved = fs::canonicalize(&target).map_err(unavailable)?;
    if !resolved.starts_with(&root) {
        return Err(CoreError::OutsideDirectory);
    }
    Ok(resolved)
}

/// 절대 경로가 등록한 디렉터리(`roots`) 가운데 하나의 안에 있으면 실제 경로로 바꾼다.
/// 어느 디렉터리에도 들지 않거나 심볼릭 링크로 벗어나면 거부한다. (FR-0004-23)
pub fn locate<'a>(
    roots: impl IntoIterator<Item = &'a Path>,
    path: &Path,
) -> Result<PathBuf, CoreError> {
    let mut failure = CoreError::OutsideDirectory;
    for root in roots {
        let Ok(inside) = path.strip_prefix(root) else {
            continue;
        };
        // 이름을 문자열로 바꾸지 않는다. 이름에 `\`가 든 파일도 열 수 있어야 한다.
        if !inside
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            continue;
        }
        let inside_root = fs::canonicalize(root)
            .map_err(unavailable)
            .and_then(|root| {
                let resolved = fs::canonicalize(root.join(inside)).map_err(unavailable)?;
                if resolved.starts_with(&root) {
                    Ok(resolved)
                } else {
                    Err(CoreError::OutsideDirectory)
                }
            });
        match inside_root {
            Ok(resolved) => return Ok(resolved),
            // 겹쳐 등록한 디렉터리가 있으면 다른 쪽에서 찾을 수 있다.
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// 폴더 하나의 항목을 읽는다. 정렬하지 않는다.
pub fn list(
    root: &Path,
    location: &[String],
    categories: &[Category],
) -> Result<Listing, CoreError> {
    let folder = resolve(root, location)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(&folder).map_err(unavailable)?.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let excluded = scan::exclusion(&entry, file_type);
        // 심볼릭 링크는 따라가지 않는다. 링크 자체의 정보만 보여준다.
        let metadata = entry.metadata().ok();
        let is_folder = file_type.is_dir();
        let extension = (!is_folder)
            .then(|| entry.path().extension()?.to_str().map(str::to_lowercase))
            .flatten();
        let category = extension.as_ref().and_then(|extension| {
            categories
                .iter()
                .find(|c| c.extensions.contains(extension))
                .map(|c| c.name.clone())
        });
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_folder,
            extension,
            category,
            size: metadata.as_ref().filter(|_| !is_folder).map(|m| m.len()),
            modified_ms: metadata.and_then(|m| m.modified().ok()).map(scan::millis),
            excluded,
        });
    }
    Ok(Listing {
        location: location.to_vec(),
        entries,
    })
}

fn unavailable(error: std::io::Error) -> CoreError {
    let detail = match error.kind() {
        ErrorKind::NotFound => "not found".to_string(),
        ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => error.to_string(),
    };
    CoreError::DirectoryUnavailable { detail }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::default_categories;
    use tempfile::TempDir;

    /// `root/` 가 등록한 디렉터리, `outside/` 는 그 밖.
    fn tree() -> TempDir {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        fs::create_dir_all(base.join("root/문서/계약")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(base.join("outside/secret.txt"), "secret").unwrap();
        fs::write(base.join("root/보고서.PDF"), "12345").unwrap();
        fs::write(base.join("root/메모"), "1").unwrap();
        fs::write(base.join("root/.DS_Store"), "123").unwrap();
        fs::write(base.join("root/영상.mp4.crdownload"), "12").unwrap();
        fs::write(base.join("root/문서/계약/a.hwp"), "1234").unwrap();
        temp
    }

    fn location(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| p.to_string()).collect()
    }

    fn entry<'a>(listing: &'a Listing, name: &str) -> &'a Entry {
        listing
            .entries
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("no entry {name}"))
    }

    #[test]
    fn lists_files_and_folders_with_their_details() {
        let temp = tree();
        let listing = list(
            &temp.path().join("root"),
            &[],
            &default_categories(crate::Language::Ko),
        )
        .unwrap();

        assert_eq!(listing.location, Vec::<String>::new());
        assert_eq!(listing.entries.len(), 5);

        let report = entry(&listing, "보고서.PDF");
        assert!(!report.is_folder);
        assert_eq!(report.extension.as_deref(), Some("pdf"));
        assert_eq!(report.category.as_deref(), Some("문서"));
        assert_eq!(report.size, Some(5));
        assert!(report.modified_ms.unwrap() > 1_600_000_000_000);
        assert_eq!(report.excluded, None);

        let folder = entry(&listing, "문서");
        assert!(folder.is_folder);
        assert_eq!(
            (folder.size, &folder.extension, &folder.category),
            (None, &None, &None)
        );

        let memo = entry(&listing, "메모");
        assert_eq!((&memo.extension, &memo.category), (&None, &None));
    }

    #[test]
    fn marks_entries_that_cleanup_ignores() {
        let temp = tree();
        let listing = list(
            &temp.path().join("root"),
            &[],
            &default_categories(crate::Language::Ko),
        )
        .unwrap();
        assert_eq!(
            entry(&listing, ".DS_Store").excluded,
            Some(Exclusion::Hidden)
        );
        assert_eq!(
            entry(&listing, "영상.mp4.crdownload").excluded,
            Some(Exclusion::PartialDownload)
        );
    }

    #[test]
    fn descends_into_subfolders() {
        let temp = tree();
        let listing = list(
            &temp.path().join("root"),
            &location(&["문서", "계약"]),
            &default_categories(crate::Language::Ko),
        )
        .unwrap();
        assert_eq!(listing.location, location(&["문서", "계약"]));
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(entry(&listing, "a.hwp").category.as_deref(), Some("문서"));
    }

    #[test]
    fn rejects_locations_that_leave_the_directory() {
        let temp = tree();
        let root = temp.path().join("root");
        for parts in [
            vec![".."],
            vec!["..", "outside"],
            vec!["문서", "..", ".."],
            vec!["../outside"],
            vec!["문서/../../outside"],
            vec![""],
            vec!["."],
        ] {
            assert_eq!(
                list(&root, &location(&parts), &[]),
                Err(CoreError::OutsideDirectory),
                "{parts:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_be_used_to_leave_the_directory() {
        let temp = tree();
        let root = temp.path().join("root");
        std::os::unix::fs::symlink(temp.path().join("outside"), root.join("바깥")).unwrap();
        std::os::unix::fs::symlink(root.join("문서"), root.join("안쪽 링크")).unwrap();

        let listing = list(&root, &[], &[]).unwrap();
        let link = entry(&listing, "바깥");
        assert_eq!(link.excluded, Some(Exclusion::Symlink));
        assert!(!link.is_folder);

        assert_eq!(
            list(&root, &location(&["바깥"]), &[]),
            Err(CoreError::OutsideDirectory)
        );
        assert_eq!(
            resolve(&root, &location(&["바깥", "secret.txt"])),
            Err(CoreError::OutsideDirectory)
        );
        // 안쪽을 가리키는 링크는 디렉터리 안에 머무므로 읽을 수 있다.
        assert!(list(&root, &location(&["안쪽 링크"]), &[]).is_ok());
    }

    #[test]
    fn missing_folders_are_reported_as_unavailable() {
        let temp = tree();
        assert!(matches!(
            list(&temp.path().join("root"), &location(&["없음"]), &[]),
            Err(CoreError::DirectoryUnavailable { .. })
        ));
    }

    #[test]
    fn listing_does_not_change_the_directory() {
        let temp = tree();
        let root = temp.path().join("root");
        let snapshot = |dir: &Path| {
            let mut names: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .flatten()
                // 목록에 딸려 온 정보는 Windows에서 늦게 갱신된다. 항목마다 새로 읽는다.
                .map(|e| {
                    let modified = fs::metadata(e.path()).unwrap().modified().unwrap();
                    (e.file_name(), modified)
                })
                .collect();
            names.sort();
            names
        };
        let before = snapshot(&root);
        list(&root, &[], &default_categories(crate::Language::Ko)).unwrap();
        list(
            &root,
            &location(&["문서"]),
            &default_categories(crate::Language::Ko),
        )
        .unwrap();
        assert_eq!(snapshot(&root), before);
    }

    #[test]
    fn locates_a_file_inside_a_registered_directory() {
        let temp = tree();
        let root = temp.path().join("root");
        let other = temp.path().join("outside");
        let file = root.join("문서/계약/a.hwp");

        let found = locate([other.as_path(), root.as_path()], &file).unwrap();

        assert_eq!(found, fs::canonicalize(&file).unwrap());
    }

    #[test]
    fn refuses_a_path_outside_every_registered_directory() {
        let temp = tree();
        let root = temp.path().join("root");

        let outside = locate([root.as_path()], &temp.path().join("outside/secret.txt"));
        let climbing = locate([root.as_path()], &root.join("../outside/secret.txt"));

        assert_eq!(outside, Err(CoreError::OutsideDirectory));
        assert_eq!(climbing, Err(CoreError::OutsideDirectory));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_link_that_leaves_the_registered_directory() {
        let temp = tree();
        let root = temp.path().join("root");
        std::os::unix::fs::symlink(temp.path().join("outside"), root.join("밖")).unwrap();

        let escaped = locate([root.as_path()], &root.join("밖/secret.txt"));

        assert_eq!(escaped, Err(CoreError::OutsideDirectory));
    }

    #[cfg(unix)]
    #[test]
    fn locates_a_file_whose_name_has_a_backslash() {
        let temp = tree();
        let root = temp.path().join("root");
        let file = root.join("a\\b.txt");
        fs::write(&file, "1").unwrap();

        let found = locate([root.as_path()], &file).unwrap();

        assert_eq!(found, fs::canonicalize(&file).unwrap());
    }

    #[test]
    fn reports_a_file_that_is_no_longer_there() {
        let temp = tree();
        let root = temp.path().join("root");

        let missing = locate([root.as_path()], &root.join("없음.txt"));

        assert!(matches!(
            missing,
            Err(CoreError::DirectoryUnavailable { .. })
        ));
    }
}
