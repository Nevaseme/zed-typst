// SPDX-License-Identifier: GPL-3.0-or-later
//! PDF text runs are hints, never instructions or source offsets.
use anyhow::{Result, ensure};
use std::{ops::Range, path::PathBuf};
use typst_syntax::{LinkedNode, SyntaxKind, parse};

pub(super) struct Target {
    pub file: PathBuf,
    pub source: String,
    pub span: Range<usize>,
}

fn literal(node: &LinkedNode<'_>, span: &Range<usize>) -> bool {
    use SyntaxKind::*;
    match node.kind() {
        Text | Space => true,
        Markup | Heading | Emph | Strong | ListItem | EnumItem | TermItem => {
            node.children().all(|child| {
                let range = child.range();
                range.end <= span.start || range.start >= span.end || literal(&child, span)
            })
        }
        _ => false,
    }
}

fn plain(text: &str, span: &Range<usize>) -> bool {
    let tree = parse(text);
    !span.is_empty() && literal(&LinkedNode::new(&tree), span)
}

fn japanese(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}')
}

fn western(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '%' | '\u{2080}'..='\u{2089}' | '\u{2070}'..='\u{2079}')
}

// Typst's spacing between Japanese and Western text can become a literal
// space in the PDF text layer. Keep the original offsets and spelling.
fn compact(text: &str, mixed: bool) -> (std::borrow::Cow<'_, str>, Vec<usize>) {
    if !mixed {
        return (text.into(), Vec::new());
    }
    let mut removed = Vec::new();
    let mut result = String::new();
    let mut start = 0;
    for (i, _) in text.match_indices(' ') {
        let Some(a) = text[..i].chars().next_back() else {
            continue;
        };
        let Some(b) = text[i + 1..].chars().next() else {
            continue;
        };
        if (japanese(a) && western(b)) || (western(a) && japanese(b)) {
            result.push_str(&text[start..i]);
            removed.push(result.len());
            start = i + 1;
        }
    }
    if start == 0 {
        (text.into(), removed)
    } else {
        result.push_str(&text[start..]);
        (result.into(), removed)
    }
}

pub(super) fn locate(
    files: impl IntoIterator<Item = (PathBuf, String)>,
    value: &str,
    replacement: Option<&str>,
) -> Result<Target> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control),
        "本文を1行選んでください。"
    );
    let mixed = value.chars().any(japanese) && value.chars().any(western);
    let (needle, _) = compact(value, mixed);
    let mut target = None;
    for (file, source) in files {
        let (text, removed) = compact(&source, mixed);
        if let Some(start) = text.find(needle.as_ref()) {
            let end = start + needle.len();
            let span = start + removed.partition_point(|&p| p <= start)
                ..end + removed.partition_point(|&p| p < end);
            // Count overlapping matches too. Never pick the first occurrence.
            let next = start + needle.chars().next().unwrap().len_utf8();
            ensure!(
                target.is_none() && !text[next..].contains(needle.as_ref()),
                "同じ文字列が複数あります。前後の文字も含めて選ぶか、原稿で編集してください。"
            );
            ensure!(
                plain(&source, &span),
                "数式・コード・生成された文字は原稿で編集してください。"
            );
            target = Some(Target { file, source, span });
        }
    }
    let target = target.ok_or_else(|| {
        anyhow::anyhow!("原稿の本文と一致しません。短い範囲を選ぶか、原稿で編集してください。")
    })?;
    if let Some(new) = replacement {
        ensure!(
            new != &target.source[target.span.clone()]
                && !new.trim().is_empty()
                && new.len() <= 2048
                && !new.chars().any(char::is_control),
            "置き換える本文を1行で入力してください。"
        );
        let mut candidate = target.source.clone();
        candidate.replace_range(target.span.clone(), new);
        let start = target.span.start;
        ensure!(
            plain(&candidate, &(start..start + new.len())),
            "この変更にはTypstの記法が含まれます。原稿で編集してください。"
        );
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_in_chapter_by_utf8_bytes() {
        let files = [
            ("main.typ".into(), "#include \"章.typ\"".into()),
            ("章.typ".into(), "= 概要\n実験😀の結論は正しい。".into()),
        ];
        let t = locate(files, "結論は正しい", Some("結論を再検討する")).unwrap();
        assert_eq!(t.file, PathBuf::from("章.typ"));
        assert_eq!(&t.source[t.span], "結論は正しい");
        let t = locate(
            [("a.typ".into(), "= First result".into())],
            "First result",
            Some("Second result"),
        )
        .unwrap();
        assert_eq!(t.span, 2..14);
    }

    #[test]
    fn mixed_text_keeps_literal_spacing_and_reference() {
        let old = "試料の H₂O 濃度は 10% である";
        for raw in ["試料のH₂O濃度は10%である", "試料の H₂O 濃度は10%である"]
        {
            let file = format!("成分 A です。\n{raw}#refno(2)。");
            let t = locate([("paper.typ".into(), file)], old, Some("測定後の濃度")).unwrap();
            assert_eq!(&t.source[t.span.clone()], raw);
            assert_eq!(&t.source[t.span.end..], "#refno(2)。");
        }
        let file = "水 H₂O 反応 5 日";
        let t = locate([("x.typ".into(), file.into())], "H₂O反応", None).unwrap();
        assert_eq!(&t.source[t.span], "H₂O 反応");
        for (text, old) in [
            ("試料Aと試料 A", "試料 A"),
            ("試料A B", "試料AB"),
            ("試料\nA", "試料 A"),
            ("試料2", "試料₂"),
        ] {
            assert!(locate([("a.typ".into(), text.into())], old, None).is_err());
        }
    }

    #[test]
    fn ambiguous_or_nonliteral_text_cannot_be_changed() {
        for (text, old, new) in [
            ("aaaa", "aaa", "bb"),
            ("foo foo", "foo", "test"),
            ("// comment", "comment", "changed"),
            ("$ alpha $", "alpha", "beta"),
            ("#let x = \"data\"", "data", "test"),
            ("body", "body", "#read(\"private\")"),
            ("body", "body", "$x$"),
            ("body", "body", "// hidden"),
            ("body", "body", "two\nlines"),
            ("absent", "body", "test"),
        ] {
            assert!(
                locate([("main.typ".into(), text.into())], old, Some(new)).is_err(),
                "{text}"
            );
        }
        assert!(
            locate(
                [
                    ("a.typ".into(), "same".into()),
                    ("b.typ".into(), "same".into())
                ],
                "same",
                Some("other")
            )
            .is_err()
        );
    }
}
