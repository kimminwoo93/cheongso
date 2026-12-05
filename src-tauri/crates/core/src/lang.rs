//! 언어 설정과, 코어가 만들어 내는 이름의 언어별 표기. (PRD-0008)
//!
//! 화면의 문구는 UI가 갖고 있다. 여기에는 디스크에 폴더 이름으로 남거나 프리셋에
//! 들어가는 이름만 둔다.

use serde::{Deserialize, Serialize};

/// 저장된 값이 없으면 영어다. (FR-0008-02)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    En,
    Ko,
}

/// 폴더 이름 변수. 순서는 [`VARIABLES_EN`], [`VARIABLES_KO`]에서 같다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variable {
    Year,
    Month,
    Day,
    Extension,
    Category,
}

const VARIABLE_ORDER: [Variable; 5] = [
    Variable::Year,
    Variable::Month,
    Variable::Day,
    Variable::Extension,
    Variable::Category,
];
const VARIABLES_EN: [&str; 5] = ["year", "month", "day", "ext", "category"];
const VARIABLES_KO: [&str; 5] = ["연도", "월", "일", "확장자", "범주"];

impl Variable {
    /// 두 언어의 표기를 언제나 모두 받는다. 저장된 프리셋은 언어를 바꿔도 그대로 읽힌다. (FR-0008-09)
    pub fn parse(name: &str) -> Option<Self> {
        VARIABLES_EN
            .iter()
            .zip(VARIABLE_ORDER)
            .chain(VARIABLES_KO.iter().zip(VARIABLE_ORDER))
            .find_map(|(known, variable)| (*known == name).then_some(variable))
    }
}

impl Language {
    /// 화면이 안내하고 넣어 주는 변수 표기.
    pub fn variables(self) -> [&'static str; 5] {
        match self {
            Self::En => VARIABLES_EN,
            Self::Ko => VARIABLES_KO,
        }
    }

    /// `{범주}`에 들어갈, 어느 범주에도 들지 않는 파일의 폴더 이름. (FR-0008-10)
    pub fn other_category(self) -> &'static str {
        match self {
            Self::En => "Other",
            Self::Ko => "기타",
        }
    }

    /// `{확장자}`에 들어갈, 확장자가 없는 파일의 폴더 이름. (FR-0008-10)
    pub fn no_extension(self) -> &'static str {
        match self {
            Self::En => "No extension",
            Self::Ko => "확장자 없음",
        }
    }
}

/// 폴더 이름 틀의 변수를 `value`가 주는 글자로 바꾼다. 모르는 변수와 짝이 안 맞는
/// 중괄호는 그대로 둔다(저장할 때 이미 걸러진다).
pub fn fill_variables(template: &str, mut value: impl FnMut(Variable) -> String) -> String {
    let mut filled = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let known = after
            .find('}')
            .and_then(|close| Variable::parse(&after[..close]).map(|variable| (close, variable)));
        match known {
            Some((close, variable)) => {
                filled.push_str(&rest[..open]);
                filled.push_str(&value(variable));
                rest = &after[close + 1..];
            }
            None => {
                filled.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    filled
}

/// 틀에 든 변수들.
pub fn variables_in(template: &str) -> Vec<Variable> {
    let mut found = Vec::new();
    fill_variables(template, |variable| {
        found.push(variable);
        String::new()
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_language_is_english() {
        assert_eq!(Language::default(), Language::En);
        assert_eq!(serde_json::to_string(&Language::Ko).unwrap(), "\"ko\"");
        assert_eq!(
            serde_json::from_str::<Language>("\"en\"").unwrap(),
            Language::En
        );
    }

    #[test]
    fn variables_are_read_in_both_languages() {
        for language in [Language::En, Language::Ko] {
            let parsed: Vec<_> = language
                .variables()
                .iter()
                .map(|name| Variable::parse(name))
                .collect();
            assert_eq!(parsed, VARIABLE_ORDER.map(Some));
        }
        assert_eq!(Variable::parse("Year"), None);
        assert_eq!(Variable::parse(""), None);
    }

    #[test]
    fn templates_mixing_both_spellings_are_filled() {
        let value = |variable| match variable {
            Variable::Year => "2026".to_string(),
            Variable::Month => "12".to_string(),
            Variable::Category => "문서".to_string(),
            _ => "x".to_string(),
        };
        assert_eq!(
            fill_variables("{category}/{연도}-{month}", value),
            "문서/2026-12"
        );
        assert_eq!(
            variables_in("사진/{year}/{월}"),
            [Variable::Year, Variable::Month]
        );
    }

    #[test]
    fn unknown_braces_are_left_as_they_are() {
        let value = |_| "v".to_string();
        assert_eq!(fill_variables("a{b}c{day}", value), "a{b}cv");
        assert_eq!(fill_variables("a{day", value), "a{day");
        assert_eq!(fill_variables("{{day}}", value), "{v}");
    }
}
