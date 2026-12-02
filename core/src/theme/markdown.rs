//! Server-side Markdown rendering for public pages

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

/// Above this size code is shown without highlighting
const MAX_HIGHLIGHT_BYTES: usize = 100_000;

static SANITIZER: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags(["input"])
        .add_tag_attributes("input", ["checked", "disabled"])
        .tag_attribute_values(HashMap::from([(
            "input",
            HashMap::from([("type", HashSet::from(["checkbox"]))]),
        )]))
        .set_tag_attribute_value("input", "disabled", "")
        .set_tag_attribute_value("img", "loading", "lazy")
        .add_tag_attributes("span", ["class"])
        .add_tag_attributes("code", ["class"])
        .add_tag_attributes("th", ["style"])
        .add_tag_attributes("td", ["style"])
        .filter_style_properties(HashSet::from(["text-align"]));
    builder
});

fn parse(source: &str) -> Parser<'_> {
    Parser::new_ext(
        source,
        Options::ENABLE_TABLES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_FOOTNOTES,
    )
}

/// Render Markdown to sanitized HTML with highlighted code blocks. A leading
/// H1 that repeats the title is dropped, since themes print the title.
pub fn render(source: &str, title: &str) -> String {
    let mut events = Vec::new();
    let mut code: Option<(String, String)> = None;

    for event in parse(source) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split([' ', ',']).next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((language, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, text)) = code.take() {
                    let body = highlight(&language, &text);
                    events.push(Event::Html(
                        format!("<pre><code>{body}</code></pre>\n").into(),
                    ));
                }
            }
            Event::Text(text) if code.is_some() => {
                code.as_mut().unwrap().1.push_str(&text);
            }
            other => events.push(other),
        }
    }

    let start = duplicate_title_len(&events, title);
    let mut output = String::new();
    html::push_html(&mut output, events.drain(start..));
    SANITIZER.clean(&output).to_string()
}

fn duplicate_title_len(events: &[Event], title: &str) -> usize {
    if !matches!(
        events.first(),
        Some(Event::Start(Tag::Heading {
            level: HeadingLevel::H1,
            ..
        }))
    ) {
        return 0;
    }
    let Some(end) = events
        .iter()
        .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))
    else {
        return 0;
    };
    let text: String = events[..end]
        .iter()
        .filter_map(|e| match e {
            Event::Text(t) | Event::Code(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect();
    if text.trim() == title.trim() { end + 1 } else { 0 }
}

fn highlight(language: &str, text: &str) -> String {
    // The bundled grammars have no TypeScript; JavaScript is close enough
    let language = match language {
        "ts" | "tsx" | "typescript" | "jsx" => "js",
        "shell" | "console" => "sh",
        other => other,
    };
    let syntax = SYNTAXES
        .find_syntax_by_token(language)
        .filter(|_| !language.is_empty() && text.len() <= MAX_HIGHLIGHT_BYTES);
    if let Some(syntax) = syntax {
        let mut generator = ClassedHTMLGenerator::new_with_class_style(
            syntax,
            &SYNTAXES,
            ClassStyle::SpacedPrefixed { prefix: "hl-" },
        );
        if LinesWithEndings::from(text).all(|line| {
            generator
                .parse_html_for_line_which_includes_newline(line)
                .is_ok()
        }) {
            return generator.finalize();
        }
    }
    ammonia::clean_text(text)
}

/// Plain text of the prose, without headings, code or HTML
pub fn plain_text(source: &str) -> String {
    let mut skip = 0;
    let mut output = String::new();
    for event in parse(source) {
        match event {
            Event::Start(Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::Image { .. }) => skip += 1,
            Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Image) => skip -= 1,
            Event::Text(text) | Event::Code(text) if skip == 0 => output.push_str(&text),
            Event::SoftBreak | Event::HardBreak => output.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell) => output.push(' '),
            _ => {}
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Shorten text to at most `max` characters, at a word boundary if possible
pub fn excerpt(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > cut.len() / 2 => &cut[..i],
        _ => &cut,
    };
    format!("{}…", cut.trim_end())
}

/// Estimated reading time. CJK text is counted by character.
pub fn reading_minutes(text: &str) -> usize {
    let cjk = text
        .chars()
        .filter(|c| matches!(*c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF))
        .count();
    let words = text.split_whitespace().filter(|w| w.is_ascii()).count();
    (words.div_ceil(220) + cjk.div_ceil(400)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_active_content() {
        let html = render(
            "<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n[a](javascript:alert(1))\n\n<iframe srcdoc='x'></iframe>\n\n<input type=password>",
            "",
        );
        for bad in ["<script", "onerror", "javascript:", "<iframe", "password"] {
            assert!(!html.contains(bad), "{bad} in {html}");
        }
    }

    #[test]
    fn renders_github_flavored_markdown() {
        let html = render("- [x] done\n\n|a|b|\n|-|-:|\n|1|2|\n\n~~old~~", "");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("text-align"), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
    }

    #[test]
    fn highlights_and_escapes_code() {
        let html = render("```rust\nlet x = \"</code><b>\";\n```", "");
        assert!(html.contains("hl-string"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        let unknown = render("```nope\n<b>\n```", "");
        assert!(unknown.contains("&lt;b&gt;"), "{unknown}");
    }

    #[test]
    fn drops_only_a_heading_that_repeats_the_title() {
        assert!(!render("# Hello\n\ntext", "Hello").contains("<h1>"));
        assert!(render("# Other\n\ntext", "Hello").contains("<h1>"));
    }

    #[test]
    fn summarizes_text() {
        let text = plain_text("# Title\n\nSome *bold* text\nand `code`.\n\n```\nskip\n```\n");
        assert_eq!(text, "Some bold text and code.");
        assert_eq!(excerpt("one two three", 9), "one two…");
        assert_eq!(excerpt("你好世界你好", 4), "你好世界…");
        assert_eq!(reading_minutes(&"字".repeat(801)), 3);
    }
}
