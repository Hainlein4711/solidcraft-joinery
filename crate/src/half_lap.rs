//! Half-lap: two flush boards that cross, meet in a T or meet at a corner each lose half their
//! thickness where they overlap, from opposite faces, so they lie in one plane. Each notch is
//! wider than the board it takes by the clearance on each side.

use serde_json::{Value, json};

use crate::boards::{self, Crossing, RERUN, block, cut_box, reach};
use crate::common::{PlanError, Step, choice, clearance, require_object, round, round_to};

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub boards: [String; 2],
    /// Index into `boards` of the board that keeps its upper half (towards +thickness axis).
    pub on_top: usize,
    pub clearance: f64,
}

pub fn request(params: &Value) -> Result<Request, PlanError> {
    require_object(params)?;
    let top = choice(params, "on_top", "first", &["first", "second"])?;
    Ok(Request {
        boards: boards::two_boards(params, "boards")?,
        on_top: usize::from(top == "second"),
        clearance: clearance(params)?,
    })
}

pub struct Plan {
    pub steps: Vec<Step>,
    pub removed: [f64; 2],
    pub depth: f64,
}

/// `x` is the crossing of `boxes[0]` (as `a`) and `boxes[1]` (as `b`).
pub fn plan(r: &Request, x: &Crossing, boxes: [&boards::Bbox; 2]) -> Plan {
    let g = x.region;
    let mid = g.center(x.n);
    let c = r.clearance;
    let mut steps = Vec::new();
    let mut removed = [0.0; 2];
    for (i, b) in boxes.iter().enumerate() {
        let mut ranges = [[0.0; 2]; 3];
        // The top board loses its lower half, the other its upper half.
        ranges[x.n] = if i == r.on_top {
            [g.min[x.n] - boards::OVERRUN, mid]
        } else {
            [mid, g.max[x.n] + boards::OVERRUN]
        };
        // Board a is crossed by b along u, board b by a along v; the notch is that board's
        // width plus the clearance on each side, and runs across the notched board.
        let (along, across) = if i == 0 { (x.u, x.v) } else { (x.v, x.u) };
        ranges[across] = reach(g.min[across], g.max[across]);
        let lo = g.min[along] - c;
        let hi = g.max[along] + c;
        // Past an end of the notched board, run on so no face of the cut lies on its end.
        let lo = if (g.min[along] - b.min[along]).abs() < boards::TOL {
            lo - boards::OVERRUN
        } else {
            lo
        };
        let hi = if (g.max[along] - b.max[along]).abs() < boards::TOL {
            hi + boards::OVERRUN
        } else {
            hi
        };
        ranges[along] = [lo, hi];
        let within = hi.min(b.max[along]) - lo.max(b.min[along]);
        if let Some(sum) = removed.get_mut(i) {
            *sum = within * g.size(across) * g.size(x.n) / 2.0;
        }
        if let Some(name) = r.boards.get(i) {
            steps.push(cut_box(
                name,
                &block(ranges),
                &format!("Half-lap notch {}", i + 1),
            ));
        }
    }
    Plan {
        steps,
        removed,
        depth: g.size(x.n) / 2.0,
    }
}

pub fn reply(r: &Request, x: &Crossing, p: &Plan) -> Value {
    json!({
        "joint": "half-lap",
        "boards": r.boards,
        "on_top": r.boards.get(r.on_top),
        "thickness_axis": boards::AXES.get(x.n).copied().unwrap_or("?"),
        "notch_depth": round(p.depth),
        "clearance": r.clearance,
        "removed_mm3": {
            "first": round_to(p.removed[0], 3),
            "second": round_to(p.removed[1], 3),
        },
        "note": RERUN,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::crossing;
    use crate::boards::tests::{bb, front, side};
    use serde_json::json;

    #[test]
    fn requests() {
        let r = request(&json!({"boards": ["A", "B"], "on_top": "second", "made_for": "wood"}))
            .unwrap();
        assert_eq!((r.on_top, r.clearance), (1, 0.0));
        assert!(request(&json!({"boards": ["A", "B"], "on_top": "both"})).is_err());
    }

    #[test]
    fn a_cross_lap_takes_half_of_each_board() {
        let a = bb([0.0, 40.0, 0.0], [200.0, 80.0, 18.0]);
        let b = bb([80.0, 0.0, 0.0], [120.0, 150.0, 18.0]);
        let x = crossing(&a, &b).unwrap();
        let r = request(&json!({"boards": ["A", "B"], "clearance": 0.1})).unwrap();
        let p = plan(&r, &x, [&a, &b]);
        // A keeps its upper half: its notch is from below, 40.2 mm wide, across its 40 mm width.
        let na = &p.steps[0].params;
        assert_eq!(na["corner"], json!([79.9, 39.0, -1.0]));
        assert_eq!(na["length"], json!(40.2));
        assert_eq!(na["height"], json!(10.0));
        let nb = &p.steps[1].params;
        assert_eq!(nb["corner"], json!([79.0, 39.9, 9.0]));
        assert_eq!(nb["width"], json!(40.2));
        assert!((p.removed[0] - 40.2 * 40.0 * 9.0).abs() < 1e-9);
        assert!((p.removed[1] - 40.2 * 40.0 * 9.0).abs() < 1e-9);
        assert_eq!(reply(&r, &x, &p)["notch_depth"], json!(9.0));
    }

    #[test]
    fn a_corner_lap_runs_past_the_board_ends() {
        let (a, b) = (side(), front());
        let x = crossing(&a, &b).unwrap();
        let r = request(&json!({"boards": ["Side", "Front"], "made_for": "wood"})).unwrap();
        let p = plan(&r, &x, [&a, &b]);
        // Side ends at x = 0: its notch runs to x = -1, over the 18 mm of Front.
        assert_eq!(p.steps[0].params["corner"], json!([-1.0, -1.0, -1.0]));
        assert_eq!(p.steps[0].params["length"], json!(19.0));
        assert!((p.removed[0] - 18.0 * 18.0 * 50.0).abs() < 1e-9);
    }
}
