//! 프리셋의 기본값, 정리(normalize), 검증. (PRD-0002 4.2)

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::error::CoreError;
use crate::lang::{Language, Variable};
use crate::model::*;

pub const BUILT_IN_DOWNLOADS: &str = "builtin:downloads";
pub const BUILT_IN_VERSIONS: &str = "builtin:versions";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InvalidReason {
    Empty,
    /// 절대 경로는 쓸 수 없다.
    Absolute,
    /// `.`이나 `..`으로 대상 디렉터리를 벗어난다.
    EscapesDirectory,
    ForbiddenCharacter,
    /// Windows 예약 이름 (CON, NUL 등).
    ReservedName,
    UnknownVariable,
    UnknownCategory,
    DuplicateName,
    NoConditions,
    InvalidRange,
    /// 정규식으로 읽을 수 없거나 너무 길다.
    InvalidPattern,
    /// 빈 글자와도 맞는 정규식. 버전 표기로는 쓸 수 없다.
    MatchesEmpty,
}

pub fn is_built_in(id: &str) -> bool {
    id == BUILT_IN_DOWNLOADS || id == BUILT_IN_VERSIONS
}

/// 기본 제공 프리셋. 수정할 수 없고 복제해서 쓴다. (FR-0002-25)
/// 이름과 폴더 이름은 언어를 따른다. (FR-0008-07)
pub fn built_ins(language: Language) -> Vec<Preset> {
    let (downloads, versions) = match language {
        Language::En => (
            (
                "Downloads cleanup",
                "Sends duplicate files to the trash and sorts the rest into folders by type.",
            ),
            (
                "Document versions",
                "Keeps only the latest of several versions of the same file and moves the rest to an archive folder.",
            ),
        ),
        Language::Ko => (
            (
                "다운로드 정리",
                "중복 파일을 휴지통으로 보내고, 남은 파일을 종류별 폴더로 나눕니다.",
            ),
            (
                "문서 버전 정리",
                "같은 파일의 여러 버전 중 최신본만 남기고 나머지를 보관 폴더로 옮깁니다.",
            ),
        ),
    };
    let categories = default_categories(language);
    let rules = categories
        .iter()
        .enumerate()
        .map(|(index, category)| ClassifyRule {
            id: format!("builtin-rule-{index}"),
            conditions: vec![Condition::Category {
                name: category.name.clone(),
            }],
            target: category.name.clone(),
        })
        .collect();
    vec![
        Preset {
            id: BUILT_IN_DOWNLOADS.into(),
            name: downloads.0.into(),
            description: downloads.1.into(),
            built_in: true,
            dedupe: Some(default_dedupe()),
            versions: None,
            classify: Some(ClassifySettings {
                rules,
                ..default_classify(language)
            }),
        },
        Preset {
            id: BUILT_IN_VERSIONS.into(),
            name: versions.0.into(),
            description: versions.1.into(),
            built_in: true,
            dedupe: None,
            versions: Some(default_versions(language)),
            classify: None,
        },
    ]
}

pub fn default_dedupe() -> DedupeSettings {
    DedupeSettings {
        keep: DedupeKeep::Oldest,
        min_size_bytes: 0,
        removal: Removal::Trash,
    }
}

pub fn default_versions(language: Language) -> VersionSettings {
    VersionSettings {
        markers: VersionMarkers {
            copy_number: true,
            version_suffix: true,
            copy_label: true,
            date_suffix: false,
            status_suffix: Vec::new(),
            custom: Vec::new(),
        },
        keep_previous: 0,
        archive_folder: match language {
            Language::En => "_Old versions",
            Language::Ko => "_이전 버전",
        }
        .into(),
        removal: VersionRemoval::Archive,
        strip_marker_from_latest: false,
    }
}

/// 규칙이 없는 분류 설정. 규칙은 사용자가 추가한다.
pub fn default_classify(language: Language) -> ClassifySettings {
    ClassifySettings {
        rules: Vec::new(),
        categories: default_categories(language),
        unmatched: Unmatched::Leave,
        on_conflict: OnConflict::Rename,
        date_source: DateSource::Modified,
        skip_recent_minutes: 0,
    }
}

/// 기본 범주와 확장자 매핑. (FR-0005-05)
pub fn default_categories(language: Language) -> Vec<Category> {
    let names = match language {
        Language::En => [
            "Documents",
            "Images",
            "Videos",
            "Audio",
            "Archives",
            "Installers",
        ],
        Language::Ko => [
            "문서",
            "이미지",
            "동영상",
            "오디오",
            "압축 파일",
            "설치 파일",
        ],
    };
    let table: [(&str, &str); 6] = [
        (
            names[0],
            "pdf doc docx xls xlsx ppt pptx hwp hwpx txt md rtf csv odt ods odp pages numbers key epub",
        ),
        (
            names[1],
            "jpg jpeg png gif bmp webp svg heic heif tif tiff ico raw psd ai",
        ),
        (names[2], "mp4 mov avi mkv wmv flv webm m4v"),
        (names[3], "mp3 wav flac aac m4a ogg wma"),
        (names[4], "zip rar 7z tar gz bz2 xz tgz alz egg"),
        (names[5], "dmg pkg exe msi deb rpm apk appimage"),
    ];
    table
        .iter()
        .map(|(name, extensions)| Category {
            name: (*name).into(),
            extensions: extensions.split(' ').map(String::from).collect(),
        })
        .collect()
}

/// 저장 전에 입력을 정리한다: 공백 제거, 확장자 소문자화, 규칙 ID 부여.
pub fn normalize(preset: &mut Preset) {
    preset.name = preset.name.trim().to_string();
    preset.description = preset.description.trim().to_string();
    if let Some(dedupe) = &mut preset.dedupe
        && let Removal::Archive { folder } = &mut dedupe.removal
    {
        *folder = clean_folder(folder);
    }
    if let Some(versions) = &mut preset.versions {
        versions.archive_folder = clean_folder(&versions.archive_folder);
        versions.markers.status_suffix = clean_list(&versions.markers.status_suffix, false);
        // 이름은 끝의 공백을 떼고 보므로 끝이 공백인 정규식은 맞을 일이 없다. 끝만 다듬고
        // 빈 줄은 버린다. 앞의 공백은 ` copy`처럼 뜻이 있다.
        for pattern in &mut versions.markers.custom {
            pattern.truncate(pattern.trim_end().len());
        }
        versions
            .markers
            .custom
            .retain(|pattern| !pattern.is_empty());
    }
    if let Some(classify) = &mut preset.classify {
        for category in &mut classify.categories {
            category.name = category.name.trim().to_string();
            category.extensions = clean_extensions(&category.extensions);
        }
        if let Unmatched::Move { folder } = &mut classify.unmatched {
            *folder = clean_folder(folder);
        }
        for rule in &mut classify.rules {
            if rule.id.is_empty() {
                rule.id = Uuid::new_v4().to_string();
            }
            rule.target = clean_folder(&rule.target);
            for condition in &mut rule.conditions {
                match condition {
                    Condition::Extension { any_of } => *any_of = clean_extensions(any_of),
                    // 정규식은 앞뒤 공백도 뜻이 있으므로 다듬지 않는다.
                    Condition::Name {
                        mode: NameMatch::Regex,
                        ..
                    } => {}
                    Condition::Name { text, .. } => *text = text.trim().to_string(),
                    Condition::Category { name } => *name = name.trim().to_string(),
                    Condition::ModifiedBefore { .. } | Condition::Size { .. } => {}
                }
            }
        }
    }
}

/// 이름 조건의 정규식이 이보다 길면 받지 않는다.
const MAX_PATTERN_CHARS: usize = 200;

/// 이름 조건의 정규식을 읽는다. 읽을 수 없거나 너무 길거나 복잡하면 `None`.
///
/// 대소문자를 가리지 않고 이름의 일부에만 맞아도 된다. 전체에 맞추려면 `^`과 `$`를 쓴다.
/// 이 정규식 엔진은 역참조와 전후방 탐색이 없어서 입력 길이에 비례하는 시간 안에 끝난다.
/// 파일 이름은 합친 형태(NFC)로 읽으므로 패턴도 그렇게 바꿔서 읽는다.
pub fn name_pattern(text: &str) -> Option<regex::Regex> {
    let text: String = text.nfc().collect();
    compile(&text, &text)
}

/// 버전 표기로 쓸 정규식을 읽는다. 이름의 끝에만 맞도록 읽는다. (FR-0003-07)
///
/// 빈 글자와 맞는 정규식은 받지 않는다. 모든 이름의 끝에 맞아서 표기를 가려내지 못한다.
pub fn marker_pattern(text: &str) -> Result<regex::Regex, InvalidReason> {
    let text: String = text.nfc().collect();
    // 감싸기 전의 정규식부터 읽을 수 있어야 한다. `a)|(b`는 감싸면 읽히지만 뜻이 달라진다.
    let pattern = compile(&text, &text)
        .and_then(|_| compile(&text, &format!("(?:{text})$")))
        .ok_or(InvalidReason::InvalidPattern)?;
    if pattern.is_match("") {
        return Err(InvalidReason::MatchesEmpty);
    }
    Ok(pattern)
}

/// `written`은 사용자가 쓴 정규식이고 `full`은 실제로 읽을 정규식이다.
fn compile(written: &str, full: &str) -> Option<regex::Regex> {
    if written.chars().count() > MAX_PATTERN_CHARS {
        return None;
    }
    let text = full;
    // 크기 한도는 크레이트의 기본값과 같다. `\w{30}` 같은 평범한 패턴도 유니코드 표 때문에
    // 몇 MB가 된다. 길이를 200자로 묶어 두었으므로 읽는 시간이 끝없이 늘지는 않는다.
    regex::RegexBuilder::new(text)
        .case_insensitive(true)
        .size_limit(10 << 20)
        .build()
        .ok()
}

/// 프리셋이 저장 가능한지 검사한다. 처음 발견한 문제를 돌려준다.
pub fn validate(preset: &Preset) -> Result<(), CoreError> {
    if preset.name.trim().is_empty() {
        return invalid("name", InvalidReason::Empty);
    }
    if let Some(dedupe) = &preset.dedupe
        && let Removal::Archive { folder } = &dedupe.removal
    {
        check_folder("dedupe.removal.folder", folder, false)?;
    }
    if let Some(versions) = &preset.versions {
        check_folder("versions.archiveFolder", &versions.archive_folder, false)?;
        for (index, pattern) in versions.markers.custom.iter().enumerate() {
            let field = format!("versions.markers.custom[{index}]");
            if pattern.trim().is_empty() {
                return invalid(&field, InvalidReason::Empty);
            }
            if let Err(reason) = marker_pattern(pattern) {
                return invalid(&field, reason);
            }
        }
    }
    if let Some(classify) = &preset.classify {
        validate_classify(classify)?;
    }
    Ok(())
}

fn validate_classify(classify: &ClassifySettings) -> Result<(), CoreError> {
    for (index, category) in classify.categories.iter().enumerate() {
        let field = format!("classify.categories[{index}].name");
        // 범주 이름은 `{범주}` 변수로 폴더 이름이 되므로 폴더 이름 규칙을 따른다.
        check_folder(&field, &category.name, false)?;
        if category.name.contains(['/', '\\']) {
            return invalid(&field, InvalidReason::ForbiddenCharacter);
        }
        let duplicated = classify.categories[..index]
            .iter()
            .any(|other| other.name == category.name);
        if duplicated {
            return invalid(&field, InvalidReason::DuplicateName);
        }
    }
    if let Unmatched::Move { folder } = &classify.unmatched {
        check_folder("classify.unmatched.folder", folder, false)?;
    }
    for (index, rule) in classify.rules.iter().enumerate() {
        let field = format!("classify.rules[{index}]");
        if rule.conditions.is_empty() {
            return invalid(&format!("{field}.conditions"), InvalidReason::NoConditions);
        }
        for condition in &rule.conditions {
            let field = format!("{field}.conditions");
            match condition {
                Condition::Category { name } => {
                    if !classify.categories.iter().any(|c| &c.name == name) {
                        return invalid(&field, InvalidReason::UnknownCategory);
                    }
                }
                Condition::Extension { any_of } if any_of.is_empty() => {
                    return invalid(&field, InvalidReason::Empty);
                }
                // 공백뿐인 정규식도 다른 방식과 같이 빈 것으로 본다.
                Condition::Name { text, .. } if text.trim().is_empty() => {
                    return invalid(&field, InvalidReason::Empty);
                }
                Condition::Name {
                    mode: NameMatch::Regex,
                    text,
                } if name_pattern(text).is_none() => {
                    return invalid(&field, InvalidReason::InvalidPattern);
                }
                Condition::Size {
                    min_bytes,
                    max_bytes,
                } => match (min_bytes, max_bytes) {
                    (None, None) => return invalid(&field, InvalidReason::Empty),
                    (Some(min), Some(max)) if min > max => {
                        return invalid(&field, InvalidReason::InvalidRange);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        check_folder(&format!("{field}.target"), &rule.target, true)?;
    }
    Ok(())
}

/// 대상 디렉터리 기준 상대 폴더 경로인지 검사한다. (FR-0005-10, NFR-0005-03)
pub fn check_relative_folder(text: &str, allow_variables: bool) -> Result<(), InvalidReason> {
    if text.trim().is_empty() {
        return Err(InvalidReason::Empty);
    }
    let bytes = text.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic();
    if text.starts_with(['/', '\\']) || has_drive {
        return Err(InvalidReason::Absolute);
    }
    let literal = strip_variables(text, allow_variables)?;
    for component in literal.split(['/', '\\']) {
        if component.is_empty() {
            return Err(InvalidReason::Empty);
        }
        if component == "." || component == ".." {
            return Err(InvalidReason::EscapesDirectory);
        }
        let forbidden = |c: char| c.is_control() || "<>:\"|?*".contains(c);
        if component.contains(forbidden) || component.ends_with([' ', '.']) {
            return Err(InvalidReason::ForbiddenCharacter);
        }
        if is_reserved_name(component) {
            return Err(InvalidReason::ReservedName);
        }
    }
    Ok(())
}

/// 변수 자리를 일반 글자로 바꾼 문자열을 돌려준다. 알 수 없는 변수나 짝이 안 맞는 중괄호는 오류다.
fn strip_variables(text: &str, allow_variables: bool) -> Result<String, InvalidReason> {
    let mut literal = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let before = &rest[..open];
        let after = &rest[open + 1..];
        let close = after.find('}').ok_or(InvalidReason::UnknownVariable)?;
        let name = &after[..close];
        if !allow_variables || before.contains('}') || Variable::parse(name).is_none() {
            return Err(InvalidReason::UnknownVariable);
        }
        literal.push_str(before);
        literal.push('x');
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return Err(InvalidReason::UnknownVariable);
    }
    literal.push_str(rest);
    Ok(literal)
}

fn is_reserved_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or("").to_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n != "0" && n.chars().all(|c| c.is_ascii_digit()))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

fn check_folder(field: &str, text: &str, allow_variables: bool) -> Result<(), CoreError> {
    check_relative_folder(text, allow_variables).or_else(|reason| invalid(field, reason))
}

fn invalid(field: &str, reason: InvalidReason) -> Result<(), CoreError> {
    Err(CoreError::InvalidPreset {
        field: field.to_string(),
        reason,
    })
}

fn clean_folder(text: &str) -> String {
    text.trim().trim_end_matches(['/', '\\']).to_string()
}

fn clean_extensions(items: &[String]) -> Vec<String> {
    clean_list(
        &items
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .collect::<Vec<_>>(),
        true,
    )
}

/// 공백과 빈 항목을 없애고, `dedupe`면 중복도 없앤다. 순서는 유지한다.
fn clean_list(items: &[String], dedupe: bool) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for item in items {
        let item = item.trim();
        if item.is_empty() || (dedupe && result.iter().any(|r| r == item)) {
            continue;
        }
        result.push(item.to_string());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(text: &str, vars: bool) -> Option<InvalidReason> {
        check_relative_folder(text, vars).err()
    }

    #[test]
    fn accepts_plain_and_nested_relative_folders() {
        for text in ["문서", "사진/2026", "_이전 버전", "a\\b"] {
            assert_eq!(reason(text, false), None, "{text}");
        }
    }

    #[test]
    fn rejects_paths_that_leave_the_directory() {
        assert_eq!(
            reason("../밖", false),
            Some(InvalidReason::EscapesDirectory)
        );
        assert_eq!(
            reason("a/../b", false),
            Some(InvalidReason::EscapesDirectory)
        );
        assert_eq!(reason("./a", false), Some(InvalidReason::EscapesDirectory));
        assert_eq!(reason("/abs", false), Some(InvalidReason::Absolute));
        assert_eq!(reason("\\abs", false), Some(InvalidReason::Absolute));
        assert_eq!(reason("C:\\abs", false), Some(InvalidReason::Absolute));
        assert_eq!(reason("C:abs", false), Some(InvalidReason::Absolute));
    }

    #[test]
    fn rejects_names_the_os_does_not_allow() {
        assert_eq!(
            reason("a<b", false),
            Some(InvalidReason::ForbiddenCharacter)
        );
        assert_eq!(
            reason("what?", false),
            Some(InvalidReason::ForbiddenCharacter)
        );
        assert_eq!(
            reason("끝점.", false),
            Some(InvalidReason::ForbiddenCharacter)
        );
        assert_eq!(reason("a//b", false), Some(InvalidReason::Empty));
        assert_eq!(reason("  ", false), Some(InvalidReason::Empty));
        for name in ["CON", "nul", "com1", "LPT9.txt", "docs/aux"] {
            assert_eq!(
                reason(name, false),
                Some(InvalidReason::ReservedName),
                "{name}"
            );
        }
        assert_eq!(reason("COM0", false), None);
        assert_eq!(reason("console", false), None);
    }

    #[test]
    fn variables_are_allowed_only_where_enabled_and_only_known_ones() {
        assert_eq!(reason("사진/{연도}/{월}", true), None);
        assert_eq!(reason("{범주}-{확장자}", true), None);
        assert_eq!(
            reason("{연도}", false),
            Some(InvalidReason::UnknownVariable)
        );
        // 두 언어의 표기를 모두 받는다. 섞어 써도 된다. (FR-0008-09)
        assert_eq!(reason("Photos/{year}/{month}/{day}", true), None);
        assert_eq!(reason("{category}-{ext}", true), None);
        assert_eq!(reason("{year}/{월}", true), None);
        assert_eq!(
            reason("{year}", false),
            Some(InvalidReason::UnknownVariable)
        );
        assert_eq!(reason("{Year}", true), Some(InvalidReason::UnknownVariable));
        assert_eq!(reason("{yyyy}", true), Some(InvalidReason::UnknownVariable));
        assert_eq!(reason("{연도", true), Some(InvalidReason::UnknownVariable));
        assert_eq!(reason("연도}", true), Some(InvalidReason::UnknownVariable));
    }

    #[test]
    fn built_in_presets_are_valid() {
        for language in [Language::En, Language::Ko] {
            for preset in built_ins(language) {
                assert!(preset.built_in);
                assert!(is_built_in(&preset.id));
                assert_eq!(validate(&preset), Ok(()), "{}", preset.name);
            }
        }
    }

    /// 기본 제공 프리셋은 언어마다 이름만 다르고 하는 일은 같다. (FR-0008-07)
    #[test]
    fn built_in_presets_differ_between_languages_only_in_names() {
        let english = built_ins(Language::En);
        let korean = built_ins(Language::Ko);
        assert_eq!(english.len(), korean.len());
        let has_korean = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));

        for (en, ko) in english.iter().zip(&korean) {
            assert_eq!(en.id, ko.id);
            assert!(
                !has_korean(&serde_json::to_string(en).unwrap()),
                "{}",
                en.name
            );
            assert!(has_korean(&ko.name));
            assert_eq!(en.dedupe, ko.dedupe);
            assert_eq!(
                en.versions.as_ref().map(|v| (&v.markers, &v.removal)),
                ko.versions.as_ref().map(|v| (&v.markers, &v.removal))
            );
            let extensions = |preset: &Preset| {
                preset.classify.as_ref().map(|classify| {
                    classify
                        .categories
                        .iter()
                        .map(|category| category.extensions.clone())
                        .collect::<Vec<_>>()
                })
            };
            assert_eq!(extensions(en), extensions(ko));
        }
        assert_eq!(
            default_versions(Language::En).archive_folder,
            "_Old versions"
        );
        let names: Vec<_> = default_categories(Language::En)
            .into_iter()
            .map(|category| category.name)
            .collect();
        assert_eq!(
            names,
            [
                "Documents",
                "Images",
                "Videos",
                "Audio",
                "Archives",
                "Installers"
            ]
        );
    }

    #[test]
    fn normalize_cleans_extensions_and_assigns_rule_ids() {
        let mut preset = built_ins(crate::Language::Ko).remove(0);
        let classify = preset.classify.as_mut().unwrap();
        classify.rules = vec![ClassifyRule {
            id: String::new(),
            conditions: vec![Condition::Extension {
                any_of: vec![".PDF".into(), " pdf ".into(), "".into(), "Docx".into()],
            }],
            target: " 문서/ ".into(),
        }];
        preset.name = "  이름  ".into();

        normalize(&mut preset);

        let rule = &preset.classify.as_ref().unwrap().rules[0];
        assert_eq!(preset.name, "이름");
        assert!(!rule.id.is_empty());
        assert_eq!(rule.target, "문서");
        assert_eq!(
            rule.conditions[0],
            Condition::Extension {
                any_of: vec!["pdf".into(), "docx".into()]
            }
        );
    }

    fn with_rule(conditions: Vec<Condition>, target: &str) -> Preset {
        let mut preset = built_ins(crate::Language::Ko).remove(0);
        preset.classify.as_mut().unwrap().rules = vec![ClassifyRule {
            id: "r".into(),
            conditions,
            target: target.into(),
        }];
        preset
    }

    fn invalid_reason(preset: &Preset) -> Option<(String, InvalidReason)> {
        match validate(preset) {
            Err(CoreError::InvalidPreset { field, reason }) => Some((field, reason)),
            Ok(()) => None,
            Err(other) => panic!("unexpected error {other:?}"),
        }
    }

    #[test]
    fn validate_reports_the_offending_field() {
        let category = |name: &str| Condition::Category { name: name.into() };

        let mut unnamed = built_ins(crate::Language::Ko).remove(0);
        unnamed.name = " ".into();
        assert_eq!(
            invalid_reason(&unnamed),
            Some(("name".into(), InvalidReason::Empty))
        );

        assert_eq!(
            invalid_reason(&with_rule(vec![category("문서")], "../밖")),
            Some((
                "classify.rules[0].target".into(),
                InvalidReason::EscapesDirectory
            ))
        );
        assert_eq!(
            invalid_reason(&with_rule(vec![category("없는 범주")], "x")),
            Some((
                "classify.rules[0].conditions".into(),
                InvalidReason::UnknownCategory
            ))
        );
        assert_eq!(
            invalid_reason(&with_rule(vec![], "x")),
            Some((
                "classify.rules[0].conditions".into(),
                InvalidReason::NoConditions
            ))
        );
        let size = Condition::Size {
            min_bytes: Some(10),
            max_bytes: Some(1),
        };
        assert_eq!(
            invalid_reason(&with_rule(vec![size], "x")),
            Some((
                "classify.rules[0].conditions".into(),
                InvalidReason::InvalidRange
            ))
        );

        let regex = |text: &str| Condition::Name {
            mode: NameMatch::Regex,
            text: text.into(),
        };
        for broken in ["a(", r"(\w)\1", "(?<=a)b"] {
            assert_eq!(
                invalid_reason(&with_rule(vec![regex(broken)], "x")),
                Some((
                    "classify.rules[0].conditions".into(),
                    InvalidReason::InvalidPattern
                )),
                "{broken}"
            );
        }
        assert_eq!(
            invalid_reason(&with_rule(vec![regex(&"a".repeat(201))], "x")),
            Some((
                "classify.rules[0].conditions".into(),
                InvalidReason::InvalidPattern
            ))
        );
        let custom = |patterns: &[&str]| {
            let mut preset = built_ins(crate::Language::Ko).remove(1);
            preset.versions.as_mut().unwrap().markers.custom =
                patterns.iter().map(|p| p.to_string()).collect();
            preset
        };
        assert_eq!(invalid_reason(&custom(&[r"_r(\d+)", " draft"])), None);
        assert_eq!(
            invalid_reason(&custom(&["_ok", "_r("])),
            Some((
                "versions.markers.custom[1]".into(),
                InvalidReason::InvalidPattern
            ))
        );
        // `(?:a|b` 같은 꼴로 감싸는 괄호를 깨는 정규식도 읽지 못하는 것으로 본다.
        assert_eq!(
            invalid_reason(&custom(&["a)|(b"])),
            Some((
                "versions.markers.custom[0]".into(),
                InvalidReason::InvalidPattern
            ))
        );
        for empty in ["x*", "(_v)?", "^"] {
            assert_eq!(
                invalid_reason(&custom(&[empty])),
                Some((
                    "versions.markers.custom[0]".into(),
                    InvalidReason::MatchesEmpty
                )),
                "{empty}"
            );
        }
        // 빈 줄은 저장할 때 버린다.
        let mut blank = custom(&["", "  ", " draft \r"]);
        normalize(&mut blank);
        assert_eq!(blank.versions.unwrap().markers.custom, vec![" draft"]);

        // 평범한 패턴은 유니코드 표 때문에 커도 받는다.
        for fine in [r"^\w{24}$", r"^\w{1,30}_final$", r"\p{L}{30}"] {
            assert_eq!(
                invalid_reason(&with_rule(vec![regex(fine)], "x")),
                None,
                "{fine}"
            );
        }
        assert_eq!(
            invalid_reason(&with_rule(vec![regex("   ")], "x")),
            Some(("classify.rules[0].conditions".into(), InvalidReason::Empty))
        );
        // 자모로 풀어 쓴 패턴도 합친 이름과 맞는다.
        let decomposed: String = "^영수증".nfd().collect();
        assert!(name_pattern(&decomposed).unwrap().is_match("영수증-3"));
        // 정규식은 앞뒤 공백도 뜻이 있으므로 다듬지 않는다.
        let mut spaced = with_rule(vec![regex(r"^\d+ $")], "x");
        normalize(&mut spaced);
        assert_eq!(invalid_reason(&spaced), None);
        assert_eq!(
            spaced.classify.unwrap().rules[0].conditions[0],
            regex(r"^\d+ $")
        );

        let mut versions = built_ins(crate::Language::Ko).remove(1);
        versions.versions.as_mut().unwrap().archive_folder = "/tmp/old".into();
        assert_eq!(
            invalid_reason(&versions),
            Some(("versions.archiveFolder".into(), InvalidReason::Absolute))
        );
    }

    #[test]
    fn validate_rejects_duplicate_category_names() {
        let mut preset = built_ins(crate::Language::Ko).remove(0);
        let classify = preset.classify.as_mut().unwrap();
        let first = classify.categories[0].clone();
        classify.categories.push(first);
        assert_eq!(
            invalid_reason(&preset),
            Some((
                "classify.categories[6].name".into(),
                InvalidReason::DuplicateName
            ))
        );
    }

    #[test]
    fn preset_json_uses_the_documented_shape() {
        let preset = with_rule(
            vec![Condition::Name {
                mode: NameMatch::Contains,
                text: "invoice".into(),
            }],
            "청구서",
        );
        let json = serde_json::to_value(&preset).unwrap();
        assert_eq!(json["builtIn"], true);
        assert_eq!(json["dedupe"]["removal"]["kind"], "trash");
        assert_eq!(json["dedupe"]["minSizeBytes"], 0);
        assert_eq!(json["versions"], serde_json::Value::Null);
        let condition = &json["classify"]["rules"][0]["conditions"][0];
        assert_eq!(condition["kind"], "name");
        assert_eq!(condition["match"], "contains");
        assert_eq!(json["classify"]["onConflict"], "rename");

        let back: Preset = serde_json::from_value(json).unwrap();
        assert_eq!(back, preset);
    }
}
