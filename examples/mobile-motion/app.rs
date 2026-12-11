use consumer_aot::MotionConsumer;
use std::{cell::RefCell, rc::Rc, time::Duration};
use xrack_platform_winit::{Desktop, LocalTask, MotionSensor, spawn_local};

xrack_platform_winit::mobile_main!(setup);

type MotionTasks = RefCell<Vec<LocalTask<()>>>;

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut ui = MotionConsumer::new();
    let owner = ui.as_weak();
    let tasks = Rc::new(MotionTasks::default());
    let start_tasks = tasks.clone();
    let start_owner = owner.clone();
    ui.on_start_motion({
        let desktop = desktop.clone();
        move || {
            let Some(mut ui) = start_owner.upgrade() else {
                return;
            };
            stop(&start_tasks);
            for sensor in [MotionSensor::Accelerometer, MotionSensor::Gyroscope] {
                let mut updates = match desktop.watch_motion(sensor, Duration::from_millis(50)) {
                    Ok(updates) => updates,
                    Err(detail) => {
                        set_reading(&mut ui, sensor, detail);
                        continue;
                    }
                };
                let view = start_owner.clone();
                let task = spawn_local(async move {
                    loop {
                        let reading = updates.next_sample().await;
                        let Some(mut ui) = view.upgrade() else {
                            break;
                        };
                        match reading {
                            Ok(Some(sample)) => {
                                let label = match sample.sensor {
                                    MotionSensor::Accelerometer => "Acceleration",
                                    MotionSensor::Gyroscope => "Rotation",
                                };
                                set_reading(
                                    &mut ui,
                                    sensor,
                                    format!(
                                        "{label}: {:.1}, {:.1}, {:.1}",
                                        sample.x, sample.y, sample.z
                                    ),
                                );
                            }
                            Ok(None) => break,
                            Err(detail) => {
                                set_reading(&mut ui, sensor, detail);
                                break;
                            }
                        }
                    }
                });
                match task {
                    Ok(task) => start_tasks.borrow_mut().push(task),
                    Err(error) => set_reading(&mut ui, sensor, error.to_string()),
                }
            }
            let status = if start_tasks.borrow().is_empty() {
                "Motion unavailable"
            } else {
                "Motion running"
            };
            ui.set_motion_status(status.into());
        }
    });
    ui.on_stop_motion(move || {
        stop(&tasks);
        if let Some(mut ui) = owner.upgrade() {
            ui.set_motion_status("Motion stopped".into());
        }
    });
    desktop.open(ui)?;
    Ok(())
}

fn stop(tasks: &MotionTasks) {
    for task in tasks.borrow_mut().drain(..) {
        task.abort();
    }
}

fn set_reading(ui: &mut MotionConsumer, sensor: MotionSensor, reading: String) {
    match sensor {
        MotionSensor::Accelerometer => ui.set_acceleration(reading.into()),
        MotionSensor::Gyroscope => ui.set_rotation(reading.into()),
    }
}
