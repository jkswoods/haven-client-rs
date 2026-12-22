use rquickjs::{qjs, Context, Ctx, Runtime};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    io::{self, BufRead, Write},
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

pub struct Engine {
    context: Context,
    runtime: Runtime,
    deadline: Rc<Cell<Instant>>,
}

// rquickjs 0.15 exposes a full drain, but a plugin can keep adding jobs.
// Step the queue one job at a time to retain the per-request bound.
fn run_jobs(ctx: &Ctx<'_>) -> Result<(), ()> {
    for _ in 0..32 {
        let mut owner = std::ptr::null_mut();
        // SAFETY: Context::with holds the runtime lock and keeps our sole
        // context alive. QuickJS writes a borrowed context to the out pointer.
        // Neither pointer escapes this call.
        let result = unsafe {
            qjs::JS_ExecutePendingJob(qjs::JS_GetRuntime(ctx.as_raw().as_ptr()), &mut owner)
        };
        match result {
            0 => break,
            1 => continue,
            _ => {
                // Consume the runtime exception before rejecting this request.
                drop(ctx.catch());
                return Err(());
            }
        }
    }
    Ok(())
}

impl Engine {
    pub fn new() -> Option<Self> {
        let runtime = Runtime::new().ok()?;
        runtime.set_memory_limit(24 * 1024 * 1024);
        runtime.set_max_stack_size(384 * 1024);
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(1)));
        let until = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > until.get())));
        let context = Context::full(&runtime).ok()?;
        context
            .with(|c| c.eval::<(), _>(include_str!("api.js")))
            .ok()?;
        Some(Self {
            context,
            runtime,
            deadline,
        })
    }
    pub fn evaluate(&self, request: &str) -> Result<Value, ()> {
        self.deadline
            .set(Instant::now() + Duration::from_millis(100));
        self.context
            .with(|c| {
                c.globals().set("__input", request)?;
                c.eval::<(), _>("__run(JSON.parse(__input))")
            })
            .map_err(|_| ())?;
        self.context.with(|ctx| run_jobs(&ctx))?;
        if self.runtime.is_job_pending() {
            return Err(());
        }
        let output = self
            .context
            .with(|c| c.eval::<String, _>("__read()"))
            .map_err(|_| ())?;
        if output.len() > 96 * 1024 {
            return Err(());
        }
        serde_json::from_str(&output).map_err(|_| ())
    }
}
pub fn worker() {
    let Some(vm) = Engine::new() else { return };
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let Ok(input) = line else { break };
        if input.len() > 4 * 1024 * 1024 {
            break;
        }
        let Ok(value) = vm.evaluate(&input) else {
            break;
        };
        if writeln!(out, "{value}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}
pub struct Process {
    tx: SyncSender<Value>,
    pub rx: Receiver<Value>,
    pub badges: Value,
    pub actions: Vec<String>,
}
impl Process {
    pub fn send(&self, value: Value) {
        let _ = self.tx.try_send(value);
    }
    pub fn start(first: Value, wake: crate::connection::Wake) -> Result<Self, String> {
        let mut cmd =
            Command::new(std::env::current_exe().map_err(|_| "Cannot locate plugin host.")?);
        cmd.arg("--plugin-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_clear();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
            if let Some(root) = std::env::var_os("SYSTEMROOT") {
                cmd.env("SYSTEMROOT", root);
            }
        }
        let mut child = cmd.spawn().map_err(|_| "Cannot launch plugin host.")?;
        let mut writer = child.stdin.take().unwrap();
        let mut reader = io::BufReader::new(child.stdout.take().unwrap());
        let (tx, requests) = mpsc::sync_channel::<Value>(8);
        let (res, rx) = mpsc::sync_channel(8);
        let (finished, done) = mpsc::channel();
        std::thread::spawn(move || {
            // Timers belong to the plugin. Idle workers sleep until a real
            // request, without a 500 ms tick through every server window.
            let mut timer = None;
            let mut previous = Value::Null;
            loop {
                let msg = if let Some(wait) = timer {
                    match requests.recv_timeout(wait) {
                        Ok(msg) => msg,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => json!({}),
                    }
                } else {
                    let Ok(msg) = requests.recv() else {
                        break;
                    };
                    msg
                };
                if finished.send(false).is_err() {
                    break;
                }
                if writeln!(writer, "{msg}")
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.is_empty() {
                    break;
                }
                if finished.send(true).is_err() {
                    break;
                }
                let Ok(mut val) = serde_json::from_str::<Value>(&line) else {
                    break;
                };
                timer = val
                    .get_mut("next")
                    .and_then(|v| v.take().as_u64())
                    .map(|ms| Duration::from_millis(ms.clamp(50, 86_400_000)));
                let transient =
                    val["data"].is_object() || val["notice"] != "" || val["draft"] != "";
                // A snapshot resets the channel's badges on the UI thread.
                // Even an identical reply must repopulate them. Only suppress
                // duplicate background work, such as an idle timer tick.
                if msg.get("snapshot").is_some() || transient || val != previous {
                    previous = if transient { Value::Null } else { val.clone() };
                    if res.send(val).is_err() {
                        break;
                    }
                    wake.request();
                }
                if msg["stop"] == true {
                    break;
                }
            }
            drop(res);
            wake.request();
        });
        std::thread::spawn(move || {
            while let Ok(start) = done.recv() {
                if !start && !matches!(done.recv_timeout(Duration::from_secs(2)), Ok(true)) {
                    break;
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        let p = Self {
            tx,
            rx,
            badges: Value::Null,
            actions: vec![],
        };
        p.send(first);
        Ok(p)
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.send(json!({"stop":true}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_jobs_have_a_per_request_limit_even_when_chained() {
        let engine = Engine::new().unwrap();
        let start = |source| json!({"name":"Busy", "source":source}).to_string();
        let allowed = start("function start(){ for(let n=1;n<=32;n++) queueMicrotask(()=>HavenApi.Native.setDraft(String(n))); }");
        for _ in 0..2 {
            assert_eq!(engine.evaluate(&allowed).unwrap()["draft"], "32");
        }
        let chained = start("function start(){ let n=33; function next(){ if(--n) Promise.resolve().then(next); } queueMicrotask(next); }");
        assert!(engine.evaluate(&chained).is_err());
    }
    #[test]
    fn a_failed_job_aborts_without_leaving_an_exception() {
        let engine = Engine::new().unwrap();
        let source = "function start(){ queueMicrotask(()=>HavenApi.socket.emit('message',{})); }";
        assert!(engine
            .evaluate(&json!({"name":"Denied","source":source}).to_string())
            .is_err());
        assert!(!engine.context.with(|ctx| ctx.has_exception()));
    }
    #[test]
    fn limits_runaway_scripts() {
        let e = Engine::new().unwrap();
        assert!(e
            .evaluate(&json!({"source":"while (true){}","name":"Bad"}).to_string())
            .is_err());
    }
    #[test]
    fn local_plugin_lifecycle() {
        let e = Engine::new().unwrap();
        let value=e.evaluate(&json!({"name":"ChannelNote","source":include_str!("../../examples/ChannelNote.plugin.js"),"snapshot":{"messages":[],"channel":{"name":"general"}}}).to_string()).unwrap();
        assert_eq!(value["actions"][0], "Draft a channel note");
        assert_eq!(
            e.evaluate(r#"{"action":"Draft a channel note"}"#).unwrap()["draft"],
            "Notes from #general — "
        );
        assert!(e.evaluate(r#"{"stop":true}"#).unwrap()["actions"]
            .as_array()
            .unwrap()
            .is_empty());
    }
}

#[test]
fn idle_plugins_have_no_timer_and_active_ones_report_their_own_deadline() {
    let e = Engine::new().unwrap();
    let first=e.evaluate(&json!({"source":"function start(){ window.handle=setInterval(()=>{}, 5000); }","snapshot":{"messages":[]}}).to_string()).unwrap();
    assert!((1..=5000).contains(&first["next"].as_u64().unwrap()));
    let e = Engine::new().unwrap();
    let idle = e
        .evaluate(&json!({"source":"function start(){}","snapshot":{"messages":[]}}).to_string())
        .unwrap();
    assert!(idle["next"].is_null());
}
