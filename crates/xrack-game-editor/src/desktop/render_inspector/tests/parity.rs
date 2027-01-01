//! Use the shipped Studio root. Build a real interpreted instance from its
//! MLIR module instead of using the editor's live-reload host.
use std::{cell::RefCell, rc::Rc, time::Duration};
use studio_ui::{RdgLink, RdgReport, RdgRow, Studio};
use xrack_runtime::{ComponentExt, LocaleContext, Node, RecordList, RecordValue, Value};
use xrack_testing::{ActivationKey, Size, UiDriver};

fn row_path(node: &Node, name: &str) -> Option<Vec<usize>> {
    if node
        .text("accessible-name")
        .is_some_and(|n| n.contains(name))
    {
        return Some(Vec::new());
    }
    node.materialized_children().find_map(|(i, child)| {
        let mut path = row_path(child, name)?;
        path.insert(0, i);
        Some(path)
    })
}

#[test]
fn inspect_the_same_frame_in_generated_and_interpreted_studio()
-> Result<(), Box<dyn std::error::Error>> {
    let file = "crates/xrack-game-editor/ui/studio.xr";
    let source = std::fs::read_to_string(file)?;
    let mut preview = xrack_compiler::prepare_preview(&source, file, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        file,
        catalog,
    )?;
    let live = program.create("Studio")?;
    let mut native = Studio::new();
    let locale = LocaleContext::default();
    native.set_locale_context(locale.clone());
    live.set_locale_context(locale.clone());
    native.set_panel(7);
    live.set("panel", Value::Int(7))?;
    let left = Rc::new(RefCell::new(Vec::new()));
    let right = Rc::new(RefCell::new(Vec::new()));
    let trace = left.clone();
    let _a = native.issue().connect(move |args| {
        if args.0.starts_with("rdg-") {
            trace.borrow_mut().push((args.0.clone(), args.1 as i64));
        }
    });
    let trace = right.clone();
    let _b = live.connect("issue", move |args| {
        if let [Value::String(verb), Value::Float(key), ..] = args
            && verb.starts_with("rdg-")
        {
            trace.borrow_mut().push((verb.clone(), *key as i64));
        }
    })?;
    // Scroll-bar geometry is in Studio's logical workspace coordinates.
    let size = Size::new(1200., 740.);
    let mut a = UiDriver::headless(native, size);
    let mut b = UiDriver::headless(live, size);
    let Value::Record(initial) = b.component().get("rdg")? else {
        panic!("Missing inspector record")
    };
    assert!(!a.component().get_rdg().opened);
    for (tag, caption, key) in [("en-US", "Inspect frame", 17), ("zh-CN", "检查单帧", 29)] {
        locale.set_locale(tag)?;
        a.update(|app| app.set_rdg(RdgReport::default()));
        b.component().set("rdg", Value::Record(initial.clone()))?;
        b.update(|_| {});
        for ui in [a.node("rdg-capture"), b.node("rdg-capture")] {
            assert_eq!(ui.text("text"), Some(caption));
        }
        a.click("rdg-capture");
        b.click("rdg-capture");
        let name = format!("AO / Evaluate {key}");
        let row = RdgRow {
            key,
            name: name.clone(),
            tag: "Compute".into(),
            compute: true,
            waits: 1,
            chosen: true,
            span: 1.,
            ..Default::default()
        };
        let links = (0..6)
            .map(|line| RdgLink {
                line,
                key: key + line,
                name: format!("peer {line}"),
                detail: "512 B".into(),
                resource: true,
                relation: "Reuse".into(),
            })
            .collect::<Vec<_>>();
        let peers = links
            .iter()
            .map(|row| {
                RecordValue::new(
                    "RdgLink",
                    [
                        ("line", Value::Int(row.line)),
                        ("key", Value::Int(row.key)),
                        ("name", Value::String(row.name.clone())),
                        ("detail", Value::String(row.detail.clone())),
                        ("resource", Value::Bool(row.resource)),
                        ("relation", Value::String(row.relation.clone())),
                    ]
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), value))
                    .collect(),
                )
            })
            .collect();
        let report = RdgReport {
            opened: true,
            pending: true,
            frame: 3,
            graph: 1,
            graphs: 2,
            page: 1,
            pages: 1,
            passes: 1,
            waits: 1,
            scope: "worker/submission".into(),
            rows: vec![row].into(),
            link_count: links.len() as i64,
            links: links.into(),
            ..Default::default()
        };
        let item = RecordValue::new(
            "RdgRow",
            [
                ("key", Value::Int(key)),
                ("name", Value::String(name.clone())),
                ("tag", Value::String("Compute".into())),
                ("compute", Value::Bool(true)),
                ("line", Value::Int(0)),
                ("chosen", Value::Bool(true)),
                ("waits", Value::Int(1)),
                ("start", Value::Float(0.)),
                ("span", Value::Float(1.)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        );
        let mut fields = initial
            .fields()
            .map(|(k, v)| (k.to_owned(), v.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        for (key, value) in [
            ("opened", Value::Bool(true)),
            ("pending", Value::Bool(true)),
            ("frame", Value::Int(3)),
            ("graph", Value::Int(1)),
            ("graphs", Value::Int(2)),
            ("page", Value::Int(1)),
            ("pages", Value::Int(1)),
            ("passes", Value::Int(1)),
            ("waits", Value::Int(1)),
            ("scope", Value::String(report.scope.clone())),
            ("link-count", Value::Int(report.link_count)),
            (
                "links",
                Value::RecordList(RecordList::new("RdgLink", peers)),
            ),
            (
                "rows",
                Value::RecordList(RecordList::new("RdgRow", vec![item])),
            ),
        ] {
            fields.insert(key.into(), value);
        }
        a.update(|app| app.set_rdg(report));
        b.component()
            .set("rdg", Value::Record(RecordValue::new("RdgReport", fields)))?;
        b.update(|_| {});
        macro_rules! exercise {
            ($ui:expr) => {{
                assert!($ui.node("rdg-inspector").boolean("visible", false));
                assert!(!$ui.node("rdg-refresh").boolean("enabled", true));
                let _ = $ui.try_click("rdg-refresh");
                $ui.advance_time(Duration::from_millis(260));
                let row = row_path($ui.scene(), &name)
                    .ok_or_else(|| format!("missing pass row in {} ({tag})", stringify!($ui)))?;
                $ui.click_at_path(&row);
                assert!($ui.drag_scroll_bar("rdg-scroll", 1., true));
                let peer = row_path($ui.scene(), "peer 5").ok_or("missing linked allocation")?;
                $ui.click_at_path(&peer);
                assert!($ui.drag_scroll_bar("rdg-scroll", 0., true));
                $ui.click("rdg-live");
                assert!($ui.focused().is_some());
                assert!($ui.activate(ActivationKey::Space));
                $ui.click("rdg-resources");
                $ui.click("rdg-next");
                $ui.click("rdg-stages");
            }};
        }
        exercise!(a);
        exercise!(b);
        assert_eq!(*left.borrow(), *right.borrow());
        let commands = left.borrow().clone();
        assert_eq!(
            commands
                .iter()
                .map(|(op, key)| (op.as_str(), *key))
                .collect::<Vec<_>>(),
            [
                ("rdg-capture", 0),
                ("rdg-poll", 0),
                ("rdg-pick", key),
                ("rdg-resource", key + 5),
                ("rdg-live", 0),
                ("rdg-live", 0),
                ("rdg-resources", 0),
                ("rdg-next", 0),
                ("rdg-stages", 0)
            ]
        );
        left.borrow_mut().clear();
        right.borrow_mut().clear();
    }
    Ok(())
}
