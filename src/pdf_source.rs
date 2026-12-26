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

#[derive(Clone, Debug)]
pub(super) struct SourcePoint {
    pub file: PathBuf,
    pub row: u32,
    pub col: u32,
}

// Tinymist reports an insertion point in UTF-16. It can lie immediately
// after the last glyph. A source point never authorizes editing code.
pub(super) fn locate_mapped(
    files: Vec<(PathBuf, String)>,
    value: &str,
    point: &SourcePoint,
    replacement: Option<&str>,
) -> Result<Target> {
    const MISMATCH: &str = "The PDF and source position disagree. Refresh or edit the source.";
    ensure!(
        !value.trim().is_empty()
            && value.len() <= 2048
            && value
                .lines()
                .all(|s| !s.trim().is_empty() && !s.chars().any(char::is_control)),
        "{MISMATCH}"
    );
    let (file, source) = files
        .into_iter()
        .find(|(path, _)| path == &point.file)
        .ok_or_else(|| anyhow::anyhow!("{MISMATCH}"))?;
    let base = if point.row == 0 {
        0
    } else {
        source
            .match_indices('\n')
            .nth(point.row as usize - 1)
            .ok_or_else(|| anyhow::anyhow!("{MISMATCH}"))?
            .0
            + 1
    };
    let row = source[base..].split('\n').next().unwrap();
    let mut col = point.col;
    let mut offset = 0;
    for c in row.chars() {
        if col == 0 {
            break;
        }
        col = col
            .checked_sub(c.len_utf16() as u32)
            .ok_or_else(|| anyhow::anyhow!("{MISMATCH}"))?;
        offset += c.len_utf8();
    }
    ensure!(col == 0, "{MISMATCH}");
    let mixed = value.chars().any(japanese) && value.chars().any(western);
    // A visual wrap in the PDF may replace one source space, or no
    // character at all. No source newline, code or punctuation may be
    // skipped. Recheck the exact source literal when applying the edit.
    let mut runs = value.lines().map(|s| compact(s.trim(), mixed).0);
    let needle = runs.next().ok_or_else(|| anyhow::anyhow!("{MISMATCH}"))?;
    let more: Vec<_> = runs.collect();
    let (line, removed) = compact(row, mixed);
    let mut found = None;
    let mut cursor = 0;
    while let Some(next) = line[cursor..].find(needle.as_ref()) {
        let start = cursor + next;
        let mut end = start + needle.len();
        cursor = start + needle.chars().next().unwrap().len_utf8();
        if !more.iter().all(|part| {
            if line[end..].starts_with(' ') {
                end += 1;
            }
            if !line[end..].starts_with(part.as_ref()) {
                return false;
            }
            end += part.len();
            true
        }) {
            continue;
        }
        let left = start + removed.partition_point(|&n| n <= start);
        let right = end + removed.partition_point(|&n| n < end);
        if left > offset {
            break;
        }
        if right >= offset {
            ensure!(found.is_none(), "{AMBIGUOUS}");
            found = Some(base + left..base + right);
        }
    }
    let span = found.ok_or_else(|| anyhow::anyhow!("{MISMATCH}"))?;
    ensure!(
        plain(&source, &span),
        "Edit generated text or code in the source."
    );
    validate_replacement(Target { file, source, span }, replacement)
}

// Keep the first changed characters in view even for a long equation.
pub(super) fn diff_lines(old: &str, new: &str) -> (String, String) {
    let shared = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let start = if old.chars().count().max(new.chars().count()) <= 72 {
        0
    } else {
        shared.saturating_sub(12)
    };
    let excerpt = |s: &str| {
        let mut chars = s.chars().skip(start);
        let mut out = if start > 0 {
            "…".to_string()
        } else {
            String::new()
        };
        out.extend(chars.by_ref().take(72));
        if chars.next().is_some() {
            out.push('…');
        }
        out
    };
    (excerpt(old), excerpt(new))
}

fn literal(node: &LinkedNode<'_>, span: &Range<usize>) -> bool {
    use SyntaxKind::*;
    match node.kind() {
        Text | Space => true,
        // Only the text under a markup node is editable. Walk through calls
        // to reach #align(...)[...] and named arguments such as caption: [...].
        Markup | Heading | Emph | Strong | ListItem | EnumItem | TermItem | FuncCall | Args
        | Named | ContentBlock => node.children().all(|child| {
            let range = child.range();
            range.end <= span.start || range.start >= span.end || literal(&child, span)
        }),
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

// Return byte offsets in the unmodified source, including any real spacing.
fn find_unique(source: &str, value: &str) -> Result<Option<Range<usize>>> {
    let mixed = value.chars().any(japanese) && value.chars().any(western);
    let (needle, _) = compact(value, mixed);
    let (text, removed) = compact(source, mixed);
    let Some(start) = text.find(needle.as_ref()) else {
        return Ok(None);
    };
    let end = start + needle.len();
    let next = start + needle.chars().next().unwrap().len_utf8();
    ensure!(!text[next..].contains(needle.as_ref()), "{AMBIGUOUS}");
    Ok(Some(
        start + removed.partition_point(|&p| p <= start)
            ..end + removed.partition_point(|&p| p < end),
    ))
}

const AMBIGUOUS: &str =
    "同じ文字列が複数あります。前後の文字も含めて選ぶか、原稿で編集してください。";

pub(super) fn locate_with_line(
    files: impl IntoIterator<Item = (PathBuf, String)>,
    value: &str,
    line: Option<&str>,
    replacement: Option<&str>,
) -> Result<Target> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 2048 && !value.chars().any(char::is_control),
        "本文を1行選んでください。"
    );
    let files: Vec<_> = files.into_iter().collect();
    // A generated PDF fragment can match unrelated literal text elsewhere.
    // Never discard the rendered line supplied with a drag selection.
    let mut context = None;
    if let Some(line) = line {
        ensure!(
            line.len() <= 4096 && !line.trim().is_empty() && !line.chars().any(char::is_control),
            "選択した行を確認できません。原稿で編集してください。"
        );
        for (i, (_, source)) in files.iter().enumerate() {
            if let Some(row) = find_unique(source, line)? {
                ensure!(context.is_none(), "{AMBIGUOUS}");
                let span = find_unique(&source[row.clone()], value)?
                    .ok_or_else(|| anyhow::anyhow!("選択した本文を確認できません。"))?;
                context = Some((i, row.start + span.start..row.start + span.end));
            }
        }
        ensure!(
            context.is_some(),
            "選択した行が原稿と一致しません。原稿で編集してください。"
        );
    }
    let mut target = None;
    for (i, (file, source)) in files.into_iter().enumerate() {
        let span = match &context {
            Some((which, span)) => (*which == i).then(|| span.clone()),
            None => find_unique(&source, value)?,
        };
        if let Some(span) = span {
            ensure!(target.is_none(), "{AMBIGUOUS}");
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
    validate_replacement(target, replacement)
}

fn validate_replacement(target: Target, replacement: Option<&str>) -> Result<Target> {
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

pub(super) type Glyph = (u32, f32, f32, f32, f32);

pub(super) fn equation_number(text: &[Glyph], i: usize, width: f32) -> Option<u32> {
    let g = *text.get(i)?;
    let mut label = None;
    let mut digits = String::new();
    for a in text
        .iter()
        .filter(|a| a.1 > width * 0.7 && ((a.2 + a.4) - (g.2 + g.4)).abs() < 20.)
    {
        if let Some(c) = char::from_u32(a.0)
            && !c.is_whitespace()
        {
            if matches!(c, '(' | '（') {
                label = Some(a);
            }
            digits.push(c);
        }
    }
    let body = digits.strip_suffix([')', '）'])?;
    let number = body.rsplit_once(['(', '（'])?.1.parse().ok()?;
    // A reference at the end of right-aligned prose is not an equation.
    // Require a separate label, at least one glyph height from the body.
    let label = label?;
    let mut left = width;
    let mut right = 0.0_f32;
    for a in text
        .iter()
        .filter(|a| a.0 > 32 && a.1 < label.1 && ((a.2 + a.4) - (label.2 + label.4)).abs() < 20.)
    {
        left = left.min(a.1);
        right = right.max(a.3);
    }
    (left > width * 0.19 && left < width * 0.65 && label.1 - right >= (label.4 - label.2).max(8.))
        .then_some(number)
}

fn simple_equation(node: &LinkedNode<'_>) -> bool {
    use SyntaxKind::*;
    !matches!(
        node.kind(),
        Hash | Code | CodeBlock | Error | LineComment | BlockComment
    ) && node.children().all(|child| simple_equation(&child))
}

// Only a direct, numbered #eq(N, $ ... $) in markup is eligible. Never
// round-trip the PDF glyphs as source, or replace the enclosing call.
pub(super) fn locate_equation(
    files: impl IntoIterator<Item = (PathBuf, String)>,
    number: u32,
    replacement: Option<&str>,
) -> Result<Target> {
    use SyntaxKind::{Args, Comma, Equation, FuncCall, Ident, Int, LeftParen, RightParen, Space};
    let id = number.to_string();
    let mut result = None;
    for (file, source) in files {
        if !source.contains("#eq") {
            continue;
        }
        let tree = parse(&source);
        let root = LinkedNode::new(&tree);
        let mut found = None;
        for call in root.children().filter(|n| n.kind() == FuncCall) {
            let mut children = call.children();
            let Some(name) = children.next() else {
                continue;
            };
            if name.kind() != Ident || &source[name.range()] != "eq" {
                continue;
            }
            let Some(args) = children.find(|a| a.kind() == Args) else {
                continue;
            };
            let items: Vec<_> = args.children().filter(|a| a.kind() != Space).collect();
            if items.len() < 4 || items[1].kind() != Int || &source[items[1].range()] != id {
                continue;
            }
            ensure!(
                found.is_none() && result.is_none(),
                "同じ式番号が複数あります。原稿で編集してください。"
            );
            ensure!(
                (items.len() == 5 || (items.len() == 6 && items[4].kind() == Comma))
                    && items[0].kind() == LeftParen
                    && items[2].kind() == Comma
                    && items[3].kind() == Equation
                    && items[items.len() - 1].kind() == RightParen
                    && simple_equation(&items[3]),
                "この数式は原稿で編集してください。"
            );
            let range = items[3].range();
            let inner = &source[range.start + 1..range.end - 1];
            let text = inner.trim();
            ensure!(
                !text.is_empty() && text.len() <= 2048 && !text.chars().any(char::is_control),
                "長い数式や複数行の数式は原稿で編集してください。"
            );
            let start = range.start + 1 + inner.len() - inner.trim_start().len();
            found = Some(start..start + text.len());
        }
        if let Some(span) = found {
            result = Some(Target { file, source, span });
        }
    }
    let target =
        result.ok_or_else(|| anyhow::anyhow!("式（{number}）に対応する #eq が見つかりません。"))?;
    if let Some(new) = replacement {
        ensure!(
            !new.trim().is_empty()
                && new.len() <= 2048
                && !new.chars().any(char::is_control)
                && !new.contains(['#', '$'])
                && new != &target.source[target.span.clone()],
            "数式の中身だけを1行で入力してください。"
        );
        let expr = format!("$ {new} $");
        let formula = parse(&expr);
        let node = LinkedNode::new(&formula);
        ensure!(
            formula.errors_and_warnings().0.is_empty()
                && simple_equation(&node)
                && node
                    .children()
                    .any(|n| n.kind() == Equation && n.range() == (0..expr.len())),
            "数式の括弧や引用符を確認してください。"
        );
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locate(
        files: impl IntoIterator<Item = (PathBuf, String)>,
        value: &str,
        replacement: Option<&str>,
    ) -> Result<Target> {
        locate_with_line(files, value, None, replacement)
    }

    #[test]
    fn mapped_text_requires_the_exact_file_and_utf16_position() {
        let doc = "Same line\n\n😀 前半 同じ行 同じ行\nSame line";
        let file = PathBuf::from("章.typ");
        let files = || {
            vec![
                (file.clone(), doc.to_string()),
                ("other.typ".into(), doc.to_string()),
            ]
        };
        let hint = |row, col| SourcePoint {
            file: file.clone(),
            row,
            col,
        };
        let t = locate_mapped(files(), "Same line", &hint(3, 3), Some("New")).unwrap();
        assert_eq!(t.file, file);
        assert_eq!(t.span.start, doc.rfind("Same line").unwrap());
        let t = locate_mapped(files(), "同じ行", &hint(2, 11), None).unwrap();
        assert_eq!(t.span.start, doc.rfind("同じ行").unwrap());
        for pos in [hint(1, 0), hint(2, 1), hint(2, 2), hint(3, 20)] {
            assert!(locate_mapped(files(), "同じ行", &pos, None).is_err());
        }
        let p = SourcePoint {
            file: "main.typ".into(),
            row: 0,
            col: 6,
        };
        for (text, old) in [
            ("Code #name\nLiteral ALPHA", "ALPHA"),
            ("Code #name", "name"),
        ] {
            assert!(locate_mapped(vec![(p.file.clone(), text.into())], old, &p, None).is_err());
        }
        let text = "Ru/CeO₂触媒上でのCO₂の水素化#refno(1)。";
        let t = locate_mapped(
            vec![(p.file.clone(), text.into())],
            "CeO₂ 触媒",
            &p,
            Some("触媒"),
        )
        .unwrap();
        assert_eq!(&t.source[t.span], "CeO₂触媒");
        assert!(locate_mapped(files(), "Same line", &hint(0, 2), Some("#read(\"x\")")).is_err());
    }
    #[test]
    fn wrapped_pdf_selection_must_be_one_literal_at_the_source_anchor() {
        let point = SourcePoint {
            file: "chapter.typ".into(),
            row: 0,
            col: 11,
        };
        let text = "Ru/CeO₂触媒上でのCO₂の水素化では、次の二つの反応が起こる#refno(1)。";
        let files = || vec![(point.file.clone(), text.into())];
        let found =
            locate_mapped(files(), "CeO₂ 触媒上での\r\nCO₂ の水素化", &point, None).unwrap();
        assert_eq!(&found.source[found.span], "CeO₂触媒上でのCO₂の水素化");
        assert!(locate_mapped(files(), "水素化\n反応", &point, None).is_err());
        assert!(locate_mapped(files(), "起こる\n(1)", &point, None).is_err());
        let english = || vec![(point.file.clone(), "First visible phrase".into())];
        let found = locate_mapped(
            english(),
            "First visible\nphrase",
            &point,
            Some("New phrase"),
        )
        .unwrap();
        assert_eq!(found.span, 0..20);
        assert!(locate_mapped(english(), "First\nphrase", &point, None).is_err());
    }

    #[test]
    fn numbered_equation_with_trailing_comma_keeps_the_call() {
        let text = r#"#eq(1, $ "CO"_2 + "H"_2 arrow.r "CO" + "H"_2"O" $,)"#;
        let target =
            locate_equation([("paper.typ".into(), text.into())], 1, Some("a arrow.r b")).unwrap();
        assert_eq!(
            &text[target.span],
            r#""CO"_2 + "H"_2 arrow.r "CO" + "H"_2"O""#
        );
        assert!(locate_equation([("bad.typ".into(), "#eq(1,$ a $, x)".into())], 1, None).is_err());
    }

    #[test]
    fn diff_focuses_the_changed_characters_even_in_long_lines() {
        let prefix = "文".repeat(320);
        let before = format!("{prefix}😀 水素化反応");
        let after = format!("{prefix}😀 酸化反応");
        let (old, new) = diff_lines(&before, &after);
        assert!(old.chars().count() < 100 && old.contains("😀 水素"));
        assert!(new.contains("😀 酸化"));
        assert_eq!(diff_lines("ABC", "ABCD"), ("ABC".into(), "ABCD".into()));
        let short = "Repeated study report";
        assert_eq!(diff_lines(short, &format!("{short}z")).0, short);
    }
    #[test]
    fn equation_label_must_be_separate_from_the_text() {
        let row = |body: &str, left: f32| {
            body.chars()
                .enumerate()
                .map(|(i, c)| {
                    let x = left + i as f32 * 6.;
                    (c as u32, x, 10., x + 5., 20.)
                })
                .collect::<Vec<Glyph>>()
        };
        let prose = row("Research results from experiment (1)", 340.);
        assert_eq!(equation_number(&prose, 3, 600.), None);
        let mut math = row("CO₂ + H₂ → CO + H₂O", 235.);
        math.extend(row("(1)", 536.));
        assert_eq!(equation_number(&math, 0, 600.), Some(1));
        assert_eq!(equation_number(&math, math.len() - 1, 600.), Some(1));
    }
    #[test]
    fn numbered_equation_changes_only_the_math_body() {
        let doc = "#let eq(i, x) = x\n#eq(1, $ a_1 arrow.r b $)\n#eq(2, $ a_1 arrow.r b $)";
        let files = || [("paper.typ".into(), doc.to_string())];
        let t = locate_equation(files(), 2, Some("a_2 arrow.r b")).unwrap();
        assert_eq!(t.span.start, doc.rfind("a_1").unwrap());
        assert_eq!(&doc[t.span], "a_1 arrow.r b");
        for value in ["a $ text $ b", "#read(\"x\")", "a_", "x\ny", "a // x"] {
            assert!(locate_equation(files(), 1, Some(value)).is_err(), "{value}");
        }
        assert!(locate_equation(files(), 3, None).is_err());
        assert!(locate_equation(files().into_iter().chain(files()), 1, None).is_err());
        assert!(locate_equation([("p.typ".into(), "#eq(1, $ #x $)".into())], 1, None).is_err());
    }
    #[test]
    fn content_and_selection_context() {
        let doc = "#align(center)[前半の測定結果]\n#figure([図], caption: [後半の測定結果])";
        let files = || [("main.typ".into(), doc.to_owned())];
        assert!(locate(files(), "測定結果", None).is_err());
        let t = locate_with_line(files(), "測定結果", Some("後半の測定結果"), Some("値")).unwrap();
        assert_eq!(t.span.start, doc.rfind("測定結果").unwrap());
        assert!(locate(files(), "前半の測定結果", Some("別の見出し")).is_ok());
        assert!(locate(files(), "図", Some("]#read(\"x\")[")).is_err());
        assert!(locate(files(), "center", None).is_err());
        assert!(
            locate(
                [("main.typ".into(), "#text(\"本文\")".into())],
                "本文",
                None
            )
            .is_err()
        );
        for doc in ["図は図", "図の説明\n図の説明"] {
            assert!(
                locate_with_line(
                    [("main.typ".into(), doc.into())],
                    "図",
                    doc.lines().next(),
                    None
                )
                .is_err()
            );
        }
    }

    #[test]
    fn drag_cannot_target_a_literal_on_an_unrelated_line() {
        let doc = "#let name = \"AL\" + \"PHA\"\nGenerated #name\n\nLiteral ALPHA";
        let files = || [("main.typ".into(), doc.to_owned())];
        for new in [None, Some("LPHAz")] {
            assert!(locate_with_line(files(), "LPHA", Some("Generated ALPHA"), new).is_err());
            assert!(locate_with_line(files(), "LPHA", Some(""), new).is_err());
            let target = locate_with_line(files(), "LPHA", Some("Literal ALPHA"), new).unwrap();
            assert_eq!(&doc[target.span], "LPHA");
        }
    }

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
