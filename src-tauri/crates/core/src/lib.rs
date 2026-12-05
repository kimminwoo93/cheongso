//! 파일 정리 로직.
//!
//! 이 크레이트는 Tauri와 UI에 의존하지 않는다. 앱은 얇은 커맨드 계층을 통해
//! 이 크레이트를 호출하고, 로직은 UI 없이 `cargo test`로 검증한다. (FR-0001-02)

pub mod browse;
pub mod capture;
pub mod error;
pub mod execute;
pub mod guard;
pub mod hash_cache;
pub mod history;
pub mod job;
pub mod lang;
pub mod library;
pub mod model;
pub mod name;
pub mod plan;
pub mod preset;
pub mod scan;
pub mod settings;
mod store;
pub mod tasks;

pub use error::CoreError;
pub use hash_cache::HashCache;
pub use lang::Language;
pub use library::Library;

/// 코어 크레이트의 버전.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_the_crate_manifest() {
        let manifest = include_str!("../Cargo.toml");
        assert!(manifest.contains(&format!("version = \"{}\"", version())));
    }
}
