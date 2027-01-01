use async_ui::AsyncDemo;
use clap::Parser;
use search_completion::{
    Completion, completion, finished, property_write, property_written, request_span, started,
};
use std::{cell::Cell, process::ExitCode, rc::Rc, thread, time::Duration};
use tokio::{
    runtime::{Builder, Handle},
    time::sleep,
};
use trace_capture::Capture;
use tracing::Instrument;
use tracing_subscriber::{Layer, filter::filter_fn, layer::SubscriberExt, util::SubscriberInitExt};
use xrack_platform_winit::{
    FrameProfileOptions, PresentationProfile, run_with_frame_profile, spawn_local,
};
use xrack_runtime::{
    Component, ComponentExt, WindowInspector,
    action_trace::{self, TimingKind},
    ui_trace::{Buffer, TARGET},
};

fn setup(ui: &mut AsyncDemo, runtime: Handle, inspector: Option<WindowInspector>) {
    let weak = ui.as_weak();
    let generation = Rc::new(Cell::new(0_u64));
    let timer_runtime = runtime.clone();
    ui.on_start_local(move || {
        let weak = weak.clone();
        let generation = generation.clone();
        let task = generation.get() + 1;
        generation.set(task);
        let ui_thread = thread::current().id();
        let timer = timer_runtime.spawn(async { sleep(Duration::from_millis(500)).await });
        if let Err(error) = spawn_local(async move {
            if let Some(mut ui) = weak.upgrade() {
                ui.set_local_status(
                    "UI future suspended. You can still interact with the app.".into(),
                );
            }
            let result = timer.await;
            assert_eq!(thread::current().id(), ui_thread);
            if generation.get() == task
                && let Some(mut ui) = weak.upgrade()
            {
                match result {
                    Ok(()) => {
                        ui.set_local_status(
                            "Tokio timer finished. The UI future resumed on the main thread."
                                .into(),
                        );
                        println!("Tokio timer completed, local future resumed on the UI thread");
                    }
                    Err(error) => ui.set_local_status(format!("Tokio Timer finished: {error}")),
                }
            }
        }) {
            eprintln!("could not start XRack local task: {error}");
        }
    });

    let weak = ui.as_weak();
    let current_request = Rc::new(Cell::new(0_usize));
    ui.on_search(move |query| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let request = current_request.get() + 1;
        current_request.set(request);
        let span = request_span(request, ui.source_generation());
        span.in_scope(|| {
            started();
            property_write("loading", || ui.set_loading(true));
        });

        let weak = weak.clone();
        let current_request = current_request.clone();
        let background = runtime.clone();
        let search_query = query.clone();
        let timing = action_trace::timing();
        let worker_timing = timing.clone();
        let job = runtime.spawn(
            async move {
                let _work = worker_timing
                    .as_ref()
                    .map(|timing| timing.measure(TimingKind::Background, "Search"));
                sleep(Duration::from_millis(350)).await;
                tracing::debug!(target: TARGET, event = "search_background_ready");
                (1..=12)
                    .map(|index| format!("{search_query} · Result {index}"))
                    .collect::<Vec<_>>()
            }
            .instrument(span.clone()),
        );

        let update_inspector = inspector.clone();
        let detail_span = span.clone();
        if let Err(error) = spawn_local(
            async move {
                let result = job.await;
                {
                    let Some(mut ui) = weak.upgrade() else {
                        return;
                    };
                    let generation = ui.source_generation();
                    let decision =
                        completion(request, current_request.get(), &query, &ui.get_query());
                    if matches!(decision, Completion::Superseded) {
                        finished("superseded", generation);
                        return;
                    }
                    let write = timing
                        .as_ref()
                        .map(|timing| timing.measure(TimingKind::UiWrite, "Search"));
                    property_write("loading", || ui.set_loading(false));
                    if let Some(inspector) = &update_inspector {
                        inspector.trace_update_from(request as u64);
                    }
                    if matches!(decision, Completion::QueryChanged) {
                        drop(write);
                        action_trace::mark_update();
                        finished("query_changed", generation);
                        return;
                    }
                    match result {
                        Ok(rows) => {
                            property_write("suggestions", || {
                                ui.set_suggestions(rows.iter().take(8).cloned().collect())
                            });
                            property_write("results", || ui.set_results(rows));
                            property_write("result-query", || ui.set_result_query(query.clone()));
                            drop(write);
                            action_trace::mark_update();
                            finished("applied", generation);
                        }
                        Err(error) => {
                            drop(write);
                            action_trace::mark_update();
                            finished("error", generation);
                            eprintln!("could not finish search: {error}");
                            return;
                        }
                    }
                }

                let worker_timing = timing.clone();
                let detail = background.spawn(
                    async move {
                        let _work = worker_timing
                            .as_ref()
                            .map(|timing| timing.measure(TimingKind::Background, "Add details"));
                        sleep(Duration::from_millis(700)).await;
                        format!("{query} · Result 2 Updated")
                    }
                    .instrument(detail_span),
                );
                let Ok(text) = detail.await else {
                    return;
                };
                if request == current_request.get()
                    && let Some(ui) = weak.upgrade()
                    && ui.get_result_query() == ui.get_query()
                {
                    let write = timing
                        .as_ref()
                        .map(|timing| timing.measure(TimingKind::UiWrite, "Add details"));
                    if !ui.model_results().set_row(1, text.clone()) {
                        return;
                    }
                    property_written("results");
                    if ui.model_suggestions().set_row(1, text) {
                        property_written("suggestions");
                    }
                    drop(write);
                    action_trace::mark_update();
                    tracing::debug!(
                        target: TARGET,
                        event = "search_detail_applied",
                        processed_generation = ui.source_generation(),
                    );
                    if let Some(inspector) = &update_inspector {
                        inspector.trace_update_from(request as u64);
                    }
                }
            }
            .instrument(span.clone()),
        ) {
            span.in_scope(|| {
                property_write("loading", || ui.set_loading(false));
                finished("error", ui.source_generation());
                if let Some(inspector) = &inspector {
                    inspector.trace_update_from(request as u64);
                }
            });
            eprintln!("{error}");
        }
    });
}

#[derive(Parser)]
struct Args {
    /// Print structured UI diagnostics to stderr.
    #[arg(long)]
    trace: bool,
    /// Capture feedback for Metal frames that reach the screen on macOS.
    #[arg(long)]
    profile_present: bool,
    /// Also capture the Metal GPU completion probe.
    #[arg(long, requires = "profile_present")]
    profile_gpu: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let trace = args.trace.then(Buffer::default);
    if let Some(buffer) = &trace
        && let Err(error) = tracing_subscriber::registry()
            .with(
                Capture(buffer.clone())
                    .with_filter(filter_fn(|metadata| metadata.target() == TARGET)),
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_filter(filter_fn(|metadata| metadata.target() == TARGET)),
            )
            .try_init()
    {
        eprintln!("could not start XRack tracing: {error}");
        return ExitCode::FAILURE;
    }
    let runtime = match Builder::new_multi_thread().enable_time().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("could not start Tokio: {error}");
            return ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "live-ui")]
    let mut ui = match AsyncDemo::try_new() {
        Ok(ui) => ui,
        Err(error) => {
            eprintln!("could not start XRack live UI: {error}");
            return ExitCode::FAILURE;
        }
    };
    #[cfg(not(feature = "live-ui"))]
    let mut ui = AsyncDemo::new();
    let inspector = trace.and_then(|buffer| {
        let inspector = ui.window_inspector(&ui.render_shared())?;
        inspector.set_trace_buffer(buffer);
        Some(inspector)
    });
    setup(&mut ui, runtime.handle().clone(), inspector);
    let presentation = match (args.profile_present, args.profile_gpu) {
        (_, true) => PresentationProfile::PresentedAndGpu,
        (true, false) => PresentationProfile::Presented,
        _ => PresentationProfile::Disabled,
    };
    match run_with_frame_profile(
        ui,
        FrameProfileOptions {
            presentation,
            ..Default::default()
        },
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
