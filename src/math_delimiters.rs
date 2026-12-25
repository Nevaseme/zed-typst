// A price followed by a formula ("$10。$x$") can consume its opening
// delimiter. Mask only ambiguous openings reported by the Markdown parser.
// The single-byte replacement keeps source byte offsets intact.
use pulldown_cmark::{CowStr, Event, Options, Parser};
use std::borrow::Cow;

const MASK: char = '\x1f';

pub(super) fn protect_prices(body: &str, options: Options) -> Cow<'_, str> {
    let mut input = Cow::Borrowed(body);
    if !options.contains(Options::ENABLE_MATH)
        || !body
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'$' && w[1].is_ascii_digit())
        || body.contains(MASK)
    {
        return input;
    }
    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        if let Event::Text(ref value) = event
            && value.as_ref() == "$"
            && &body[range.clone()] == "$"
            && body[range.end..].starts_with(|c: char| c.is_ascii_digit())
        {
            input.to_mut().replace_range(range, "\x1f");
            continue;
        }
        let Event::InlineMath(value) = event else {
            continue;
        };
        let Some(first) = value.as_bytes().first() else {
            continue;
        };
        if !first.is_ascii_digit() {
            continue;
        }
        let after = &body[range.end..];
        let punctuation = value.ends_with(['。', '、', '，', '：', '！', '？', '.', ',', ':', ';']);
        if after.starts_with(|c: char| c.is_ascii_digit())
            || (punctuation && after.contains('$') && !after.starts_with(char::is_whitespace))
        {
            input
                .to_mut()
                .replace_range(range.start..range.start + 1, "\x1f");
        }
    }
    input
}

pub(super) fn restore_price(event: Event<'_>) -> Event<'_> {
    match event {
        Event::Text(text) if text.contains(MASK) => {
            Event::Text(CowStr::from(text.replace(MASK, "$")))
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_code_and_escaped_dollars() {
        let src = r"価格は $5 と $10。$x^2$ と $2+2$、".to_string()
            + r"\$15、"
            + "`$code$`"
            + "\n\n$$\na=b\n$$";
        let input = protect_prices(&src, Options::ENABLE_MATH);
        assert_eq!(input.len(), src.len());
        let mut formulas = Vec::new();
        let mut text = String::new();
        for event in Parser::new_ext(&input, Options::ENABLE_MATH).map(restore_price) {
            match event {
                Event::Text(s) => text.push_str(&s),
                Event::InlineMath(s) | Event::DisplayMath(s) => formulas.push(s.trim().to_string()),
                _ => {}
            }
        }
        assert_eq!(formulas, ["x^2", "2+2", "a=b"]);
        assert!(text.contains("$5 と $10。") && text.contains("$15"));
    }
}
