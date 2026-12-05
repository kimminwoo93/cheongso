//! 파일 해시 캐시. 경로·크기·수정 시각이 같으면 해시를 다시 계산하지 않는다. (NFR-0004-05)
//!
//! 캐시는 지워지거나 손상돼도 무방하다. 읽을 수 없으면 빈 캐시로 시작한다.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::scan::FileEntry;
use crate::store;

/// 이보다 커지면 캐시를 비우고 다시 쌓는다.
const MAX_ENTRIES: usize = 200_000;

/// 해시와 그 해시가 유효한 파일 상태.
#[derive(Clone, Serialize, Deserialize)]
struct Cached {
    size: u64,
    modified_ms: i64,
    /// 수정 시각을 되돌려 놓는 도구로 내용을 바꿔도 달라지는 값. (NFR-0004-01)
    stamp: Stamp,
    hash: String,
}

/// 사용자 도구가 임의로 맞출 수 없는 파일 상태: inode 번호와 상태 변경 시각(ctime).
type Stamp = (u64, i64, i64);

#[cfg(unix)]
fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.ino(), metadata.ctime(), metadata.ctime_nsec()))
}

/// Windows에서는 표준 라이브러리로 얻을 수 있는 값이 없어 크기와 수정 시각만 본다.
#[cfg(not(unix))]
fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path).ok().map(|_| (0, 0, 0))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheFile {
    format_version: u32,
    /// 경로 → 해시와, 해시를 계산한 시점의 파일 상태
    entries: HashMap<String, Cached>,
}

pub struct HashCache {
    file: Option<PathBuf>,
    entries: Mutex<HashMap<String, Cached>>,
}

impl HashCache {
    pub fn load(file: PathBuf) -> Self {
        let entries = store::read::<CacheFile>(&file)
            .ok()
            .flatten()
            .map(|f| f.entries)
            .unwrap_or_default();
        Self {
            file: Some(file),
            entries: Mutex::new(entries),
        }
    }

    /// 저장된 캐시를 지운다. 다음 중복 스캔이 느려질 뿐이다. (NFR-0004-05)
    pub fn clear(file: &Path) -> Result<(), CoreError> {
        match fs::remove_file(file) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CoreError::storage(&file.display().to_string(), e)),
        }
    }

    /// 저장하지 않는 캐시. 테스트용.
    pub fn in_memory() -> Self {
        Self {
            file: None,
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, entry: &FileEntry) -> Option<String> {
        let stamp = stamp(&entry.path)?;
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .get(&key(&entry.path))
            .filter(|cached| {
                cached.size == entry.size
                    && cached.modified_ms == entry.modified_ms
                    && cached.stamp == stamp
            })
            .map(|cached| cached.hash.clone())
    }

    pub fn put(&self, entry: &FileEntry, hash: &str) {
        let Some(stamp) = stamp(&entry.path) else {
            return;
        };
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() >= MAX_ENTRIES {
            entries.clear();
        }
        entries.insert(
            key(&entry.path),
            Cached {
                size: entry.size,
                modified_ms: entry.modified_ms,
                stamp,
                hash: hash.to_string(),
            },
        );
    }

    /// 저장에 실패해도 다음 스캔이 느려질 뿐이므로 오류를 알리지 않는다.
    pub fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let _ = store::write(
            file,
            &CacheFile {
                format_version: store::FORMAT_VERSION,
                entries: entries.clone(),
            },
        );
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
