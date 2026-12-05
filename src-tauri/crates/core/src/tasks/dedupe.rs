//! 중복 파일 판별과 보존 대상 선택. (PRD-0004)
//!
//! 중복은 내용이 바이트 단위로 같은 파일이다. 크기 → 앞부분 해시 → 전체 해시 순으로 좁히고,
//! 전체 해시가 같은 파일만 중복으로 확정한다.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::hash_cache::HashCache;
use crate::job::{Job, Progress, Stage};
use crate::model::{DedupeKeep, DedupeSettings};
use crate::name;
use crate::scan::FileEntry;

/// 2단계에서 비교하는 파일 앞부분의 크기.
const PREFIX_BYTES: u64 = 64 * 1024;
const BUFFER_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub id: String,
    /// 파일 하나의 크기.
    pub size: u64,
    /// 경로순으로 정렬한 파일들.
    pub files: Vec<FileEntry>,
    /// 남길 파일의 경로. 항상 하나 이상이다. (FR-0004-13)
    pub keep: Vec<PathBuf>,
    pub included: bool,
}

impl DuplicateGroup {
    /// 제거 대상 파일.
    pub fn removals(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.iter().filter(|f| !self.keep.contains(&f.path))
    }
}

/// 파일 목록에서 중복 그룹을 찾는다. 확보 용량이 큰 그룹부터 돌려준다.
pub fn find(
    files: &[FileEntry],
    settings: &DedupeSettings,
    root: &Path,
    cache: &HashCache,
    job: &Job,
    label: &str,
) -> Result<Vec<DuplicateGroup>, CoreError> {
    // 1단계: 크기. 크기가 유일한 파일은 해시하지 않는다.
    let mut by_size: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    for file in files {
        if file.size > 0 && file.size >= settings.min_size_bytes {
            by_size.entry(file.size).or_default().push(file);
        }
    }
    let candidates: Vec<&FileEntry> = by_size
        .into_values()
        .map(without_hard_links)
        .filter(|same_size| same_size.len() > 1)
        .flatten()
        .collect();

    // 2단계: 앞부분 해시.
    let prefixes = hash_all(&candidates, job, label, |file, _| {
        hash_file(&file.path, Some(PREFIX_BYTES), job, &AtomicU64::new(0))
    })?;
    let mut by_prefix: HashMap<(u64, String), Vec<&FileEntry>> = HashMap::new();
    for (file, prefix) in prefixes {
        by_prefix.entry((file.size, prefix)).or_default().push(file);
    }
    let candidates: Vec<&FileEntry> = by_prefix
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    // 3단계: 전체 해시. 앞부분이 전부인 작은 파일도 같은 경로로 처리해 캐시를 쓴다.
    let hashes = hash_all(&candidates, job, label, |file, bytes_done| {
        if let Some(hash) = cache.get(file) {
            bytes_done.fetch_add(file.size, Ordering::Relaxed);
            return Ok(Some(hash));
        }
        let hash = hash_file(&file.path, None, job, bytes_done)?;
        if let Some(hash) = &hash {
            cache.put(file, hash);
        }
        Ok(hash)
    })?;
    let mut by_hash: HashMap<String, Vec<&FileEntry>> = HashMap::new();
    for (file, hash) in hashes {
        by_hash.entry(hash).or_default().push(file);
    }

    let mut groups: Vec<DuplicateGroup> = by_hash
        .into_iter()
        .filter(|(_, group)| group.len() > 1)
        .map(|(hash, group)| {
            let mut files: Vec<FileEntry> = group.into_iter().cloned().collect();
            files.sort_by(|a, b| a.path.cmp(&b.path));
            let keep = vec![choose_keep(&files, settings.keep, root).path.clone()];
            DuplicateGroup {
                id: hash[..16].to_string(),
                size: files[0].size,
                files,
                keep,
                included: true,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        let reclaim = |g: &DuplicateGroup| g.size * (g.files.len() as u64 - 1);
        reclaim(b)
            .cmp(&reclaim(a))
            .then_with(|| a.files[0].path.cmp(&b.files[0].path))
    });
    Ok(groups)
}

/// 여러 파일을 병렬로 해시한다. 읽을 수 없는 파일은 결과에서 빠진다.
fn hash_all<'a>(
    files: &[&'a FileEntry],
    job: &Job,
    label: &str,
    hash: impl Fn(&FileEntry, &AtomicU64) -> Result<Option<String>, CoreError> + Sync,
) -> Result<Vec<(&'a FileEntry, String)>, CoreError> {
    let total = files.len() as u64;
    let bytes_total: u64 = files.iter().map(|f| f.size).sum();
    let done = AtomicU64::new(0);
    let bytes_done = AtomicU64::new(0);
    let progress = || {
        Progress::new(Stage::Hash, label)
            .count(done.load(Ordering::Relaxed), total)
            .bytes(bytes_done.load(Ordering::Relaxed), bytes_total)
    };
    let results: Result<Vec<_>, CoreError> = files
        .par_iter()
        .map(|file| {
            job.check()?;
            let result = hash(file, &bytes_done)?;
            done.fetch_add(1, Ordering::Relaxed);
            job.report(progress().current(&file.name));
            Ok(result.map(|hash| (*file, hash)))
        })
        .collect();
    Ok(results?.into_iter().flatten().collect())
}

/// 파일을 스트리밍으로 해시한다. `limit`이 있으면 앞부분만 읽는다.
/// 읽을 수 없으면 `None`, 취소되면 오류다. (NFR-0004-02)
pub(crate) fn hash_file(
    path: &Path,
    limit: Option<u64>,
    job: &Job,
    bytes_done: &AtomicU64,
) -> Result<Option<String>, CoreError> {
    let Ok(file) = File::open(path) else {
        return Ok(None);
    };
    let mut reader = file.take(limit.unwrap_or(u64::MAX));
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BUFFER_BYTES.min(limit.unwrap_or(u64::MAX) as usize)];
    loop {
        job.check()?;
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buffer[..read]);
                bytes_done.fetch_add(read as u64, Ordering::Relaxed);
            }
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(hasher.finalize().to_hex().to_string()))
}

/// 같은 파일을 가리키는 하드링크는 하나만 남긴다. 중복이 아니기 때문이다. (FR-0004-07)
#[cfg(unix)]
fn without_hard_links(files: Vec<&FileEntry>) -> Vec<&FileEntry> {
    use std::collections::HashSet;
    use std::os::unix::fs::MetadataExt;
    let mut seen = HashSet::new();
    files
        .into_iter()
        .filter(|file| match std::fs::metadata(&file.path) {
            Ok(metadata) => seen.insert((metadata.dev(), metadata.ino())),
            Err(_) => false,
        })
        .collect()
}

/// Windows에서는 표준 라이브러리로 파일 식별자를 얻을 수 없어 하드링크를 구분하지 않는다.
#[cfg(not(unix))]
fn without_hard_links(files: Vec<&FileEntry>) -> Vec<&FileEntry> {
    files
}

/// 그룹에서 남길 파일을 고른다. 복사본 표기가 없는 이름을 규칙보다 우선한다. (FR-0004-10/11)
fn choose_keep<'a>(files: &'a [FileEntry], rule: DedupeKeep, root: &Path) -> &'a FileEntry {
    let is_copy = |file: &FileEntry| name::has_copy_marker(name::split(&file.name).0);
    let originals: Vec<&FileEntry> = files.iter().filter(|f| !is_copy(f)).collect();
    let pool: Vec<&FileEntry> = if originals.is_empty() {
        files.iter().collect()
    } else {
        originals
    };
    let depth = |file: &FileEntry| {
        file.path
            .strip_prefix(root)
            .unwrap_or(&file.path)
            .components()
            .count()
    };
    // 동률이면 경로순으로 앞선 파일을 고른다. `files`는 이미 경로순이다.
    let best = match rule {
        DedupeKeep::Oldest => pool.iter().min_by_key(|f| f.modified_ms),
        DedupeKeep::Newest => pool.iter().rev().max_by_key(|f| f.modified_ms),
        DedupeKeep::ShortestName => pool.iter().min_by_key(|f| f.name.chars().count()),
        DedupeKeep::ShallowestPath => pool.iter().min_by_key(|f| depth(f)),
    };
    best.copied().expect("a duplicate group is never empty")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Removal;
    use crate::scan;
    use std::fs;
    use std::time::{Duration, SystemTime};
    use tempfile::TempDir;

    fn settings(keep: DedupeKeep) -> DedupeSettings {
        DedupeSettings {
            keep,
            min_size_bytes: 0,
            removal: Removal::Trash,
        }
    }

    /// 파일을 쓰고 수정 시각을 `age_days`일 전으로 맞춘다.
    fn write(root: &Path, relative: &str, content: &[u8], age_days: u64) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        let modified = SystemTime::now() - Duration::from_secs(age_days * 86_400);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    fn groups(root: &Path, settings: &DedupeSettings) -> Vec<DuplicateGroup> {
        let files = scan::collect(root, true, &[], &Job::silent(), "t").unwrap();
        find(
            &files,
            settings,
            root,
            &HashCache::in_memory(),
            &Job::silent(),
            "t",
        )
        .unwrap()
    }

    fn names(group: &DuplicateGroup) -> Vec<String> {
        let name = |f: &FileEntry| f.path.file_name().unwrap().to_string_lossy().into_owned();
        group.files.iter().map(name).collect()
    }

    fn kept(group: &DuplicateGroup) -> String {
        assert_eq!(group.keep.len(), 1);
        group.keep[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn identical_files_form_one_group_across_subfolders() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.txt", b"same content", 3);
        write(temp.path(), "b.txt", b"same content", 2);
        write(temp.path(), "sub/c.txt", b"same content", 1);
        write(temp.path(), "other.txt", b"different!!!", 1);

        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));

        assert_eq!(found.len(), 1);
        assert_eq!(names(&found[0]), ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(found[0].size, 12);
        assert_eq!(kept(&found[0]), "a.txt");
        assert_eq!(found[0].removals().count(), 2);
        assert!(found[0].included);
    }

    #[test]
    fn same_size_but_one_byte_different_is_not_a_duplicate() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.bin", b"0123456789", 1);
        write(temp.path(), "b.bin", b"0123456780", 1);
        assert!(groups(temp.path(), &settings(DedupeKeep::Oldest)).is_empty());
    }

    #[test]
    fn large_files_sharing_only_a_prefix_are_not_duplicates() {
        let temp = TempDir::new().unwrap();
        let mut first = vec![7u8; 300 * 1024];
        let mut second = first.clone();
        *first.last_mut().unwrap() = 1;
        *second.last_mut().unwrap() = 2;
        write(temp.path(), "a.bin", &first, 1);
        write(temp.path(), "b.bin", &second, 1);
        write(temp.path(), "c.bin", &first, 1);

        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));

        assert_eq!(found.len(), 1);
        assert_eq!(names(&found[0]), ["a.bin", "c.bin"]);
    }

    #[test]
    fn empty_files_and_files_below_the_minimum_size_are_ignored() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "empty1", b"", 1);
        write(temp.path(), "empty2", b"", 1);
        write(temp.path(), "small1", b"abc", 1);
        write(temp.path(), "small2", b"abc", 1);
        write(temp.path(), "big1", b"abcdefghij", 1);
        write(temp.path(), "big2", b"abcdefghij", 1);

        let mut with_minimum = settings(DedupeKeep::Oldest);
        with_minimum.min_size_bytes = 5;
        let found = groups(temp.path(), &with_minimum);

        assert_eq!(found.len(), 1);
        assert_eq!(names(&found[0]), ["big1", "big2"]);
        assert_eq!(groups(temp.path(), &settings(DedupeKeep::Oldest)).len(), 2);
    }

    #[test]
    fn a_name_without_a_copy_marker_is_kept_over_the_rule() {
        let temp = TempDir::new().unwrap();
        // 복사본이 더 오래됐어도 원래 이름을 남긴다.
        write(temp.path(), "파일 (1).pdf", b"pdf content", 9);
        write(temp.path(), "파일.pdf", b"pdf content", 1);
        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));
        assert_eq!(kept(&found[0]), "파일.pdf");
    }

    #[test]
    fn keep_rules_choose_the_expected_file() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "middle-name.txt", b"keep rules", 5);
        write(temp.path(), "x.txt", b"keep rules", 9);
        write(temp.path(), "deep/dir/newest-file.txt", b"keep rules", 1);

        let kept_by = |rule| kept(&groups(temp.path(), &settings(rule))[0]);
        assert_eq!(kept_by(DedupeKeep::Oldest), "x.txt");
        assert_eq!(kept_by(DedupeKeep::Newest), "newest-file.txt");
        assert_eq!(kept_by(DedupeKeep::ShortestName), "x.txt");
        assert_eq!(kept_by(DedupeKeep::ShallowestPath), "middle-name.txt");
    }

    #[test]
    fn when_every_name_is_a_copy_the_rule_still_picks_one() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a (1).txt", b"copies", 2);
        write(temp.path(), "a (2).txt", b"copies", 5);
        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));
        assert_eq!(kept(&found[0]), "a (2).txt");
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_to_the_same_file_are_not_duplicates() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a.txt", b"linked content", 1);
        fs::hard_link(temp.path().join("a.txt"), temp.path().join("link.txt")).unwrap();
        assert!(groups(temp.path(), &settings(DedupeKeep::Oldest)).is_empty());

        write(temp.path(), "real-copy.txt", b"linked content", 1);
        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].files.len(), 2);
    }

    #[test]
    fn groups_are_ordered_by_reclaimable_space() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "s1", b"small", 1);
        write(temp.path(), "s2", b"small", 1);
        write(temp.path(), "l1", &[1u8; 5000], 1);
        write(temp.path(), "l2", &[1u8; 5000], 1);
        let found = groups(temp.path(), &settings(DedupeKeep::Oldest));
        assert_eq!(found.iter().map(|g| g.size).collect::<Vec<_>>(), [5000, 5]);
    }

    #[test]
    fn cached_hashes_are_reused_until_the_file_changes() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a", b"cache me", 1);
        write(temp.path(), "b", b"cache me", 1);
        let cache = HashCache::in_memory();
        let scan_and_find = || {
            let files = scan::collect(temp.path(), false, &[], &Job::silent(), "t").unwrap();
            let found = find(
                &files,
                &settings(DedupeKeep::Oldest),
                temp.path(),
                &cache,
                &Job::silent(),
                "t",
            )
            .unwrap();
            (files, found)
        };

        let (files, found) = scan_and_find();
        assert_eq!(found.len(), 1);
        assert!(files.iter().all(|f| cache.get(f).is_some()));

        // 캐시에 틀린 해시를 넣으면 그대로 믿는다 = 다시 계산하지 않는다.
        cache.put(&files[0], "0000000000000000ffff");
        assert!(scan_and_find().1.is_empty());

        // 파일이 바뀌면 캐시에 남은 예전 해시는 쓰이지 않는다.
        write(temp.path(), &files[0].name, b"changed!!", 0);
        let (files, found) = scan_and_find();
        assert!(found.is_empty());
        let changed = files.iter().find(|f| f.size == 9).unwrap();
        assert_eq!(cache.get(changed), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_cached_hash_is_not_trusted_when_content_changed_but_size_and_time_did_not() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a", b"same size 1", 1);
        write(temp.path(), "b", b"same size 1", 1);
        let cache = HashCache::in_memory();
        let search = || {
            let files = scan::collect(temp.path(), false, &[], &Job::silent(), "t").unwrap();
            let rule = settings(DedupeKeep::Oldest);
            find(&files, &rule, temp.path(), &cache, &Job::silent(), "t").unwrap()
        };
        assert_eq!(search().len(), 1);

        // 내용만 바꾸고 수정 시각을 원래대로 되돌린다.
        let path = temp.path().join("b");
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, b"same size 2").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();

        assert!(search().is_empty());
    }

    #[test]
    fn cancelling_stops_the_search() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a", b"cancel", 1);
        write(temp.path(), "b", b"cancel", 1);
        let files = scan::collect(temp.path(), false, &[], &Job::silent(), "t").unwrap();
        let job = Job::silent();
        job.cancel();
        let result = find(
            &files,
            &settings(DedupeKeep::Oldest),
            temp.path(),
            &HashCache::in_memory(),
            &job,
            "t",
        );
        assert_eq!(result, Err(CoreError::Cancelled));
    }
}
