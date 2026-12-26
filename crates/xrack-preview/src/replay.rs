//! Reproduce an exported event prefix without linking wgpu into xrackc.
use std::{fs, path::Path};
use xrack_renderer_wgpu::HeadlessRendererStartup;
use xrack_runtime::Value;
use xrack_testing::{Scenario, Step, value_json};

pub fn run(test: &Path, output: &Path) -> Result<(), String> {
    let read = |path: &Path| fs::read_to_string(path).map_err(|e| e.to_string());
    let scenario = Scenario::parse(&read(test)?)?;
    scenario.validate()?;
    let source = test
        .parent()
        .unwrap_or(Path::new("."))
        .join(&scenario.source);
    let mut module = xrack_compiler::prepare_preview(
        &read(&source)?,
        source.to_str().ok_or("non-UTF8 source")?,
        Default::default(),
    )
    .map_err(|e| e.to_string())?;
    let catalog = module.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &module.module,
        &source,
        catalog,
    )
    .map_err(|e| e.to_string())?;
    let create = || {
        program
            .create(&scenario.component)
            .map_err(|e| e.to_string())
    };
    let mut before = None;
    let mut current = None;
    let report = scenario.observe(
        create()?,
        "interpreter",
        |instance, key| {
            value_json(&instance.get_snapshot(key).map_err(|e| e.to_string())?)
                .ok_or_else(|| "unsupported assertion".to_string())
        },
        |i| i.take_error().map(|e| e.to_string()),
        (
            |i| match i.invoke("export-save", &[]).map_err(|e| e.to_string())? {
                Some(Value::StringList(tokens)) => Ok(tokens),
                _ => Err("missing export-save".into()),
            },
            |tokens| {
                let i = create()?;
                match i
                    .invoke("import-save", &[Value::StringList(tokens.to_vec())])
                    .map_err(|e| e.to_string())?
                {
                    Some(Value::Bool(true)) => Ok(i),
                    _ => Err("restore failed".into()),
                }
            },
        ),
        |index, ui| {
            if index > 0
                && !matches!(
                    scenario.steps[index - 1],
                    Step::ExpectNode { .. }
                        | Step::ExpectProperty { .. }
                        | Step::ExpectFocus { .. }
                        | Step::ExpectCheckpoint { .. }
                )
            {
                before = current.take();
            }
            current = Some((ui.scene().clone(), ui.input().clone(), ui.viewport_size()));
        },
    )?;
    fs::create_dir_all(output).map_err(|e| e.to_string())?;
    let (scene, input, size) = current.ok_or("no frame")?;
    let (base, old_input, old_size) =
        before.unwrap_or_else(|| (scene.clone(), input.clone(), size));
    // Render both states using the same renderer and device. No golden image
    // is implied by a property assertion.
    let (mut renderer, _device) = HeadlessRendererStartup::start().finish(&base)?;
    let extent = |v: xrack_layout::Size| -> Result<[u32; 2], String> {
        let dims = [v.width.ceil() as u32, v.height.ceil() as u32];
        if dims.iter().any(|d| !(1..=4096).contains(d)) {
            return Err("replay viewport outside 1..4096".into());
        }
        Ok(dims)
    };
    let [w, h] = extent(old_size)?;
    let previous = renderer.snapshot(&base, w, h, 1., &old_input)?;
    let [w, h] = extent(size)?;
    let mut frame = renderer.snapshot(&scene, w, h, 1., &input)?;
    previous.save_png(output.join("before.png"))?;
    frame.save_png(output.join("actual.png"))?;
    let mut changed = 0u64;
    for (i, rgba) in frame.rgba.chunks_exact_mut(4).enumerate() {
        let old = previous.pixel(i as u32 % w, i as u32 / w);
        if old.as_ref().is_some_and(|p| p.as_slice() == rgba) {
            rgba.copy_from_slice(&[25, 33, 46, 255]);
        } else {
            rgba.copy_from_slice(&[255, 101, 57, 255]);
            changed += 1;
        }
    }
    frame.save_png(output.join("diff.png"))?;
    let result = serde_json::json!({"report":report,"changedPixels":changed,"reference":"before-last-input","viewport":[w,h],"previousViewport":[previous.width,previous.height]});
    fs::write(
        output.join("result.json"),
        serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
