xrack::include_modules!();

fn main() -> Result<(), String> {
    let mut ui = Counter::new();
    let weak = ui.as_weak();
    ui.on_increment(move || {
        if let Some(mut ui) = weak.upgrade() {
            ui.set_count(ui.get_count() + 1);
        }
    });
    xrack::run(ui)
}
