#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

mod boards;
mod box_joint;
mod common;
mod cut_list;
mod dovetail;
mod dowel;
mod half_lap;
mod names;

#[cfg(target_arch = "wasm32")]
mod component {
    wit_bindgen::generate!({ path: "wit", world: "command-plugin" });

    use craft::plugin::commands;
    use craft::plugin::types::{FieldFailure, PluginError};
    use exports::craft::plugin::entry::Guest;
    use serde_json::{Value, json};

    use crate::boards::{self, Body};
    use crate::common::{self, PlanError, Step};
    use crate::names;
    use crate::{box_joint, cut_list, dovetail, dowel, half_lap};

    struct Plugin;

    impl Guest for Plugin {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            names::start();
            let params: Value =
                serde_json::from_str(&params).map_err(|e| invalid("params", e.to_string()))?;
            match entry.as_str() {
                "box-joint" => run_box_joint(&params),
                "dovetail" => run_dovetail(&params),
                "dowel-joint" => run_dowel(&params),
                "half-lap" => run_half_lap(&params),
                "cut-list" => run_cut_list(&params),
                other => Err(invalid("entry", format!("unknown entry: {other}"))),
            }
        }
    }

    fn run_steps(steps: &[Step]) -> Result<(), PluginError> {
        let mut sketches: Vec<Value> = Vec::new();
        for step in steps {
            let mut call = step.params.clone();
            common::resolve_sketch_refs(&mut call, &sketches).map_err(from_plan)?;
            let reply = names::run(step.command, &call.to_string())?;
            if step.command == common::SKETCH_CREATE {
                let id = common::sketch_id(&parse(&reply)?)
                    .ok_or_else(|| invalid("reply", "sketch.create gave no sketch id"))?;
                sketches.push(id);
            }
        }
        Ok(())
    }

    fn measure() -> Result<Vec<Body>, PluginError> {
        Ok(boards::bodies(&parse(&commands::run(
            "inspect.measure",
            "{}",
        )?)?))
    }

    /// The two picked boards, each checked to be an axis-aligned rectangular board.
    fn two(names: &[String; 2]) -> Result<[Body; 2], PluginError> {
        let all = measure()?;
        let mut out = Vec::new();
        for name in names {
            let body = boards::find(&all, name, "boards")
                .map_err(from_plan)?
                .clone();
            if !boards::fills_box(&body) {
                let faces = parse(&commands::run(
                    "model.faces",
                    &json!({"body": name}).to_string(),
                )?)?;
                if !boards::is_board(&body, &boards::planar_faces(&faces)) {
                    return Err(invalid("boards", boards::not_a_board(name)));
                }
            }
            out.push(body);
        }
        match <[Body; 2]>::try_from(out) {
            Ok(pair) => Ok(pair),
            Err(_) => Err(invalid("boards", "pick exactly two boards")),
        }
    }

    fn run_box_joint(params: &Value) -> Result<String, PluginError> {
        let r = box_joint::request(params).map_err(from_plan)?;
        let [a, b] = two(&r.boards)?;
        let c = boards::corner(&a.bbox, &b.bbox).map_err(from_plan)?;
        let plan = box_joint::plan(&r, &c).map_err(from_plan)?;
        run_steps(&plan.steps)?;
        Ok(box_joint::reply(&r, &c, &plan).to_string())
    }

    fn run_dovetail(params: &Value) -> Result<String, PluginError> {
        let r = dovetail::request(params).map_err(from_plan)?;
        let [a, b] = two(&r.boards)?;
        let (tail, pin) = if r.tail == 0 { (a, b) } else { (b, a) };
        let c = boards::corner(&pin.bbox, &tail.bbox).map_err(from_plan)?;
        let plan = dovetail::plan(&r, &c).map_err(from_plan)?;
        run_steps(&plan.steps)?;
        Ok(dovetail::reply(&r, &plan).to_string())
    }

    fn run_dowel(params: &Value) -> Result<String, PluginError> {
        let r = dowel::request(params).map_err(from_plan)?;
        let [a, b] = two(&r.boards)?;
        let j = boards::butt(&a.bbox, &b.bbox).map_err(from_plan)?;
        let plan = dowel::plan(&r, &j, [&a.bbox, &b.bbox]).map_err(from_plan)?;
        run_steps(&plan.steps)?;
        Ok(dowel::reply(&r, &plan).to_string())
    }

    fn run_half_lap(params: &Value) -> Result<String, PluginError> {
        let r = half_lap::request(params).map_err(from_plan)?;
        let [a, b] = two(&r.boards)?;
        let x = boards::crossing(&a.bbox, &b.bbox).map_err(from_plan)?;
        let plan = half_lap::plan(&r, &x, [&a.bbox, &b.bbox]);
        run_steps(&plan.steps)?;
        Ok(half_lap::reply(&r, &x, &plan).to_string())
    }

    fn run_cut_list(params: &Value) -> Result<String, PluginError> {
        let r = cut_list::request(params).map_err(from_plan)?;
        let listed = cut_list::chosen(&r, &measure()?).map_err(from_plan)?;
        let rows = cut_list::rows(&listed);
        let note = if r.add_note {
            let reply = parse(&commands::run(
                "note.add",
                &json!({
                    "anchor": cut_list::note_anchor(&listed),
                    "text": cut_list::note_text(&rows, r.inches),
                })
                .to_string(),
            )?)?;
            reply.get("note").cloned()
        } else {
            None
        };
        Ok(cut_list::reply(&r, &rows, note).to_string())
    }

    fn parse(text: &str) -> Result<Value, PluginError> {
        serde_json::from_str(text).map_err(|e| invalid("reply", e.to_string()))
    }

    fn from_plan(e: PlanError) -> PluginError {
        match e {
            PlanError::Field { field, reason } => invalid(field, reason),
        }
    }

    fn invalid(field: &str, reason: impl Into<String>) -> PluginError {
        PluginError::InvalidInput(FieldFailure {
            field: field.into(),
            reason: reason.into(),
        })
    }

    export!(Plugin);
}
