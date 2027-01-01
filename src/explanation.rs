//! Finds the explanation in the documents that the archive sends instead of a result.
//!
//! - A rejected query is answered with a VOTable, with the explanation in `<INFO name="QUERY_STATUS" value="ERROR">`.
//!   It repeats the whole query before it says what is wrong.
//! - Other errors, such as an overloaded archive, are answered with an HTML page, with the explanation after
//!   `<b>Message: </b>`.
//!
//! A server in front of the archive can answer with anything else, so nothing here relies on a valid document. The
//! client's timeout does not apply here, so nothing may search the rest of the document again and again.

/// The longest [`summary`], in characters.
const MAX_SUMMARY: usize = 500;

/// The longest entity that is recognised, in bytes between `&` and `;`.
const MAX_ENTITY: usize = 32;

/// The explanation of an error, if the document has one of the known forms.
pub(crate) fn explanation(document: &str) -> Option<String> {
    from_votable(document)
        .or_else(|| from_html(document))
        .filter(|message| !message.is_empty())
}

fn from_votable(mut document: &str) -> Option<String> {
    loop {
        let (_, info) = document.split_once("<INFO")?;
        let (tag, content) = info.split_once('>')?;
        let tag = tag.replace('\'', "\"");
        let is_error = tag.contains(r#"name="QUERY_STATUS""#) && tag.contains(r#"value="ERROR""#);
        if is_error && !tag.ends_with('/') {
            // The lines are kept, because the archive lists several problems in separate lines.
            return Some(text(content, "</INFO>").trim().to_string());
        }
        document = content;
    }
}

fn from_html(document: &str) -> Option<String> {
    let (_, content) = document.split_once("<b>Message:")?;
    Some(join_words(&text(content, "</li>")))
}

/// The beginning of the document's text, for documents without a known form.
pub(crate) fn summary(document: &str) -> Option<String> {
    let text = join_words(&text(document, "</html>"));
    if text.is_empty() {
        return None;
    }
    match text.char_indices().nth(MAX_SUMMARY) {
        Some((end, _)) => Some(format!("{}…", &text[..end])),
        None => Some(text),
    }
}

fn join_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of an XML or HTML fragment up to the tag `end`, or all of it if that is missing. Every other tag becomes
/// a space.
fn text(mut markup: &str, end: &str) -> String {
    let mut text = String::new();
    while let Some(start) = markup.find('<') {
        text.push_str(&unescape(&markup[..start]));
        markup = &markup[start..];
        if starts_with(markup, end) {
            return text;
        }
        if let Some(content) = markup.strip_prefix("<![CDATA[") {
            let (content, rest) = content.split_once("]]>").unwrap_or((content, ""));
            text.push_str(content);
            markup = rest;
            continue;
        }
        let is_tag = markup[1..].starts_with(|next: char| next.is_ascii_alphabetic())
            || markup[1..].starts_with(['/', '!', '?']);
        if !is_tag {
            text.push('<');
            markup = &markup[1..];
            continue;
        }
        text.push(' ');
        let closing = if markup.starts_with("<!--") {
            "-->"
        } else {
            // These contain no text for the reader.
            [
                ("<head>", "</head>"),
                ("<style", "</style>"),
                ("<script", "</script>"),
            ]
            .into_iter()
            .find(|(opening, _)| starts_with(markup, opening))
            .map_or(">", |(_, closing)| closing)
        };
        markup = find(markup, closing).map_or("", |position| &markup[position + closing.len()..]);
    }
    text.push_str(&unescape(markup));
    text
}

/// Like [`str::starts_with`], but ignores the case, as HTML does.
fn starts_with(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Like [`str::find`], but ignores the case.
fn find(text: &str, pattern: &str) -> Option<usize> {
    text.as_bytes()
        .windows(pattern.len())
        .position(|window| window.eq_ignore_ascii_case(pattern.as_bytes()))
}

/// Replaces the entities of XML and numeric ones. Everything else stays as it is.
fn unescape(mut text: &str) -> String {
    let mut unescaped = String::new();
    while let Some(start) = text.find('&') {
        unescaped.push_str(&text[..start]);
        text = &text[start..];
        let end = text.bytes().take(MAX_ENTITY + 2).position(|b| b == b';');
        match end.and_then(|end| Some((character(&text[1..end])?, &text[end + 1..]))) {
            Some((character, rest)) => {
                unescaped.push(character);
                text = rest;
            }
            None => {
                unescaped.push('&');
                text = &text[1..];
            }
        }
    }
    unescaped.push_str(text);
    unescaped
}

fn character(entity: &str) -> Option<char> {
    match entity {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = entity.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn assert_explanation(document: &str, expected: &str) {
        assert_eq!(explanation(document).as_deref(), Some(expected));
    }

    #[test]
    fn the_lines_of_a_votable_are_kept() {
        assert_explanation(
            "<RESOURCE>\n<INFO name='QUERY_STATUS' value='ERROR'>\n2 problems!\n - a\n - b\n</INFO>\n<INFO>c</INFO>",
            "2 problems!\n - a\n - b",
        );
    }

    #[test]
    fn only_the_query_status_of_an_error_counts() {
        assert_explanation(
            "<INFO name='Action' value='ERROR'>a</INFO>
             <INFO name='QUERY_STATUS' value='OK'>b</INFO>
             <INFO value = 'x' value='ERROR' name='QUERY_STATUS'>c</INFO>",
            "c",
        );
        let without_text = r#"<INFO name="QUERY_STATUS" value="ERROR"/><INFO name="a">b</INFO>"#;
        assert_eq!(explanation(without_text), None);
        let empty = r#"<INFO name="QUERY_STATUS" value="ERROR"> </INFO>"#;
        assert_eq!(explanation(empty), None);
    }

    #[test]
    fn escaped_characters_are_restored_once() {
        let info = |content| format!(r#"<INFO name="QUERY_STATUS" value="ERROR">{content}</INFO>"#);
        for (content, expected) in [
            (
                "a &lt; b &amp;&amp; c &gt; &quot;d&quot;&apos;",
                "a < b && c > \"d\"'",
            ),
            ("&#233;&#xe9;&#XE9;", "ééé"),
            ("&amp;lt;", "&lt;"),
            // These are not entities.
            (
                "a & b; &unknown; &#x110000; &#; & &",
                "a & b; &unknown; &#x110000; &#; & &",
            ),
            ("a < b > c ]]> <", "a < b > c ]]> <"),
            (
                "<![CDATA[a &lt; </INFO> <b>]]> &lt; c",
                "a &lt; </INFO> <b> < c",
            ),
            ("<![CDATA[a", "a</INFO>"),
        ] {
            assert_explanation(&info(content), expected);
        }
    }

    #[test]
    fn the_time_to_read_a_document_does_not_explode() {
        let size = 200_000;
        let start = std::time::Instant::now();
        for part in [
            "& ",
            "&",
            "<INFO ",
            "<INFO>",
            "<",
            "<a",
            "<!--",
            "<![CDATA[",
        ] {
            let document = part.repeat(size / part.len());
            for document in [format!("{document}>"), document] {
                let _ = (explanation(&document), summary(&document));
            }
        }
        // Takes less than a second, or much longer if every part searches the rest of the document.
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn the_explanation_can_follow_a_long_query() {
        let query = "a &lt; 1 OR ".repeat(100_000);
        let document =
            format!(r#"<INFO name="QUERY_STATUS" value="ERROR">{query}: unknown</INFO>"#);
        let message = explanation(&document).unwrap();
        assert!(message.ends_with("a < 1 OR : unknown"));
    }

    #[test]
    fn an_incomplete_document_keeps_its_explanation() {
        assert_explanation(
            r#"<INFO name="QUERY_STATUS" value="ERROR">Unknown col"#,
            "Unknown col",
        );
        assert_explanation("<li><b>Message: </b>Server over", "Server over");
        assert_eq!(
            explanation(r#"<INFO name="QUERY_STATUS" value="ERROR""#),
            None
        );
    }

    #[test]
    fn an_html_message_ends_with_its_list_entry() {
        assert_explanation(
            "<li><b>Action: </b>a</li><li><b>Message: </b>Try <i>again</i>\n later.</LI><li>b</li>",
            "Try again later.",
        );
        assert_eq!(explanation("<b>Message: </b></li>"), None);
    }

    #[test]
    fn a_summary_contains_only_visible_text() {
        let page = "<!DOCTYPE html><HTML><Head><title>x</title></head><body><!-- a > b -->
            <style type='a'>p > a {}</STYLE>
            <h1>Proxy&nbsp;Error</h1><script>if (a > b) {}</script><header>No <b>answer</b>.</header></body></html> ";
        assert_eq!(summary(page).unwrap(), "Proxy Error No answer .");
        assert_eq!(summary("plain text,\n 1 < 2").unwrap(), "plain text, 1 < 2");
        for empty in [
            "",
            " \n",
            "<html><head><title>x</title></head></html>",
            "<head>x",
            "<!--",
        ] {
            assert_eq!(summary(empty), None, "{empty}");
        }
    }

    #[test]
    fn a_summary_is_short() {
        assert_eq!(summary(&"é".repeat(500)).unwrap(), "é".repeat(500));
        assert_eq!(
            summary(&"é".repeat(501)).unwrap(),
            format!("{}…", "é".repeat(500))
        );
    }
}
