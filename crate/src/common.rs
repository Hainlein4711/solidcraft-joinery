//! Parameter readers, rounding and the placeholder for sketch ids shared by every entry.

use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Field { field: &'static str, reason: String },
}

pub fn field(field: &'static str, reason: impl Into<String>) -> PlanError {
    PlanError::Field {
        field,
        reason: reason.into(),
    }
}

/// Rounds to 1e-9 mm so replies and command parameters carry no float noise.
pub fn round(v: f64) -> f64 {
    let r = (v * 1e9).round() / 1e9;
    if r == 0.0 { 0.0 } else { r }
}

/// Rounds to `places` decimals, for numbers people read.
pub fn round_to(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    let r = (v * f).round() / f;
    if r == 0.0 { 0.0 } else { r }
}

pub fn require_object(params: &Value) -> Result<(), PlanError> {
    if params.is_object() {
        Ok(())
    } else {
        Err(field("params", "must be an object"))
    }
}

/// A number in `range`; `None` when the key is missing or null.
pub fn optional_number(
    params: &Value,
    key: &'static str,
    range: (f64, f64),
) -> Result<Option<f64>, PlanError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let n = v.as_f64().ok_or_else(|| field(key, "must be a number"))?;
            if n.is_finite() && n >= range.0 && n <= range.1 {
                Ok(Some(n))
            } else {
                Err(field(
                    key,
                    format!("must be between {} and {}", range.0, range.1),
                ))
            }
        }
    }
}

pub fn number(
    params: &Value,
    key: &'static str,
    default: f64,
    range: (f64, f64),
) -> Result<f64, PlanError> {
    Ok(optional_number(params, key, range)?.unwrap_or(default))
}

/// A whole number in `range`.
pub fn integer(
    params: &Value,
    key: &'static str,
    default: u32,
    range: (u32, u32),
) -> Result<u32, PlanError> {
    let n = number(
        params,
        key,
        f64::from(default),
        (f64::from(range.0), f64::from(range.1)),
    )?;
    if n.fract() != 0.0 {
        return Err(field(key, "must be a whole number"));
    }
    // In range and whole, so the conversion is exact.
    Ok(n as u32)
}

pub fn boolean(params: &Value, key: &'static str, default: bool) -> Result<bool, PlanError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| field(key, "must be true or false")),
    }
}

pub fn choice(
    params: &Value,
    key: &'static str,
    default: &str,
    allowed: &[&str],
) -> Result<String, PlanError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default.to_string()),
        Some(v) => {
            let s = v.as_str().ok_or_else(|| field(key, "must be a string"))?;
            if allowed.contains(&s) {
                Ok(s.to_string())
            } else {
                Err(field(
                    key,
                    format!("must be one of: {}", allowed.join(", ")),
                ))
            }
        }
    }
}

/// Clearance per side: the typed value, else 0.15 mm for a print and 0 for wood.
pub fn clearance(params: &Value) -> Result<f64, PlanError> {
    let made_for = choice(params, "made_for", "print", &["print", "wood"])?;
    let default = if made_for == "wood" { 0.0 } else { 0.15 };
    number(params, "clearance", default, (0.0, 1.0))
}

/// One host command the runner sends.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub command: &'static str,
    pub params: Value,
}

pub fn step(command: &'static str, params: Value) -> Step {
    Step { command, params }
}

/// The command whose reply gives the id later steps refer to with [`sketch_ref`].
pub const SKETCH_CREATE: &str = "sketch.create";

const SKETCH_REF: &str = "$sketch";

/// A placeholder for the id of the `index`-th sketch this entry creates (counted from 0).
pub fn sketch_ref(index: usize) -> Value {
    json!({ SKETCH_REF: index })
}

/// The sketch id in a `sketch.create` reply.
pub fn sketch_id(reply: &Value) -> Option<Value> {
    match reply.get("sketch")? {
        id @ (Value::Number(_) | Value::String(_)) => Some(id.clone()),
        _ => None,
    }
}

/// Replaces every [`sketch_ref`] placeholder in `params` with the id of that sketch.
pub fn resolve_sketch_refs(params: &mut Value, sketches: &[Value]) -> Result<(), PlanError> {
    let wanted = params
        .as_object()
        .filter(|o| o.len() == 1)
        .and_then(|o| o.get(SKETCH_REF))
        .map(|v| v.as_u64().and_then(|i| usize::try_from(i).ok()));
    match wanted {
        Some(index) => {
            let id = index
                .and_then(|i| sketches.get(i))
                .ok_or_else(|| field("sketch", "refers to a sketch this entry has not made"))?;
            *params = id.clone();
            Ok(())
        }
        None => match params {
            Value::Array(items) => items
                .iter_mut()
                .try_for_each(|v| resolve_sketch_refs(v, sketches)),
            Value::Object(map) => map
                .values_mut()
                .try_for_each(|v| resolve_sketch_refs(v, sketches)),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_defaults_ranges_and_types() {
        let p = json!({"a": 2.5, "b": "x", "c": 50, "d": null});
        assert_eq!(number(&p, "a", 1.0, (0.0, 10.0)), Ok(2.5));
        assert_eq!(number(&p, "d", 1.0, (0.0, 10.0)), Ok(1.0));
        assert_eq!(number(&p, "missing", 1.0, (0.0, 10.0)), Ok(1.0));
        assert!(number(&p, "b", 1.0, (0.0, 10.0)).is_err());
        assert!(number(&p, "c", 1.0, (0.0, 10.0)).is_err());
        assert_eq!(number(&p, "c", 1.0, (0.0, 50.0)), Ok(50.0));
    }

    #[test]
    fn integers_must_be_whole() {
        let p = json!({"n": 4, "f": 4.5, "big": 400});
        assert_eq!(integer(&p, "n", 2, (1, 10)), Ok(4));
        assert_eq!(integer(&p, "x", 2, (1, 10)), Ok(2));
        assert!(integer(&p, "f", 2, (1, 10)).is_err());
        assert!(integer(&p, "big", 2, (1, 10)).is_err());
    }

    #[test]
    fn booleans_and_choices() {
        let p = json!({"b": true, "s": "wood", "n": 3});
        assert_eq!(boolean(&p, "b", false), Ok(true));
        assert_eq!(boolean(&p, "x", false), Ok(false));
        assert!(boolean(&p, "n", false).is_err());
        assert_eq!(
            choice(&p, "s", "print", &["print", "wood"]),
            Ok("wood".into())
        );
        assert!(choice(&p, "s", "print", &["print"]).is_err());
        assert!(choice(&p, "n", "print", &["print"]).is_err());
    }

    #[test]
    fn clearance_follows_what_it_is_made_for() {
        assert_eq!(clearance(&json!({})), Ok(0.15));
        assert_eq!(clearance(&json!({"made_for": "wood"})), Ok(0.0));
        assert_eq!(
            clearance(&json!({"made_for": "wood", "clearance": 0.3})),
            Ok(0.3)
        );
        assert!(clearance(&json!({"clearance": 2.0})).is_err());
        assert!(clearance(&json!({"made_for": "metal"})).is_err());
    }

    #[test]
    fn objects_only() {
        assert!(require_object(&json!({})).is_ok());
        assert!(require_object(&json!([1])).is_err());
    }

    #[test]
    fn rounding() {
        assert_eq!(round(0.1 + 0.2), 0.3);
        assert_eq!(round(-1e-12), 0.0);
        assert_eq!(round_to(1.23456, 2), 1.23);
    }

    #[test]
    fn sketch_refs_are_replaced_with_created_ids() {
        let mut params = json!({"sketch": sketch_ref(1), "distance": 5.0});
        resolve_sketch_refs(&mut params, &[json!(4), json!(7)]).unwrap();
        assert_eq!(params, json!({"sketch": 7, "distance": 5.0}));
        let mut bad = json!({"sketch": sketch_ref(2)});
        assert!(resolve_sketch_refs(&mut bad, &[json!(1)]).is_err());
        assert_eq!(sketch_id(&json!({"sketch": 3})), Some(json!(3)));
        assert_eq!(sketch_id(&json!({"name": "S"})), None);
    }
}
