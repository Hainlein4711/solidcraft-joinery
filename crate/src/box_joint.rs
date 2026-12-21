//! Box (finger) joint at a corner where two boards overlap: the overlap is split along the corner
//! into fingers that belong to the two boards in turn; each board loses the fingers of the other.
//! Every slot is widened by half the clearance on each side, so each finger has the clearance on
//! each side in its slot.

use serde_json::{Value, json};

use crate::boards::{self, Corner, RERUN, block, cut_box, overrun, reach};
use crate::common::{
    PlanError, Step, choice, clearance, field, integer, number, require_object, round, round_to,
};

/// The narrowest finger that is left after the clearance, mm.
pub const MIN_FINGER: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub boards: [String; 2],
    pub by_width: bool,
    pub fingers: u32,
    pub finger_width: f64,
    /// 0: the first picked board has the finger at the corner's low end, 1: the second.
    pub first_finger: usize,
    pub clearance: f64,
}

pub fn request(params: &Value) -> Result<Request, PlanError> {
    require_object(params)?;
    let size_by = choice(params, "size_by", "count", &["count", "width"])?;
    let first = choice(params, "first_finger", "first", &["first", "second"])?;
    Ok(Request {
        boards: boards::two_boards(params, "boards")?,
        by_width: size_by == "width",
        fingers: integer(params, "fingers", 5, (2, 100))?,
        finger_width: number(params, "finger_width", 20.0, (2.0, 500.0))?,
        first_finger: usize::from(first == "second"),
        clearance: clearance(params)?,
    })
}

/// The finger count and width for a joint `length` long.
pub fn layout(r: &Request, length: f64) -> Result<(u32, f64), PlanError> {
    let n = if r.by_width {
        let n = (length / r.finger_width).round();
        if n < 2.0 {
            return Err(field(
                "finger_width",
                format!(
                    "is too wide for the joint: it is {} mm long, so make the fingers at most {} mm",
                    round_to(length, 2),
                    round_to(length / 1.5, 2)
                ),
            ));
        }
        // At least 2 and at most the joint length over 2 mm, so it fits a u32.
        n.min(1e6) as u32
    } else {
        r.fingers
    };
    let width = length / f64::from(n);
    if width - r.clearance < MIN_FINGER {
        return Err(field(
            if r.by_width {
                "finger_width"
            } else {
                "fingers"
            },
            format!(
                "too many fingers for the width: {n} fingers along {} mm leave {} mm each after the clearance, at least {MIN_FINGER} mm are needed",
                round_to(length, 2),
                round_to(width - r.clearance, 2)
            ),
        ));
    }
    Ok((n, width))
}

/// The slots cut into each board: `(board index, e-range)`.
pub fn slots(r: &Request, e0: f64, length: f64, n: u32, width: f64) -> Vec<(usize, [f64; 2])> {
    let half = r.clearance / 2.0;
    let e1 = e0 + length;
    (0..n)
        .map(|i| {
            let owner = (r.first_finger + i as usize) % 2;
            let lo = (e0 + f64::from(i) * width - half).max(e0);
            let hi = (e0 + f64::from(i + 1) * width + half).min(e1);
            // The finger belongs to `owner`; the other board gets the slot.
            (1 - owner, [lo, hi])
        })
        .collect()
}

pub struct Plan {
    pub steps: Vec<Step>,
    pub fingers: u32,
    pub width: f64,
    pub removed: [f64; 2],
    pub length: f64,
}

/// `c` is the corner of `boards[0]` (as `a`) and `boards[1]` (as `b`).
pub fn plan(r: &Request, c: &Corner) -> Result<Plan, PlanError> {
    let g = c.region;
    let length = g.size(c.e);
    let (n, width) = layout(r, length)?;
    let mut steps = Vec::new();
    let mut removed = [0.0; 2];
    let section = g.size(c.u) * g.size(c.v);
    for (k, (board, e)) in slots(r, g.min[c.e], length, n, width)
        .into_iter()
        .enumerate()
    {
        let mut ranges = [[0.0; 2]; 3];
        ranges[c.e] = e;
        if board == 0 {
            // Board a: full across v, ends along u.
            ranges[c.v] = reach(g.min[c.v], g.max[c.v]);
            ranges[c.u] = overrun(g.min[c.u], g.max[c.u], c.a_end);
        } else {
            ranges[c.u] = reach(g.min[c.u], g.max[c.u]);
            ranges[c.v] = overrun(g.min[c.v], g.max[c.v], c.b_end);
        }
        if let (Some(name), Some(sum)) = (r.boards.get(board), removed.get_mut(board)) {
            *sum += section * (e[1] - e[0]);
            steps.push(cut_box(
                name,
                &block(ranges),
                &format!("Box joint slot {}", k + 1),
            ));
        }
    }
    Ok(Plan {
        steps,
        fingers: n,
        width,
        removed,
        length,
    })
}

pub fn reply(r: &Request, c: &Corner, p: &Plan) -> Value {
    json!({
        "joint": "box",
        "boards": r.boards,
        "corner_axis": boards::AXES.get(c.e).copied().unwrap_or("?"),
        "joint_length": round(p.length),
        "fingers": p.fingers,
        "finger_width": round_to(p.width, 4),
        "clearance": r.clearance,
        "first_finger": r.boards.get(r.first_finger),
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
    use crate::boards::corner;
    use crate::boards::tests::{front, side};

    fn req(extra: Value) -> Request {
        let mut p = json!({"boards": ["Side", "Front"]});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        request(&p).unwrap()
    }

    #[test]
    fn requests_read_their_fields() {
        let r = req(json!({}));
        assert_eq!(
            (r.fingers, r.by_width, r.first_finger, r.clearance),
            (5, false, 0, 0.15)
        );
        let w = req(
            json!({"size_by": "width", "finger_width": 12, "first_finger": "second", "made_for": "wood"}),
        );
        assert_eq!(
            (w.by_width, w.finger_width, w.first_finger, w.clearance),
            (true, 12.0, 1, 0.0)
        );
        assert!(request(&json!({"boards": ["A", "B"], "fingers": 1})).is_err());
        assert!(request(&json!({"boards": ["A", "B"], "fingers": 2.5})).is_err());
        assert!(request(&json!({"boards": ["A", "B"], "size_by": "pitch"})).is_err());
        assert!(request(&json!({"boards": ["A"]})).is_err());
        assert!(request(&json!(3)).is_err());
    }

    #[test]
    fn layout_by_count_and_by_width() {
        assert_eq!(layout(&req(json!({})), 100.0), Ok((5, 20.0)));
        let w = req(json!({"size_by": "width", "finger_width": 12}));
        // 100 / 12 = 8.33: 8 fingers of 12.5 mm.
        assert_eq!(layout(&w, 100.0), Ok((8, 12.5)));
        let wide = req(json!({"size_by": "width", "finger_width": 80}));
        assert!(layout(&wide, 100.0).is_err());
    }

    #[test]
    fn too_many_fingers_for_the_width() {
        let r = req(json!({"fingers": 60}));
        let Err(PlanError::Field { field, reason }) = layout(&r, 100.0) else {
            panic!("60 fingers on 100 mm must be refused");
        };
        assert_eq!(field, "fingers");
        assert!(reason.starts_with("too many fingers for the width"));
        // 2.15 mm fingers less 0.15 mm clearance leave exactly 2 mm: still allowed.
        let edge = req(json!({"fingers": 46}));
        assert!(layout(&edge, 46.0 * 2.15).is_ok());
    }

    #[test]
    fn slots_alternate_and_widen_by_half_the_clearance() {
        let r = req(json!({}));
        let s = slots(&r, 0.0, 100.0, 5, 20.0);
        let boards: Vec<usize> = s.iter().map(|(b, _)| *b).collect();
        // Side (0) has the first finger, so Front (1) gets slots 1, 3, 5.
        assert_eq!(boards, vec![1, 0, 1, 0, 1]);
        assert_eq!(s[0].1, [0.0, 20.075]);
        assert!((s[1].1[0] - 19.925).abs() < 1e-9 && (s[1].1[1] - 40.075).abs() < 1e-9);
        assert_eq!(s[4].1, [79.925, 100.0]);
        let second = req(json!({"first_finger": "second"}));
        assert_eq!(slots(&second, 0.0, 100.0, 5, 20.0)[0].0, 0);
    }

    #[test]
    fn the_test_corner_removes_the_slot_volumes() {
        let r = req(json!({}));
        let c = corner(&side(), &front()).unwrap();
        let p = plan(&r, &c).unwrap();
        assert_eq!(p.steps.len(), 5);
        // Front loses 20.075 + 20.15 + 20.075 mm of the 18 x 18 corner, Side 2 x 20.15 mm.
        assert!((p.removed[1] - 324.0 * 60.3).abs() < 1e-6);
        assert!((p.removed[0] - 324.0 * 40.3).abs() < 1e-6);
        let first = &p.steps[0].params;
        assert_eq!(first["targets"], json!(["Front"]));
        // Front's slot runs past its outside faces along X and at its end along Y.
        assert_eq!(first["corner"], json!([-1.0, -1.0, 0.0]));
        assert_eq!(first["length"], json!(20.0));
        assert_eq!(first["width"], json!(19.0));
        let second = &p.steps[1].params;
        assert_eq!(second["targets"], json!(["Side"]));
        assert_eq!(second["corner"], json!([-1.0, -1.0, 19.925]));
        assert_eq!(second["width"], json!(20.0));
        assert_eq!(second["length"], json!(19.0));
        let reply = reply(&r, &c, &p);
        assert_eq!(reply["fingers"], json!(5));
        assert_eq!(reply["corner_axis"], json!("Z"));
        assert_eq!(reply["removed_mm3"]["first"], json!(13057.2));
    }
}
