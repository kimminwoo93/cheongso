//! 대상 디렉터리로 등록할 수 있는 경로인지 판단한다. (FR-0000-09, FR-0002-03/04/06)

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

/// 등록을 거부하는 사유.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Rejection {
    NotAbsolute,
    NotFound,
    NotADirectory,
    NoPermission,
    SystemDirectory,
    HomeDirectory,
    AlreadyRegistered,
}

/// 등록된 디렉터리의 현재 접근 상태.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectoryStatus {
    Ok,
    Missing,
    NotADirectory,
    NoPermission,
}

/// 어떤 경로를 금지할지에 대한 정책. 테스트에서는 직접 구성한다.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// 홈 디렉터리. 홈 자체와 그 상위 경로는 등록할 수 없다.
    pub home: Option<PathBuf>,
    /// 이 경로와 그 아래 전체, 그리고 이 경로의 상위 경로를 금지한다.
    pub forbidden_trees: Vec<PathBuf>,
    /// 이 경로 자체만 금지한다. 하위 경로는 허용한다.
    pub forbidden_exact: Vec<PathBuf>,
    /// 경로 비교 시 대소문자를 무시한다.
    pub case_insensitive: bool,
}

impl Policy {
    /// 현재 OS의 시스템 디렉터리와 홈 디렉터리를 금지하는 정책.
    pub fn for_current_os() -> Self {
        let home = home_dir().map(|p| resolve(&p));
        let (mut trees, exact) = system_paths();
        if let Some(home) = &home {
            trees.extend(home_system_subdirs(home));
        }
        Self {
            home,
            forbidden_trees: trees.iter().map(|p| resolve(p)).collect(),
            forbidden_exact: exact.iter().map(|p| resolve(p)).collect(),
            case_insensitive: cfg!(any(target_os = "macos", windows)),
        }
    }

    /// 경로를 비교용 키로 바꾼다. 유니코드 정규화(NFC/NFD) 차이를 없앤다. (NFR-0000-07)
    pub fn key(&self, path: &Path) -> Vec<String> {
        path.components()
            .map(|component| {
                let text: String = component.as_os_str().to_string_lossy().nfc().collect();
                if self.case_insensitive {
                    text.to_lowercase()
                } else {
                    text
                }
            })
            .collect()
    }

    /// 등록 가능한 경로면 정규화한 절대 경로를 돌려준다.
    /// 이미 등록된 디렉터리와의 관계는 [`Policy::relation`]으로 따로 확인한다.
    pub fn check(&self, path: &Path) -> Result<PathBuf, Rejection> {
        if !path.is_absolute() {
            return Err(Rejection::NotAbsolute);
        }
        let canonical = fs::canonicalize(path)
            .map(simplify)
            .map_err(|e| match e.kind() {
                ErrorKind::PermissionDenied => Rejection::NoPermission,
                _ => Rejection::NotFound,
            })?;
        match status(&canonical) {
            DirectoryStatus::Ok => {}
            DirectoryStatus::Missing => return Err(Rejection::NotFound),
            DirectoryStatus::NotADirectory => return Err(Rejection::NotADirectory),
            DirectoryStatus::NoPermission => return Err(Rejection::NoPermission),
        }

        let key = self.key(&canonical);
        if canonical.parent().is_none() {
            return Err(Rejection::SystemDirectory);
        }
        if let Some(home) = &self.home {
            let home_key = self.key(home);
            if key == home_key {
                return Err(Rejection::HomeDirectory);
            }
            if home_key.starts_with(&key) {
                return Err(Rejection::SystemDirectory);
            }
        }
        if self.forbidden_exact.iter().any(|p| self.key(p) == key) {
            return Err(Rejection::SystemDirectory);
        }
        let in_forbidden_tree = self.forbidden_trees.iter().any(|tree| {
            let tree_key = self.key(tree);
            key.starts_with(&tree_key) || tree_key.starts_with(&key)
        });
        if in_forbidden_tree {
            return Err(Rejection::SystemDirectory);
        }
        Ok(canonical)
    }

    /// 두 경로의 관계.
    pub fn relation(&self, a: &Path, b: &Path) -> Relation {
        let (a, b) = (self.key(a), self.key(b));
        if a == b {
            Relation::Same
        } else if a.starts_with(&b) || b.starts_with(&a) {
            Relation::Nested
        } else {
            Relation::Unrelated
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// 한쪽이 다른 쪽을 포함한다.
    Nested,
    Unrelated,
}

/// 등록된 디렉터리의 현재 접근 상태를 확인한다.
pub fn status(path: &Path) -> DirectoryStatus {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return DirectoryStatus::NoPermission,
        Err(_) => return DirectoryStatus::Missing,
    };
    if !metadata.is_dir() {
        return DirectoryStatus::NotADirectory;
    }
    match fs::read_dir(path) {
        Ok(_) => DirectoryStatus::Ok,
        Err(e) if e.kind() == ErrorKind::NotFound => DirectoryStatus::Missing,
        Err(_) => DirectoryStatus::NoPermission,
    }
}

/// 현재 사용자의 홈 디렉터리.
pub fn home_dir() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 심볼릭 링크를 풀 수 있으면 풀고, 없는 경로면 그대로 둔다.
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(simplify)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Windows의 `\\?\C:\…` 형태를 일반 경로로 바꾼다. 다른 OS에서는 그대로다.
pub(crate) fn simplify(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && !rest.starts_with("UNC\\")
        {
            return PathBuf::from(rest.to_string());
        }
    }
    path
}

/// (하위 전체를 금지할 경로, 그 경로 자체만 금지할 경로)
fn system_paths() -> (Vec<PathBuf>, Vec<PathBuf>) {
    if cfg!(target_os = "macos") {
        let trees = [
            "/System",
            "/Library",
            "/Applications",
            "/usr",
            "/bin",
            "/sbin",
            "/etc",
            "/var",
            "/private",
            "/dev",
            "/opt",
            "/cores",
        ];
        let exact = ["/Users", "/Volumes"];
        (paths(&trees), paths(&exact))
    } else if cfg!(windows) {
        let trees = [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
        ]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
        (trees, Vec::new())
    } else {
        let trees = [
            "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/sbin", "/sys", "/usr",
            "/var", "/opt",
        ];
        (paths(&trees), paths(&["/home"]))
    }
}

/// 홈 아래에서 앱 데이터가 들어 있는 시스템성 디렉터리.
fn home_system_subdirs(home: &Path) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![home.join("Library")]
    } else if cfg!(windows) {
        vec![home.join("AppData")]
    } else {
        Vec::new()
    }
}

fn paths(items: &[&str]) -> Vec<PathBuf> {
    items.iter().map(PathBuf::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// 임시 디렉터리 안에 가짜 홈과 시스템 디렉터리를 둔 정책.
    fn sandbox() -> (TempDir, Policy) {
        let temp = TempDir::new().unwrap();
        let root = root(&temp);
        for dir in [
            "home/me/Downloads",
            "home/me/Library/Caches",
            "System/Lib",
            "Volumes/Disk",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let policy = Policy {
            home: Some(root.join("home/me")),
            forbidden_trees: vec![root.join("System"), root.join("home/me/Library")],
            forbidden_exact: vec![root.join("Volumes")],
            case_insensitive: true,
        };
        (temp, policy)
    }

    /// 앱이 경로를 다루는 모양 그대로의 임시 디렉터리. Windows의 `\\?\` 접두어를 뗀다.
    fn root(temp: &TempDir) -> PathBuf {
        simplify(fs::canonicalize(temp.path()).unwrap())
    }

    #[test]
    fn accepts_an_ordinary_directory_under_home() {
        let (temp, policy) = sandbox();
        let downloads = root(&temp).join("home/me/Downloads");
        assert_eq!(policy.check(&downloads), Ok(downloads));
    }

    #[test]
    fn rejects_the_filesystem_root() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        assert_eq!(
            Policy::default().check(Path::new(root)),
            Err(Rejection::SystemDirectory)
        );
    }

    #[test]
    fn rejects_home_itself_and_its_ancestors() {
        let (temp, policy) = sandbox();
        assert_eq!(
            policy.check(&root(&temp).join("home/me")),
            Err(Rejection::HomeDirectory)
        );
        assert_eq!(
            policy.check(&root(&temp).join("home")),
            Err(Rejection::SystemDirectory)
        );
    }

    #[test]
    fn rejects_a_forbidden_tree_and_everything_under_it() {
        let (temp, policy) = sandbox();
        for dir in ["System", "System/Lib", "home/me/Library/Caches"] {
            assert_eq!(
                policy.check(&root(&temp).join(dir)),
                Err(Rejection::SystemDirectory),
                "{dir}"
            );
        }
    }

    #[test]
    fn forbidden_exact_path_still_allows_its_children() {
        let (temp, policy) = sandbox();
        assert_eq!(
            policy.check(&root(&temp).join("Volumes")),
            Err(Rejection::SystemDirectory)
        );
        assert!(policy.check(&root(&temp).join("Volumes/Disk")).is_ok());
    }

    #[test]
    fn rejects_missing_paths_files_and_relative_paths() {
        let (temp, policy) = sandbox();
        let file = root(&temp).join("home/me/Downloads/a.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(policy.check(&file), Err(Rejection::NotADirectory));
        assert_eq!(
            policy.check(&root(&temp).join("home/me/nope")),
            Err(Rejection::NotFound)
        );
        assert_eq!(
            policy.check(Path::new("Downloads")),
            Err(Rejection::NotAbsolute)
        );
    }

    #[test]
    fn real_os_policy_rejects_real_system_locations() {
        let policy = Policy::for_current_os();
        let home = policy.home.clone().expect("home directory");
        assert_eq!(policy.check(&home), Err(Rejection::HomeDirectory));
        if cfg!(target_os = "macos") {
            for dir in ["/System", "/usr/bin", "/Users", "/Applications", "/etc"] {
                assert_eq!(
                    policy.check(Path::new(dir)),
                    Err(Rejection::SystemDirectory),
                    "{dir}"
                );
            }
        }
    }

    #[test]
    fn relation_ignores_unicode_normalization_and_case() {
        let policy = Policy {
            case_insensitive: true,
            ..Policy::default()
        };
        let nfc = Path::new("/data/\u{D55C}\u{AE00}");
        let nfd = Path::new("/Data/\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}");
        assert_eq!(policy.relation(nfc, nfd), Relation::Same);
        assert_eq!(
            policy.relation(Path::new("/data"), Path::new("/data/sub")),
            Relation::Nested
        );
        assert_eq!(
            policy.relation(Path::new("/data"), Path::new("/database")),
            Relation::Unrelated
        );
    }

    #[test]
    fn status_reports_missing_and_non_directory() {
        let temp = TempDir::new().unwrap();
        let file = temp.path().join("f");
        fs::write(&file, "x").unwrap();
        assert_eq!(status(temp.path()), DirectoryStatus::Ok);
        assert_eq!(status(&file), DirectoryStatus::NotADirectory);
        assert_eq!(status(&temp.path().join("gone")), DirectoryStatus::Missing);
    }
}
