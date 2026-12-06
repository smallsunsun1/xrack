use credentials_ui::CredentialsDemo;
use std::rc::Rc;
use xrack_platform_winit::{Desktop, MobileCredentialStore, spawn_local};

xrack_platform_winit::mobile_main!(setup);

const NAME: &str = "sample-session";
const SAMPLE: &[u8] = b"xrack-demo\0token-v1\xff";
const REPLACEMENT: &[u8] = b"xrack-demo\0token-v2\xfe";

enum Action {
    Save,
    Replace,
    Read,
    Remove,
}

async fn operate(store: &MobileCredentialStore, action: Action) -> Result<&'static str, String> {
    match action {
        Action::Save => {
            store.write(NAME, SAMPLE).await?;
            Ok("Sample saved")
        }
        Action::Replace => {
            store.write(NAME, REPLACEMENT).await?;
            Ok("Replacement saved")
        }
        Action::Read => match store.read(NAME).await?.as_deref() {
            Some(SAMPLE) => Ok("Sample credential found"),
            Some(REPLACEMENT) => Ok("Replacement credential found"),
            Some(_) => Ok("Stored credential differs from the sample"),
            None => Ok("No credential saved"),
        },
        Action::Remove => {
            store.remove(NAME).await?;
            Ok("Credential removed")
        }
    }
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let store = desktop.credential_store()?;
    let ui = CredentialsDemo::new();
    let weak = ui.as_weak();
    desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The credential demo window closed.")?;
    let run = Rc::new(move |action: Action| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        let weak = weak.clone();
        let store = store.clone();
        if let Err(error) = spawn_local(async move {
            let status = operate(&store, action)
                .await
                .map(str::to_owned)
                .unwrap_or_else(|error| error);
            if let Some(mut ui) = weak.upgrade() {
                ui.set_status(status);
                ui.set_busy(false);
            }
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });
    let save = run.clone();
    ui.on_save_sample(move || save(Action::Save));
    let replace = run.clone();
    ui.on_replace_sample(move || replace(Action::Replace));
    let read = run.clone();
    ui.on_read_credential(move || read(Action::Read));
    ui.on_remove_credential(move || run(Action::Remove));
    Ok(())
}
