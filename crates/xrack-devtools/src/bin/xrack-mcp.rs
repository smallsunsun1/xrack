//! Local stdio adapter. Control, draft edits and trusted tasks are opt-in.
use clap::Parser;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use xrack_devtools::{Access, Permission, Workspace};

#[derive(Parser)]
#[command(
    name = "xrack-mcp",
    version,
    about = "XRack development tools over MCP stdio. Read-only by default."
)]
struct Options {
    /// Bind the server to one local workspace for its lifetime.
    #[arg(long, alias = "project")]
    workspace: PathBuf,
    /// Explicitly trust this local registry of named tests and Studio tasks.
    #[arg(long)]
    tasks: Option<PathBuf>,
    /// Allow named input only on development hosts explicitly configured for control.
    #[arg(long)]
    allow_control: bool,
    /// Offer draft editing with approval in Studio. Does not enable saving.
    #[arg(long)]
    allow_edit: bool,
    /// Reuse this client's Studio receipts after restart. Create or read a
    /// private, absolute state file outside the workspace. Requires --allow-edit.
    #[arg(long, requires = "allow_edit")]
    client_state: Option<PathBuf>,
}

const MAX_LINE: u64 = 64 * 1024;
const LEGACY: &str = "2025-11-25";
const MODERN: &str = "2026-07-28";
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn dispatch(
    workspace: &Workspace,
    initialized: &mut bool,
    request: Value,
    cancelled: &AtomicBool,
) -> Option<Value> {
    let id = &request["id"];
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0"
        || method.is_none()
        || (request.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64()))
    {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    }
    request.get("id")?;
    let params = &request["params"];
    if !params.is_null() && !params.is_object() {
        return Some(error(id, -32602, "Expected named parameters"));
    }
    let info = json!({"name":"xrack-devtools","version":env!("CARGO_PKG_VERSION")});
    let meta = &params["_meta"];
    let modern = meta.get(VERSION).is_some();
    if modern {
        if meta[VERSION] != MODERN {
            let mut reply = error(id, -32022, "Unsupported protocol version");
            reply["error"]["data"] = json!({"supported":[MODERN]});
            return Some(reply);
        }
        if !meta[CAPABILITIES].is_object() {
            return Some(error(id, -32602, "Missing client capabilities"));
        }
    }
    let method = method?;
    let capabilities = json!({"tools":{},"resources":{}});
    if matches!(
        method,
        "tools/list" | "resources/list" | "resources/templates/list"
    ) && params.get("cursor").is_some()
    {
        return Some(error(id, -32602, "Unknown cursor"));
    }
    let mut result = match method {
        "server/discover" if modern => json!({
            "supportedVersions": [MODERN],
            "capabilities": capabilities,
            "_meta":{"io.modelcontextprotocol/serverInfo":info},
        }),
        "server/discover" => return Some(error(id, -32602, "Missing protocol metadata")),
        "initialize" if modern => return Some(error(id, -32601, "Use server/discover")),
        "initialize" => {
            if params["protocolVersion"].as_str().is_none() {
                return Some(error(id, -32602, "Missing protocolVersion"));
            }
            *initialized = true;
            json!({"protocolVersion":LEGACY,"capabilities":capabilities,"serverInfo":info})
        }
        "ping" => json!({}),
        _ if !modern && !*initialized => {
            return Some(error(id, -32002, "Initialize the MCP session first"));
        }
        "resources/list" => json!({"resources": workspace.resources()}),
        "resources/templates/list" => json!({"resourceTemplates": Workspace::resource_templates()}),
        "resources/read" => {
            let Some(uri) = params["uri"].as_str() else {
                return Some(error(id, -32602, "Missing resource URI"));
            };
            let Some(data) = workspace.read_resource(uri) else {
                return Some(error(
                    id,
                    if modern { -32602 } else { -32002 },
                    "Resource not found",
                ));
            };
            json!({"contents":[{"uri":uri,"mimeType":"application/json","text":data.to_string()}]})
        }
        "tools/list" => {
            let tools: Vec<_> = workspace.operations()
                .map(|desc| {
                    json!({
                        "name": desc.tool,
                        "description": desc.description,
                        "inputSchema": desc.input_schema(),
                        "outputSchema": desc.output_schema(),
                        "annotations": {
                            "readOnlyHint": desc.read_only(),
                            "openWorldHint": !desc.read_only() && matches!(desc.permission, Permission::Control | Permission::Execute)
                        }
                    })
                })
                .collect();
            json!({"tools":tools})
        }
        "tools/call" => {
            let Some(desc) = workspace.operations().find(|d| params["name"] == d.tool) else {
                return Some(error(id, -32602, "Unknown tool"));
            };
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let key = id
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| id.to_string());
            let mut outcome = workspace.execute_cancellable(desc, args, &key, cancelled);
            let mut content = Vec::new();
            if matches!(
                desc.tool,
                "xrack_scene_snapshot" | "xrack_job_status" | "xrack_job_cancel"
            ) {
                let path = if desc.tool == "xrack_scene_snapshot" {
                    "/data/image"
                } else {
                    "/data/result/image"
                };
                if let Some(image) = outcome.value.pointer_mut(path) {
                    let data = image.take();
                    *image = json!({"mimeType":"image/png","attached":true});
                    content.push(data);
                }
            }
            content.insert(0, json!({"type":"text","text":outcome.value.to_string()}));
            json!({"isError":outcome.exit>1,"content":content,"structuredContent":outcome.value})
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    if modern {
        result["resultType"] = json!("complete");
        if matches!(
            method,
            "server/discover" | "tools/list" | "resources/list" | "resources/templates/list"
        ) {
            result["ttlMs"] = json!(60000);
            result["cacheScope"] = json!("private");
        }
    }
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

// Keep reading stdin while a disk check runs. The bounded worker owns stdout
// and preserves request order. Cancellation discards a pending result even
// when an already running parser cannot stop in the middle of a document.
type Pending = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>;

enum Message {
    Request {
        key: Option<String>,
        request: Value,
        cancelled: Arc<AtomicBool>,
    },
    Error(Value),
}

fn read_requests(sender: mpsc::SyncSender<Message>, pending: &Pending) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        let message = if line.len() as u64 > MAX_LINE {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Message::Error(error(&Value::Null, -32600, "Request exceeds 64 KiB"))
        } else {
            match serde_json::from_slice::<Value>(&line) {
                Ok(request) => {
                    let key = request.get("id").map(Value::to_string);
                    let mut active = pending
                        .lock()
                        .map_err(|_| io::Error::other("Request queue failed"))?;
                    if request["jsonrpc"] == "2.0"
                        && key.is_none()
                        && request["method"] == "notifications/cancelled"
                    {
                        let target = request["params"]["requestId"].to_string();
                        if let Some(cancelled) = active.get_mut(&target) {
                            cancelled.store(true, Ordering::Release);
                        }
                        continue;
                    }
                    let cancelled = Arc::new(AtomicBool::new(false));
                    if let Some(id) = &key {
                        if active.contains_key(id) {
                            Message::Error(error(
                                &Value::Null,
                                -32600,
                                "Duplicate in-flight request ID",
                            ))
                        } else {
                            active.insert(id.clone(), cancelled.clone());
                            Message::Request {
                                key,
                                request,
                                cancelled,
                            }
                        }
                    } else {
                        Message::Request {
                            key,
                            request,
                            cancelled,
                        }
                    }
                }
                Err(_) => Message::Error(error(&Value::Null, -32700, "Parse error")),
            }
        };
        if sender.send(message).is_err() {
            break;
        }
    }
    Ok(())
}

fn serve(workspace: &Workspace) -> io::Result<()> {
    let (sender, receiver) = mpsc::sync_channel(16);
    let pending = Pending::default();
    std::thread::scope(|scope| {
        let state = pending.clone();
        let worker = scope.spawn(move || -> io::Result<()> {
            let mut output = io::stdout().lock();
            let mut initialized = false;
            for message in receiver {
                let reply = match message {
                    Message::Error(reply) => reply,
                    Message::Request {
                        key,
                        request,
                        cancelled,
                    } => {
                        let result = if cancelled.load(Ordering::Acquire) {
                            None
                        } else {
                            dispatch(workspace, &mut initialized, request, &cancelled)
                        };
                        if let Some(id) = key {
                            state
                                .lock()
                                .map_err(|_| io::Error::other("Request queue failed"))?
                                .remove(&id);
                        }
                        if cancelled.load(Ordering::Acquire) {
                            continue;
                        }
                        let Some(reply) = result else {
                            continue;
                        };
                        reply
                    }
                };
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
            Ok(())
        });
        read_requests(sender, &pending)?;
        worker
            .join()
            .map_err(|_| io::Error::other("MCP worker failed"))?
    })
}

fn main() -> ExitCode {
    let options = Options::parse();
    match Workspace::open(&options.workspace)
        .and_then(|w| w.with_tasks(options.tasks.as_deref()))
        .and_then(|w| match options.client_state.as_deref() {
            Some(file) => w.for_mcp_with_state(file),
            None => w.for_mcp(),
        }) {
        Err(e) => {
            eprintln!("{}: {}", e.code, e.message);
            ExitCode::from(e.exit)
        }
        Ok(workspace) => match serve(&workspace.with_access(Access {
            control: options.allow_control,
            edit: options.allow_edit,
        })) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
    }
}
