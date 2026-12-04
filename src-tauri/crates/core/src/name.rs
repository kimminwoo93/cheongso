//! 파일명 다루기: 이름과 확장자 분리, 복사본 표기 인식, 충돌 시 번호 붙이기.

use regex::Regex;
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

/// 파일명 끝에 붙은 버전 표기의 종류. (FR-0003-02/03)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    /// `이름 (1)`, `이름(2)`
    CopyNumber,
    /// `_v2`, `-v2`, ` v2`, `_ver2`, `_rev3`, `_v1.2`
    Version,
    /// `_20261203`, `_2026-12-03`, `_261203`
    Date,
    /// ` - 복사본`, ` 복사본`, ` copy`, ` 복사본 2`
    CopyLabel,
    /// `_최종`, `_final` 등 프리셋이 정한 접미사
    Status,
}

impl MarkerKind {
    /// 표기만으로 순서를 알 수 있는 종류인가. 나머지는 시각으로 판단한다. (FR-0003-10)
    pub fn is_ordered(self) -> bool {
        matches!(self, Self::CopyNumber | Self::Version | Self::Date)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub kind: MarkerKind,
    /// 표기에 담긴 수. `_v1.2` → `[1, 2]`, `_20261203` → `[2026, 12, 3]`. 없으면 비어 있다.
    pub number: Vec<u32>,
}

/// 어떤 표기를 인식할지. 프리셋의 설정에서 온다. (FR-0003-06)
#[derive(Debug, Clone, Copy)]
pub struct MarkerRules<'a> {
    pub copy_number: bool,
    pub version_suffix: bool,
    pub copy_label: bool,
    pub date_suffix: bool,
    pub status_suffix: &'a [String],
    /// 사용자가 정한 표기. 이름 끝에 맞도록 읽어 둔 정규식이다. (FR-0003-07)
    pub custom: &'a [Regex],
}

/// 확장자를 뺀 이름을 기준 이름과 버전 표기로 나눈다. 표기가 여러 겹이면 모두 벗긴다.
/// `견적서_v2 (1)` → (`견적서`, [Version 2, CopyNumber 1])
///
/// 이름 전체가 표기인 경우(`v2`, `(1)`, `2024`)는 표기로 보지 않는다. 기준 이름이 남지 않기 때문이다.
pub fn parse_markers<'a>(stem: &'a str, rules: MarkerRules<'_>) -> (&'a str, Vec<Marker>) {
    let mut base = stem.trim_end();
    let mut markers = Vec::new();
    let mut rules = rules;
    while let Some((rest, marker, by_custom)) = strip_marker(base, rules) {
        base = rest;
        markers.push(marker);
        // 사용자가 정한 표기는 한 이름에서 한 번만 벗긴다. `_(\d+)` 같은 정규식을 거듭
        // 적용하면 `견적_2024_3`과 `견적_2025_4`가 같은 기준 이름이 된다.
        if by_custom {
            rules.custom = &[];
        }
    }
    markers.reverse();
    (base, markers)
}

const SEPARATORS: [char; 3] = ['_', '-', ' '];

/// 끝의 표기 하나를 벗긴다. 세 번째 값은 사용자가 정한 표기였는지다.
fn strip_marker<'a>(stem: &'a str, rules: MarkerRules<'_>) -> Option<(&'a str, Marker, bool)> {
    // 사용자가 일부러 적은 표기를 먼저 본다. 기본 표기를 먼저 보면 `_final_v(\d+)`의
    // `_v2`를 기본 표기가 떼어 가서 사용자의 표기는 맞을 일이 없다.
    if let Some((rest, marker)) = custom(stem, rules.custom) {
        return Some((rest, marker, true));
    }
    let found = None
        .or_else(|| rules.copy_number.then(|| copy_number(stem)).flatten())
        .or_else(|| rules.version_suffix.then(|| version_suffix(stem)).flatten())
        .or_else(|| rules.date_suffix.then(|| date_suffix(stem)).flatten())
        .or_else(|| rules.copy_label.then(|| copy_label(stem)).flatten())
        .or_else(|| status_suffix(stem, rules.status_suffix));
    let (rest, marker) = found?;
    let rest = rest.trim_end();
    (!rest.is_empty()).then_some((rest, marker, false))
}

/// 끝의 숫자를 떼어 낸다. `abc123` → (`abc`, `123`)
fn trailing_digits(text: &str) -> (&str, &str) {
    let rest = text.trim_end_matches(|c: char| c.is_ascii_digit());
    (rest, &text[rest.len()..])
}

/// 대소문자를 무시하고 접미사를 떼어 낸다.
fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let mut chars = text.char_indices().rev();
    let mut start = text.len();
    for expected in suffix.chars().rev() {
        let (index, actual) = chars.next()?;
        if !actual.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
        start = index;
    }
    Some(&text[..start])
}

/// 구분자(`_`, `-`, 공백)를 하나 이상 떼어 낸다. 구분자가 없으면 `None`.
fn strip_separator(text: &str) -> Option<&str> {
    let rest = text.trim_end_matches(SEPARATORS);
    (rest.len() < text.len()).then_some(rest)
}

/// 복사본 번호로 보는 가장 큰 수. `연말정산 (2023)`의 연도처럼 큰 수는 이름의 일부다.
const MAX_COPY_NUMBER: u32 = 999;

fn copy_number(stem: &str) -> Option<(&str, Marker)> {
    let inner = stem.strip_suffix(')')?;
    let (rest, digits) = trailing_digits(inner);
    let rest = rest.strip_suffix('(')?;
    let number: u32 = digits.parse().ok()?;
    let marker = Marker {
        kind: MarkerKind::CopyNumber,
        number: vec![number],
    };
    (number <= MAX_COPY_NUMBER).then_some((rest, marker))
}

fn version_suffix(stem: &str) -> Option<(&str, Marker)> {
    let rest = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let digits = &stem[rest.len()..];
    let number: Vec<u32> = digits
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    // 긴 것부터 본다. `_ver2`를 `_ve` + `r2`로 읽지 않기 위해서다.
    let rest = ["version", "ver", "rev", "v"]
        .iter()
        .find_map(|label| strip_suffix_ignore_case(rest, label))?;
    let marker = Marker {
        kind: MarkerKind::Version,
        number,
    };
    Some((strip_separator(rest)?, marker))
}

fn date_suffix(stem: &str) -> Option<(&str, Marker)> {
    let rest = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '.');
    // 구분자 `-`까지 먹었을 수 있으므로 숫자가 시작하는 곳을 다시 찾는다.
    let text = stem[rest.len()..].trim_start_matches(['-', '.']);
    let rest = &stem[..stem.len() - text.len()];
    let parts: Vec<&str> = text.split(['-', '.']).collect();
    let digits = |part: &str, from: usize, to: usize| part.get(from..to)?.parse::<u32>().ok();
    let (year, month, day) = match (parts.as_slice(), text.len()) {
        ([all], 8) => (digits(all, 0, 4)?, digits(all, 4, 6)?, digits(all, 6, 8)?),
        ([all], 6) => (
            2000 + digits(all, 0, 2)?,
            digits(all, 2, 4)?,
            digits(all, 4, 6)?,
        ),
        ([y, m, d], 10) if y.len() == 4 && m.len() == 2 => {
            (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
        }
        _ => return None,
    };
    let plausible =
        (1990..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day);
    let marker = Marker {
        kind: MarkerKind::Date,
        number: vec![year, month, day],
    };
    plausible.then_some((strip_separator(rest)?, marker))
}

fn copy_label(stem: &str) -> Option<(&str, Marker)> {
    // "복사본 2", "copy 3"처럼 뒤에 번호가 붙은 경우.
    let (unnumbered, digits) = trailing_digits(stem);
    let (label, number) = match unnumbered.strip_suffix(' ') {
        Some(label) if !digits.is_empty() => (label, vec![digits.parse().ok()?]),
        _ => (stem, Vec::new()),
    };
    // "사본"은 넣지 않는다. `통장 사본`, `신분증 사본`은 복사본이 아니라 서류의 이름이다.
    let rest = ["복사본", "copy"]
        .iter()
        .find_map(|word| strip_suffix_ignore_case(label, word))?;
    let marker = Marker {
        kind: MarkerKind::CopyLabel,
        number,
    };
    Some((strip_separator(rest)?, marker))
}

fn status_suffix<'a>(stem: &'a str, suffixes: &[String]) -> Option<(&'a str, Marker)> {
    let marker = Marker {
        kind: MarkerKind::Status,
        number: Vec::new(),
    };
    suffixes
        .iter()
        .map(|suffix| suffix.trim_start_matches(SEPARATORS))
        .filter(|suffix| !suffix.is_empty())
        .find_map(|suffix| strip_separator(strip_suffix_ignore_case(stem, suffix)?))
        .map(|rest| (rest, marker))
}

/// 사용자가 정한 정규식이 이름 끝에 맞으면 그 부분을 표기로 본다. (FR-0003-07)
///
/// 첫 번째 괄호 묶음에 숫자가 잡히면 버전 번호로 보아 이름으로 순서를 정한다
/// (`_r(\d+)`의 `_r12` → 12). 없으면 상태 접미사처럼 시각으로 순서를 정한다.
fn custom<'a>(stem: &'a str, patterns: &[Regex]) -> Option<(&'a str, Marker)> {
    patterns.iter().find_map(|pattern| {
        let found = pattern.captures(stem)?;
        let whole = found.get(0)?;
        // 빈 글자에 맞은 것은 표기가 아니다. 표기로 보면 벗겨도 이름이 줄지 않는다.
        if whole.is_empty() || whole.end() != stem.len() {
            return None;
        }
        // 기준 이름이 남지 않으면 표기가 아니다. 다음 정규식을 본다.
        let rest = stem[..whole.start()].trim_end();
        if rest.is_empty() {
            return None;
        }
        // 숫자가 너무 크면 기본 표기와 같이 표기로 보지 않는다.
        let number = match found.get(1) {
            Some(group) => numbers(group.as_str())?,
            None => Vec::new(),
        };
        let kind = if number.is_empty() {
            MarkerKind::Status
        } else {
            MarkerKind::Version
        };
        Some((rest, Marker { kind, number }))
    })
}

/// 글자 사이의 숫자들. `1.2` → `[1, 2]`. 숫자가 없으면 비어 있고, 너무 크면 `None`.
fn numbers(text: &str) -> Option<Vec<u32>> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect()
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

    fn all() -> MarkerRules<'static> {
        static STATUS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
            ["_최종", "final", "_진짜최종", "_수정"]
                .map(String::from)
                .to_vec()
        });
        MarkerRules {
            copy_number: true,
            version_suffix: true,
            copy_label: true,
            date_suffix: true,
            status_suffix: &STATUS,
            custom: &[],
        }
    }

    /// (기준 이름, 표기 종류, 수)로 줄여 비교한다.
    fn parsed(stem: &str) -> (&str, Vec<(MarkerKind, Vec<u32>)>) {
        let (base, markers) = parse_markers(stem, all());
        (
            base,
            markers.into_iter().map(|m| (m.kind, m.number)).collect(),
        )
    }

    fn one(stem: &str) -> (&str, MarkerKind, Vec<u32>) {
        let (base, mut markers) = parsed(stem);
        assert_eq!(markers.len(), 1, "{stem}");
        let (kind, number) = markers.remove(0);
        (base, kind, number)
    }

    #[test]
    fn copy_numbers_are_recognised() {
        assert_eq!(
            one("보고서 (1)"),
            ("보고서", MarkerKind::CopyNumber, vec![1])
        );
        assert_eq!(
            one("보고서(2)"),
            ("보고서", MarkerKind::CopyNumber, vec![2])
        );
        assert_eq!(
            one("report (12)"),
            ("report", MarkerKind::CopyNumber, vec![12])
        );
        // 연도 같은 큰 수는 복사본 번호가 아니다.
        assert_eq!(parsed("연말정산 (2023)"), ("연말정산 (2023)", vec![]));
    }

    #[test]
    fn version_suffixes_are_recognised() {
        assert_eq!(one("견적서_v2"), ("견적서", MarkerKind::Version, vec![2]));
        assert_eq!(one("견적서-v2"), ("견적서", MarkerKind::Version, vec![2]));
        assert_eq!(one("견적서 v2"), ("견적서", MarkerKind::Version, vec![2]));
        assert_eq!(one("견적서_V10"), ("견적서", MarkerKind::Version, vec![10]));
        assert_eq!(one("spec_ver2"), ("spec", MarkerKind::Version, vec![2]));
        assert_eq!(one("도면_rev3"), ("도면", MarkerKind::Version, vec![3]));
        assert_eq!(
            one("앱_v1.2.10"),
            ("앱", MarkerKind::Version, vec![1, 2, 10])
        );
    }

    #[test]
    fn date_suffixes_are_recognised() {
        assert_eq!(
            one("회의록_20261203"),
            ("회의록", MarkerKind::Date, vec![2026, 12, 3])
        );
        assert_eq!(
            one("회의록_2026-12-03"),
            ("회의록", MarkerKind::Date, vec![2026, 12, 3])
        );
        assert_eq!(
            one("회의록-2026-12-03"),
            ("회의록", MarkerKind::Date, vec![2026, 12, 3])
        );
        assert_eq!(
            one("회의록_261203"),
            ("회의록", MarkerKind::Date, vec![2026, 12, 3])
        );
        // 날짜가 될 수 없는 숫자는 표기가 아니다.
        assert_eq!(parsed("회의록_20261345").1, []);
        assert_eq!(parsed("주문_123456").1, []);
        assert_eq!(parsed("사진_2026").1, []);
    }

    #[test]
    fn copy_labels_are_recognised() {
        for stem in ["파일 - 복사본", "파일 복사본", "파일 copy", "파일 - Copy"] {
            assert_eq!(one(stem), ("파일", MarkerKind::CopyLabel, vec![]), "{stem}");
        }
        assert_eq!(
            one("파일 복사본 2"),
            ("파일", MarkerKind::CopyLabel, vec![2])
        );
        assert_eq!(one("file copy 3"), ("file", MarkerKind::CopyLabel, vec![3]));
        // "OO 사본"은 서류 이름이다.
        assert_eq!(parsed("통장 사본"), ("통장 사본", vec![]));
    }

    #[test]
    fn status_suffixes_come_from_the_rules() {
        assert_eq!(one("보고서_최종"), ("보고서", MarkerKind::Status, vec![]));
        assert_eq!(
            one("보고서_진짜최종"),
            ("보고서", MarkerKind::Status, vec![])
        );
        assert_eq!(one("report-FINAL"), ("report", MarkerKind::Status, vec![]));
        let (base, markers) = parse_markers(
            "보고서_최종",
            MarkerRules {
                status_suffix: &[],
                ..all()
            },
        );
        assert_eq!((base, markers.len()), ("보고서_최종", 0));
    }

    #[test]
    fn stacked_markers_are_all_removed() {
        assert_eq!(
            parsed("견적서_v2 (1)"),
            (
                "견적서",
                vec![
                    (MarkerKind::Version, vec![2]),
                    (MarkerKind::CopyNumber, vec![1])
                ]
            )
        );
        assert_eq!(
            parsed("보고서_최종_v3 - 복사본")
                .1
                .iter()
                .map(|m| m.0)
                .collect::<Vec<_>>(),
            [
                MarkerKind::Status,
                MarkerKind::Version,
                MarkerKind::CopyLabel
            ]
        );
    }

    #[test]
    fn names_that_only_look_like_markers_are_left_alone() {
        // 기준 이름이 남지 않으면 표기가 아니다.
        for stem in ["2024", "v2", "(1)", "20261203", "copy", "복사본", "_v2"] {
            assert_eq!(parsed(stem), (stem, vec![]), "{stem}");
        }
        // 구분자 없이 붙은 글자는 단어의 일부다.
        for stem in ["photocopy", "driver2", "rev", "Trev3", "nav2", "오탈자수정"] {
            assert_eq!(parsed(stem), (stem, vec![]), "{stem}");
        }
    }

    #[test]
    fn disabled_kinds_are_not_recognised() {
        let none = MarkerRules {
            copy_number: false,
            version_suffix: false,
            copy_label: false,
            date_suffix: false,
            status_suffix: &[],
            custom: &[],
        };
        for stem in ["a (1)", "a_v2", "a copy", "a_20261203", "a_최종"] {
            assert_eq!(parse_markers(stem, none), (stem, vec![]), "{stem}");
        }
        let only_copies = MarkerRules {
            copy_number: true,
            ..none
        };
        assert_eq!(parse_markers("a_v2 (1)", only_copies).0, "a_v2");
    }

    #[test]
    fn custom_patterns_mark_the_end_of_a_name() {
        let patterns: Vec<Regex> = [r"_r(\d+)", "_draft", r"\[(\d+\.\d+)\]", "x*"]
            .iter()
            .map(|text| {
                crate::preset::marker_pattern(text).unwrap_or_else(|_| {
                    // 빈 글자와 맞는 정규식은 저장할 때 걸러지지만, 들어와도 표기로 보지 않아야 한다.
                    Regex::new(&format!("(?i)(?:{text})$")).unwrap()
                })
            })
            .collect();
        let rules = MarkerRules {
            custom: &patterns,
            ..all()
        };
        let parsed = |stem| {
            let (base, markers) = parse_markers(stem, rules);
            let markers: Vec<_> = markers.into_iter().map(|m| (m.kind, m.number)).collect();
            (base, markers)
        };

        // 괄호에 잡힌 숫자는 버전 번호다.
        assert_eq!(
            parsed("도면_R12"),
            ("도면", vec![(MarkerKind::Version, vec![12])])
        );
        assert_eq!(
            parsed("도면[1.2]"),
            ("도면", vec![(MarkerKind::Version, vec![1, 2])])
        );
        // 숫자가 없으면 시각으로 순서를 정하는 표기다.
        assert_eq!(
            parsed("도면_Draft"),
            ("도면", vec![(MarkerKind::Status, vec![])])
        );
        // 기본 표기와 겹쳐도 모두 벗긴다.
        assert_eq!(
            parsed("도면_r3 (1)"),
            (
                "도면",
                vec![
                    (MarkerKind::Version, vec![3]),
                    (MarkerKind::CopyNumber, vec![1])
                ]
            )
        );
        // 이름 끝이 아니면 표기가 아니고, 이름 전체가 표기일 수도 없다.
        assert_eq!(parsed("도면_r12_현장"), ("도면_r12_현장", vec![]));
        assert_eq!(parsed("_r12"), ("_r12", vec![]));
        // 한 이름에서 한 번만 벗긴다.
        assert_eq!(
            parsed("도면_r2_r3"),
            ("도면_r2", vec![(MarkerKind::Version, vec![3])])
        );
        // 너무 큰 숫자는 표기가 아니다.
        assert_eq!(parsed("도면_r99999999999"), ("도면_r99999999999", vec![]));
        // 빈 글자에 맞는 정규식으로 멈추지 않는다.
        assert_eq!(parsed("도면"), ("도면", vec![]));
        assert_eq!(
            parsed("도면xx"),
            ("도면", vec![(MarkerKind::Status, vec![])])
        );
    }

    #[test]
    fn a_loose_custom_pattern_is_applied_once_and_before_the_built_in_markers() {
        let compiled = |texts: &[&str]| -> Vec<Regex> {
            texts
                .iter()
                .map(|text| crate::preset::marker_pattern(text).unwrap())
                .collect()
        };
        fn parsed<'a>(stem: &'a str, patterns: &[Regex]) -> (&'a str, Vec<(MarkerKind, Vec<u32>)>) {
            let rules = MarkerRules {
                custom: patterns,
                ..all()
            };
            let (base, markers) = parse_markers(stem, rules);
            (
                base,
                markers.into_iter().map(|m| (m.kind, m.number)).collect(),
            )
        }

        // 연도가 다른 파일이 한 그룹이 되지 않는다.
        let number = compiled(&[r"_(\d+)"]);
        assert_eq!(
            parsed("견적_2024_3", &number),
            ("견적_2024", vec![(MarkerKind::Version, vec![3])])
        );
        assert_eq!(parsed("견적_2025_4", &number).0, "견적_2025");
        // 아무 글자나 맞는 정규식도 한 글자만 벗긴다.
        let any = compiled(&["."]);
        assert_eq!(parsed("memo", &any).0, "mem");
        assert_eq!(parsed("map", &any).0, "ma");
        // 기본 표기가 끝을 먼저 떼어 가지 않는다.
        let stacked = compiled(&[r"_final_v(\d+)"]);
        assert_eq!(
            parsed("보고서_final_v2", &stacked),
            ("보고서", vec![(MarkerKind::Version, vec![2])])
        );
        // 이름 전체에 맞는 정규식은 넘기고 다음 정규식을 본다.
        let fallback = compiled(&[".+", "_old"]);
        assert_eq!(
            parsed("보고서_old", &fallback),
            ("보고서", vec![(MarkerKind::Status, vec![])])
        );
    }
}
