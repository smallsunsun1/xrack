use schedule_ui::NativeSchedule;
use xrack_platform_winit::{Desktop, spawn_local};
use xrack_runtime::{Date, Time};

xrack_platform_winit::mobile_main!(setup);

enum Selection {
    Date(Date),
    Time(Time),
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let component = NativeSchedule::new();
    let weak = component.as_weak();
    let window = desktop.open(component)?;
    let mut component = weak.upgrade().ok_or("The schedule view was released.")?;
    let pick = move |date: bool| {
        let Some(mut component) = weak.upgrade() else {
            return;
        };
        if component.get_busy() {
            return;
        }
        component.set_busy(true);
        let initial_date = component.get_selected_date();
        let initial_time = component.get_selected_time();
        let window = window.clone();
        let weak = weak.clone();
        if let Err(error) = spawn_local(async move {
            let result = if date {
                window
                    .pick_date(
                        initial_date,
                        Date {
                            year: 2028,
                            month: 2,
                            day: 27,
                        }..=Date {
                            year: 2028,
                            month: 3,
                            day: 2,
                        },
                    )
                    .await
                    .map(|value| value.map(Selection::Date))
            } else {
                window
                    .pick_time(
                        initial_time,
                        Time {
                            hour: 14,
                            minute: 0,
                            second: 45,
                        }..=Time {
                            hour: 15,
                            minute: 0,
                            second: 10,
                        },
                    )
                    .await
                    .map(|value| value.map(Selection::Time))
            };
            let Some(mut component) = weak.upgrade() else {
                return;
            };
            component.set_busy(false);
            match result {
                Ok(Some(Selection::Date(value))) => {
                    component.set_selected_date(value);
                    component.set_status("Date selected".into());
                }
                Ok(Some(Selection::Time(value))) => {
                    component.set_selected_time(value);
                    component.set_status("Time selected".into());
                }
                Ok(None) => component.set_status("Selection canceled".into()),
                Err(error) => component.set_status(error),
            }
        }) {
            component.set_busy(false);
            component.set_status(error.to_string());
        }
    };
    let date = pick.clone();
    component.on_choose_date(move || date(true));
    component.on_choose_time(move || pick(false));
    Ok(())
}
