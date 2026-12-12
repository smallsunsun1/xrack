use serde::Serialize;
use xrack_interpreter::{Instance, ValueType};
use xrack_runtime::Value;

use crate::{PreviewError, failure};

const MAX_TOKENS: usize = 131_072;
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum GameFile {
    Replay,
    Save,
    Stage,
}

impl GameFile {
    fn hooks(self) -> (&'static str, &'static str) {
        match self {
            Self::Replay => ("import-replay", "export-replay"),
            Self::Save => ("import-save", "export-save"),
            Self::Stage => ("import-stage", "export-stage"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::Save => "game save",
            Self::Stage => "stage",
        }
    }

    fn value_type(self) -> ValueType {
        match self {
            Self::Replay | Self::Save => ValueType::StringList,
            Self::Stage => ValueType::String,
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct FileCapabilities {
    pub load: bool,
    pub save: bool,
}

pub(crate) fn capabilities(instance: &Instance, kind: GameFile) -> Option<FileCapabilities> {
    let mut files = FileCapabilities::default();
    let (import, export) = kind.hooks();
    let value_type = kind.value_type();
    for (name, parameters, result) in instance.callbacks() {
        if name == import
            && parameters == std::slice::from_ref(&value_type)
            && result == Some(ValueType::Bool)
        {
            files.load = true;
        } else if name == export && parameters.is_empty() && result.as_ref() == Some(&value_type) {
            files.save = true;
        }
    }
    (files.load || files.save).then_some(files)
}

fn tokens_fit(tokens: &[String]) -> bool {
    tokens.len() <= MAX_TOKENS
        && tokens
            .iter()
            .try_fold(0_usize, |size, token| size.checked_add(token.len()))
            .is_some_and(|size| size <= MAX_BYTES)
        && serde_json::to_vec(tokens).is_ok_and(|json| json.len() <= MAX_BYTES)
}

fn validate(kind: GameFile, value: &Value) -> Result<(), PreviewError> {
    let label = kind.label();
    let (empty, bounded) = match (kind, value) {
        (GameFile::Stage, Value::String(contents)) => {
            (contents.is_empty(), contents.len() <= MAX_BYTES)
        }
        (GameFile::Replay | GameFile::Save, Value::StringList(tokens)) => {
            (tokens.is_empty(), tokens_fit(tokens))
        }
        _ => return Err(failure(format!("Unexpected value for a {label} file."))),
    };
    if empty {
        return Err(failure(format!("The {label} is empty.")));
    }
    if !bounded {
        return Err(failure(format!(
            "The {label} exceeds the preview file limit."
        )));
    }
    Ok(())
}

pub(crate) fn load(
    instance: &Instance,
    kind: GameFile,
    value: Value,
) -> Result<bool, PreviewError> {
    if !capabilities(instance, kind).is_some_and(|files| files.load) {
        return Err(failure(format!(
            "This component does not open {} files.",
            kind.label()
        )));
    }
    validate(kind, &value)?;
    let (import, _) = kind.hooks();
    invoke_import(instance, import, value)
}

pub(crate) fn reload_stage(instance: &Instance, contents: String) -> Result<bool, PreviewError> {
    let value = Value::String(contents);
    validate(GameFile::Stage, &value)?;
    let reload = "reload-stage";
    if !instance
        .callbacks()
        .into_iter()
        .any(|(name, parameters, result)| {
            name == reload && parameters == [ValueType::String] && result == Some(ValueType::Bool)
        })
    {
        return Err(failure("This component does not reload stages in place."));
    }
    let accepted = invoke_import(instance, reload, value)?;
    if !accepted
        && let Ok(Value::String(message)) = instance.get("stage-error")
        && !message.trim().is_empty()
    {
        return Err(failure(message));
    }
    Ok(accepted)
}

fn invoke_import(instance: &Instance, import: &str, value: Value) -> Result<bool, PreviewError> {
    match instance.invoke(import, &[value])? {
        Some(Value::Bool(accepted)) => Ok(accepted),
        _ => Err(failure(format!("{import} must return a bool."))),
    }
}

pub(crate) fn save(instance: &Instance, kind: GameFile) -> Result<Value, PreviewError> {
    if !capabilities(instance, kind).is_some_and(|files| files.save) {
        return Err(failure(format!(
            "This component does not save {} files.",
            kind.label()
        )));
    }
    let (_, export) = kind.hooks();
    let value = instance
        .invoke(export, &[])?
        .ok_or_else(|| failure(format!("{export} did not return a file.")))?;
    validate(kind, &value)?;
    Ok(value)
}

/// Callers verify both hooks before taking the first snapshot. An empty
/// export during startup means there is no running game to capture yet.
pub(crate) fn checkpoint(instance: &Instance) -> Result<Option<Vec<String>>, PreviewError> {
    let (_, export) = GameFile::Save.hooks();
    let Some(Value::StringList(tokens)) = instance.invoke(export, &[])? else {
        return Err(failure("Game history needs an exported string list."));
    };
    if tokens.is_empty() {
        return Ok(None);
    }
    if !tokens_fit(&tokens) {
        return Err(failure("The game save exceeds the preview file limit."));
    }
    Ok(Some(tokens))
}

/// Keep the save inside the preview process. Exporters can return an empty
/// list when a game has not been started yet.
pub(crate) fn restore_on_edit(
    previous: &Instance,
    candidate: &Instance,
) -> Result<(), PreviewError> {
    for instance in [previous, candidate] {
        if !capabilities(instance, GameFile::Save).is_some_and(|files| files.load && files.save) {
            return Err(failure(
                "Keep game requires both export-save() and import-save(tokens).",
            ));
        }
    }
    if let Some(tokens) = checkpoint(previous)?
        && !load(candidate, GameFile::Save, Value::StringList(tokens))?
    {
        return Err(failure(
            "The edited game rejected the save. The previous game is still active. Turn off Keep game to start fresh.",
        ));
    }
    Ok(())
}
