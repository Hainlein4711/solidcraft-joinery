//! Cut list: every body (or the picked ones) as a board of its bounding box, sized length x width
//! x thickness, identical parts grouped, with totals per thickness, stock volume and board feet.

use serde_json::{Value, json};

use crate::boards::Body;
use crate::common::{PlanError, boolean, choice, field, require_object, round_to};

/// mm³ in one board foot (12 x 12 x 1 inches).
pub const MM3_PER_BOARD_FOOT: f64 = 144.0 * 25.4 * 25.4 * 25.4;
/// Sizes that agree to this step are one part, mm.
pub const GROUP_STEP: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub bodies: Option<Vec<String>>,
    pub inches: bool,
    pub add_note: bool,
    pub add_drawing: bool,
}

pub fn request(params: &Value) -> Result<Request, PlanError> {
    require_object(params)?;
    let units = choice(params, "units", "mm", &["mm", "in"])?;
    Ok(Request {
        bodies: crate::boards::picked_names(params, "bodies")?,
        inches: units == "in",
        add_note: boolean(params, "add_note", false)?,
        add_drawing: boolean(params, crate::cut_sheet::FIELD, false)?,
    })
}

/// A body's bounding box as length >= width >= thickness.
pub fn sorted_size(b: &Body) -> [f64; 3] {
    let mut s = [b.bbox.size(0), b.bbox.size(1), b.bbox.size(2)];
    s.sort_by(|x, y| y.total_cmp(x));
    s
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub size: [f64; 3],
    pub names: Vec<String>,
}

impl Row {
    pub fn count(&self) -> usize {
        self.names.len()
    }
    pub fn volume(&self) -> f64 {
        self.size[0] * self.size[1] * self.size[2] * self.count() as f64
    }
}

fn key(size: &[f64; 3]) -> [i64; 3] {
    // Board sizes are far below i64's range.
    size.map(|x| (x / GROUP_STEP).round() as i64)
}

/// The bodies to list: all, or the picked ones in the design.
pub fn chosen(r: &Request, all: &[Body]) -> Result<Vec<Body>, PlanError> {
    let list: Vec<Body> = match &r.bodies {
        None => all.to_vec(),
        Some(names) => names
            .iter()
            .map(|n| {
                all.iter()
                    .find(|b| &b.name == n)
                    .cloned()
                    .ok_or_else(|| field("bodies", format!("no body named `{n}` in the design")))
            })
            .collect::<Result<_, _>>()?,
    };
    if list.is_empty() {
        return Err(field("bodies", "the design has no bodies to list"));
    }
    Ok(list)
}

/// Identical parts grouped, thickest first, then longest, widest.
pub fn rows(bodies: &[Body]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for b in bodies {
        let size = sorted_size(b);
        match rows.iter_mut().find(|r| key(&r.size) == key(&size)) {
            Some(r) => r.names.push(b.name.clone()),
            None => rows.push(Row {
                size,
                names: vec![b.name.clone()],
            }),
        }
    }
    rows.sort_by(|a, b| {
        let (ka, kb) = (key(&a.size), key(&b.size));
        kb[2]
            .cmp(&ka[2])
            .then(kb[0].cmp(&ka[0]))
            .then(kb[1].cmp(&ka[1]))
    });
    rows
}

/// Total length and board feet per thickness, thickest first.
pub fn by_thickness(rows: &[Row]) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for r in rows {
        let length = r.size[0] * r.count() as f64;
        let bf = r.volume() / MM3_PER_BOARD_FOOT;
        match out
            .iter_mut()
            .find(|(t, _, _)| ((t - r.size[2]) / GROUP_STEP).round() == 0.0)
        {
            Some(entry) => {
                entry.1 += length;
                entry.2 += bf;
            }
            None => out.push((r.size[2], length, bf)),
        }
    }
    out
}

pub fn dim(mm: f64, inches: bool) -> f64 {
    if inches {
        round_to(mm / 25.4, 3)
    } else {
        round_to(mm, 2)
    }
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn csv(rows: &[Row], inches: bool) -> String {
    let unit = if inches { "in" } else { "mm" };
    let mut out = format!(
        "Part,Count,Length ({unit}),Width ({unit}),Thickness ({unit}),Volume (cm3),Board feet,Bodies\n"
    );
    for (i, r) in rows.iter().enumerate() {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            i + 1,
            r.count(),
            dim(r.size[0], inches),
            dim(r.size[1], inches),
            dim(r.size[2], inches),
            round_to(r.volume() / 1000.0, 2),
            round_to(r.volume() / MM3_PER_BOARD_FOOT, 3),
            csv_cell(&r.names.join("; "))
        ));
    }
    out
}

/// The note's text: one line per part.
pub fn note_text(rows: &[Row], inches: bool) -> String {
    let unit = if inches { "in" } else { "mm" };
    let mut out = String::from("Cut list (length x width x thickness)");
    for (i, r) in rows.iter().enumerate() {
        out.push_str(&format!(
            "\n{}. {} x {} x {} x {} {unit}  ({})",
            i + 1,
            r.count(),
            dim(r.size[0], inches),
            dim(r.size[1], inches),
            dim(r.size[2], inches),
            r.names.join(", ")
        ));
    }
    out
}

/// Where the note goes: above the listed bodies.
pub fn note_anchor(bodies: &[Body]) -> [f64; 3] {
    let x = bodies
        .iter()
        .map(|b| b.bbox.min[0])
        .fold(f64::INFINITY, f64::min);
    let y = bodies
        .iter()
        .map(|b| b.bbox.min[1])
        .fold(f64::INFINITY, f64::min);
    let z = bodies
        .iter()
        .map(|b| b.bbox.max[2])
        .fold(f64::NEG_INFINITY, f64::max);
    [x, y, z + 10.0].map(|v| if v.is_finite() { round_to(v, 3) } else { 0.0 })
}

pub fn reply(r: &Request, rows: &[Row], note: Option<Value>, drawing: Option<Value>) -> Value {
    let inches = r.inches;
    let parts: usize = rows.iter().map(Row::count).sum();
    let volume: f64 = rows.iter().map(Row::volume).sum();
    json!({
        "units": if inches { "in" } else { "mm" },
        "rows": rows.iter().enumerate().map(|(i, row)| json!({
            "part": i + 1,
            "count": row.count(),
            "length": dim(row.size[0], inches),
            "width": dim(row.size[1], inches),
            "thickness": dim(row.size[2], inches),
            "volume_cm3": round_to(row.volume() / 1000.0, 2),
            "board_feet": round_to(row.volume() / MM3_PER_BOARD_FOOT, 3),
            "bodies": row.names,
        })).collect::<Vec<_>>(),
        "by_thickness": by_thickness(rows).iter().map(|(t, length, bf)| json!({
            "thickness": dim(*t, inches),
            "total_length": dim(*length, inches),
            "board_feet": round_to(*bf, 3),
        })).collect::<Vec<_>>(),
        "totals": {
            "parts": parts,
            "volume_cm3": round_to(volume / 1000.0, 2),
            "board_feet": round_to(volume / MM3_PER_BOARD_FOOT, 3),
        },
        "csv": csv(rows, inches),
        "note": note,
        "drawing": drawing,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::boards::tests::bb;

    fn body(name: &str, min: [f64; 3], max: [f64; 3]) -> Body {
        Body {
            name: name.into(),
            bbox: bb(min, max),
            volume: 1.0,
        }
    }

    /// A carcass: two sides, top and bottom, a 6 mm back.
    pub fn carcass() -> Vec<Body> {
        vec![
            body("Side L", [0.0, 0.0, 0.0], [18.0, 300.0, 400.0]),
            body("Side R", [582.0, 0.0, 0.0], [600.0, 300.0, 400.0]),
            body("Top", [18.0, 0.0, 382.0], [582.0, 300.0, 400.0]),
            body("Bottom", [18.0, 0.0, 0.0], [582.0, 300.0, 18.0]),
            body("Back", [0.0, 300.0, 0.0], [600.0, 306.0, 400.0]),
        ]
    }

    #[test]
    fn sizes_are_sorted() {
        assert_eq!(sorted_size(&carcass()[0]), [400.0, 300.0, 18.0]);
        assert_eq!(sorted_size(&carcass()[4]), [600.0, 400.0, 6.0]);
    }

    #[test]
    fn identical_parts_are_grouped() {
        let r = rows(&carcass());
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].size, [564.0, 300.0, 18.0]);
        assert_eq!(r[0].names, vec!["Top", "Bottom"]);
        assert_eq!(r[1].names, vec!["Side L", "Side R"]);
        assert_eq!(r[2].count(), 1);
        // 0.04 mm apart is the same part, 0.2 mm is not.
        let close = vec![
            body("A", [0.0; 3], [100.0, 50.0, 18.0]),
            body("B", [0.0; 3], [100.04, 50.0, 18.0]),
            body("C", [0.0; 3], [100.2, 50.0, 18.0]),
        ];
        assert_eq!(rows(&close).len(), 2);
    }

    #[test]
    fn totals_per_thickness_and_board_feet() {
        let r = rows(&carcass());
        let t = by_thickness(&r);
        assert_eq!(t.len(), 2);
        assert!((t[0].1 - 1928.0).abs() < 1e-9);
        assert!((t[1].1 - 600.0).abs() < 1e-9);
        // One board foot is 2,359,737.216 mm³.
        assert!((MM3_PER_BOARD_FOOT - 2_359_737.216).abs() < 1e-6);
        let side_bf = 400.0 * 300.0 * 18.0 / MM3_PER_BOARD_FOOT;
        assert!((r[1].volume() / MM3_PER_BOARD_FOOT - 2.0 * side_bf).abs() < 1e-12);
    }

    #[test]
    fn csv_and_note() {
        let r = rows(&carcass());
        let text = csv(&r, false);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[1], "1,2,564,300,18,6091.2,2.581,Top; Bottom");
        assert!(csv(&r, true).contains("1,2,22.205,11.811,0.709,"));
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("say \"x\""), "\"say \"\"x\"\"\"");
        assert!(note_text(&r, false).contains("2. 2 x 400 x 300 x 18 mm  (Side L, Side R)"));
        assert_eq!(note_anchor(&carcass()), [0.0, 0.0, 410.0]);
    }

    #[test]
    fn picked_bodies_and_errors() {
        let all = carcass();
        let r = request(&json!({"bodies": ["Back"]})).unwrap();
        assert_eq!(chosen(&r, &all).unwrap().len(), 1);
        let unknown = request(&json!({"bodies": ["Lid"]})).unwrap();
        assert!(chosen(&unknown, &all).is_err());
        let every = request(&json!({})).unwrap();
        assert!(chosen(&every, &[]).is_err());
        assert!(request(&json!({"units": "cm"})).is_err());
        let rep = reply(&every, &rows(&all), None, None);
        assert_eq!(rep["totals"]["parts"], json!(5));
        assert_eq!(rep["by_thickness"][0]["total_length"], json!(1928.0));
    }
}
