// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The startup banner: the Bluink mark beside the facts a problem report needs.
//! The mark is knocked out of the terminal's own ink, as the logo appears on a
//! dark background, so it reads in light and dark themes alike.

use unicode_width::UnicodeWidthStr;

use super::style::{Colour, Look, Shade, paint};

/// One character per pixel, two pixel rows per terminal row: `.` is the
/// terminal background, `#` its ink, and `b`, `g`, `i` the cube's faces.
const LOGO: &str = include_str!("logo.txt");
const MARGIN: usize = 2;
const GUTTER: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pixel {
    Empty,
    Ink,
    Face(Shade),
}

fn pixel(symbol: char, colour: Colour) -> Pixel {
    match symbol {
        '#' => Pixel::Ink,
        // Without colour the faces take the ink; the knocked-out edges still
        // separate the cube from the letter around it.
        'b' | 'g' | 'i' if colour == Colour::None => Pixel::Ink,
        'b' => Pixel::Face(Shade::Blue),
        'g' => Pixel::Face(Shade::Grey),
        'i' => Pixel::Face(Shade::Indigo),
        _ => Pixel::Empty,
    }
}

/// One cell from its upper and lower pixel. Ink is always the glyph's own
/// default colour, never a background, so it follows the terminal's theme.
fn cell(top: Pixel, bottom: Pixel, colour: Colour) -> String {
    let face = |pixel: Pixel, background: bool| match pixel {
        Pixel::Face(shade) if background => shade.background(colour),
        Pixel::Face(shade) => shade.foreground(colour),
        Pixel::Empty | Pixel::Ink => String::new(),
    };
    let (glyph, ink, paper) = match (top, bottom) {
        (Pixel::Empty, Pixel::Empty) => return " ".to_owned(),
        _ if top == bottom => ('█', top, Pixel::Empty),
        (_, Pixel::Ink) | (Pixel::Empty, _) => ('▄', bottom, top),
        _ => ('▀', top, bottom),
    };
    let codes = face(ink, false) + &face(paper, true);
    if codes.is_empty() {
        glyph.to_string()
    } else {
        format!("{codes}{glyph}\x1b[0m")
    }
}

/// The logo's rows, each with the column after its last visible cell.
fn logo(colour: Colour) -> Vec<(String, usize)> {
    let rows: Vec<Vec<char>> = LOGO.lines().map(|row| row.chars().collect()).collect();
    rows.chunks(2)
        .map(|pair| {
            let top = &pair[0];
            let bottom = pair.get(1).unwrap_or(top);
            let cells: Vec<(Pixel, Pixel)> = top
                .iter()
                .zip(bottom)
                .map(|(top, bottom)| (pixel(*top, colour), pixel(*bottom, colour)))
                .collect();
            let end = cells
                .iter()
                .rposition(|pair| *pair != (Pixel::Empty, Pixel::Empty))
                .map_or(0, |last| last + 1);
            let drawn = cells
                .iter()
                .map(|(top, bottom)| cell(*top, *bottom, colour))
                .collect::<String>();
            (drawn, end)
        })
        .collect()
}

fn logo_width() -> usize {
    LOGO.lines()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0)
}

/// The banner's lines for a terminal `width` columns wide. The logo is left
/// out when the facts would not fit beside it, so no fact is ever cut short.
pub(super) fn render(
    title: &str,
    facts: &[(&str, String)],
    width: usize,
    colour: Colour,
) -> Vec<String> {
    let label = facts.iter().map(|(key, _)| key.width()).max().unwrap_or(0) + 2;
    let mut text = vec![
        (paint(colour, Look::Bold, title), title.width()),
        (
            paint(colour, Look::Dim, &"─".repeat(title.width())),
            title.width(),
        ),
    ];
    text.extend(facts.iter().map(|(key, value)| {
        let key = format!("{key:label$}");
        (
            format!("{}{value}", paint(colour, Look::Accent, &key)),
            label + value.width(),
        )
    }));
    let widest = text.iter().map(|(_, width)| *width).max().unwrap_or(0);
    let beside = MARGIN + logo_width() + GUTTER;
    if beside + widest > width {
        return text.into_iter().map(|(line, _)| line).collect();
    }
    let logo = logo(colour);
    let offset = logo.len().saturating_sub(text.len()) / 2;
    let rows = logo.len().max(text.len() + offset);
    (0..rows)
        .map(|row| {
            let fact = row.checked_sub(offset).and_then(|index| text.get(index));
            let (drawn, end) = logo.get(row).map_or((String::new(), 0), Clone::clone);
            match fact {
                Some((line, _)) => {
                    // Every drawn row spans the logo's full width.
                    let padding = if drawn.is_empty() { logo_width() } else { 0 };
                    format!(
                        "{}{drawn}{}{line}",
                        " ".repeat(MARGIN),
                        " ".repeat(padding + GUTTER)
                    )
                }
                None if end == 0 => String::new(),
                None => format!("{}{}", " ".repeat(MARGIN), trim_cells(&drawn, end)),
            }
        })
        .collect()
}

/// The first `end` cells of a drawn row, so rows without a fact carry no
/// trailing spaces.
fn trim_cells(drawn: &str, end: usize) -> String {
    let mut kept = String::new();
    let mut cells = 0;
    let mut escape = false;
    for character in drawn.chars() {
        if character == '\x1b' {
            escape = true;
        }
        if !escape && cells == end {
            break;
        }
        kept.push(character);
        if escape {
            escape = character != 'm';
        } else {
            cells += 1;
        }
    }
    kept
}

#[cfg(test)]
pub(super) fn strip(value: &str) -> String {
    let mut plain = String::new();
    let mut escape = false;
    for character in value.chars() {
        if character == '\x1b' {
            escape = true;
        } else if escape {
            escape = character != 'm';
        } else {
            plain.push(character);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Vec<(&'static str, String)> {
        vec![
            ("Version", "26.11.0".to_owned()),
            ("Project", r"D:\Writing\my-novel".to_owned()),
            (
                "System",
                "Windows 11 (build 26300.7019) · x86_64".to_owned(),
            ),
            ("Started", "2026-11-08 14:02".to_owned()),
        ]
    }

    #[test]
    fn logo_rows_pair_up_into_equal_width_cells() {
        let rows: Vec<&str> = LOGO.lines().collect();
        assert_eq!(rows.len() % 2, 0);
        assert!(rows.iter().all(|row| row.chars().count() == logo_width()));
        assert!(LOGO.chars().all(|c| ".#bgi\n".contains(c)));
    }

    #[test]
    fn facts_sit_beside_the_logo_when_they_fit() {
        let lines = render("Bluink · my-novel", &facts(), 80, Colour::None);
        let text = lines.join("\n");
        assert_eq!(lines.len(), LOGO.lines().count() / 2);
        assert!(text.contains("█"));
        let project = lines.iter().find(|line| line.contains("Project")).unwrap();
        assert!(project.ends_with(r"Project  D:\Writing\my-novel"));
        assert_eq!(column(project, "Project"), MARGIN + logo_width() + GUTTER);
        assert!(lines.iter().all(|line| line == line.trim_end()));
        assert!(lines.iter().all(|line| line.width() <= 80));
        assert!(!text.contains('\x1b'));
    }

    fn column(line: &str, needle: &str) -> usize {
        line[..line.find(needle).unwrap()].chars().count()
    }

    #[test]
    fn narrow_terminals_get_the_facts_alone_and_uncut() {
        let lines = render("Bluink · my-novel", &facts(), 60, Colour::None);
        assert_eq!(lines[0], "Bluink · my-novel");
        assert_eq!(lines[1], "─".repeat(17));
        assert_eq!(lines[4], "System   Windows 11 (build 26300.7019) · x86_64");
        assert!(!lines.join("").contains('█'));
    }

    #[test]
    fn colour_keeps_ink_and_paper_with_the_terminal() {
        for colour in [Colour::Indexed, Colour::True] {
            let lines = render("Bluink · my-novel", &facts(), 100, colour);
            let text = lines.join("\n");
            assert!(text.contains(&Shade::Indigo.foreground(colour)));
            assert!(text.contains(&Shade::Blue.foreground(colour)));
            // Ink and paper are never named, so they stay the theme's own.
            for code in ["[30m", "[37m", "[39m", "[40m", "[47m", "[49m", ";0;0;0m"] {
                assert!(!text.contains(code), "{code}");
            }
            let project = lines
                .iter()
                .map(|line| strip(line))
                .find(|line| line.contains("Project"))
                .unwrap();
            assert_eq!(column(&project, "Project"), MARGIN + logo_width() + GUTTER);
        }
    }

    #[test]
    fn wide_characters_count_as_two_columns() {
        let facts = vec![("Project", "D:\\写作\\小说".to_owned())];
        let lines = render("Bluink · 小说", &facts, 80, Colour::None);
        assert!(lines.iter().all(|line| line.width() <= 80));
        // Facts 13 columns wide fit beside the logo; 52 would not.
        let long = vec![("Project", "写".repeat(26))];
        let lines = render("Bluink", &long, 80, Colour::None);
        assert!(!lines.join("").contains('█'));
    }
}
