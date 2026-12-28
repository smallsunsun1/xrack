//! Explicit, host-owned allowlist. No command strings, upload or arbitrary execution tool.
use crate::{Descriptor, Failure, Workspace};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAX_LOG: u64 = 256 * 1024;
const MAX_IMAGE: u64 = 2 * 1024 * 1024;
const MAX_JOBS: usize = 16;
const TTL: Duration = Duration::from_secs(300);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    workspace: PathBuf,
    compiler: Option<PathBuf>,
    studio: Option<PathBuf>,
    cases: BTreeMap<String, Case>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "camelCase")]
enum Case {
    Ui {
        file: String,
    },
    Resources {
        entry: String,
    },
    Trial {
        project: String,
        input: Option<String>,
        #[serde(rename = "inputScene")]
        input_scene: Option<String>,
    },
    Audio {
        directory: String,
    },
    Release {
        index: String,
        installed: String,
        previous: Option<String>,
    },
}
impl Case {
    fn kind(&self) -> &'static str {
        match self {
            Self::Ui { .. } => "ui",
            Self::Resources { .. } => "resources",
            Self::Audio { .. } => "audio",
            Self::Trial { .. } => "trial",
            Self::Release { .. } => "release",
        }
    }

    fn uses_compiler(&self) -> bool {
        matches!(self, Self::Ui { .. } | Self::Resources { .. })
    }

    fn operations(&self) -> &'static [&'static str] {
        match self {
            Self::Ui { .. } => &["test.run@1"],
            Self::Audio { .. } | Self::Resources { .. } => &["assets.validate@1"],
            Self::Trial { input: Some(_), .. } => &[
                "game.step@1",
                "game.replay@1",
                "scene.snapshot@1",
                "project.preflight@1",
            ],
            Self::Trial { .. } => &["game.step@1", "scene.snapshot@1", "project.preflight@1"],
            Self::Release { .. } => &["release.verify@1"],
        }
    }
}

struct Completion {
    finished_at: Instant,
    result: Result<Value, Failure>,
}

impl Completion {
    fn now(result: Result<Value, Failure>) -> Self {
        Self {
            finished_at: Instant::now(),
            result,
        }
    }
}

struct Job {
    id: String,
    cancelled: Arc<AtomicBool>,
    handle: Option<JoinHandle<Completion>>,
    completion: Option<Completion>,
}

impl Job {
    fn finish(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.completion = Some(handle.join().unwrap_or_else(|_| {
                Completion::now(Err(Failure::new("HOST_FAILED", "Task worker stopped", 7)))
            }));
        }
    }
    fn status(&mut self, cancel: bool) -> Value {
        if self.handle.as_ref().is_some_and(JoinHandle::is_finished) {
            self.finish();
        }
        if cancel && self.completion.is_none() {
            self.cancelled.store(true, Ordering::Release);
        }
        match self.completion.as_ref().map(|done| &done.result) {
            Some(Ok(result)) => {
                json!({"jobId":self.id,"state":if result["passed"]==true {"succeeded"}else{"failed"},"result":result})
            }
            Some(Err(e)) => {
                json!({"jobId":self.id,"state":if e.code=="CANCELLED"{"cancelled"}else{"failed"},"error":{"code":e.code,"message":e.message}})
            }
            None => {
                json!({"jobId":self.id,"state":if self.cancelled.load(Ordering::Acquire){"cancel_requested"}else{"running"}})
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.finish();
    }
}

pub(super) struct Registry {
    config: Config,
    jobs: Mutex<VecDeque<Job>>,
    workers: Arc<AtomicUsize>,
}

// Foreground calls must observe exactly the same concurrency budget as
// background jobs. Retained, completed reports do not occupy worker slots.
struct Slot(Arc<AtomicUsize>);
impl Slot {
    fn acquire(workers: &Arc<AtomicUsize>) -> Result<Self, Failure> {
        workers
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < 2).then_some(active + 1)
            })
            .map_err(|_| Failure::new("BUSY", "Two task workers are already running", 5))?;
        Ok(Self(workers.clone()))
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}
fn bounded_file(path: &Path, limit: u64) -> Result<Vec<u8>, Failure> {
    let meta = path.symlink_metadata().map_err(Failure::io)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(Failure::invalid("Expected a bounded regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(Failure::io)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(Failure::io)?;
    if bytes.len() as u64 > limit {
        return Err(Failure::invalid("File size changed while reading"));
    }
    Ok(bytes)
}

impl Registry {
    pub fn open(path: &Path, ws: &Workspace) -> Result<Self, Failure> {
        let mut config: Config = serde_json::from_slice(&bounded_file(path, 64 * 1024)?)
            .map_err(|e| Failure::invalid(format!("Invalid task configuration: {e}")))?;
        if !config.workspace.is_absolute()
            || config.workspace.canonicalize().map_err(Failure::io)? != ws.root
        {
            return Err(Failure::new(
                "DENIED",
                "Task file belongs to another workspace",
                4,
            ));
        }
        if config.cases.is_empty() || config.cases.len() > 128 {
            return Err(Failure::invalid("Register between 1 and 128 cases"));
        }
        for path in [&mut config.compiler, &mut config.studio]
            .into_iter()
            .flatten()
        {
            if !path.is_absolute()
                || !path.is_file()
                || (cfg!(windows)
                    && !path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe")))
            {
                return Err(Failure::invalid(
                    "Expected an absolute runner executable path",
                ));
            }
            *path = path.canonicalize().map_err(Failure::io)?;
        }
        for (key, case) in &config.cases {
            if key.is_empty()
                || key.len() > 80
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err(Failure::invalid(
                    "Use a short case ID with letters, numbers, dot, dash or underscore",
                ));
            }
            let runner = if case.uses_compiler() {
                &config.compiler
            } else {
                &config.studio
            };
            if runner.is_none() {
                return Err(Failure::invalid(format!(
                    "No trusted runner registered for {key}"
                )));
            }
        }
        Ok(Self {
            config,
            jobs: Mutex::default(),
            workers: Arc::default(),
        })
    }

    pub fn supports(&self, d: &Descriptor, mcp: bool) -> bool {
        if d.group == "job" {
            return mcp;
        }
        let id = d.id();
        id == "test.list@1"
            || self
                .config
                .cases
                .values()
                .any(|c| c.operations().contains(&id.as_str()))
    }

    pub fn call(
        &self,
        ws: &Workspace,
        d: &Descriptor,
        args: &Value,
        request_cancelled: &AtomicBool,
    ) -> Result<Value, Failure> {
        let op = d.id();
        if op == "test.list@1" {
            let cases: Vec<_> = self
                .config
                .cases
                .iter()
                .map(|(id, c)| json!({"caseId":id,"kind":c.kind(),"operations":c.operations()}))
                .collect();
            return Ok(json!({"cases":cases,"background":ws.caller!="cli"}));
        }
        if d.group == "job" {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| Failure::new("HOST_FAILED", "Job registry unavailable", 7))?;
            Self::prune(&mut jobs, Instant::now());
            let job = jobs
                .iter_mut()
                .find(|j| args["jobId"] == j.id)
                .ok_or_else(|| {
                    Failure::new("NOT_FOUND", "Job expired or belongs to another server", 3)
                })?;
            return Ok(job.status(d.verb == "cancel"));
        }
        let id = args["caseId"]
            .as_str()
            .ok_or_else(|| Failure::invalid("Missing case ID"))?;
        let case = self
            .config
            .cases
            .get(id)
            .filter(|c| c.operations().contains(&op.as_str()))
            .ok_or_else(|| {
                Failure::new("DENIED", "Case is not registered for this operation", 4)
            })?;
        let slot = Slot::acquire(&self.workers)?;
        let task = Task::prepare(ws, &self.config, case, id, &op, args)?;
        if args["background"] != true {
            return task.run(request_cancelled, slot);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        if ws.caller == "cli" {
            return Err(Failure::invalid(
                "Background jobs require a persistent MCP connection",
            ));
        }
        let mut jobs = self
            .jobs
            .lock()
            .map_err(|_| Failure::new("HOST_FAILED", "Job registry unavailable", 7))?;
        Self::prune(&mut jobs, Instant::now());
        if jobs.len() >= MAX_JOBS
            && let Some(i) = jobs.iter().position(|j| j.completion.is_some())
        {
            jobs.remove(i);
        }
        let id = xrack_devtools_bridge::random_id().map_err(Failure::io)?;
        let flag = cancelled.clone();
        let handle = thread::Builder::new()
            .name("xrack-devtools-job".into())
            .spawn(move || Completion::now(task.run(&flag, slot)))
            .map_err(Failure::io)?;
        jobs.push_back(Job {
            id: id.clone(),
            cancelled,
            handle: Some(handle),
            completion: None,
        });
        Ok(json!({"jobId":id,"state":"running"}))
    }

    fn prune(jobs: &mut VecDeque<Job>, now: Instant) {
        for job in jobs.iter_mut() {
            if job.handle.as_ref().is_some_and(JoinHandle::is_finished) {
                job.finish()
            }
        }
        jobs.retain(|j| {
            j.completion
                .as_ref()
                .is_none_or(|done| now.saturating_duration_since(done.finished_at) < TTL)
        });
    }
}

struct Task {
    name: String,
    op: String,
    kind: &'static str,
    root: PathBuf,
    command: Command,
    scratch: tempfile::TempDir,
}

fn path_input(ws: &Workspace, relative: &str, folder: bool) -> Result<PathBuf, Failure> {
    let p = ws.resolve(&ws.root, relative)?;
    if (folder && !p.is_dir()) || (!folder && !p.is_file()) {
        return Err(Failure::invalid("Invalid case input type"));
    }
    Ok(p)
}

impl Task {
    fn prepare(
        ws: &Workspace,
        config: &Config,
        case: &Case,
        name: &str,
        op: &str,
        args: &Value,
    ) -> Result<Self, Failure> {
        let runner = if case.uses_compiler() {
            &config.compiler
        } else {
            &config.studio
        };
        let mut command = Command::new(
            runner
                .as_ref()
                .ok_or_else(|| Failure::invalid("Missing runner"))?,
        );
        let scratch = tempfile::tempdir().map_err(Failure::io)?;
        let dir = scratch.path();
        command.current_dir(dir).stdin(Stdio::null()).env_clear();
        for key in [
            "SystemRoot",
            "WINDIR",
            "PATH",
            "LANG",
            "LC_ALL",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
        ] {
            if let Some(v) = std::env::var_os(key) {
                command.env(key, v);
            }
        }
        for key in [
            "HOME",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "TMP",
            "TEMP",
            "TMPDIR",
            "TEST_UNDECLARED_OUTPUTS_DIR",
        ] {
            command.env(key, dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        match case {
            Case::Resources { entry } => {
                let path = ws.source(&ws.root, entry)?;
                command.arg("--check").arg(path);
            }
            Case::Ui { file } => {
                let path = path_input(ws, file, false)?;
                if !path.extension().is_some_and(|e| e == "xrtest") {
                    return Err(Failure::invalid("Expected a registered .xrtest file"));
                }
                let scenario: Value = serde_json::from_slice(&bounded_file(&path, 4 << 20)?)
                    .map_err(|_| Failure::invalid("Invalid scenario JSON"))?;
                ws.source(
                    path.parent().ok_or_else(Failure::denied)?,
                    scenario["source"]
                        .as_str()
                        .ok_or_else(|| Failure::invalid("Missing scenario source"))?,
                )?;
                command
                    .args(["--emit", "ui-test"])
                    .arg(path)
                    .arg("--output")
                    .arg(dir.join("report.json"));
            }
            Case::Trial {
                project,
                input,
                input_scene,
            } => {
                let project = path_input(ws, project, true)?;
                match op {
                    "scene.snapshot@1" => {
                        let view = args["view"].as_str().unwrap_or("play");
                        let ticks = args["ticks"].as_u64().unwrap_or(0);
                        if view != "play" && ticks != 0 {
                            return Err(Failure::invalid("Fixed ticks require the play view"));
                        }
                        command
                            .args(["snapshot", "--project"])
                            .arg(project)
                            .arg("--view")
                            .arg(view)
                            .arg("--output")
                            .arg(dir.join("frame.png"));
                        if view == "play" {
                            command.arg("--ticks").arg(ticks.to_string());
                        }
                    }
                    "project.preflight@1" => {
                        command
                            .args(["preflight", "--target", "content", "--project"])
                            .arg(project)
                            .arg("--ticks")
                            .arg(args["steps"].to_string());
                    }
                    _ => {
                        command
                            .args(["verify", "trial", "--project"])
                            .arg(project)
                            .arg("--steps")
                            .arg(args["steps"].to_string());
                        if op == "game.replay@1" {
                            let input = input
                                .as_ref()
                                .ok_or_else(|| Failure::invalid("No trial inputs registered"))?;
                            command.arg("--input").arg(path_input(ws, input, false)?);
                            if let Some(scene) = input_scene {
                                if scene.is_empty()
                                    || !scene
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                                {
                                    return Err(Failure::invalid("Invalid input scene ID"));
                                }
                                command.arg(format!("--scene={scene}"));
                            }
                        }
                    }
                }
            }
            Case::Audio { directory } => {
                command
                    .args(["verify", "audio", "--directory"])
                    .arg(path_input(ws, directory, true)?);
            }
            Case::Release {
                index,
                installed,
                previous,
            } => {
                command
                    .args(["verify", "cook", "--index"])
                    .arg(path_input(ws, index, true)?)
                    .arg("--installed")
                    .arg(path_input(ws, installed, true)?);
                if let Some(path) = previous {
                    command.arg("--previous").arg(path_input(ws, path, true)?);
                }
            }
        }
        Ok(Self {
            name: name.to_string(),
            op: op.to_string(),
            kind: case.kind(),
            root: ws.root.clone(),
            command,
            scratch,
        })
    }

    fn run(mut self, cancel: &AtomicBool, _slot: Slot) -> Result<Value, Failure> {
        if cancel.load(Ordering::Acquire) {
            return Err(Failure::new("CANCELLED", "Task cancelled before launch", 6));
        }
        let start = Instant::now();
        let dir = self.scratch.path();
        let out = dir.join("stdout");
        let err = dir.join("stderr");
        let mut child = self
            .command
            .stdout(File::create_new(&out).map_err(Failure::io)?)
            .stderr(File::create_new(&err).map_err(Failure::io)?)
            .spawn()
            .map_err(Failure::io)?;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Failure::io(e));
                }
                _ => {}
            }
            let reason = if cancel.load(Ordering::Acquire) {
                Some(("CANCELLED", "Task cancelled", 6))
            } else if start.elapsed() > Duration::from_secs(120) {
                Some(("DEADLINE_EXCEEDED", "Task exceeded 120 seconds", 6))
            } else if [&out, &err]
                .iter()
                .any(|p| p.metadata().is_ok_and(|m| m.len() > MAX_LOG))
            {
                Some(("LIMIT_EXCEEDED", "Task output exceeded its limit", 3))
            } else {
                None
            };
            if let Some((code, msg, exit)) = reason {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::new(code, msg, exit));
            }
            thread::sleep(Duration::from_millis(20));
        };
        let mut result = json!({"passed":status.success(),"caseId":self.name,"operation":self.op,"kind":self.kind,
            "exitCode":status.code(),"elapsedMs":start.elapsed().as_millis() as u64});
        if self.kind == "resources" {
            // xrackc --check has a process status and human diagnostics only.
            // Preserve that evidence without inventing structured positions.
            result["report"] = json!({"passed":status.success(),"backend":"xrackc --check",
                "checks":["frontend","mlir","translations","staticResources"],"runtimeAssetsTested":false});
        } else if self.op == "scene.snapshot@1" && status.success() {
            let image = bounded_file(&dir.join("frame.png"), MAX_IMAGE)?;
            if !image.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(Failure::invalid("Expected a PNG frame"));
            }
            result["image"] =
                json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(&image)});
        } else {
            let report = if self.op == "test.run@1" {
                dir.join("report.json")
            } else {
                out
            };
            if report.exists() {
                let bytes = bounded_file(&report, MAX_LOG)?;
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    result["report"] = value;
                } else if status.success() {
                    return Err(Failure::new(
                        "HOST_FAILED",
                        "Runner did not return a JSON report",
                        7,
                    ));
                }
            } else if status.success() {
                return Err(Failure::new("HOST_FAILED", "Missing runner report", 7));
            }
        }
        if !status.success() || self.kind == "resources" {
            let message = bounded_file(&err, MAX_LOG)?;
            if !message.is_empty() {
                result["message"] = json!(
                    String::from_utf8_lossy(&message)
                        .chars()
                        .take(2048)
                        .collect::<String>()
                );
                result["messageTruncated"] =
                    json!(String::from_utf8_lossy(&message).chars().count() > 2048);
            }
        }
        redact_paths(&mut result, dir, &self.root);
        Ok(result)
    }
}

fn redact_paths(value: &mut Value, temporary: &Path, root: &Path) {
    match value {
        Value::Object(fields)
            if fields.get("type").is_some_and(|v| v == "image")
                && fields.get("mimeType").is_some_and(|v| v == "image/png") => {}
        Value::Object(fields) => {
            for v in fields.values_mut() {
                redact_paths(v, temporary, root);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                redact_paths(row, temporary, root);
            }
        }
        Value::String(s) if s.contains(['/', '\\']) => {
            for (base, to) in [(temporary, "<temporary>"), (root, ".")] {
                let original = base.to_string_lossy();
                let name = original.strip_prefix(r"\\?\").unwrap_or(&original);
                if name.len() > 3 {
                    *s = s
                        .replace(&*original, to)
                        .replace(name, to)
                        .replace(&name.replace('\\', "/"), to);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_poll_cannot_extend_the_lifetime_of_an_unobserved_report() {
        let start = Instant::now();
        let handle = thread::spawn(move || Completion {
            finished_at: start,
            result: Ok(json!({"passed":true})),
        });
        while !handle.is_finished() {
            thread::yield_now();
        }
        let mut jobs = VecDeque::from([Job {
            id: "unobserved".into(),
            cancelled: Arc::default(),
            handle: Some(handle),
            completion: None,
        }]);
        // Simulate the first poll a full retention interval after the worker
        // completed. No wall-clock delay or background cleanup task is needed.
        Registry::prune(&mut jobs, start + TTL);
        assert!(jobs.is_empty());
    }

    #[test]
    fn finished_and_failed_workers_release_their_slots() {
        let slots = Arc::default();
        let a = Slot::acquire(&slots).unwrap();
        let _b = Slot::acquire(&slots).unwrap();
        assert!(matches!(Slot::acquire(&slots), Err(f) if f.code=="BUSY"));
        drop(a);
        assert!(Slot::acquire(&slots).is_ok());
    }
}
