//! 디렉터리 순회와 기본 제외 규칙. 파일을 변경하지 않는다. (FR-0000-08/10)

use std::fs::{self, DirEntry, FileType, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::CoreError;
use crate::job::{Job, Progress, Stage};
use crate::model::DirectoryStats;

/// 다운로드 중인 임시 파일의 확장자.
const PARTIAL_DOWNLOAD_EXTENSIONS: [&str; 4] = ["crdownload", "part", "download", "partial"];
/// 내부를 들여다보지 않는 macOS 패키지 폴더의 확장자.
const PACKAGE_EXTENSIONS: [&str; 5] = ["app", "bundle", "framework", "photoslibrary", "pkg"];

/// 정리 대상에서 제외되는 사유. (FR-0000-08)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Exclusion {
    Hidden,
    Symlink,
    PartialDownload,
}

/// 이 항목이 정리 대상에서 제외되는지 판단한다.
pub fn exclusion(entry: &DirEntry, file_type: FileType) -> Option<Exclusion> {
    if file_type.is_symlink() {
        Some(Exclusion::Symlink)
    } else if is_hidden(entry) {
        Some(Exclusion::Hidden)
    } else if file_type.is_file() && has_extension(entry, &PARTIAL_DOWNLOAD_EXTENSIONS) {
        Some(Exclusion::PartialDownload)
    } else {
        None
    }
}

/// 정리 작업의 대상이 되는 파일 하나.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub path: PathBuf,
    /// NFC로 정규화한 파일명. (NFR-0000-07)
    pub name: String,
    pub size: u64,
    /// 수정 시각 (유닉스 시각, 밀리초).
    pub modified_ms: i64,
    pub created_ms: Option<i64>,
}

impl FileEntry {
    /// 파일이 스캔 시점 그대로인지 확인한다. (FR-0004-21)
    pub fn is_intact(&self) -> bool {
        fs::symlink_metadata(&self.path).is_ok_and(|m| {
            m.is_file()
                && m.len() == self.size
                && m.modified().is_ok_and(|t| millis(t) == self.modified_ms)
        })
    }
}

pub fn millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    }
}

pub fn now_ms() -> i64 {
    millis(SystemTime::now())
}

/// 작업 대상이 되는 파일의 수와 용량을 센다. (FR-0002-11)
pub fn stats(root: &Path, include_subdirs: bool) -> io::Result<DirectoryStats> {
    let mut total = DirectoryStats::default();
    walk(root, include_subdirs, &[], &mut |_, metadata| {
        total.files += 1;
        total.bytes += metadata.len();
        true
    })?;
    Ok(total)
}

/// 작업 대상이 되는 파일을 모은다. `skip_dirs`는 들어가지 않을 폴더(보관 폴더 등)다.
pub fn collect(
    root: &Path,
    include_subdirs: bool,
    skip_dirs: &[PathBuf],
    job: &Job,
    label: &str,
) -> Result<Vec<FileEntry>, CoreError> {
    let mut files = Vec::new();
    let result = walk(root, include_subdirs, skip_dirs, &mut |entry, metadata| {
        let Ok(modified) = metadata.modified() else {
            return true;
        };
        files.push(FileEntry {
            path: entry.path(),
            name: entry.file_name().to_string_lossy().nfc().collect(),
            size: metadata.len(),
            modified_ms: millis(modified),
            created_ms: metadata.created().ok().map(millis),
        });
        job.report(Progress::new(Stage::Scan, label).count(files.len() as u64, 0));
        !job.is_cancelled()
    });
    job.check()?;
    result.map_err(|e| CoreError::DirectoryUnavailable {
        detail: e.to_string(),
    })?;
    Ok(files)
}

/// 제외 규칙을 적용하며 파일을 순회한다. `visit`이 false를 돌려주면 멈춘다.
fn walk(
    root: &Path,
    include_subdirs: bool,
    skip_dirs: &[PathBuf],
    visit: &mut dyn FnMut(&DirEntry, &Metadata) -> bool,
) -> io::Result<()> {
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            // 최상위는 오류로 알리고, 읽을 수 없는 하위 폴더는 건너뛴다.
            Err(e) if dir == root => return Err(e),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if exclusion(&entry, file_type).is_some() {
                continue;
            }
            if file_type.is_dir() {
                let path = entry.path();
                if include_subdirs
                    && !has_extension(&entry, &PACKAGE_EXTENSIONS)
                    && !skip_dirs.contains(&path)
                {
                    pending.push(path);
                }
            } else if file_type.is_file()
                && let Ok(metadata) = entry.metadata()
                && !visit(&entry, &metadata)
            {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn has_extension(entry: &DirEntry, extensions: &[&str]) -> bool {
    entry
        .path()
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.contains(&e.to_lowercase().as_str()))
}

fn is_hidden(entry: &DirEntry) -> bool {
    if entry.file_name().to_string_lossy().starts_with('.') {
        return true;
    }
    has_hidden_attribute(entry)
}

#[cfg(windows)]
fn has_hidden_attribute(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    entry
        .metadata()
        .is_ok_and(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn has_hidden_attribute(_entry: &DirEntry) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn tree() -> TempDir {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        fs::write(root.join("a.txt"), "12345").unwrap();
        fs::write(root.join(".hidden"), "123").unwrap();
        fs::write(root.join("movie.mp4.crdownload"), "1234567").unwrap();
        fs::create_dir_all(root.join("sub/.git")).unwrap();
        fs::write(root.join("sub/b.txt"), "12").unwrap();
        fs::write(root.join("sub/.git/config"), "1").unwrap();
        fs::create_dir_all(root.join("Tool.app/Contents")).unwrap();
        fs::write(root.join("Tool.app/Contents/Info.plist"), "1234").unwrap();
        temp
    }

    #[test]
    fn counts_only_top_level_files_by_default() {
        let temp = tree();
        let stats = stats(temp.path(), false).unwrap();
        assert_eq!(stats, DirectoryStats { files: 1, bytes: 5 });
    }

    #[test]
    fn recursion_skips_hidden_folders_and_packages() {
        let temp = tree();
        let stats = stats(temp.path(), true).unwrap();
        assert_eq!(stats, DirectoryStats { files: 2, bytes: 7 });
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_counted() {
        let temp = tree();
        std::os::unix::fs::symlink(temp.path().join("a.txt"), temp.path().join("link.txt"))
            .unwrap();
        assert_eq!(stats(temp.path(), false).unwrap().files, 1);
    }

    #[test]
    fn collect_returns_entries_and_honours_skipped_folders() {
        let temp = tree();
        fs::create_dir_all(temp.path().join("_보관")).unwrap();
        fs::write(temp.path().join("_보관/old.txt"), "1").unwrap();
        let skip = [temp.path().join("_보관")];

        let mut files = collect(temp.path(), true, &skip, &Job::silent(), "t").unwrap();
        files.sort_by(|a, b| a.name.cmp(&b.name));

        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "b.txt"]);
        assert_eq!(files[0].size, 5);
        assert!(files[0].is_intact());

        fs::write(&files[0].path, "changed!").unwrap();
        assert!(!files[0].is_intact());
        fs::remove_file(&files[1].path).unwrap();
        assert!(!files[1].is_intact());
    }

    #[test]
    fn collect_stops_when_cancelled() {
        let temp = tree();
        let job = Job::silent();
        job.cancel();
        assert_eq!(
            collect(temp.path(), true, &[], &job, "t"),
            Err(CoreError::Cancelled)
        );
    }

    #[test]
    fn missing_root_is_an_error() {
        let temp = TempDir::new().unwrap();
        assert!(stats(&temp.path().join("gone"), false).is_err());
    }
}
