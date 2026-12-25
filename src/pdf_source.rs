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

pub(super) fn locate(
    files: impl IntoIterator<Item = (PathBuf, String)>,
    value: &str,
    replacement: Option<&str>,
) -> Result<Target> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control),
        "本文を1行選んでください。"
    );
    let mut target = None;
    for (file, source) in files {
        if let Some(start) = source.find(value) {
            let span = start..start + value.len();
            // Count overlapping matches too. Never pick the first occurrence.
            let next = start + value.chars().next().unwrap().len_utf8();
            ensure!(
                target.is_none() && !source[next..].contains(value),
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
            new != value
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
