//! Dowel joint across a butt joint: the boards touch face to face (an end or edge against the
//! other board); holes are bored square to the contact, in a row along its long side, centred
//! across its short side, into both boards.

use serde_json::{Value, json};

use crate::boards::{Bbox, Butt, RERUN};
use crate::common::{
    PlanError, Step, choice, clearance, field, integer, number, require_object, round, round_to,
    step,
};

/// Wood left beside a hole and below its bottom, mm.
pub const MIN_WALL: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub boards: [String; 2],
    pub diameter: f64,
    pub by_spacing: bool,
    pub count: u32,
    pub spacing: f64,
    pub edge_distance: f64,
    /// Into the first and the second picked board.
    pub depth: [f64; 2],
    pub clearance: f64,
}

pub fn request(params: &Value) -> Result<Request, PlanError> {
    require_object(params)?;
    let size = choice(params, "size", "8", &["6", "8", "10", "custom"])?;
    let diameter = match size.as_str() {
        "6" => 6.0,
        "8" => 8.0,
        "10" => 10.0,
        _ => number(params, "diameter", 8.0, (2.0, 40.0))?,
    };
    let place = choice(params, "place_by", "count", &["count", "spacing"])?;
    Ok(Request {
        boards: crate::boards::two_boards(params, "boards")?,
        diameter,
        by_spacing: place == "spacing",
        count: integer(params, "count", 2, (1, 50))?,
        spacing: number(params, "spacing", 32.0, (4.0, 2000.0))?,
        edge_distance: number(params, "edge_distance", 20.0, (1.0, 2000.0))?,
        depth: [
            number(params, "depth_first", 12.0, (2.0, 200.0))?,
            number(params, "depth_second", 12.0, (2.0, 200.0))?,
        ],
        clearance: clearance(params)?,
    })
}

/// The hole centres along the contact, from `q0` to `q1`.
pub fn positions(r: &Request, q0: f64, q1: f64, hole: f64) -> Result<Vec<f64>, PlanError> {
    let length = q1 - q0;
    if r.edge_distance < hole / 2.0 + MIN_WALL {
        return Err(field(
            "edge_distance",
            format!(
                "is too small: the holes would break out of the edge, keep at least {} mm",
                round_to(hole / 2.0 + MIN_WALL, 2)
            ),
        ));
    }
    let span = length - 2.0 * r.edge_distance;
    if span < -1e-9 {
        return Err(field(
            "edge_distance",
            format!(
                "is too large for the joint: it is {} mm long, so at most {} mm",
                round_to(length, 2),
                round_to(length / 2.0, 2)
            ),
        ));
    }
    let span = span.max(0.0);
    let (n, step) = if r.by_spacing {
        let n = (span / r.spacing + 1e-9).floor() + 1.0;
        (n, r.spacing)
    } else {
        let n = f64::from(r.count);
        (n, if r.count > 1 { span / (n - 1.0) } else { 0.0 })
    };
    if n > 1.0 && step < hole + MIN_WALL {
        return Err(field(
            if r.by_spacing { "spacing" } else { "count" },
            format!(
                "too many dowels: the holes would be {} mm apart, at least {} mm are needed",
                round_to(step, 2),
                round_to(hole + MIN_WALL, 2)
            ),
        ));
    }
    let mid = (q0 + q1) / 2.0;
    let start = mid - (n - 1.0) * step / 2.0;
    // `n` is at most the span over 4 mm plus one, or 50.
    Ok((0..(n.min(10_000.0) as u32))
        .map(|i| start + f64::from(i) * step)
        .collect())
}

pub struct Plan {
    pub steps: Vec<Step>,
    pub hole: f64,
    pub positions: Vec<f64>,
    pub removed: [f64; 2],
}

/// `j` is the butt of `boxes[0]` (first picked) and `boxes[1]`.
pub fn plan(r: &Request, j: &Butt, boxes: [&Bbox; 2]) -> Result<Plan, PlanError> {
    let hole = r.diameter + 2.0 * r.clearance;
    let across = j.region.size(j.p);
    if hole + 2.0 * MIN_WALL > across {
        return Err(field(
            "size",
            format!(
                "the dowel is too thick for the boards: the contact is {} mm wide, so a hole of at most {} mm fits",
                round_to(across, 2),
                round_to(across - 2.0 * MIN_WALL, 2)
            ),
        ));
    }
    // Which side of the contact each board lies on, and how deep it can be bored.
    let mut below = 0.0;
    let mut above = 0.0;
    for (i, b) in boxes.iter().enumerate() {
        let depth = r.depth.get(i).copied().unwrap_or(0.0);
        let key = if i == 0 {
            "depth_first"
        } else {
            "depth_second"
        };
        let on_low_side = b.center(j.n) < j.at;
        let room = if on_low_side {
            j.at - b.min[j.n]
        } else {
            b.max[j.n] - j.at
        };
        if depth > room - MIN_WALL {
            return Err(field(
                key,
                format!(
                    "is too deep: the hole would break through `{}`, it can be at most {} mm deep",
                    r.boards.get(i).map(String::as_str).unwrap_or(""),
                    round_to(room - MIN_WALL, 2)
                ),
            ));
        }
        if on_low_side {
            below = depth;
        } else {
            above = depth;
        }
    }
    let positions = positions(r, j.region.min[j.q], j.region.max[j.q], hole)?;
    let p_mid = j.region.center(j.p);
    let mut axis = [0.0; 3];
    if let Some(slot) = axis.get_mut(j.n) {
        *slot = 1.0;
    }
    let steps = positions
        .iter()
        .enumerate()
        .map(|(k, q)| {
            let mut base = [0.0; 3];
            for (i, slot) in base.iter_mut().enumerate() {
                *slot = if i == j.n {
                    j.at - below
                } else if i == j.p {
                    p_mid
                } else {
                    *q
                };
            }
            step(
                "solid.cylinder",
                json!({
                    "base": base.map(round),
                    "axis": axis,
                    "diameter": round(hole),
                    "height": round(below + above),
                    "operation": "cut",
                    "targets": r.boards,
                    "name": format!("Dowel hole {}", k + 1),
                }),
            )
        })
        .collect();
    let section = std::f64::consts::PI * hole * hole / 4.0;
    let n = positions.len() as f64;
    Ok(Plan {
        steps,
        hole,
        removed: r.depth.map(|d| d * section * n),
        positions,
    })
}

pub fn reply(r: &Request, p: &Plan) -> Value {
    json!({
        "joint": "dowel",
        "boards": r.boards,
        "dowels": p.positions.len(),
        "dowel_diameter": r.diameter,
        "hole_diameter": round(p.hole),
        "depth": {"first": r.depth[0], "second": r.depth[1]},
        "dowel_length": round(r.depth[0] + r.depth[1] - 2.0),
        "positions": p.positions.iter().map(|x| round_to(*x, 4)).collect::<Vec<_>>(),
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
    use crate::boards::butt;
    use crate::boards::tests::{bb, side};

    fn req(extra: Value) -> Request {
        let mut p = json!({"boards": ["Side", "Front"], "made_for": "wood"});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        request(&p).unwrap()
    }

    fn butted() -> Bbox {
        bb([0.0, 18.0, 0.0], [18.0, 150.0, 100.0])
    }

    #[test]
    fn sizes() {
        assert_eq!(req(json!({})).diameter, 8.0);
        assert_eq!(req(json!({"size": "10"})).diameter, 10.0);
        assert_eq!(req(json!({"size": "custom", "diameter": 5})).diameter, 5.0);
        assert!(request(&json!({"boards": ["A", "B"], "size": "12"})).is_err());
        assert!(request(&json!({"boards": ["A", "B"], "count": 0})).is_err());
    }

    #[test]
    fn positions_by_count_and_spacing() {
        let r = req(json!({"count": 3}));
        assert_eq!(positions(&r, 0.0, 100.0, 8.0), Ok(vec![20.0, 50.0, 80.0]));
        let one = req(json!({"count": 1}));
        assert_eq!(positions(&one, 0.0, 100.0, 8.0), Ok(vec![50.0]));
        // 60 mm between the edge distances, 32 mm spacing: two dowels, centred.
        let s = req(json!({"place_by": "spacing", "spacing": 32}));
        assert_eq!(positions(&s, 0.0, 100.0, 8.0), Ok(vec![34.0, 66.0]));
        let s20 = req(json!({"place_by": "spacing", "spacing": 20}));
        assert_eq!(
            positions(&s20, 0.0, 100.0, 8.0),
            Ok(vec![20.0, 40.0, 60.0, 80.0])
        );
    }

    #[test]
    fn positions_are_refused_when_they_do_not_fit() {
        assert!(positions(&req(json!({"edge_distance": 4})), 0.0, 100.0, 8.0).is_err());
        assert!(positions(&req(json!({"edge_distance": 60})), 0.0, 100.0, 8.0).is_err());
        assert!(positions(&req(json!({"count": 20})), 0.0, 100.0, 8.0).is_err());
        assert!(
            positions(
                &req(json!({"place_by": "spacing", "spacing": 5})),
                0.0,
                100.0,
                8.0
            )
            .is_err()
        );
    }

    #[test]
    fn the_butt_joint_gets_holes_into_both_boards() {
        let r = req(json!({"depth_first": 12, "depth_second": 25}));
        let (a, b) = (side(), butted());
        let j = butt(&a, &b).unwrap();
        let p = plan(&r, &j, [&a, &b]).unwrap();
        assert_eq!(p.steps.len(), 2);
        let first = &p.steps[0].params;
        // Side lies below y = 18: the hole starts 12 mm into it and runs 25 mm into Front.
        assert_eq!(first["base"], json!([9.0, 6.0, 20.0]));
        assert_eq!(first["axis"], json!([0.0, 1.0, 0.0]));
        assert_eq!(first["height"], json!(37.0));
        assert_eq!(first["targets"], json!(["Side", "Front"]));
        let area = std::f64::consts::PI * 16.0;
        assert!((p.removed[0] - 2.0 * 12.0 * area).abs() < 1e-9);
        assert!((p.removed[1] - 2.0 * 25.0 * area).abs() < 1e-9);
        assert_eq!(reply(&r, &p)["dowel_length"], json!(35.0));
    }

    #[test]
    fn holes_that_break_through_or_do_not_fit_are_refused() {
        let (a, b) = (side(), butted());
        let j = butt(&a, &b).unwrap();
        let deep = req(json!({"depth_first": 18}));
        assert!(plan(&deep, &j, [&a, &b]).is_err());
        let thick = req(json!({"size": "custom", "diameter": 17}));
        assert!(plan(&thick, &j, [&a, &b]).is_err());
        let print = req(json!({"made_for": "print"}));
        assert!((plan(&print, &j, [&a, &b]).unwrap().hole - 8.3).abs() < 1e-9);
    }
}
