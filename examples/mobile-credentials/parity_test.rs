use credentials_ui::CredentialsDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

const ACTIONS: [(&str, &str); 4] = [
    ("save", "save-sample"),
    ("replace", "replace-sample"),
    ("read", "read-credential"),
    ("remove", "remove-credential"),
];

fn exercise<C: Component>(component: C, busy: impl Fn(&mut C, bool), message: impl FnOnce(&mut C)) {
    let mut driver = UiDriver::headless(component, Size::new(390.0, 360.0));
    driver.update(|app| busy(app, true));
    for (button, _) in ACTIONS {
        assert!(driver.try_click(button).is_err());
    }
    driver.update(|app| busy(app, false));
    for (button, _) in ACTIONS {
        driver.click(button);
    }
    driver.update(message);
    assert_eq!(
        driver.node("result").text("text"),
        Some("Replacement credential found")
    );
}

#[test]
fn credential_actions_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let mut app = CredentialsDemo::new();
    let aot_callback = |name| {
        let actions = actions.clone();
        move || actions.borrow_mut().push(name)
    };
    app.on_save_sample(aot_callback("save-sample"));
    app.on_replace_sample(aot_callback("replace-sample"));
    app.on_read_credential(aot_callback("read-credential"));
    app.on_remove_credential(aot_callback("remove-credential"));
    exercise(app, CredentialsDemo::set_busy, |app| {
        app.set_status("Replacement credential found".into())
    });
    let expected = ACTIONS.map(|(_, action)| action);
    assert_eq!(actions.take(), expected);

    let output = xrack_compiler::compile(include_str!("credentials.xr"), "credentials.xr")?;
    let app = load_mlir(&output.mlir)?.create("CredentialsDemo")?;
    for action in expected {
        let actions = actions.clone();
        app.on(
            action,
            Rc::new(move |_| {
                actions.borrow_mut().push(action);
                Ok(None)
            }),
        )?;
    }
    exercise(
        app,
        |app, value| app.set("busy", HostValue::Bool(value)).unwrap(),
        |app| {
            app.set(
                "status",
                HostValue::String("Replacement credential found".into()),
            )
            .unwrap()
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
