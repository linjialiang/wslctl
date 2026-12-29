//! Language is applied at presentation boundaries. Machine identifiers, paths
//! and operational decisions are independent of the current display language.
use regex::Regex;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Chinese,
}

impl Language {
    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Chinese => "zh-CN",
        }
    }

    pub fn render(self, text: &str) -> String {
        match self {
            Self::Chinese => text.to_owned(),
            Self::English => english(text, 0),
        }
    }
}

// A CLI invocation has one immutable language, including its worker threads.
// The GUI instead passes its live language to render() from Slint bindings.
static CLI: OnceLock<Language> = OnceLock::new();
pub fn set_cli(lang: Language) {
    let _ = CLI.set(lang);
}
pub fn cli() -> Language {
    CLI.get().copied().unwrap_or_default()
}

struct Catalog {
    by_source: HashMap<String, String>,
    longest: usize,
    keys: HashMap<String, String>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let ids: HashMap<String, String> =
        serde_json::from_str(include_str!("../../../locales/zh-CN/messages.json"))
            .expect("Chinese messages");
    let translations: HashMap<String, String> =
        serde_json::from_str(include_str!("../../../locales/en/messages.json"))
            .expect("English messages");
    assert_eq!(ids.len(), translations.len());
    let by_source: HashMap<_, _> = ids
        .iter()
        .map(|(id, source)| (source.clone(), translations[id].clone()))
        .collect();
    let keys = ids
        .iter()
        .map(|(id, source)| (source.clone(), id.clone()))
        .collect();
    let longest = ids.values().map(String::len).max().unwrap();
    assert_eq!(ids.len(), by_source.len(), "duplicate message");
    Catalog {
        longest,
        by_source,
        keys,
    }
});

/// Legacy event labels remain part of the on-disk diagnostic format. Convert
/// them to locale-independent message IDs before deciding UI state.
pub fn id(label: &str) -> &'static str {
    CATALOG.keys.get(label).map_or("", String::as_str)
}
pub fn text(message: &'static str) -> &'static str {
    if cli() == Language::Chinese {
        return message;
    }
    CATALOG
        .by_source
        .get(message)
        .map_or(message, String::as_str)
}

// The progress model owns formatted descriptions and can outlive a language
// switch. Match complete templates, keeping opaque arguments (paths, IDs) intact.
struct Template {
    literal: String,
    pattern: Regex,
    fragments: Vec<String>,
    fields: Vec<String>,
}
static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^{}]*\}").unwrap());
static TEMPLATES: LazyLock<Vec<Template>> = LazyLock::new(|| {
    let mut messages: Vec<_> = CATALOG
        .by_source
        .iter()
        .filter(|(s, _)| FIELD.is_match(s))
        .collect();
    messages.sort_by_key(|(s, _)| (std::cmp::Reverse(s.len()), s.as_str()));
    messages
        .into_iter()
        .map(|(src, dst)| {
            let fields = |s: &str| {
                FIELD
                    .find_iter(s)
                    .map(|f| f.as_str().to_owned())
                    .collect::<Vec<_>>()
            };
            let names = fields(src);
            assert_eq!(names, fields(dst), "placeholder mismatch: {src}");
            let body = FIELD
                .split(src)
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join("(.*?)");
            Template {
                literal: FIELD.split(src).max_by_key(|s| s.len()).unwrap().to_owned(),
                pattern: Regex::new(&format!(r"(?s)\A{body}\z")).unwrap(),
                fragments: FIELD.split(dst).map(str::to_owned).collect(),
                fields: names,
            }
        })
        .collect()
});

fn english(text: &str, depth: usize) -> String {
    if text.is_ascii() || depth > 6 {
        return text.to_owned();
    }
    if let Some(value) = CATALOG.by_source.get(text) {
        return value.clone();
    }
    // An absolute Windows path may contain words that are also UI labels.
    if text.as_bytes().get(1..3) == Some(b":\\") || text.starts_with(r"\\") {
        return text.to_owned();
    }
    // Offline choices and retry prompts are appended as separate sentences.
    // Split before matching their templates so one field can't swallow the next.
    if let Some((first, next)) = text.split_once("。 ")
        && (text.starts_with(' ') || CATALOG.by_source.contains_key(&format!("{first}。")))
    {
        return format!(
            "{}{}",
            english(&format!("{first}。"), depth + 1),
            english(&format!(" {next}"), depth + 1)
        );
    }
    for template in TEMPLATES.iter() {
        if !text.contains(&template.literal) {
            continue;
        }
        let Some(args) = template.pattern.captures(text) else {
            continue;
        };
        let mut rendered = template.fragments[0].clone();
        for (index, field) in template.fields.iter().enumerate() {
            let value = &args[index + 1];
            if matches!(
                field.as_str(),
                "{name}"
                    | "{path}"
                    | "{location}"
                    | "{old}"
                    | "{dir}"
                    | "{root}"
                    | "{p}"
                    | "{id}"
                    | "{n}"
                    | "{names:?}"
                    | "{confirm:?}"
                    | "{root:?}"
            ) {
                rendered.push_str(value);
            } else {
                rendered.push_str(&english(value, depth + 1));
            }
            rendered.push_str(&template.fragments[index + 1]);
        }
        return rendered;
    }
    // Composite displays use the same separators in both languages.
    for (sep, join) in [
        ("\n", "\n"),
        ("  ·  ", "  ·  "),
        (" · ", " · "),
        ("    ", "    "),
        ("   ", "   "),
        ("  ", "  "),
        ("、", ", "),
    ] {
        if text.contains(sep) {
            return text
                .split(sep)
                .map(|s| english(s, depth + 1))
                .collect::<Vec<_>>()
                .join(join);
        }
    }
    // Avoid repeatedly hashing the entire input on unrecognized diagnostic text.
    let mut end = text.len().min(CATALOG.longest + 4);
    while !text.is_char_boundary(end) {
        end -= 1
    }
    for (pos, _) in text[..end].char_indices().rev().take_while(|(i, _)| *i > 0) {
        let (begin, rest) = text.split_at(pos);
        if let Some(label) = CATALOG.by_source.get(begin) {
            let tail = rest
                .strip_prefix('。')
                .map(|s| format!(". {}", english(s, depth + 1)))
                .unwrap_or_else(|| english(rest, depth + 1));
            return format!("{label}{tail}");
        }
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_keys_placeholders_and_formatted_messages_match() {
        let fields = |s: &str| {
            FIELD
                .find_iter(s)
                .map(|f| f.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        for (src, dst) in &CATALOG.by_source {
            assert!(!id(src).is_empty() && !dst.trim().is_empty(), "{src}");
            assert_eq!(fields(src), fields(dst), "{src}");
            assert_eq!(
                Language::English.render(&FIELD.replace_all(src, "42")),
                FIELD.replace_all(dst, "42"),
                "{src}"
            );
        }
    }

    #[test]
    fn combined_status_keeps_instance_names_verbatim() {
        let en = Language::English;
        assert_eq!(
            en.render("默认 · 已停止 · WSL 2 · 已关联 · 原盘保护"),
            "Default · Stopped · WSL 2 · Linked · Protected"
        );
        assert_eq!(
            en.render("校验通过   已完成\nSHA256  abc"),
            "Verified   已完成\nSHA256  abc"
        );
        let hint = en.render(
            "安装未完成，已停止本次尝试。 可使用内置版 1.39.0。 已登记的组件不可直接跳过。",
        );
        assert!(hint.contains("1.39.0") && hint.is_ascii(), "{hint}");
    }

    #[test]
    fn paired_resources_preserve_arguments_and_paths() {
        assert!(!TEMPLATES.is_empty());
        assert_eq!(
            Language::English.render("已下载 12.5 / 50.0 MiB    ·    25%"),
            "Downloaded 12.5 / 50.0 MiB    ·    25%"
        );
        assert_eq!(Language::Chinese.render("已完成"), "已完成");
        assert_eq!(
            Language::English.render(r"目标目录  D:\已完成\中文"),
            r"Target directory  D:\已完成\中文"
        );
        assert_eq!(
            Language::English.render("已停止 · WSL 2 · 外部"),
            "Stopped · WSL 2 · External"
        );
    }
}
