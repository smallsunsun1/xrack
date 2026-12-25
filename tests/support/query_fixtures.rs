//! Build raw and optimized query fixtures outside the measured loops.
use xrack_compiler::{mlir, parse};
use xrack_interpreter::{Instance, Program};

pub fn game_instance(module: &mlir::Module) -> Result<Instance, xrack_interpreter::Error> {
    Program::from_module(module)?.create("GameQueries")
}

pub fn game_modules() -> Result<(mlir::Module, mlir::Module), String> {
    let source = include_str!("../mlir/cases/game_queries.xr");
    let document = parse(source).map_err(|errors| format!("{errors:?}"))?;
    let raw = mlir::lower_module(&document, "game_queries.xr").map_err(|e| format!("{e:?}"))?;
    raw.verify()?;
    let optimized = mlir::Module::parse(&raw.to_mlir())?.optimize()?;
    optimized.verify()?;
    Ok((raw, optimized))
}

fn spatial_pair(source: &str, path: &str) -> Result<[mlir::Module; 2], String> {
    let document = parse(source).map_err(|errors| format!("{errors:?}"))?;
    let build = || mlir::lower_module(&document, path).map_err(|e| format!("{e:?}"));
    let raw = build()?;
    raw.verify()?;
    let optimized = build()?.optimize()?;
    let loaded = mlir::Module::parse(&optimized.to_mlir())?;
    loaded.verify()?;
    Ok([raw, loaded])
}

pub fn spatial_modules() -> Result<[mlir::Module; 2], String> {
    spatial_pair(
        include_str!("../mlir/cases/spatial_queries.xr"),
        "spatial_queries.xr",
    )
}

pub fn spatial_batch_modules() -> Result<[mlir::Module; 2], String> {
    spatial_pair(
        include_str!("../mlir/cases/batch_queries.xr"),
        "batch_queries.xr",
    )
}
