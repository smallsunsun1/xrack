use contacts_ui::ContactPickerDemo;
use std::rc::Rc;
use xrack_platform_winit::{ContactField, Desktop, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = ContactPickerDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak
        .upgrade()
        .ok_or("The contact picker view was released.")?;
    let pick = Rc::new(move |field| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        let weak = weak.clone();
        let window = window.clone();
        let task = spawn_local(async move {
            let result = window.select_contact(field).await;
            if let Some(mut ui) = weak.upgrade() {
                ui.set_busy(false);
                match result {
                    Ok(Some(selection)) => {
                        ui.set_contact_name(selection.name);
                        match field {
                            ContactField::Phone => ui.set_phone(selection.value),
                            ContactField::Email => ui.set_email_address(selection.value),
                        }
                        ui.set_status("Contact selected".into());
                    }
                    Ok(None) => ui.set_status("Selection canceled".into()),
                    Err(error) => ui.set_status(error),
                }
            }
        });
        if let Err(error) = task {
            ui.set_status(error.to_string());
            ui.set_busy(false);
        }
    });
    let phone = pick.clone();
    ui.on_pick_phone(move || phone(ContactField::Phone));
    ui.on_pick_email(move || pick(ContactField::Email));
    Ok(())
}
