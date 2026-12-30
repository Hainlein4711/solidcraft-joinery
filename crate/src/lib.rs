#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

mod boards;
mod box_joint;
mod common;
mod cut_list;
mod cut_sheet;
mod dovetail;
mod dowel;
mod half_lap;
mod host;
mod names;
mod panel;

#[cfg(target_arch = "wasm32")]
mod component {
    wit_bindgen::generate!({ path: "wit", world: "panel-plugin" });

    use craft::plugin::types::{Datum, FieldFailure, PluginError, Value as Cell};
    use craft::plugin::ui;
    use exports::craft::plugin::entry::Guest;
    use exports::craft::plugin::ui_provider;
    use serde_json::{Value, json};

    use crate::boards::{self, Body};
    use crate::common::{self, PlanError, Step};
    use crate::host::commands;
    use crate::names;
    use crate::panel;
    use crate::{box_joint, cut_list, cut_sheet, dovetail, dowel, half_lap};

    struct Plugin;

    impl Guest for Plugin {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            commands::start();
            run_entry(&entry, &params).map_err(|e| commands::name_field(&entry, e))
        }
    }

    fn run_entry(entry: &str, params: &str) -> Result<String, PluginError> {
        let params: Value =
            serde_json::from_str(params).map_err(|e| invalid("params", e.to_string()))?;
        match entry {
            "box-joint" => run_box_joint(&params),
            "dovetail" => run_dovetail(&params),
            "dowel-joint" => run_dowel(&params),
            "half-lap" => run_half_lap(&params),
            "cut-list" => run_cut_list(&params),
            "cut-list-panel" => run_cut_list_panel(),
            "cut-list-changed" => {
                ui::set_data(panel::PANEL, &to_data(panel::stale_data()))?;
                Ok("{}".into())
            }
            other => Err(invalid("entry", format!("unknown entry: {other}"))),
        }
    }

    fn run_steps(steps: &[Step]) -> Result<(), PluginError> {
        let mut sketches: Vec<Value> = Vec::new();
        for step in steps {
            let mut call = step.params.clone();
            common::resolve_sketch_refs(&mut call, &sketches).map_err(from_plan)?;
            let reply = commands::run(step.command, &call.to_string())?;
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
        // The preview shows the model; a drawing would only take its place.
        let drawing = if r.add_drawing && !is_preview() {
            Some(add_drawing(&rows, r.inches)?)
        } else {
            None
        };
        let _ = ui::clear_data(panel::PANEL);
        let _ = ui::set_data(panel::PANEL, &to_data(panel::build_data(&rows)));
        Ok(cut_list::reply(&r, &rows, note, drawing).to_string())
    }

    fn run_cut_list_panel() -> Result<String, PluginError> {
        let all = measure()?;
        let rows = cut_list::rows(&all);
        ui::clear_data(panel::PANEL)?;
        ui::set_data(panel::PANEL, &to_data(panel::build_data(&rows)))?;
        ui::show_panel(panel::PANEL, true)?;
        let parts: usize = rows.iter().map(cut_list::Row::count).sum();
        Ok(json!({
            "groups": rows.len(),
            "parts": parts,
        })
        .to_string())
    }

    fn to_data(cells: Vec<(String, panel::Cell)>) -> Vec<Datum> {
        cells
            .into_iter()
            .map(|(path, cell)| Datum {
                path,
                value: match cell {
                    panel::Cell::Text(t) => Cell::Text(t),
                    panel::Cell::Number(n) => Cell::Number(n),
                },
            })
            .collect()
    }

    impl ui_provider::Guest for Plugin {
        fn describe() -> ui::Declarations {
            declarations()
        }
        fn on_event(_event: ui::UiEvent) -> Result<(), PluginError> {
            Ok(())
        }
        fn on_enter(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }
        fn on_exit(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }
    }

    fn declarations() -> ui::Declarations {
        use ui::{
            ButtonSpec, Column, Declarations, DockZone, Field, FieldKind, FormSpec, Layout, Node,
            PanelSpec, SelectionMode, TableSpec, Widget,
        };
        let col = |key: &str, label: &str, unit: Option<&str>| Column {
            key: key.into(),
            label: label.into(),
            unit: unit.map(str::to_string),
        };
        let field = |key: &str, label: &str| Field {
            key: key.into(),
            label: label.into(),
            kind: FieldKind::Text,
            choices: Vec::new(),
            on_change: None,
        };
        Declarations {
            ui_version: 1,
            panels: vec![PanelSpec {
                id: panel::PANEL.into(),
                title: "Cut List".into(),
                zones: vec![DockZone::Bottom, DockZone::Right],
                layout: Layout {
                    root: 0,
                    nodes: vec![
                        Node {
                            widget: Widget::Group(vec![1, 2, 3]),
                        },
                        Node {
                            widget: Widget::Toolbar(vec![
                                ButtonSpec {
                                    label: "Refresh".into(),
                                    icon: None,
                                    entry: "cut-list-panel".into(),
                                },
                                ButtonSpec {
                                    label: "Cut List".into(),
                                    icon: None,
                                    entry: "cut-list".into(),
                                },
                            ]),
                        },
                        Node {
                            widget: Widget::Table(TableSpec {
                                bind: "/boards".into(),
                                row_id: "id".into(),
                                columns: vec![
                                    col("part", "Boards", None),
                                    col("count", "Qty", None),
                                    col("length", "Length", Some("length")),
                                    col("width", "Width", Some("length")),
                                    col("thickness", "Thickness", Some("length")),
                                ],
                                select: SelectionMode::None,
                                on_select: None,
                                on_edit: None,
                            }),
                        },
                        Node {
                            widget: Widget::Form(FormSpec {
                                bind: "/summary".into(),
                                fields: vec![
                                    field("state", "Status"),
                                    field("totals", "Totals"),
                                ],
                            }),
                        },
                    ],
                },
            }],
            workspaces: Vec::new(),
        }
    }

    /// Puts the list on a drawing of its own, ready to print.
    fn add_drawing(rows: &[cut_list::Row], inches: bool) -> Result<Value, PluginError> {
        let query = json!({"timeline": "summary", "bodies": false, "sketches": false});
        let design = parse(&commands::run("document.inspect", &query.to_string())?)?;
        let drawings = parse(&commands::run("drawing.list", "{}")?)?;
        let name = names::FeatureNames::from_items(&drawings["drawings"]).claim(cut_sheet::NAME);
        let title = design["name"].as_str().unwrap_or_default();
        for (command, params) in cut_sheet::steps(rows, inches, title, &name).map_err(from_plan)? {
            commands::run(command, &params.to_string())?;
        }
        // The window stays on the model, whose tools would wait for an open drawing.
        commands::run("drawing.close", "{}")?;
        Ok(json!(name))
    }

    fn is_preview() -> bool {
        commands::run("plugin.preview", "{}")
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("preview")?.as_bool())
            .unwrap_or(false)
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
