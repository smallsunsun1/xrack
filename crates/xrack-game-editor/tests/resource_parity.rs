//! Exercise the same imported inspector and command signals in both hosts.
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};
#[test]
fn resource_commands_match_generated_and_interpreted_windows()
-> Result<(), Box<dyn std::error::Error>> {
    macro_rules! extra {
        (particles_ui,$left:ident,$right:ident,$live:ident) => {};
        (mixer_ui,$left:ident,$right:ident,$live:ident) => {{
            $left.click("mix-dialogue");
            $right.click("mix-dialogue");
            let first = Rc::new(RefCell::new(Vec::new()));
            let second = Rc::new(RefCell::new(Vec::new()));
            let a = first.clone();
            let _one = $left
                .component()
                .monitor()
                .connect(move |(op, n, path)| a.borrow_mut().push((op.clone(), *n, path.clone())));
            let b = second.clone();
            let _two = $live.connect("monitor", move |args| {
                if let [Value::String(op), Value::Int(n), Value::String(path)] = args {
                    b.borrow_mut().push((op.clone(), *n, path.clone()));
                }
            })?;
            for id in ["mix-solo", "mix-repeat", "mix-listen"] {
                $left.click(id);
                $right.click(id);
            }
            assert_eq!(*first.borrow(), *second.borrow());
            assert_eq!(
                first
                    .borrow()
                    .iter()
                    .map(|(v, _, _)| v.as_str())
                    .collect::<Vec<_>>(),
                ["solo", "loop", "listen"]
            );
        }};
        (material_ui,$left:ident,$right:ident,$live:ident) => {
            extra!(compare, $left, $right, $live, canvas, "add-mix", "add");
        };
        (animation_ui,$left:ident,$right:ident,$live:ident) => {
            extra!(compare, $left, $right, $live, timeline, "select-y", "axis");
        };
        (compare,$left:ident,$right:ident,$live:ident,$signal:ident,$button:literal,$op:literal) => {{
            let a = Rc::new(RefCell::new(Vec::new()));
            let b = Rc::new(RefCell::new(Vec::new()));
            let trace = a.clone();
            let _one = $left
                .component()
                .$signal()
                .connect(move |args| trace.borrow_mut().push((args.0.clone(), args.1)));
            let trace = b.clone();
            let _two = $live.connect(stringify!($signal), move |args| {
                if let [Value::String(op), Value::Int(key), ..] = args {
                    trace.borrow_mut().push((op.clone(), *key));
                }
            })?;
            $left.click($button);
            $right.click($button);
            assert_eq!(*a.borrow(), vec![($op.to_string(), 1)]);
            assert_eq!(*a.borrow(), *b.borrow());
        }};
    }
    macro_rules! compare {
        ($name:literal,$component:ident,$module:ident) => {{
            let path = concat!("crates/xrack-game-editor/ui/assets/", $name, ".xr");
            let source = std::fs::read_to_string(path)?;
            let mut preview = xrack_compiler::prepare_preview(&source, path, Default::default())?;
            let catalog = preview.take_translation_catalog();
            let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
                &preview.module,
                path,
                catalog,
            )?;
            let live = program.create(stringify!($component))?;
            let compiled = $module::$component::new();
            let a = Rc::new(RefCell::new(Vec::new()));
            let b = Rc::new(RefCell::new(Vec::new()));
            let trace = a.clone();
            let _first = compiled
                .command()
                .connect(move |verb| trace.borrow_mut().push(verb.clone()));
            let trace = b.clone();
            let _second = live.connect("command", move |args| {
                if let [Value::String(op)] = args {
                    trace.borrow_mut().push(op.clone());
                }
            })?;
            let size = if $name == "particles" {
                Size::new(1000., 680.)
            } else {
                Size::new(1440., 820.)
            };
            let mut left = UiDriver::headless(compiled, size);
            let mut right = UiDriver::headless(live.clone(), size);
            for op in ["undo", "redo", "reset", "save", "reload"] {
                let id = format!("resource-{op}");
                left.click(&id);
                right.click(&id);
                assert_eq!(a.borrow().last().map(String::as_str), Some(op));
                assert_eq!(*a.borrow(), *b.borrow());
            }
            extra!($module, left, right, live);
            left.click("asset-play");
            right.click("asset-play");
            assert!(!left.component().get_playing());
            assert_eq!(live.get("playing")?, Value::Bool(false));
        }};
    }
    compare!("material", MaterialDesk, material_ui);
    compare!("animation", AnimationDesk, animation_ui);
    compare!("mixer", MixerDesk, mixer_ui);
    compare!("particles", ParticleDesk, particles_ui);
    Ok(())
}
