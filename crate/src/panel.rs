use crate::cut_list::{MM3_PER_BOARD_FOOT, Row};

pub const PANEL: &str = "cut-list";

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
}

pub fn build_data(rows: &[Row]) -> Vec<(String, Cell)> {
    let mut out = Vec::new();
    let mut total_parts = 0usize;
    let mut total_mm3 = 0.0;
    for (i, r) in rows.iter().enumerate() {
        let prefix = format!("/boards/{i}");
        let label = r.names.join(", ");
        total_parts += r.count();
        total_mm3 += r.volume();
        out.push((format!("{prefix}/id"), Cell::Text(format!("b:{i}"))));
        out.push((format!("{prefix}/part"), Cell::Text(label)));
        out.push((format!("{prefix}/count"), Cell::Text(r.count().to_string())));
        out.push((format!("{prefix}/length"), Cell::Number(r.size[0])));
        out.push((format!("{prefix}/width"), Cell::Number(r.size[1])));
        out.push((format!("{prefix}/thickness"), Cell::Number(r.size[2])));
    }
    let bf = total_mm3 / MM3_PER_BOARD_FOOT;
    out.push((
        "/summary/state".into(),
        Cell::Text(if rows.is_empty() {
            "No boards in design".into()
        } else {
            "Up to date".into()
        }),
    ));
    out.push((
        "/summary/totals".into(),
        Cell::Text(format!("{total_parts} board(s) | {bf:.2} board feet")),
    ));
    out
}

pub fn stale_data() -> Vec<(String, Cell)> {
    vec![(
        "/summary/state".into(),
        Cell::Text("Design changed - click Refresh".into()),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_cut_list_panel_data() {
        let rows = vec![Row {
            size: [564.0, 300.0, 18.0],
            names: vec!["Top".into(), "Bottom".into()],
        }];
        let data = build_data(&rows);
        assert!(data.contains(&("/boards/0/part".into(), Cell::Text("Top, Bottom".into()))));
        assert!(data.contains(&("/boards/0/length".into(), Cell::Number(564.0))));
        assert!(data.contains(&("/summary/state".into(), Cell::Text("Up to date".into()))));
        assert_eq!(stale_data().len(), 1);
    }
}
