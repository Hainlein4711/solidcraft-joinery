//! Through dovetail at a corner where two boards overlap. The tail profile lies on the tail
//! board's face (the plane across the tail board's thickness): tails widen towards the tail
//! board's end by the slope. The tail board loses the pins between its tails, the pin board loses
//! the sockets the tails go in; both are sketched and cut by extrusion through the tail board's
//! thickness, so the geometry is exact. The sockets are widened by the clearance on each side.

use serde_json::{Value, json};

use crate::boards::{self, Corner, End, OVERRUN, RERUN};
use crate::common::{
    PlanError, SKETCH_CREATE, Step, boolean, choice, clearance, field, integer, number,
    require_object, round, round_to, sketch_ref, step,
};

/// The narrowest tail end and pin end left, mm.
pub const MIN_TAIL: f64 = 2.0;
pub const MIN_PIN: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub boards: [String; 2],
    /// Index into `boards` of the tail board.
    pub tail: usize,
    pub angle_deg: f64,
    pub tails: u32,
    pub pin_width: f64,
    pub half_pins: bool,
    pub clearance: f64,
}

pub fn slope_angle(slope: &str, custom: f64) -> f64 {
    match slope {
        "1:6" => (1.0f64 / 6.0).atan().to_degrees(),
        "1:8" => (1.0f64 / 8.0).atan().to_degrees(),
        _ => custom,
    }
}

pub fn request(params: &Value) -> Result<Request, PlanError> {
    require_object(params)?;
    let tail = choice(params, "tail_board", "first", &["first", "second"])?;
    let slope = choice(params, "slope", "1:6", &["1:6", "1:8", "custom"])?;
    let custom = number(params, "angle", 9.5, (3.0, 20.0))?;
    Ok(Request {
        boards: boards::two_boards(params, "boards")?,
        tail: usize::from(tail == "second"),
        angle_deg: slope_angle(&slope, custom),
        tails: integer(params, "tails", 3, (1, 30))?,
        pin_width: number(params, "pin_width", 6.0, (2.0, 100.0))?,
        half_pins: boolean(params, "half_pins", true)?,
        clearance: clearance(params)?,
    })
}

/// One tail: its left and right sides at the tail board's inner face (`in`) and end (`out`),
/// along the corner, clipped to the joint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tail {
    pub left: [f64; 2],
    pub right: [f64; 2],
}

/// Tail width at the end, and the tails, for a joint from `e0` to `e1`, `depth` deep.
pub fn layout(r: &Request, e0: f64, e1: f64, depth: f64) -> Result<(f64, Vec<Tail>), PlanError> {
    let length = e1 - e0;
    let n = r.tails;
    if !r.half_pins && n < 2 {
        return Err(field(
            "tails",
            "without half-pins at the edges a joint needs at least two tails",
        ));
    }
    let pitch = if r.half_pins {
        length / f64::from(n)
    } else {
        length / f64::from(n - 1)
    };
    let wide = pitch - r.pin_width;
    let shift = depth * r.angle_deg.to_radians().tan();
    if wide - 2.0 * shift < MIN_TAIL {
        return Err(field(
            "tails",
            format!(
                "too many tails for the width: {n} tails with {} mm pins along {} mm leave tails {} mm wide at their narrow end, at least {MIN_TAIL} mm are needed",
                round_to(r.pin_width, 2),
                round_to(length, 2),
                round_to(wide - 2.0 * shift, 2)
            ),
        ));
    }
    let side_clearance = r.clearance / r.angle_deg.to_radians().cos();
    if r.pin_width / 2.0 - side_clearance < MIN_PIN {
        return Err(field(
            "pin_width",
            format!(
                "is too narrow for the clearance: the pins need to be at least {} mm wide",
                round_to(2.0 * (MIN_PIN + side_clearance), 2)
            ),
        ));
    }
    let tails = (0..n)
        .map(|i| {
            let c = if r.half_pins {
                e0 + (f64::from(i) + 0.5) * pitch
            } else {
                e0 + f64::from(i) * pitch
            };
            let (a, b) = (wide / 2.0, wide / 2.0 - shift);
            Tail {
                left: [(c - b).max(e0), (c - a).max(e0)],
                right: [(c + b).min(e1), (c + a).min(e1)],
            }
        })
        .collect();
    Ok((wide, tails))
}

/// The pins between the tails (what the tail board loses): left and right boundaries, `[in, out]`.
pub fn pins(tails: &[Tail], e0: f64, e1: f64) -> Vec<([f64; 2], [f64; 2])> {
    let mut lefts = vec![[e0, e0]];
    lefts.extend(tails.iter().map(|t| t.right));
    let mut rights: Vec<[f64; 2]> = tails.iter().map(|t| t.left).collect();
    rights.push([e1, e1]);
    lefts
        .into_iter()
        .zip(rights)
        .filter(|(l, r)| r[0] - l[0] > 1e-9 || r[1] - l[1] > 1e-9)
        .collect()
}

/// The sockets in the pin board: the tails widened by `side` on each side, clipped to the joint.
pub fn sockets(tails: &[Tail], side: f64, e0: f64, e1: f64) -> Vec<([f64; 2], [f64; 2])> {
    tails
        .iter()
        .map(|t| {
            (
                t.left.map(|x| (x - side).max(e0)),
                t.right.map(|x| (x + side).min(e1)),
            )
        })
        .collect()
}

/// A region between a left and right boundary, from `v_in` to `v_out`, run on past `v_out` by
/// `beyond_out` and before `v_in` by `beyond_in` (straight, in the direction away from the joint).
/// Points are (v, e).
pub fn polygon(
    region: &([f64; 2], [f64; 2]),
    v_in: f64,
    v_out: f64,
    beyond_in: f64,
    beyond_out: f64,
) -> Vec<[f64; 2]> {
    let (l, r) = region;
    let dir = if v_out >= v_in { 1.0 } else { -1.0 };
    let far = v_out + dir * beyond_out;
    let near = v_in - dir * beyond_in;
    let mut pts = Vec::new();
    if beyond_in > 0.0 {
        pts.push([near, l[0]]);
    }
    pts.extend([
        [v_in, l[0]],
        [v_out, l[1]],
        [far, l[1]],
        [far, r[1]],
        [v_out, r[1]],
        [v_in, r[0]],
    ]);
    if beyond_in > 0.0 {
        pts.push([near, r[0]]);
    }
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    pts
}

/// The area between the boundaries over the joint's depth.
pub fn area(region: &([f64; 2], [f64; 2]), depth: f64) -> f64 {
    let (l, r) = region;
    depth * ((r[0] - l[0]) + (r[1] - l[1])) / 2.0
}

/// Sketch coordinates of a (v, e) point on a plane square to `u`, whose sketch x and y run along
/// the next two axes in turn (so its normal is +u).
pub fn to_sketch(c: &Corner, v: f64, e: f64) -> [f64; 2] {
    let mut w = [0.0; 3];
    if let Some(slot) = w.get_mut(c.v) {
        *slot = v;
    }
    if let Some(slot) = w.get_mut(c.e) {
        *slot = e;
    }
    [
        round(w.get((c.u + 1) % 3).copied().unwrap_or(0.0)),
        round(w.get((c.u + 2) % 3).copied().unwrap_or(0.0)),
    ]
}

fn unit(k: usize) -> [f64; 3] {
    let mut a = [0.0; 3];
    if let Some(slot) = a.get_mut(k) {
        *slot = 1.0;
    }
    a
}

/// The steps for one cut: a sketch on the plane square to `u` at `start`, the polygons, and an
/// extrusion of `distance` along +u that cuts `target`.
fn cut(
    c: &Corner,
    sketch: usize,
    start: f64,
    distance: f64,
    polygons: &[Vec<[f64; 2]>],
    target: &str,
    name: &str,
) -> Vec<Step> {
    let mut origin = [0.0; 3];
    if let Some(slot) = origin.get_mut(c.u) {
        *slot = round(start);
    }
    let mut steps = vec![step(
        SKETCH_CREATE,
        json!({
            "plane": {"origin": origin, "x_dir": unit((c.u + 1) % 3), "y_dir": unit((c.u + 2) % 3)},
            "name": format!("{name} sketch"),
        }),
    )];
    for poly in polygons {
        let points: Vec<[f64; 2]> = poly.iter().map(|p| to_sketch(c, p[0], p[1])).collect();
        steps.push(step(
            "sketch.line",
            json!({"sketch": sketch_ref(sketch), "points": points, "closed": true}),
        ));
    }
    steps.push(step("sketch.finish", json!({"sketch": sketch_ref(sketch)})));
    steps.push(step(
        "solid.extrude",
        json!({
            "sketch": sketch_ref(sketch),
            "distance": round(distance),
            "operation": "cut",
            "targets": [target],
            "name": name,
        }),
    ));
    steps
}

pub struct Plan {
    pub steps: Vec<Step>,
    pub tail_width: f64,
    /// Removed from the tail board and from the pin board.
    pub removed_tail: f64,
    pub removed_pin: f64,
}

/// `c` is the corner of the pin board (as `a`) and the tail board (as `b`).
pub fn plan(r: &Request, c: &Corner) -> Result<Plan, PlanError> {
    let g = c.region;
    let (e0, e1) = (g.min[c.e], g.max[c.e]);
    let depth = g.size(c.v);
    let (v_in, v_out) = match c.b_end {
        End::Max => (g.min[c.v], g.max[c.v]),
        End::Min => (g.max[c.v], g.min[c.v]),
    };
    let (wide, tails) = layout(r, e0, e1, depth)?;
    let side = r.clearance / r.angle_deg.to_radians().cos();
    let pin_regions = pins(&tails, e0, e1);
    let socket_regions = sockets(&tails, side, e0, e1);
    let thickness = g.size(c.u);
    let removed_tail = pin_regions.iter().map(|p| area(p, depth)).sum::<f64>() * thickness;
    let removed_pin = socket_regions.iter().map(|p| area(p, depth)).sum::<f64>() * thickness;
    let tail_name = r.boards.get(r.tail).map(String::as_str).unwrap_or("");
    let pin_name = r.boards.get(1 - r.tail).map(String::as_str).unwrap_or("");
    let pin_polys: Vec<_> = pin_regions
        .iter()
        .map(|p| polygon(p, v_in, v_out, 0.0, OVERRUN))
        .collect();
    let socket_polys: Vec<_> = socket_regions
        .iter()
        .map(|p| polygon(p, v_in, v_out, OVERRUN, OVERRUN))
        .collect();
    let mut steps = cut(
        c,
        0,
        g.min[c.u] - OVERRUN,
        thickness + 2.0 * OVERRUN,
        &pin_polys,
        tail_name,
        "Dovetail pins",
    );
    // The pin board runs on along u past the joint: the sockets stop at the tail board's inside.
    let start = match c.a_end {
        End::Min => g.min[c.u] - OVERRUN,
        End::Max => g.min[c.u],
    };
    steps.extend(cut(
        c,
        1,
        start,
        thickness + OVERRUN,
        &socket_polys,
        pin_name,
        "Dovetail sockets",
    ));
    Ok(Plan {
        steps,
        tail_width: wide,
        removed_tail,
        removed_pin,
    })
}

pub fn reply(r: &Request, p: &Plan) -> Value {
    json!({
        "joint": "dovetail",
        "tail_board": r.boards.get(r.tail),
        "pin_board": r.boards.get(1 - r.tail),
        "angle_deg": round_to(r.angle_deg, 3),
        "tails": r.tails,
        "half_pins": r.half_pins,
        "tail_width": round_to(p.tail_width, 4),
        "pin_width": r.pin_width,
        "clearance": r.clearance,
        "removed_mm3": {
            "tail_board": round_to(p.removed_tail, 3),
            "pin_board": round_to(p.removed_pin, 3),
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
        let mut p = json!({"boards": ["Front", "Side"]});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        request(&p).unwrap()
    }

    #[test]
    fn slopes() {
        assert!((slope_angle("1:6", 0.0) - 9.462322208).abs() < 1e-6);
        assert!((slope_angle("1:8", 0.0) - 7.125016349).abs() < 1e-6);
        assert_eq!(slope_angle("custom", 12.0), 12.0);
        assert_eq!(req(json!({"slope": "custom", "angle": 12})).angle_deg, 12.0);
        assert!(request(&json!({"boards": ["A", "B"], "slope": "1:5"})).is_err());
        assert!(request(&json!({"boards": ["A", "B"], "angle": 30})).is_err());
        assert_eq!(req(json!({"tail_board": "second"})).tail, 1);
    }

    #[test]
    fn layout_with_half_pins() {
        // 3 tails over 100 mm: pitch 33.33, tails 27.33 wide at the end; 1:6 over 18 mm: 3 mm.
        let r = req(json!({}));
        let (wide, tails) = layout(&r, 0.0, 100.0, 18.0).unwrap();
        assert!((wide - (100.0 / 3.0 - 6.0)).abs() < 1e-9);
        assert_eq!(tails.len(), 3);
        // The first tail starts after a 3 mm half-pin at the end, 6 mm at the inside.
        assert!((tails[0].left[1] - 3.0).abs() < 1e-9);
        assert!((tails[0].left[0] - 6.0).abs() < 1e-9);
        // Pins between tails are 6 mm at the end, 12 mm at the inside.
        let gap_out = tails[1].left[1] - tails[0].right[1];
        let gap_in = tails[1].left[0] - tails[0].right[0];
        assert!((gap_out - 6.0).abs() < 1e-9 && (gap_in - 12.0).abs() < 1e-9);
        let p = pins(&tails, 0.0, 100.0);
        assert_eq!(p.len(), 4);
        // Pins and tails fill the joint.
        let filled: f64 = p.iter().map(|x| area(x, 18.0)).sum::<f64>()
            + tails
                .iter()
                .map(|t| area(&(t.left, t.right), 18.0))
                .sum::<f64>();
        assert!((filled - 1800.0).abs() < 1e-9);
    }

    #[test]
    fn layout_without_half_pins_ends_in_half_tails() {
        let r = req(json!({"half_pins": false}));
        let (_, tails) = layout(&r, 0.0, 100.0, 18.0).unwrap();
        assert_eq!(tails[0].left, [0.0, 0.0]);
        assert_eq!(tails[2].right, [100.0, 100.0]);
        assert_eq!(pins(&tails, 0.0, 100.0).len(), 2);
        let one = req(json!({"half_pins": false, "tails": 1}));
        assert!(layout(&one, 0.0, 100.0, 18.0).is_err());
    }

    #[test]
    fn too_many_tails_and_narrow_pins_are_refused() {
        let many = req(json!({"tails": 12}));
        let Err(PlanError::Field { field, reason }) = layout(&many, 0.0, 100.0, 18.0) else {
            panic!("12 tails on 100 mm must be refused");
        };
        assert_eq!(field, "tails");
        assert!(reason.starts_with("too many tails"));
        let narrow = req(json!({"pin_width": 2, "clearance": 0.5}));
        assert!(layout(&narrow, 0.0, 100.0, 18.0).is_err());
    }

    #[test]
    fn polygons_run_past_the_outside() {
        let region = ([0.0, 0.0], [6.0, 3.0]);
        let p = polygon(&region, 18.0, 0.0, 0.0, 1.0);
        assert_eq!(
            p,
            vec![
                [18.0, 0.0],
                [0.0, 0.0],
                [-1.0, 0.0],
                [-1.0, 3.0],
                [0.0, 3.0],
                [18.0, 6.0]
            ]
        );
        let both = polygon(&region, 0.0, 18.0, 1.0, 1.0);
        assert_eq!(both.len(), 8);
        assert_eq!(both[0], [-1.0, 0.0]);
        assert!((area(&region, 18.0) - 81.0).abs() < 1e-9);
    }

    #[test]
    fn the_test_corner() {
        // Side is the tail board (b), Front the pin board (a): corner(Front, Side).
        let r = req(json!({"tail_board": "second"}));
        let c = corner(&front(), &side()).unwrap();
        assert_eq!((c.u, c.v, c.e), (1, 0, 2));
        let p = plan(&r, &c).unwrap();
        // Two sketches: create, 4 pins, finish, extrude; create, 3 sockets, finish, extrude.
        assert_eq!(p.steps.len(), 7 + 6);
        // Pins and tails fill 18 x 100 mm; each tail averages 27.33 - 3 mm wide over 18 mm, so
        // the tail board loses 1800 mm2 less the tails, times its 18 mm thickness.
        let tails_area = 3.0 * (100.0 / 3.0 - 6.0 - 3.0) * 18.0;
        assert!((p.removed_tail - (1800.0 - tails_area) * 18.0).abs() < 1e-6);
        let side_c = 0.15 / r.angle_deg.to_radians().cos();
        assert!((p.removed_pin - (tails_area + 3.0 * 2.0 * side_c * 18.0) * 18.0).abs() < 1e-6);
        // Sketch plane square to Y at y = -1: sketch x is Z, y is X.
        assert_eq!(
            p.steps[0].params["plane"]["origin"],
            json!([0.0, -1.0, 0.0])
        );
        assert_eq!(p.steps[0].params["plane"]["x_dir"], json!([0.0, 0.0, 1.0]));
        assert_eq!(p.steps[6].params["distance"], json!(20.0));
        assert_eq!(p.steps[6].params["targets"], json!(["Side"]));
        assert_eq!(p.steps[12].params["targets"], json!(["Front"]));
        assert_eq!(p.steps[12].params["distance"], json!(19.0));
        assert_eq!(to_sketch(&c, 5.0, 40.0), [40.0, 5.0]);
        assert_eq!(reply(&r, &p)["tail_board"], json!("Side"));
    }
}
