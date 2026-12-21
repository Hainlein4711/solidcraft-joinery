//! Boards: the two picked bodies, the check that each is an axis-aligned rectangular board, and
//! how two boards meet (a corner where they overlap, a butt where they touch, a flush crossing).
//! Pure maths on bounding boxes and face lists; no host calls.

use serde_json::{Value, json};

use crate::common::{PlanError, Step, field, round, step};

/// Two coordinates closer than this are the same, mm.
pub const TOL: f64 = 1e-4;
/// How far a cut runs past a board's outside face, so no cut face lies on a board face.
pub const OVERRUN: f64 = 1.0;
pub const AXES: [&str; 3] = ["X", "Y", "Z"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bbox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bbox {
    pub fn size(&self, k: usize) -> f64 {
        self.max[k] - self.min[k]
    }
    pub fn volume(&self) -> f64 {
        self.size(0) * self.size(1) * self.size(2)
    }
    pub fn center(&self, k: usize) -> f64 {
        (self.min[k] + self.max[k]) / 2.0
    }
}

/// A body as `inspect.measure` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub name: String,
    pub bbox: Bbox,
    pub volume: f64,
}

fn point(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    let mut p = [0.0; 3];
    for (slot, x) in p.iter_mut().zip(a) {
        *slot = x.as_f64().filter(|x| x.is_finite())?;
    }
    Some(p)
}

/// Every body in an `inspect.measure` reply that has a name and a bounding box.
pub fn bodies(measure: &Value) -> Vec<Body> {
    measure
        .get("bodies")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|b| {
                    let bbox = b.get("bbox")?;
                    Some(Body {
                        name: b.get("name")?.as_str()?.to_string(),
                        bbox: Bbox {
                            min: point(bbox.get("min"))?,
                            max: point(bbox.get("max"))?,
                        },
                        volume: b.get("volume_mm3").and_then(Value::as_f64).unwrap_or(0.0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The body name one pick names: a name, a body reference, or a face or edge of a body.
pub fn pick_name(pick: &Value) -> Option<String> {
    match pick {
        Value::String(name) => Some(name.as_str()),
        Value::Object(_) => match pick.get("type").and_then(Value::as_str) {
            Some("body") => pick.get("name").and_then(Value::as_str),
            Some("face") | Some("edge") => pick.get("body").and_then(Value::as_str),
            _ => None,
        },
        _ => None,
    }
    .filter(|n| !n.is_empty())
    .map(str::to_string)
}

/// The two boards picked in `key`, in pick order.
pub fn two_boards(params: &Value, key: &'static str) -> Result<[String; 2], PlanError> {
    let list = match params.get(key) {
        Some(Value::Array(a)) => a,
        _ => return Err(field(key, "pick two boards")),
    };
    let names: Vec<String> = list
        .iter()
        .map(|p| pick_name(p).ok_or_else(|| field(key, "pick bodies only")))
        .collect::<Result<_, _>>()?;
    match names.as_slice() {
        [a, b] if a == b => Err(field(key, "pick two different boards")),
        [a, b] => Ok([a.clone(), b.clone()]),
        _ => Err(field(key, "pick exactly two boards")),
    }
}

/// The picked bodies' names, or `None` when nothing is picked.
pub fn picked_names(params: &Value, key: &'static str) -> Result<Option<Vec<String>>, PlanError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) if a.is_empty() => Ok(None),
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| pick_name(p).ok_or_else(|| field(key, "pick bodies only")))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(field(key, "must be a list of bodies")),
    }
}

pub fn find<'a>(all: &'a [Body], name: &str, key: &'static str) -> Result<&'a Body, PlanError> {
    all.iter()
        .find(|b| b.name == name)
        .ok_or_else(|| field(key, format!("no body named `{name}` in the design")))
}

/// Whether a body fills its bounding box: a plain rectangular block, no face list needed.
pub fn fills_box(body: &Body) -> bool {
    let full = body.bbox.volume();
    full > 0.0 && (body.volume - full).abs() <= 1e-6 * full.max(1.0)
}

/// A planar face from `model.faces`: its outward normal and a point on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    pub normal: [f64; 3],
    pub point: [f64; 3],
}

/// The planar faces in a `model.faces` reply.
pub fn planar_faces(reply: &Value) -> Vec<Face> {
    reply
        .get("faces")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|f| f.get("surface_type").and_then(Value::as_str) == Some("plane"))
                .filter_map(|f| {
                    Some(Face {
                        normal: point(f.get("plane_normal"))?,
                        point: point(f.get("point"))?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a body is an axis-aligned rectangular board: each of its bounding box's six sides holds
/// a flat face of the body, facing out along that axis. A plain block passes, and so does a board
/// whose ends were jointed before; a cylinder, a sphere or a turned board does not.
pub fn is_board(body: &Body, faces: &[Face]) -> bool {
    if body.bbox.volume() <= 0.0 {
        return false;
    }
    (0..3).all(|k| {
        [(-1.0, body.bbox.min[k]), (1.0, body.bbox.max[k])]
            .iter()
            .all(|&(sign, plane)| {
                faces.iter().any(|f| {
                    (0..3).all(|j| {
                        let want = if j == k { sign } else { 0.0 };
                        (f.normal[j] - want).abs() < 1e-6
                    }) && (f.point[k] - plane).abs() < TOL
                })
            })
    })
}

pub fn not_a_board(name: &str) -> String {
    format!(
        "`{name}` is not a rectangular board: Joinery works on boards that are boxes square to the X, Y and Z axes"
    )
}

/// One end of an interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Min,
    Max,
}

/// How the overlap of two boards sits in one board, along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rel {
    /// The overlap spans the board's whole extent.
    Full,
    /// The overlap reaches one end of the board.
    End(End),
    /// The overlap lies inside the board.
    Inner,
}

fn relation(board: &Bbox, region: &Bbox, k: usize) -> Rel {
    let lo = (region.min[k] - board.min[k]).abs() < TOL;
    let hi = (region.max[k] - board.max[k]).abs() < TOL;
    match (lo, hi) {
        (true, true) => Rel::Full,
        (true, false) => Rel::End(End::Min),
        (false, true) => Rel::End(End::Max),
        (false, false) => Rel::Inner,
    }
}

/// How two boxes meet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Meeting {
    /// Apart, or touching only along an edge or at a corner point.
    Apart,
    /// Face to face: the overlap is flat across `axis`.
    Touch { axis: usize, region: Bbox },
    /// The boxes share a volume.
    Overlap(Bbox),
}

pub fn meeting(a: &Bbox, b: &Bbox) -> Meeting {
    let mut region = Bbox {
        min: [0.0; 3],
        max: [0.0; 3],
    };
    let mut flat = Vec::new();
    for k in 0..3 {
        region.min[k] = a.min[k].max(b.min[k]);
        region.max[k] = a.max[k].min(b.max[k]);
        let extent = region.size(k);
        if extent < -TOL {
            return Meeting::Apart;
        }
        if extent <= TOL {
            flat.push(k);
        }
    }
    match flat.as_slice() {
        [] => Meeting::Overlap(region),
        [axis] => {
            region.max[*axis] = region.min[*axis];
            Meeting::Touch {
                axis: *axis,
                region,
            }
        }
        _ => Meeting::Apart,
    }
}

/// A corner where the end of board `a` (along `u`) and the end of board `b` (along `v`) overlap,
/// both running to the outside of the corner; `e` runs along the corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub u: usize,
    pub v: usize,
    pub e: usize,
    /// The end of `a` (along `u`) at the corner: the outside.
    pub a_end: End,
    /// The end of `b` (along `v`) at the corner: the outside.
    pub b_end: End,
    pub region: Bbox,
}

pub const APART: &str = "the boards do not touch: move them together first";
pub const ONLY_TOUCH: &str = "the boards only touch: let both boards run to the outside of the corner, so they overlap there";
pub const NOT_A_CORNER: &str = "the boards do not meet at a corner: the end of each board must overlap the end of the other, both running to the outside of the corner";

/// The corner two boards meet at, or why they do not.
pub fn corner(a: &Bbox, b: &Bbox) -> Result<Corner, PlanError> {
    let region = match meeting(a, b) {
        Meeting::Apart => return Err(field("boards", APART)),
        Meeting::Touch { .. } => return Err(field("boards", ONLY_TOUCH)),
        Meeting::Overlap(r) => r,
    };
    let ra = [0, 1, 2].map(|k| relation(a, &region, k));
    let rb = [0, 1, 2].map(|k| relation(b, &region, k));
    let mut best: Option<Corner> = None;
    for (u, v) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)] {
        let e = 3 - u - v;
        if let (Rel::End(a_end), Rel::Full, Rel::End(b_end), Rel::Full) =
            (ra[u], rb[u], rb[v], ra[v])
        {
            let c = Corner {
                u,
                v,
                e,
                a_end,
                b_end,
                region,
            };
            if best.is_none_or(|old| region.size(e) > region.size(old.e)) {
                best = Some(c);
            }
        }
    }
    best.ok_or_else(|| field("boards", NOT_A_CORNER))
}

/// Two flush boards that cross or meet: both span the overlap's whole extent along `n` (their
/// thickness); `b` spans it along `u`, `a` along `v`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    pub n: usize,
    pub u: usize,
    pub v: usize,
    pub region: Bbox,
}

pub const NOT_FLUSH: &str =
    "the boards must lie flush where they cross: the same thickness, with their faces level";
pub const NOT_CROSSING: &str =
    "the boards do not cross: each board must run right across the other one's width";

pub fn crossing(a: &Bbox, b: &Bbox) -> Result<Crossing, PlanError> {
    let region = match meeting(a, b) {
        Meeting::Apart => return Err(field("boards", APART)),
        Meeting::Touch { .. } => {
            return Err(field(
                "boards",
                "the boards only touch: place them so they overlap where they cross",
            ));
        }
        Meeting::Overlap(r) => r,
    };
    let ra = [0, 1, 2].map(|k| relation(a, &region, k));
    let rb = [0, 1, 2].map(|k| relation(b, &region, k));
    let mut flush = false;
    for n in 0..3 {
        if ra[n] != Rel::Full || rb[n] != Rel::Full {
            continue;
        }
        flush = true;
        let (p, q) = ((n + 1) % 3, (n + 2) % 3);
        for (u, v) in [(p, q), (q, p)] {
            if rb[u] == Rel::Full && ra[u] != Rel::Full && ra[v] == Rel::Full && rb[v] != Rel::Full
            {
                return Ok(Crossing { n, u, v, region });
            }
        }
    }
    Err(field(
        "boards",
        if flush { NOT_CROSSING } else { NOT_FLUSH },
    ))
}

/// A butt joint: the boards touch face to face across `n`; `p` runs across the contact (its
/// shorter side) and `q` along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Butt {
    pub n: usize,
    pub p: usize,
    pub q: usize,
    /// Where the contact lies along `n`.
    pub at: f64,
    pub region: Bbox,
}

pub fn butt(a: &Bbox, b: &Bbox) -> Result<Butt, PlanError> {
    match meeting(a, b) {
        Meeting::Apart => Err(field("boards", APART)),
        Meeting::Overlap(_) => Err(field(
            "boards",
            "the boards overlap: for a dowel joint the end or edge of one board must butt against the other",
        )),
        Meeting::Touch { axis, region } => {
            let (s, t) = ((axis + 1) % 3, (axis + 2) % 3);
            let (p, q) = if region.size(s) <= region.size(t) {
                (s, t)
            } else {
                (t, s)
            };
            Ok(Butt {
                n: axis,
                p,
                q,
                at: region.min[axis],
                region,
            })
        }
    }
}

/// An axis-aligned block given per axis as [min, max].
pub fn block(ranges: [[f64; 2]; 3]) -> Bbox {
    Bbox {
        min: ranges.map(|r| r[0]),
        max: ranges.map(|r| r[1]),
    }
}

/// A `solid.box` cut of `block` from the body `target`.
pub fn cut_box(target: &str, b: &Bbox, name: &str) -> Step {
    step(
        "solid.box",
        json!({
            "corner": b.min.map(round),
            "length": round(b.size(0)),
            "width": round(b.size(1)),
            "height": round(b.size(2)),
            "operation": "cut",
            "targets": [target],
            "name": name,
        }),
    )
}

/// The range `[lo, hi]` run past its `outer` end by [`OVERRUN`].
pub fn overrun(lo: f64, hi: f64, outer: End) -> [f64; 2] {
    match outer {
        End::Min => [lo - OVERRUN, hi],
        End::Max => [lo, hi + OVERRUN],
    }
}

pub fn reach(lo: f64, hi: f64) -> [f64; 2] {
    [lo - OVERRUN, hi + OVERRUN]
}

pub const RERUN: &str = "SolidCraft does not re-run plugin tools: when the boards change, undo this joint and run it again.";

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn bb(min: [f64; 3], max: [f64; 3]) -> Bbox {
        Bbox { min, max }
    }

    /// The test design: Side along X, Front along Y, overlapping at the corner at the origin.
    pub fn side() -> Bbox {
        bb([0.0, 0.0, 0.0], [200.0, 18.0, 100.0])
    }
    pub fn front() -> Bbox {
        bb([0.0, 0.0, 0.0], [18.0, 150.0, 100.0])
    }

    #[test]
    fn bodies_are_read_from_measure() {
        let m = json!({"bodies": [
            {"name": "A", "bbox": {"min": [0, 0, 0], "max": [1, 2, 3]}, "volume_mm3": 6.0},
            {"name": "B", "bbox": {"min": [0, 0], "max": [1, 2, 3]}},
            {"bbox": {"min": [0, 0, 0], "max": [1, 2, 3]}}
        ]});
        let all = bodies(&m);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "A");
        assert!(fills_box(&all[0]));
        assert!(bodies(&json!({})).is_empty());
        assert!(find(&all, "A", "boards").is_ok());
        assert!(find(&all, "Z", "boards").is_err());
    }

    #[test]
    fn picks_name_two_different_boards() {
        let p = json!({"boards": [{"type": "body", "name": "A"}, "B"]});
        assert_eq!(
            two_boards(&p, "boards"),
            Ok(["A".to_string(), "B".to_string()])
        );
        let face = json!({"boards": [{"type": "face", "body": "A", "point": [0, 0, 0]}, "B"]});
        assert!(two_boards(&face, "boards").is_ok());
        assert!(two_boards(&json!({"boards": ["A", "A"]}), "boards").is_err());
        assert!(two_boards(&json!({"boards": ["A"]}), "boards").is_err());
        assert!(two_boards(&json!({"boards": ["A", "B", "C"]}), "boards").is_err());
        assert!(two_boards(&json!({"boards": ["A", 3]}), "boards").is_err());
        assert!(two_boards(&json!({}), "boards").is_err());
        assert_eq!(picked_names(&json!({}), "bodies"), Ok(None));
        assert_eq!(picked_names(&json!({"bodies": []}), "bodies"), Ok(None));
        assert_eq!(
            picked_names(&json!({"bodies": ["A"]}), "bodies"),
            Ok(Some(vec!["A".to_string()]))
        );
        assert!(picked_names(&json!({"bodies": "A"}), "bodies").is_err());
    }

    fn box_faces(b: &Bbox) -> Vec<Face> {
        let mut out = Vec::new();
        for k in 0..3 {
            for (sign, at) in [(-1.0, b.min[k]), (1.0, b.max[k])] {
                let mut normal = [0.0; 3];
                normal[k] = sign;
                let mut point = [b.center(0), b.center(1), b.center(2)];
                point[k] = at;
                out.push(Face { normal, point });
            }
        }
        out
    }

    #[test]
    fn a_board_has_a_flat_face_on_every_side() {
        let body = Body {
            name: "A".into(),
            bbox: side(),
            volume: 1.0,
        };
        let faces = box_faces(&side());
        assert!(is_board(&body, &faces));
        // A cylinder standing on Z has flat faces only at its ends.
        let ends: Vec<Face> = faces
            .iter()
            .copied()
            .filter(|f| f.normal[2] != 0.0)
            .collect();
        assert!(!is_board(&body, &ends));
        // A face pointing out of the box but off its side does not count.
        let mut moved = faces.clone();
        moved[0].point[0] += 5.0;
        assert!(!is_board(&body, &moved));
        let reply = json!({"faces": [
            {"surface_type": "plane", "plane_normal": [0, 0, 1], "point": [1, 1, 1]},
            {"surface_type": "cylinder", "plane_normal": [0, 0, 1], "point": [1, 1, 1]}
        ]});
        assert_eq!(planar_faces(&reply).len(), 1);
    }

    #[test]
    fn the_test_corner_is_found() {
        let c = corner(&side(), &front()).unwrap();
        assert_eq!((c.u, c.v, c.e), (0, 1, 2));
        assert_eq!((c.a_end, c.b_end), (End::Min, End::Min));
        assert_eq!(c.region, bb([0.0, 0.0, 0.0], [18.0, 18.0, 100.0]));
        // Swapping the boards swaps the axes.
        let s = corner(&front(), &side()).unwrap();
        assert_eq!((s.u, s.v, s.e), (1, 0, 2));
    }

    #[test]
    fn a_corner_at_the_far_ends() {
        let a = bb([0.0, 132.0, 0.0], [200.0, 150.0, 100.0]);
        let b = bb([182.0, 0.0, 0.0], [200.0, 150.0, 100.0]);
        let c = corner(&a, &b).unwrap();
        assert_eq!((c.u, c.v, c.a_end, c.b_end), (0, 1, End::Max, End::Max));
    }

    #[test]
    fn boards_that_do_not_make_a_corner_are_refused() {
        let far = bb([300.0, 0.0, 0.0], [318.0, 150.0, 100.0]);
        assert_eq!(corner(&side(), &far), Err(field("boards", APART)));
        let butted = bb([0.0, 18.0, 0.0], [18.0, 150.0, 100.0]);
        assert_eq!(corner(&side(), &butted), Err(field("boards", ONLY_TOUCH)));
        // A T: the second board sits in the middle of the first.
        let tee = bb([90.0, 0.0, 0.0], [108.0, 150.0, 100.0]);
        assert_eq!(corner(&side(), &tee), Err(field("boards", NOT_A_CORNER)));
        // Touching along an edge only.
        let edge = bb([200.0, 18.0, 0.0], [300.0, 40.0, 100.0]);
        assert_eq!(meeting(&side(), &edge), Meeting::Apart);
    }

    #[test]
    fn flush_crossings() {
        let a = bb([0.0, 40.0, 0.0], [200.0, 80.0, 18.0]);
        let b = bb([80.0, 0.0, 0.0], [120.0, 150.0, 18.0]);
        let c = crossing(&a, &b).unwrap();
        assert_eq!((c.n, c.u, c.v), (2, 0, 1));
        assert_eq!(c.region, bb([80.0, 40.0, 0.0], [120.0, 80.0, 18.0]));
        let thick = bb([80.0, 0.0, 0.0], [120.0, 150.0, 22.0]);
        assert_eq!(crossing(&a, &thick), Err(field("boards", NOT_FLUSH)));
        // The corner design: boards on edge, flush along Z.
        let s = crossing(&side(), &front()).unwrap();
        assert_eq!(s.n, 2);
        // Same board twice over: nothing crosses.
        assert_eq!(crossing(&a, &a), Err(field("boards", NOT_CROSSING)));
    }

    #[test]
    fn butt_contacts() {
        let butted = bb([0.0, 18.0, 0.0], [18.0, 150.0, 100.0]);
        let j = butt(&side(), &butted).unwrap();
        assert_eq!((j.n, j.p, j.q, j.at), (1, 0, 2, 18.0));
        assert!(butt(&side(), &front()).is_err());
        assert!(butt(&side(), &bb([0.0, 30.0, 0.0], [18.0, 150.0, 100.0])).is_err());
    }

    #[test]
    fn cut_boxes_and_overruns() {
        let s = cut_box("A", &block([[0.0, 1.0], [2.0, 4.0], [0.0, 3.0]]), "Cut");
        assert_eq!(s.params["corner"], json!([0.0, 2.0, 0.0]));
        assert_eq!(s.params["width"], json!(2.0));
        assert_eq!(s.params["targets"], json!(["A"]));
        assert_eq!(overrun(0.0, 18.0, End::Min), [-1.0, 18.0]);
        assert_eq!(overrun(0.0, 18.0, End::Max), [0.0, 19.0]);
        assert_eq!(reach(0.0, 18.0), [-1.0, 19.0]);
    }
}
