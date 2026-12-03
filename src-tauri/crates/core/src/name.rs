//! 파일명 다루기: 이름과 확장자 분리, 복사본 표기 인식, 충돌 시 번호 붙이기.

use std::path::{Path, PathBuf};

/// `보고서.tar.gz` → (`보고서.tar`, `Some("gz")`). 점으로 시작하는 이름은 확장자가 없는 것으로 본다.
pub fn split(name: &str) -> (&str, Option<&str>) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot < name.len() - 1 => (&name[..dot], Some(&name[dot + 1..])),
        _ => (name, None),
    }
}

/// 확장자를 뺀 이름이 복사본 표기로 끝나는지 본다. (FR-0004-11)
/// `파일 (1)`, `파일(2)`, `파일 - 복사본`, `파일 복사본 2`, `file copy`, `파일의 사본`
pub fn has_copy_marker(stem: &str) -> bool {
    let lower = stem.trim_end().to_lowercase();
    if let Some(open) = lower.rfind('(')
        && let Some(inner) = lower[open + 1..].strip_suffix(')')
        && open > 0
        && !inner.is_empty()
        && inner.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    // "복사본 2", "copy 3"처럼 뒤에 번호가 붙은 경우를 위해 끝의 숫자를 떼어 본다.
    let unnumbered = lower.trim_end_matches(|c: char| c.is_ascii_digit());
    let label = if unnumbered.len() < lower.len() && unnumbered.ends_with(' ') {
        unnumbered.trim_end()
    } else {
        lower.as_str()
    };
    // 긴 표기부터 본다. "복사본"이 "사본"으로 끝난다고 해서 "복" + "사본"으로 읽지 않기 위해서다.
    [" copy", "복사본", "사본"]
        .iter()
        .find_map(|marker| label.strip_suffix(marker))
        .is_some_and(|rest| !rest.is_empty())
}

/// `dir/이름.ext`가 이미 있으면 `dir/이름 (2).ext`, `이름 (3).ext` … 중 비어 있는 첫 경로를 돌려준다.
/// `taken`은 경로가 이미 쓰였는지 알려준다.
pub fn available(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, extension) = split(name);
    (2u32..)
        .map(|n| match extension {
            Some(extension) => dir.join(format!("{stem} ({n}).{extension}")),
            None => dir.join(format!("{stem} ({n})")),
        })
        .find(|candidate| !taken(candidate))
        .expect("an unused number always exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_name_and_extension() {
        assert_eq!(split("보고서.pdf"), ("보고서", Some("pdf")));
        assert_eq!(split("a.tar.gz"), ("a.tar", Some("gz")));
        assert_eq!(split("메모"), ("메모", None));
        assert_eq!(split(".gitignore"), (".gitignore", None));
        assert_eq!(split("끝점."), ("끝점.", None));
    }

    #[test]
    fn recognises_copy_markers() {
        for stem in [
            "파일 (1)",
            "파일(2)",
            "파일 - 복사본",
            "파일 복사본",
            "파일 복사본 2",
            "파일 - 복사본 (3)",
            "report copy",
            "report Copy 4",
            "Report - Copy",
            "문서의 사본",
        ] {
            assert!(has_copy_marker(stem), "{stem}");
        }
    }

    #[test]
    fn ordinary_names_are_not_copies() {
        for stem in [
            "파일",
            "2024",
            "report 2",
            "photocopy",
            "복사본",
            "(1)",
            "함수 f(x)",
            "파일 ()",
            "copy",
        ] {
            assert!(!has_copy_marker(stem), "{stem}");
        }
    }

    #[test]
    fn available_adds_the_first_free_number() {
        let dir = Path::new("/d");
        let taken = |names: &'static [&'static str]| {
            move |path: &Path| names.iter().any(|n| path == dir.join(n))
        };
        assert_eq!(available(dir, "a.txt", taken(&[])), dir.join("a.txt"));
        assert_eq!(
            available(dir, "a.txt", taken(&["a.txt"])),
            dir.join("a (2).txt")
        );
        assert_eq!(
            available(dir, "a.txt", taken(&["a.txt", "a (2).txt"])),
            dir.join("a (3).txt")
        );
        assert_eq!(
            available(dir, "메모", taken(&["메모"])),
            dir.join("메모 (2)")
        );
    }
}
