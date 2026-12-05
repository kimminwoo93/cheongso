//! 버전 그룹 판별과 최신본 선정. (PRD-0003)
//!
//! 파일 내용을 읽지 않는다. 이름과 메타데이터만 쓴다. (NFR-0003-01)

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::model::VersionSettings;
use crate::name::{self, Marker, MarkerKind, MarkerRules};
use crate::preset;
use crate::scan::FileEntry;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionFile {
    #[serde(flatten)]
    pub entry: FileEntry,
    /// 판단한 버전 순서. 1이 가장 오래된 버전이다.
    pub order: u32,
    /// 이름에서 찾은 버전 표기. 없으면 `None`.
    pub marker: Option<String>,
    /// 보관 폴더로 옮길 때의 이름. 그 파일의 수정일을 붙인다. (FR-0003-24)
    pub archived_name: String,
    /// 최신본으로 남을 때 표기를 떼고 바꿀 이름. 옵션이 꺼져 있거나 표기가 없으면 `None`. (FR-0003-22)
    pub stripped_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionGroup {
    pub id: String,
    /// 버전 표기를 뗀 이름. 확장자는 포함하지 않는다.
    pub base_name: String,
    pub extension: Option<String>,
    /// 버전 순서대로. 마지막이 최신본이다.
    pub files: Vec<VersionFile>,
    /// 남길 파일의 경로. 항상 하나 이상이다.
    pub keep: Vec<PathBuf>,
    /// 이름의 순서와 수정 시각의 순서가 어긋난다. (FR-0003-11)
    pub needs_review: bool,
    /// `needs_review`면 기본으로 제외한다.
    pub included: bool,
}

impl VersionGroup {
    /// 구버전으로 처리할 파일.
    pub fn removals(&self) -> impl Iterator<Item = &VersionFile> {
        self.files
            .iter()
            .filter(|f| !self.keep.contains(&f.entry.path))
    }

    /// 표기를 떼고 이름을 바꿀 최신본. 하나만 남길 때에만 바꾼다.
    pub fn rename(&self) -> Option<(&VersionFile, &str)> {
        let [kept] = self.keep.as_slice() else {
            return None;
        };
        let file = self.files.iter().find(|f| &f.entry.path == kept)?;
        Some((file, file.stripped_name.as_deref()?))
    }
}

/// 이름만으로 순서를 비교할 수 있는 표기. 같은 종류끼리만 비교한다.
type Rank = (MarkerKind, Vec<u32>);

struct Member<'a> {
    file: &'a FileEntry,
    stem: &'a str,
    base: &'a str,
    extension: Option<&'a str>,
    marked: bool,
    rank: Option<Rank>,
}

impl Member<'_> {
    /// 두 파일의 선후를 이름만으로 알 수 있는가: 같은 종류의 표기이고 수가 다르다.
    fn ordered_by_name(&self, other: &Self) -> bool {
        matches!((&self.rank, &other.rank), (Some(a), Some(b)) if a.0 == b.0 && a.1 != b.1)
    }
}

/// 파일 목록에서 버전 그룹을 찾는다. 처리할 구버전이 있는 그룹만 돌려준다.
pub fn find<'a>(
    files: impl IntoIterator<Item = &'a FileEntry>,
    settings: &VersionSettings,
) -> Vec<VersionGroup> {
    // 읽을 수 없는 정규식은 저장할 때와 스캔을 시작할 때 걸러진다.
    let custom: Vec<_> = settings
        .markers
        .custom
        .iter()
        .filter_map(|text| preset::marker_pattern(text).ok())
        .collect();
    let rules = MarkerRules {
        copy_number: settings.markers.copy_number,
        version_suffix: settings.markers.version_suffix,
        copy_label: settings.markers.copy_label,
        date_suffix: settings.markers.date_suffix,
        status_suffix: &settings.markers.status_suffix,
        custom: &custom,
    };
    // 같은 폴더 · 같은 확장자 · 같은 기준 이름. (FR-0003-01)
    let mut by_key: HashMap<(PathBuf, String, String), Vec<Member<'a>>> = HashMap::new();
    for file in files {
        let (stem, extension) = name::split(&file.name);
        let (base, markers) = name::parse_markers(stem, rules);
        let key = (
            file.path.parent().unwrap_or(Path::new("")).to_path_buf(),
            extension.map(fold).unwrap_or_default(),
            fold(base),
        );
        by_key.entry(key).or_default().push(Member {
            file,
            stem,
            base,
            extension,
            marked: !markers.is_empty(),
            rank: rank(&markers),
        });
    }

    let mut groups: Vec<VersionGroup> = by_key
        .into_iter()
        .filter_map(|(key, members)| group(&key, members, settings))
        .collect();
    groups.sort_by(|a, b| a.files[0].entry.path.cmp(&b.files[0].entry.path));
    groups
}

/// 대소문자와 유니코드 정규화 차이를 무시하고 비교하기 위한 형태. (FR-0003-04)
fn fold(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

/// 이름이 알려 주는 순서.
///
/// 버전 번호나 날짜가 하나 있으면 그것이 순서다. 그 뒤에 붙은 복사본 표기는 순서를 바꾸지
/// 않는다: `견적서_v2 (1)`은 v2의 사본이지 v3보다 새 버전이 아니다. 버전 번호·날짜가 없고
/// 복사본 번호 하나뿐이면 그 번호가 순서다. 그 밖에는 이름으로 순서를 알 수 없다.
fn rank(markers: &[Marker]) -> Option<Rank> {
    let versions: Vec<&Marker> = markers
        .iter()
        .filter(|m| matches!(m.kind, MarkerKind::Version | MarkerKind::Date))
        .collect();
    let marker = match (versions.as_slice(), markers) {
        ([version], _) => version,
        ([], [only]) if only.kind == MarkerKind::CopyNumber => only,
        _ => return None,
    };
    // `_v1.0`과 `_v1`은 같은 버전이다.
    let mut number = marker.number.clone();
    while number.len() > 1 && number.last() == Some(&0) {
        number.pop();
    }
    Some((marker.kind, number))
}

fn group(
    key: &(PathBuf, String, String),
    mut members: Vec<Member<'_>>,
    settings: &VersionSettings,
) -> Option<VersionGroup> {
    // 표기가 없는 이름이 둘 이상이면(대소문자만 다른 파일 등) 버전 관계라고 볼 근거가 없다.
    let unmarked = members.iter().filter(|m| !m.marked).count();
    if members.len() < 2 || unmarked > 1 {
        return None;
    }

    // 먼저 시각 순으로 놓는다: 수정 시각 → 생성 시각. (FR-0003-10)
    members.sort_by(|a, b| {
        let time = |m: &Member| (m.file.modified_ms, m.file.created_ms.unwrap_or(i64::MIN));
        time(a)
            .cmp(&time(b))
            .then_with(|| a.file.name.cmp(&b.file.name))
    });
    // 순서를 믿을 수 없는 쌍이 있는가: 이름과 시각이 어긋나거나, 이름으로 선후를 알 수 없는데
    // 수정 시각마저 같다. (FR-0003-11)
    let needs_review = members.iter().enumerate().any(|(index, later)| {
        members[..index].iter().any(|earlier| {
            if earlier.ordered_by_name(later) {
                earlier.rank.cmp_by_number(&later.rank).is_gt()
                    && earlier.file.modified_ms < later.file.modified_ms
            } else {
                earlier.file.modified_ms == later.file.modified_ms
            }
        })
    });
    // 이름으로 순서를 아는 파일들은 그 순서를 따른다. 종류별로, 그 파일들이 차지한 자리 안에서
    // 이름 순으로 다시 놓는다. 표기 없는 파일의 자리는 시각이 정한 그대로다.
    let kinds: Vec<MarkerKind> = members
        .iter()
        .filter_map(|m| Some(m.rank.as_ref()?.0))
        .collect();
    for kind in [
        MarkerKind::CopyNumber,
        MarkerKind::Version,
        MarkerKind::Date,
    ] {
        if !kinds.contains(&kind) {
            continue;
        }
        let of_kind = |m: &Member| m.rank.as_ref().is_some_and(|r| r.0 == kind);
        let slots: Vec<usize> = (0..members.len())
            .filter(|&i| of_kind(&members[i]))
            .collect();
        let mut ordered: Vec<usize> = slots.clone();
        // 안정 정렬이라 번호가 같으면 시각 순서가 남는다.
        ordered.sort_by(|&a, &b| members[a].rank.cmp_by_number(&members[b].rank));
        let mut reordered: Vec<Option<Member>> = members.into_iter().map(Some).collect();
        let taken: Vec<Member> = ordered
            .iter()
            .map(|&i| reordered[i].take().expect("each slot is taken once"))
            .collect();
        for (slot, member) in slots.into_iter().zip(taken) {
            reordered[slot] = Some(member);
        }
        members = reordered.into_iter().flatten().collect();
    }

    let files: Vec<VersionFile> = members
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let extension = member
                .extension
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            let marker = member.stem[member.base.len()..].trim_end();
            VersionFile {
                entry: member.file.clone(),
                order: index as u32 + 1,
                marker: (!marker.is_empty()).then(|| marker.to_string()),
                archived_name: format!(
                    "{}_{}{extension}",
                    member.stem,
                    local_date(member.file.modified_ms)
                ),
                stripped_name: (settings.strip_marker_from_latest && member.marked)
                    .then(|| format!("{}{extension}", member.base)),
            }
        })
        .collect();

    // 최신본과 직전 N개를 남긴다. (FR-0003-13) 전부 남게 되면 할 일이 없다.
    let kept = 1 + settings.keep_previous as usize;
    if kept >= files.len() {
        return None;
    }
    let keep = files[files.len() - kept..]
        .iter()
        .map(|f| f.entry.path.clone())
        .collect();
    let latest = members.last().expect("a group has at least two files");
    let id = blake3::hash(format!("{}\n{}\n{}", key.0.display(), key.1, key.2).as_bytes());
    Some(VersionGroup {
        id: id.to_hex()[..16].to_string(),
        base_name: latest.base.to_string(),
        extension: latest.extension.map(str::to_string),
        files,
        keep,
        needs_review,
        included: !needs_review,
    })
}

trait CompareByNumber {
    fn cmp_by_number(&self, other: &Self) -> std::cmp::Ordering;
}

impl CompareByNumber for Option<Rank> {
    fn cmp_by_number(&self, other: &Self) -> std::cmp::Ordering {
        let number = |rank: &Option<Rank>| rank.as_ref().map(|r| r.1.clone());
        number(self).cmp(&number(other))
    }
}

/// 로컬 시간대 기준 `YYYYMMDD`.
fn local_date(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).earliest() {
        Some(time) => time.format("%Y%m%d").to_string(),
        None => "00000000".to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::job::Job;
    use crate::preset;
    use crate::scan;
    use std::fs::{self, File};
    use tempfile::TempDir;

    pub(crate) fn settings() -> VersionSettings {
        preset::default_versions(crate::Language::Ko)
    }

    /// 로컬 시각 `2026-month-day 12:00`의 밀리초.
    pub(crate) fn at(month: u32, day: u32) -> i64 {
        Local
            .with_ymd_and_hms(2026, month, day, 12, 0, 0)
            .unwrap()
            .timestamp_millis()
    }

    /// 파일을 만들고 수정 시각을 2026년 `month`월 `day`일 정오로 맞춘다.
    pub(crate) fn write(root: &Path, relative: &str, month: u32, day: u32) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, relative).unwrap();
        let modified =
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(at(month, day) as u64);
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
    }

    fn groups(root: &Path, settings: &VersionSettings) -> Vec<VersionGroup> {
        let files = scan::collect(root, true, &[], &Job::silent(), "t").unwrap();
        find(&files, settings)
    }

    fn names(group: &VersionGroup) -> Vec<&str> {
        group.files.iter().map(|f| f.entry.name.as_str()).collect()
    }

    fn kept(group: &VersionGroup) -> Vec<String> {
        let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
        group.keep.iter().map(name).collect()
    }

    #[test]
    fn numbered_versions_form_a_group_and_the_last_one_is_kept() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 12);
        write(temp.path(), "a_v2.txt", 11, 20);
        write(temp.path(), "a_v3.txt", 11, 28);
        write(temp.path(), "b.txt", 11, 1);

        let found = groups(temp.path(), &settings());

        assert_eq!(found.len(), 1);
        let group = &found[0];
        assert_eq!(names(group), ["a_v1.txt", "a_v2.txt", "a_v3.txt"]);
        assert_eq!(kept(group), ["a_v3.txt"]);
        assert_eq!(
            (group.base_name.as_str(), group.extension.as_deref()),
            ("a", Some("txt"))
        );
        assert_eq!((group.needs_review, group.included), (false, true));
        assert_eq!(group.files[0].order, 1);
        assert_eq!(group.files[0].marker.as_deref(), Some("_v1"));
        assert_eq!(group.removals().count(), 2);
    }

    #[test]
    fn the_archived_name_carries_the_modified_date_of_the_file() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 20);
        write(temp.path(), "a_v2.txt", 12, 1);
        write(temp.path(), "메모 (1)", 3, 5);
        write(temp.path(), "메모", 3, 9);

        let found = groups(temp.path(), &settings());

        assert_eq!(found[0].files[0].archived_name, "a_v1_20261120.txt");
        // 확장자가 없는 파일.
        assert_eq!(found[1].files[0].archived_name, "메모 (1)_20260305");
    }

    #[test]
    fn an_unmarked_original_and_its_copies_are_ordered_by_time() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "보고서.pdf", 11, 30);
        write(temp.path(), "보고서 (1).pdf", 11, 10);
        write(temp.path(), "보고서 (2).pdf", 11, 20);

        let found = groups(temp.path(), &settings());

        assert_eq!(found.len(), 1);
        assert_eq!(
            names(&found[0]),
            ["보고서 (1).pdf", "보고서 (2).pdf", "보고서.pdf"]
        );
        assert_eq!(kept(&found[0]), ["보고서.pdf"]);
        assert_eq!(found[0].files[2].marker, None);
        assert!(!found[0].needs_review);
    }

    #[test]
    fn different_extensions_folders_or_bases_are_not_grouped() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "보고서.pdf", 11, 1);
        write(temp.path(), "보고서.docx", 11, 2);
        write(temp.path(), "2024.pdf", 11, 1);
        write(temp.path(), "2025.pdf", 11, 2);
        write(temp.path(), "x_v1.txt", 11, 1);
        write(temp.path(), "sub/x_v2.txt", 11, 2);
        write(temp.path(), "y_v1.txt", 11, 1);
        write(temp.path(), "z_v2.txt", 11, 2);

        assert_eq!(groups(temp.path(), &settings()), []);
    }

    #[test]
    fn base_names_match_regardless_of_case_and_unicode_form() {
        let nfd = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}_v1.txt";
        let nfc = "\u{D55C}\u{AE00}_v2.txt";
        let file = |name: &str, day| FileEntry {
            path: Path::new("/d").join(name),
            name: name.nfc().collect(),
            size: 1,
            modified_ms: at(11, day),
            created_ms: None,
        };
        let files = [
            file(nfd, 1),
            file(nfc, 2),
            file("Draft_v1.txt", 1),
            file("draft_V2.txt", 2),
        ];

        let found = find(&files, &settings());

        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|g| g.files.len() == 2));
    }

    #[test]
    fn a_name_order_that_contradicts_the_times_needs_review() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "계약서_v1.pdf", 11, 15);
        write(temp.path(), "계약서_v2.pdf", 11, 10);

        let found = groups(temp.path(), &settings());

        let group = &found[0];
        assert!(group.needs_review);
        assert!(!group.included);
        // 순서는 이름을 따른다.
        assert_eq!(names(group), ["계약서_v1.pdf", "계약서_v2.pdf"]);
        assert_eq!(kept(group), ["계약서_v2.pdf"]);
    }

    #[test]
    fn dotted_and_multi_digit_numbers_compare_numerically() {
        let temp = TempDir::new().unwrap();
        // 시각이 모두 같아 이름만으로 순서를 정한다.
        for name in ["app_v1.10.zip", "app_v1.9.zip", "app_v2.zip", "app_v10.zip"] {
            write(temp.path(), name, 11, 1);
        }
        let found = groups(temp.path(), &settings());
        assert_eq!(
            names(&found[0]),
            ["app_v1.9.zip", "app_v1.10.zip", "app_v2.zip", "app_v10.zip"]
        );
        assert!(!found[0].needs_review);
    }

    #[test]
    fn unordered_markers_fall_back_to_time_and_keep_their_place_among_numbered_ones() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "기획_v1.txt", 11, 1);
        write(temp.path(), "기획 - 복사본.txt", 11, 5);
        write(temp.path(), "기획_v2.txt", 11, 9);
        write(temp.path(), "기획.txt", 11, 3);

        let found = groups(temp.path(), &settings());

        assert_eq!(
            names(&found[0]),
            [
                "기획_v1.txt",
                "기획.txt",
                "기획 - 복사본.txt",
                "기획_v2.txt"
            ]
        );
        assert!(!found[0].needs_review);
    }

    #[test]
    fn a_copy_of_an_older_version_does_not_displace_the_latest() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "견적서_v2.xlsx", 11, 1);
        write(temp.path(), "견적서_v3.xlsx", 11, 10);
        // v2를 나중에 다시 내려받았다.
        write(temp.path(), "견적서_v2 (1).xlsx", 11, 25);

        let found = groups(temp.path(), &settings());

        let group = &found[0];
        assert_eq!(
            names(group),
            ["견적서_v2.xlsx", "견적서_v2 (1).xlsx", "견적서_v3.xlsx"]
        );
        assert_eq!(kept(group), ["견적서_v3.xlsx"]);
        // 이름과 시각이 어긋나므로 사람이 확인한다.
        assert!(group.needs_review && !group.included);
    }

    #[test]
    fn files_with_the_same_time_and_no_name_order_need_review() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "논문_최종.hwp", 11, 5);
        write(temp.path(), "논문_진짜최종.hwp", 11, 5);
        let mut with_status = settings();
        with_status.markers.status_suffix = vec!["_최종".into(), "_진짜최종".into()];

        let found = groups(temp.path(), &with_status);

        assert!(found[0].needs_review && !found[0].included);
    }

    #[test]
    fn trailing_zeros_do_not_make_a_different_version() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 9);
        write(temp.path(), "a_v1.0.txt", 11, 1);
        write(temp.path(), "a_v2.txt", 11, 20);

        let found = groups(temp.path(), &settings());

        // v1과 v1.0은 같은 버전이라 시각 순으로 놓이고, 어긋남으로 보지 않는다.
        assert_eq!(names(&found[0]), ["a_v1.0.txt", "a_v1.txt", "a_v2.txt"]);
        assert!(!found[0].needs_review);
    }

    #[test]
    fn a_name_that_differs_only_by_trailing_space_is_not_a_version() {
        let file = |name: &str, day| FileEntry {
            path: Path::new("/d").join(name),
            name: name.into(),
            size: 1,
            modified_ms: at(11, day),
            created_ms: None,
        };
        assert_eq!(
            find(&[file("a .txt", 1), file("a.txt", 2)], &settings()),
            []
        );
    }

    #[test]
    fn previous_versions_can_be_kept_too() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 1);
        write(temp.path(), "a_v2.txt", 11, 2);
        write(temp.path(), "a_v3.txt", 11, 3);
        let mut keep_one_more = settings();
        keep_one_more.keep_previous = 1;

        let found = groups(temp.path(), &keep_one_more);
        assert_eq!(kept(&found[0]), ["a_v2.txt", "a_v3.txt"]);

        // 전부 남게 되면 그룹이 아니다.
        keep_one_more.keep_previous = 2;
        assert_eq!(groups(temp.path(), &keep_one_more), []);
    }

    #[test]
    fn date_suffixes_are_versions_only_when_enabled() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "회의록_20261201.md", 12, 1);
        write(temp.path(), "회의록_20261202.md", 12, 2);

        assert_eq!(groups(temp.path(), &settings()), []);

        let mut with_dates = settings();
        with_dates.markers.date_suffix = true;
        let found = groups(temp.path(), &with_dates);
        assert_eq!(kept(&found[0]), ["회의록_20261202.md"]);
    }

    #[test]
    fn custom_patterns_group_files_and_order_them_by_their_number() {
        let temp = TempDir::new().unwrap();
        // 번호가 큰 쪽이 최신본이다. 시각도 같은 순서다.
        write(temp.path(), "도면_r2.dwg", 11, 1);
        write(temp.path(), "도면_R10.dwg", 11, 2);
        // 숫자가 없는 표기는 시각으로 정한다.
        write(temp.path(), "메모.txt", 11, 1);
        write(temp.path(), "메모_draft.txt", 11, 5);
        // 패턴이 없으면 묶이지 않던 이름들이다.
        assert_eq!(groups(temp.path(), &settings()), []);

        let mut custom = settings();
        custom.markers.custom = vec![r"_r(\d+)".into(), "_draft".into()];
        let found = groups(temp.path(), &custom);

        assert_eq!(found.len(), 2);
        assert_eq!(kept(&found[0]), ["도면_R10.dwg"]);
        assert!(!found[0].needs_review);
        assert_eq!(kept(&found[1]), ["메모_draft.txt"]);
    }

    #[test]
    fn status_suffixes_group_files_and_time_decides_the_latest() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "논문.hwp", 11, 1);
        write(temp.path(), "논문_최종.hwp", 11, 5);
        write(temp.path(), "논문_진짜최종.hwp", 11, 9);
        let mut with_status = settings();
        with_status.markers.status_suffix = vec!["_최종".into(), "_진짜최종".into()];

        let found = groups(temp.path(), &with_status);

        assert_eq!(
            names(&found[0]),
            ["논문.hwp", "논문_최종.hwp", "논문_진짜최종.hwp"]
        );
        assert_eq!(kept(&found[0]), ["논문_진짜최종.hwp"]);
        assert_eq!(groups(temp.path(), &settings()), []);
    }

    #[test]
    fn stripped_names_are_offered_only_when_the_option_is_on() {
        let temp = TempDir::new().unwrap();
        write(temp.path(), "a_v1.txt", 11, 1);
        write(temp.path(), "a_v2.txt", 11, 2);

        let found = groups(temp.path(), &settings());
        assert_eq!(found[0].rename(), None);

        let mut strip = settings();
        strip.strip_marker_from_latest = true;
        let found = groups(temp.path(), &strip);
        let (file, new_name) = found[0].rename().unwrap();
        assert_eq!((file.entry.name.as_str(), new_name), ("a_v2.txt", "a.txt"));
    }

    #[test]
    fn two_unmarked_names_are_never_treated_as_versions() {
        let file = |name: &str, day| FileEntry {
            path: Path::new("/d").join(name),
            name: name.into(),
            size: 1,
            modified_ms: at(11, day),
            created_ms: None,
        };
        let files = [
            file("Readme.md", 1),
            file("README.md", 2),
            file("readme (1).md", 3),
        ];
        assert_eq!(find(&files, &settings()), []);
    }
}
