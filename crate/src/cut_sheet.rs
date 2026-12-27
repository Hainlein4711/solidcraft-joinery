//! The cut list as a drawing of the design: SolidCraft prints a drawing, or saves it as a PDF.
//! SolidCraft has no free table for a sheet, so each column is one note, a line per table line.

use serde_json::{Value, json};

use crate::common::{PlanError, field, round_to};
use crate::cut_list::{MM3_PER_BOARD_FOOT, Row, by_thickness, dim};

/// The option that asks for the drawing.
pub const FIELD: &str = "add_drawing";
/// The new drawing's name, numbered when the design has it already.
pub const NAME: &str = "Cut List";

/// Text heights on paper, mm.
const TITLE_CAP: f64 = 5.0;
const CAP: f64 = 3.0;
/// Table lines per sheet below the heading; they fit on A4 and on Letter.
const LINES: usize = 44;
/// Characters per line of the body names.
const NAME_CHARS: usize = 34;
/// A run may send 256 commands; a sheet takes nine.
const MAX_SHEETS: usize = 25;
/// Where each column stands across the sheet, mm.
const COLUMNS: [(&str, f64, &str); 6] = [
    ("Part", 26.0, "right"),
    ("Count", 41.0, "right"),
    ("Length", 63.0, "right"),
    ("Width", 85.0, "right"),
    ("Thickness", 110.0, "right"),
    ("Bodies", 117.0, "left"),
];

type Line = [String; COLUMNS.len()];

/// `names` in lines of at most [`NAME_CHARS`] characters, broken between words where it can.
fn name_lines(names: &[String]) -> Vec<String> {
    let mut lines = vec![String::new()];
    let text = names.join(", ");
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        let used = lines.last().map_or(0, |l| l.chars().count());
        if used > 0 && used + 1 + word.len() > NAME_CHARS {
            lines.push(String::new());
        }
        while word.len() > NAME_CHARS {
            let rest = word.split_off(NAME_CHARS);
            if let Some(line) = lines.last_mut() {
                line.extend(word);
            }
            lines.push(String::new());
            word = rest;
        }
        if let Some(line) = lines.last_mut() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.extend(word);
        }
    }
    lines
}

fn table(rows: &[Row], inches: bool) -> Vec<Line> {
    let size = |mm: f64| dim(mm, inches).to_string();
    let mut lines: Vec<Line> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut names = name_lines(&row.names).into_iter();
        lines.push([
            (i + 1).to_string(),
            row.count().to_string(),
            size(row.size[0]),
            size(row.size[1]),
            size(row.size[2]),
            names.next().unwrap_or_default(),
        ]);
        lines.extend(names.map(|more| {
            let mut line = Line::default();
            line[5] = more;
            line
        }));
    }
    lines.push(Line::default());
    for (thickness, length, feet) in by_thickness(rows) {
        let mut line = Line::default();
        line[0] = "Total".into();
        line[2] = size(length);
        line[4] = size(thickness);
        line[5] = format!("{} board feet", round_to(feet, 3));
        lines.push(line);
    }
    lines
}

/// The commands that draw the list: a drawing called `name` with as many sheets as it needs.
pub fn steps(
    rows: &[Row],
    inches: bool,
    design: &str,
    name: &str,
) -> Result<Vec<(&'static str, Value)>, PlanError> {
    let lines = table(rows, inches);
    let sheets = lines.len().div_ceil(LINES);
    if sheets > MAX_SHEETS {
        return Err(field(
            FIELD,
            format!("the list needs {sheets} sheets, at most {MAX_SHEETS} are possible: pick fewer bodies"),
        ));
    }
    // Letter paper for inches, A4 for millimetres.
    let (size, height, unit) = if inches {
        (json!({"custom": {"sides_mm": [215.9, 279.4]}}), 279.4, "inches")
    } else {
        (json!({"standard": "a4"}), 297.0, "millimetres")
    };
    let parts: usize = rows.iter().map(Row::count).sum();
    let feet: f64 = rows.iter().map(|r| r.volume() / MM3_PER_BOARD_FOOT).sum();
    let title = match design.trim() {
        "" => NAME.to_string(),
        design => format!("{NAME}: {}", design.chars().take(45).collect::<String>()),
    };
    let mut out = Vec::new();
    for (i, page) in lines.chunks(LINES).enumerate() {
        let sheet = format!("{NAME} {}", i + 1);
        if i == 0 {
            out.push((
                "drawing.create",
                json!({
                    "name": name, "template": "iso-a4-part", "reply": "short",
                    "first_sheet_name": sheet,
                    "first_sheet_paper": {"size": size, "orientation": "portrait"},
                    "omit_first_sheet_title_block": true,
                }),
            ));
        } else {
            out.push(("drawing.sheet.add", json!({"name": sheet})));
        }
        let note = |x: f64, y: f64, cap: f64, align: &str, text: String| {
            (
                "drawing.note.add",
                json!({"anchor": {"sheet": sheet}, "at": [x, y], "content": text, "cap_mm": cap, "align": align}),
            )
        };
        out.push(note(17.0, height - 20.0, TITLE_CAP, "left", title.clone()));
        out.push(note(
            17.0,
            height - 28.0,
            CAP,
            "left",
            format!(
                "Parts: {parts}. Board feet: {}. Sizes in {unit}. Sheet {} of {sheets}.",
                round_to(feet, 3),
                i + 1
            ),
        ));
        for (c, (head, x, align)) in COLUMNS.iter().enumerate() {
            // A blank line needs a character, so that every column has the same lines.
            let cells = page.iter().map(|l| if l[c].is_empty() { "\u{a0}" } else { &l[c] });
            let text: Vec<&str> = std::iter::once(*head).chain(cells).collect();
            // A note stands centred on its point; a line takes 5/3 of the text height.
            let middle = page.len() as f64 * CAP * 5.0 / 6.0;
            out.push(note(*x, height - 37.0 - middle, CAP, align, text.join("\n")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut_list::{rows, tests::carcass};

    fn notes(steps: &[(&'static str, Value)]) -> Vec<String> {
        steps
            .iter()
            .filter(|(command, _)| *command == "drawing.note.add")
            .map(|(_, p)| p["content"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn one_sheet_with_a_note_per_column() {
        let s = steps(&rows(&carcass()), false, "Shelf", NAME).unwrap();
        assert_eq!(s[0].0, "drawing.create");
        let n = notes(&s);
        assert_eq!(n.len(), 2 + COLUMNS.len());
        assert_eq!(n[0], "Cut List: Shelf");
        assert!(n[1].starts_with("Parts: 5. ") && n[1].ends_with("Sizes in millimetres. Sheet 1 of 1."));
        assert_eq!(n[4], "Length\n564\n400\n600\n\u{a0}\n1928\n600");
        assert!(n[7].starts_with("Bodies\nTop, Bottom\nSide L, Side R\nBack\n\u{a0}\n"));
    }

    #[test]
    fn long_names_break_and_columns_stay_level() {
        let mut bodies = carcass();
        bodies[0].name = "A very long name for a side board that does not fit on a line".into();
        bodies[1].name = "W".repeat(80);
        let lines = name_lines(&rows(&bodies)[1].names);
        assert!(lines.len() > 2 && lines.iter().all(|l| l.chars().count() <= NAME_CHARS));
        let s = steps(&rows(&bodies), true, "", NAME).unwrap();
        let counts: Vec<usize> = notes(&s)[2..].iter().map(|t| t.lines().count()).collect();
        assert!(counts.iter().all(|c| *c == counts[0]), "{counts:?}");
        assert_eq!(notes(&s)[0], "Cut List");
    }

    #[test]
    fn many_parts_take_more_sheets_up_to_a_limit() {
        let part = |i: usize| Row {
            size: [1000.0 + i as f64, 100.0, 18.0],
            names: vec![format!("Part {i}")],
        };
        let many: Vec<Row> = (0..100).map(part).collect();
        let s = steps(&many, false, "Shop", NAME).unwrap();
        assert_eq!(s.iter().filter(|(c, _)| *c == "drawing.sheet.add").count(), 2);
        let too_many: Vec<Row> = (0..1200).map(part).collect();
        assert!(steps(&too_many, false, "Shop", NAME).is_err());
        let most: Vec<Row> = (0..MAX_SHEETS * LINES - 2).map(part).collect();
        assert!(steps(&most, false, "Shop", NAME).unwrap().len() < 250);
    }
}
