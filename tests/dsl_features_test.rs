use xrack_interpreter::Program;
use xrack_runtime::Value;

#[test]
fn reject_invalid_specializations_observers_and_predicates() {
    for (source, message) in [
        (
            "type A = B; type B = A; component Demo inherits Window {}",
            "cyclic type alias",
        ),
        (
            "component Demo inherits Window { data := Map<string> {} }",
            "expects 2 type arguments",
        ),
        (
            "component Demo inherits Window { out property <bool> result <- Model.any([1,2], item => item); }",
            "predicate must return bool",
        ),
        (
            "component Demo inherits Window { changed missing(a, b) => {} }",
            "unknown observed property",
        ),
        (
            "component Demo inherits Window { callback act() -> bool => { true } out property <bool> valid <- Model.all([1], item => root.act()); }",
            "pure",
        ),
    ] {
        let error = xrack_compiler::compile(source, "invalid.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{source}: {error}");
    }
}

#[test]
fn specialized_collections_and_model_lambdas_match() {
    let source = include_str!("dsl_features.xr");
    let module = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(source).unwrap(),
        "dsl_features.xr",
    )
    .unwrap();
    let run = |module: &xrack_compiler::mlir::Module| {
        let actual = Program::from_module(module)
            .unwrap()
            .create("CollectionsDemo")
            .unwrap();
        let mut native = dsl_features_ui::CollectionsDemo::new();
        assert_eq!(native.get_cached(), -1);
        assert_eq!(actual.get("cached"), Ok(Value::Int(-1)));
        assert!(!native.get_success());
        actual.invoke("fill", &[]).unwrap();
        native.invoke_fill();
        assert_eq!(native.get_size(), 3);
        assert_eq!(actual.get("size"), Ok(Value::Int(3)));
        assert!(native.get_success() && native.get_valid() && native.get_large());
        for name in ["large", "valid", "success"] {
            assert_eq!(actual.get(name), Ok(Value::Bool(true)));
        }
        assert_eq!(actual.get("label"), Ok(Value::String("Ada".to_string())));
        assert_eq!(native.get_label(), "Ada");
        assert_eq!(native.get_selected(), 1);
        assert_eq!(actual.get("selected"), Ok(Value::Int(1)));
        assert_eq!(native.invoke_find_label(), "y");
        assert_eq!(
            actual.invoke("find-label", &[]),
            Ok(Some(Value::String("y".into())))
        );
        let native_key = native.model_rows().row_key(1).unwrap();
        let actual_key = actual
            .record_model("rows")
            .unwrap()
            .model()
            .row_key(1)
            .unwrap();
        for (threshold, amount) in [(2, 10), (1, 14), (10, 0)] {
            native.set_threshold(threshold);
            actual.set("threshold", Value::Int(threshold)).unwrap();
            assert_eq!(native.get_amount(), amount);
            assert_eq!(actual.get("amount"), Ok(Value::Int(amount)));
            if threshold < 5 {
                let selected = usize::from(threshold < 2);
                assert_eq!(native.model_active().row_key(selected), Some(native_key));
                assert_eq!(
                    actual
                        .record_model("active")
                        .unwrap()
                        .model()
                        .row_key(selected),
                    Some(actual_key)
                );
            }
        }
    };
    run(&module);
    run(&module.optimize().unwrap());
}

#[test]
fn mutable_locals_and_early_exits_preserve_lexical_scope_on_both_backends() {
    let source = include_str!("dsl_features.xr");
    let module = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(source).unwrap(),
        "dsl_features.xr",
    )
    .unwrap();
    let run = |module: &xrack_compiler::mlir::Module| {
        let actual = Program::from_module(module)
            .unwrap()
            .create("LocalFlow")
            .unwrap();
        let mut native = dsl_features_ui::LocalFlow::new();
        assert_eq!(native.render().children.len(), 1);
        assert_eq!(actual.try_render().unwrap().children.len(), 1);
        native.invoke_update_counters();
        actual.invoke("update-counters", &[]).unwrap();
        assert_eq!(native.get_total_count(), 12);
        assert_eq!(actual.get("total-count"), Ok(Value::Int(12)));
        assert_eq!(native.invoke_copied(), [1, 2, 3]);
        assert_eq!(native.invoke_count_before_edit(), 2);
        assert_eq!(
            actual.invoke("count-before-edit", &[]),
            Ok(Some(Value::Int(2)))
        );
        assert!(native.invoke_short_circuit());
        assert_eq!(
            actual.invoke("short-circuit", &[]),
            Ok(Some(Value::Bool(true)))
        );
        assert_eq!(
            actual.invoke("copied", &[]),
            Ok(Some(Value::IntList(vec![1, 2, 3])))
        );
        assert_eq!(native.get_items(), [1, 2]);
        assert_eq!(actual.get_snapshot("items"), Ok(Value::IntList(vec![1, 2])));
        assert!(actual.invoke("extra", &[]).is_err());
        assert!(!actual.callbacks().any(|(name, _, _)| name == "extra"));
        for (limit, expected) in [(0, 0), (4, 4), (9, 13)] {
            assert_eq!(
                actual.invoke("sum", &[Value::Int(limit)]),
                Ok(Some(Value::Int(expected)))
            );
            assert_eq!(native.invoke_sum(limit), expected);
        }
        for (n, calls) in [(-1, 0), (3, 6), (0, 7)] {
            actual.invoke("step", &[Value::Int(n)]).unwrap();
            native.invoke_step(n);
            assert_eq!(actual.get("calls"), Ok(Value::Int(calls)));
            assert_eq!(native.get_calls(), calls);
        }
    };
    run(&module);
    run(&module.optimize().unwrap());
}

#[test]
fn lifecycle_observers_coalesce_writes_and_call_fixed_methods_on_both_backends() {
    use std::{cell::Cell, rc::Rc};
    use xrack_testing::{Size, UiDriver};

    let source = include_str!("dsl_features.xr");
    let module = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(source).unwrap(),
        "dsl_features.xr",
    )
    .unwrap();
    let run = |module: &xrack_compiler::mlir::Module| {
        let actual = Program::from_module(module)
            .unwrap()
            .create("ObserverDemo")
            .unwrap();
        let mut native = dsl_features_ui::ObserverDemo::new();
        let removed = Rc::new(Cell::new(0));
        let mark = removed.clone();
        actual
            .on(
                "removed",
                Rc::new(move |_| {
                    mark.set(mark.get() + 1);
                    Ok(None)
                }),
            )
            .unwrap();
        let mark = removed.clone();
        native.on_removed(move || mark.set(mark.get() + 1));
        assert!(actual.on("display", Rc::new(|_| Ok(None))).is_err());

        let size = Size::new(240.0, 120.0);
        let mut a = UiDriver::headless(actual, size);
        let mut b = UiDriver::headless(native, size);
        assert_eq!(a.component().get("mounts"), Ok(Value::Int(1)));
        assert_eq!(b.component().get_mounts(), 1);
        assert_eq!(a.component().get("activations"), Ok(Value::Int(1)));
        assert_eq!(b.component().get_activations(), 1);
        assert_eq!(a.component().get("changes"), Ok(Value::Int(0)));
        assert_eq!(b.component().get_changes(), 0);
        a.update(|ui| {
            ui.set("query", Value::String("intermediate".into()))
                .unwrap();
            ui.set("query", Value::String("second".into())).unwrap();
        });
        b.update(|ui| {
            ui.set_query("intermediate".into());
            ui.set_query("second".into());
        });
        assert_eq!(a.component().get("changes"), Ok(Value::Int(1)));
        assert_eq!(b.component().get_changes(), 1);
        assert_eq!(
            a.component().get("transition"),
            Ok(Value::String("first/second".into()))
        );
        assert_eq!(b.component().get_transition(), "first/second");
        assert_eq!(
            a.component().get("message"),
            Ok(Value::String("second".into()))
        );
        assert_eq!(b.component().get_message(), "second");
        a.update(|ui| {
            ui.invoke("display", &[Value::String(String::new())])
                .unwrap();
        });
        b.update(|ui| ui.invoke_display(String::new()));
        assert_eq!(
            a.component().get("message"),
            Ok(Value::String("empty".into()))
        );
        assert_eq!(b.component().get_message(), "empty");
        drop((a, b));
        assert_eq!(removed.get(), 2);
    };
    run(&module);
    run(&module.optimize().unwrap());
}
