use crate::protocol::{self, Frame, Invocation, Request};
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Context, Ctx, Function, Module, Runtime, Value};
use std::{
    cell::Cell,
    collections::BTreeMap,
    io::BufReader,
    rc::Rc,
    sync::{Mutex, OnceLock},
    time::Instant,
};

const GUEST_MESSAGE_CHARS: usize = 500;

/// Resolve only relative imports against the immutable package snapshot.
struct PackageResolver;
impl Resolver for PackageResolver {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let invalid = || rquickjs::Error::new_resolving(base, name);
        if attributes.is_some()
            || !(name.starts_with("./") || name.starts_with("../"))
            || name.contains(['\\', ':', '?', '#', '\0'])
        {
            return Err(invalid());
        }
        let mut parts: Vec<&str> = base
            .rsplit_once('/')
            .map_or(Vec::new(), |(dir, _)| dir.split('/').collect());
        for part in name.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(invalid());
                    }
                }
                _ => parts.push(part),
            }
        }
        if parts.is_empty() {
            return Err(invalid());
        }
        Ok(parts.join("/"))
    }
}

struct PackageLoader(BTreeMap<String, String>);
impl Loader for PackageLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        if attributes.is_some() {
            return Err(rquickjs::Error::new_loading(name));
        }
        let source = self
            .0
            .get(name)
            .ok_or_else(|| rquickjs::Error::new_loading(name))?;
        Module::declare(ctx.clone(), name, source.clone())
    }
}

struct HostError {
    code: &'static str,
    message: String,
}

impl HostError {
    fn code(code: &'static str) -> Self {
        Self {
            code,
            message: String::new(),
        }
    }

    fn from_protocol(code: String) -> Self {
        match code.as_str() {
            "plugin_frame_too_large" => Self::code("plugin_frame_too_large"),
            "plugin_invalid_frame" => Self::code("plugin_invalid_frame"),
            "plugin_worker_failed" => Self::code("plugin_worker_failed"),
            other => Self::worker(other),
        }
    }

    fn worker(detail: impl AsRef<str>) -> Self {
        Self {
            code: "plugin_worker_failed",
            message: flat(detail.as_ref(), GUEST_MESSAGE_CHARS),
        }
    }

    fn exception(detail: impl AsRef<str>) -> Self {
        Self {
            code: "plugin_exception",
            message: flat(detail.as_ref(), GUEST_MESSAGE_CHARS),
        }
    }
}

fn flat(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .take(max_chars)
        .map(|c| match c {
            '\n' | '\r' => ' ',
            other => other,
        })
        .collect()
}

fn stdin_reader() -> &'static Mutex<BufReader<std::io::Stdin>> {
    static READER: OnceLock<Mutex<BufReader<std::io::Stdin>>> = OnceLock::new();
    READER.get_or_init(|| Mutex::new(BufReader::new(std::io::stdin())))
}

fn lock_stdin() -> std::sync::MutexGuard<'static, BufReader<std::io::Stdin>> {
    stdin_reader().lock().unwrap_or_else(|err| err.into_inner())
}

fn execute(input: Invocation) -> Result<serde_json::Value, HostError> {
    let timeout = crate::invocation_timeout(&input);
    let v2 = input
        .context
        .get("apiVersion")
        .and_then(serde_json::Value::as_u64)
        == Some(2)
        || input
            .context
            .get("kind")
            .and_then(serde_json::Value::as_str)
            == Some("cli");
    let runtime = Runtime::new().map_err(|err| HostError::worker(err.to_string()))?;
    if v2 {
        runtime.set_loader(PackageResolver, PackageLoader(input.modules.clone()));
    }
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(256 * 1024);
    let deadline = Rc::new(Cell::new(None));
    {
        let deadline = Rc::clone(&deadline);
        runtime.set_interrupt_handler(Some(Box::new(move || match deadline.get() {
            Some(end) => Instant::now() >= end,
            None => false,
        })));
    }
    let context = Context::full(&runtime).map_err(|err| HostError::worker(err.to_string()))?;
    context.with(|ctx| {
        install_host(&ctx, v2)?;
        let clean_env = std::env::vars().next().is_none();
        // Guest budget starts with ready, not process spawn.
        deadline.set(Some(Instant::now() + timeout));
        protocol::send(&Frame::Ready { clean_env }).map_err(HostError::from_protocol)?;
        eval_user(&ctx, &input)
    })
}

fn install_host(ctx: &Ctx<'_>, v2: bool) -> Result<(), HostError> {
    let next_id = Rc::new(Cell::new(0_u64));
    let rpc = Function::new(ctx.clone(), move |op: String, args: String| -> String {
        let reply = (|| {
            let args =
                serde_json::from_str(&args).map_err(|_| "plugin_invalid_frame".to_string())?;
            let id = next_id.get() + 1;
            next_id.set(id);
            if v2 {
                protocol::send(&Frame::Request {
                    id,
                    method: "broker.call".into(),
                    params: serde_json::json!({"op":op,"args":args}),
                })?;
            } else {
                protocol::send(&Frame::Call {
                    request: Request { op, args },
                })?;
            }
            let mut reader = lock_stdin();
            let line = protocol::read_line(&mut *reader)?;
            if !v2 {
                return Ok(line);
            }
            let reply: serde_json::Value =
                serde_json::from_str(&line).map_err(|_| "plugin_invalid_frame")?;
            if reply["type"] != "response" || reply["id"].as_u64() != Some(id) {
                return Err("plugin_invalid_frame".to_string());
            }
            if let Some(error) = reply.get("error") {
                let code = error
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("plugin_invalid_frame")?;
                return Ok(serde_json::json!({"error":code}).to_string());
            }
            let result = reply.get("result").ok_or("plugin_invalid_frame")?;
            Ok(serde_json::json!({"data":result}).to_string())
        })();
        reply.unwrap_or_else(|error| serde_json::json!({"error": error}).to_string())
    })
    .map_err(|err| HostError::worker(err.to_string()))?;
    ctx.globals()
        .set("__rpc", rpc)
        .map_err(|err| HostError::worker(err.to_string()))?;
    ctx.eval::<(), _>(
        r#"
        const call = async (op, args = {}) => {
                const reply = JSON.parse(__rpc(op, JSON.stringify(args)));
                if (reply.error) { const error = new Error(reply.error); error.code = reply.error.split(":")[0]; throw error; }
                return reply.data;
            };
        // A declared secret is named, never passed; `account` picks one of its
        // connected accounts and is only meaningful alongside `secret`.
        const netArgs = (args, options) => {
                if (options && options.secret) {
                    args.secret = options.secret;
                    if (options.account) args.account = options.account;
                }
                return args;
            };
        globalThis.agentero = Object.freeze({
            call,
            ops: Object.freeze({ call }),
            net: Object.freeze({
                fetch: async (url, options = {}) => {
                    const response = await call("net.fetch", netArgs({url}, options));
                    return Object.freeze({status: response.status, ok: response.status >= 200 && response.status < 300,
                        url: response.url, text: async () => response.body, json: async () => JSON.parse(response.body)});
                },
                // Writes into the Vault; returns {path, bytes, sha256, url}, never content.
                download: async (url, path, options = {}) => {
                    return Object.freeze(await call("net.download", netArgs({url, path}, options)));
                }
            })
        });
    "#,
    )
    .map_err(|err| HostError::worker(err.to_string()))
}

fn eval_user(ctx: &Ctx<'_>, input: &Invocation) -> Result<serde_json::Value, HostError> {
    let result = (|| -> rquickjs::Result<String> {
        let (module, ready) = Module::declare(
            ctx.clone(),
            input.entrypoint.as_deref().unwrap_or("plugin"),
            input.source.clone(),
        )?
        .eval()?;
        ready.finish::<()>()?;
        let kind = input
            .context
            .get("kind")
            .and_then(|value| value.as_str())
            .unwrap_or("command");
        let export = match kind {
            "activate" => "activate",
            "deactivate" => "deactivate",
            "event" => "onEvent",
            _ => "run",
        };
        let payload: Value = ctx.json_parse(input.context.to_string())?;
        let value: Value = if kind == "cli" {
            let handlers: rquickjs::Object = module.get("cli")?;
            let handler: Function = handlers.get(input.command.as_str())?;
            let args: Value = ctx.json_parse(input.context["args"].to_string())?;
            let context: Value = ctx.json_parse(input.context["ctx"].to_string())?;
            handler.call((args, context))?
        } else if export == "run" {
            let run: Function = module.get(export)?;
            run.call((input.command.clone(), payload))?
        } else {
            match module.get::<_, Function>(export) {
                Ok(handler) if export == "onEvent" => {
                    handler.call((input.context["event"].as_str().unwrap_or(""), payload))?
                }
                Ok(handler) => handler.call((payload,))?,
                Err(_) => Value::new_null(ctx.clone()),
            }
        };
        // Promise.resolve also accepts a synchronous plugin result.
        ctx.globals().set("__result", value)?;
        let promise: rquickjs::Promise =
            ctx.eval("Promise.resolve(__result).then(value => JSON.stringify(value ?? null))")?;
        promise.finish()
    })();
    match result {
        Ok(json) => {
            serde_json::from_str(&json).map_err(|_| HostError::code("plugin_invalid_result"))
        }
        Err(error) => Err(HostError::exception(caught_message(ctx, &error))),
    }
}

fn caught_message(ctx: &Ctx<'_>, error: &rquickjs::Error) -> String {
    let caught = ctx.catch();
    if let Some(text) = caught.as_string().and_then(|text| text.to_string().ok()) {
        return text;
    }
    if let Some(exception) = caught.as_exception() {
        return exception.to_string();
    }
    error.to_string()
}

fn exit_with(result: Result<serde_json::Value, HostError>) -> i32 {
    let sent = match result {
        Ok(value) => match protocol::encode(&Frame::Done { value }) {
            Ok(bytes) => protocol::write_frame(&bytes).is_ok(),
            Err(code) => {
                let code = if code == "plugin_frame_too_large" {
                    "plugin_frame_too_large"
                } else {
                    "plugin_worker_failed"
                };
                protocol::send(&Frame::Failed {
                    code: code.into(),
                    message: String::new(),
                })
                .is_ok()
            }
        },
        Err(error) => protocol::send(&Frame::Failed {
            code: error.code.into(),
            message: error.message,
        })
        .is_ok(),
    };
    i32::from(!sent)
}

pub fn worker_main() -> i32 {
    let parsed = (|| {
        let line = {
            let mut reader = lock_stdin();
            protocol::read_limited(&mut *reader, crate::MAX_INVOCATION)
                .map_err(HostError::from_protocol)?
        };
        serde_json::from_str(&line).map_err(|_| HostError::code("plugin_invalid_frame"))
    })();
    exit_with(parsed.and_then(execute))
}
