//! The engine: runs the modules of one add-on and carries its wishes to ADM.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::function::Args;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Context, Ctx, Error, Exception, Function, Module, Object, Result, Runtime, Value};

use crate::html::Pages;
use crate::proto::{FromBox, MAX_RESULT, Need, Stop, ToBox};

const MAIN: &str = "main.js";
/// Requests and questions to the store that one call may make; ADM draws the line for requests
/// far lower.
const MAX_NEEDS: u32 = 200;
const MAX_LOGS: u32 = 200;
const MAX_LOG: usize = 2000;

/// The line to ADM.
pub trait Pipe {
    fn send(&mut self, m: FromBox);
    /// Waits for the next line; `None` once ADM is gone.
    fn next(&mut self) -> Option<ToBox>;
}

pub struct Limits {
    pub memory: usize,
    /// How long code may work in one call; waiting for answers doesn't count.
    pub busy: Duration,
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            memory: 64 * 1024 * 1024,
            busy: Duration::from_secs(2),
            stack: 512 * 1024,
        }
    }
}

/// Runs one add-on until ADM is gone or a limit is hit.
pub fn serve(mut pipe: impl Pipe, limits: Limits, locked: bool) {
    let Some(ToBox::Load(start)) = pipe.next() else {
        return;
    };
    let failed = |pipe: &mut dyn Pipe| pipe.send(FromBox::Failed { stop: Stop::Memory });
    let Ok(rt) = Runtime::new() else {
        return failed(&mut pipe);
    };
    rt.set_memory_limit(limits.memory);
    rt.set_max_stack_size(limits.stack);
    let clock = Rc::new(Clock::new(limits.busy));
    let c = clock.clone();
    rt.set_interrupt_handler(Some(Box::new(move || c.is_over())));
    let main = start.modules.get(MAIN).cloned().unwrap_or_default();
    let files = Rc::new(start.modules);
    rt.set_loader(Files(files.clone()), Files(files));
    let Ok(context) = Context::full(&rt) else {
        return failed(&mut pipe);
    };
    context.with(|ctx| {
        let room = Rc::new(Room::default());
        let Ok(tools) = tools(&ctx, &room, &start.lang, &start.settings) else {
            return failed(&mut pipe);
        };
        let mut run = Run {
            ctx,
            pipe: &mut pipe,
            clock,
            room,
            tools,
        };
        match run.load(main) {
            Ok((own, exports)) => {
                run.pipe.send(FromBox::Ready { locked, exports });
                run.calls(&own);
            }
            Err(Some(stop)) => run.pipe.send(FromBox::Failed { stop }),
            Err(None) => {}
        }
    });
}

/// Adds up the time in which code works.
struct Clock {
    most: Duration,
    used: Cell<Duration>,
    since: Cell<Option<Instant>>,
}

impl Clock {
    fn new(most: Duration) -> Clock {
        Clock {
            most,
            used: Cell::default(),
            since: Cell::default(),
        }
    }
    fn used(&self) -> Duration {
        self.used.get() + self.since.get().map_or(Duration::ZERO, |s| s.elapsed())
    }
    fn is_over(&self) -> bool {
        self.used() > self.most
    }
    fn go(&self) {
        self.since.set(Some(Instant::now()));
    }
    fn rest(&self) {
        self.used.set(self.used());
        self.since.set(None);
    }
}

/// What a call has asked for and read.
#[derive(Default)]
struct Room {
    out: RefCell<Vec<FromBox>>,
    pages: RefCell<Pages>,
    last_id: Cell<u32>,
    needs: Cell<u32>,
    open: Cell<u32>,
    logs: Cell<u32>,
    /// While the modules are read, nothing can be asked.
    ready: Cell<bool>,
}

impl Room {
    fn clear(&self) {
        *self.pages.borrow_mut() = Pages::default();
        for n in [&self.needs, &self.open, &self.logs] {
            n.set(0);
        }
        self.ready.set(true);
    }

    fn need(&self, line: &str) -> anyhow::Result<u32> {
        anyhow::ensure!(self.ready.get(), "adm asks only inside a function");
        anyhow::ensure!(self.needs.get() < MAX_NEEDS, "too many requests");
        let need: Need = serde_json::from_str(line)?;
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        self.needs.set(self.needs.get() + 1);
        self.open.set(self.open.get() + 1);
        self.out.borrow_mut().push(FromBox::Need { id, need });
        Ok(id)
    }

    fn log(&self, text: &str) {
        if self.logs.get() < MAX_LOGS {
            self.logs.set(self.logs.get() + 1);
            let text = text.chars().take(MAX_LOG).collect();
            self.out.borrow_mut().push(FromBox::Log { text });
        }
    }
}

/// The modules of the package, and nothing else.
struct Files(Rc<BTreeMap<String, String>>);

impl Resolver for Files {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        beside(base, name)
            .filter(|n| self.0.contains_key(n))
            .ok_or_else(|| Error::new_resolving_message(base, name, "not a file of the add-on"))
    }
}

/// "./a.js" and "../a.js" as seen from another module; what leads out of the package is nothing.
fn beside(base: &str, name: &str) -> Option<String> {
    if !name.starts_with("./") && !name.starts_with("../") {
        return None;
    }
    let mut path: Vec<&str> = base.split('/').collect();
    path.pop();
    for part in name.split('/') {
        match part {
            "." => {}
            ".." => drop(path.pop()?),
            _ => path.push(part),
        }
    }
    Some(path.join("/"))
}

impl Loader for Files {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        let code = self.0.get(name).ok_or_else(|| Error::new_loading(name))?;
        Module::declare(ctx.clone(), name, code.as_str())
    }
}

/// ADM's end of `adm`.
struct Tools<'js> {
    settle: Function<'js>,
    json: Function<'js>,
    forget: Function<'js>,
}

fn tools<'js>(
    ctx: &Ctx<'js>,
    room: &Rc<Room>,
    lang: &str,
    settings: &BTreeMap<String, serde_json::Value>,
) -> Result<Tools<'js>> {
    fn or_throw<T>(ctx: &Ctx<'_>, r: anyhow::Result<T>) -> Result<T> {
        r.map_err(|e| Exception::throw_message(ctx, &e.to_string()))
    }
    let host = Object::new(ctx.clone())?;
    let r = room.clone();
    let need = move |c: Ctx<'js>, line: String| or_throw(&c, r.need(&line));
    host.set("need", Function::new(ctx.clone(), need)?)?;
    let r = room.clone();
    let log = move |text: String| r.log(&text);
    host.set("log", Function::new(ctx.clone(), log)?)?;
    let r = room.clone();
    let html = move |c: Ctx<'js>, page: String| or_throw(&c, r.pages.borrow_mut().read(&page));
    host.set("html", Function::new(ctx.clone(), html)?)?;
    for (name, most) in [("all", usize::MAX), ("one", 1)] {
        let r = room.clone();
        let find = move |c: Ctx<'js>, id: u32, selector: String| {
            or_throw(&c, r.pages.borrow_mut().find(id, &selector, most))
        };
        host.set(name, Function::new(ctx.clone(), find)?)?;
    }
    let r = room.clone();
    let text = move |c: Ctx<'js>, id: u32| or_throw(&c, r.pages.borrow().text(id));
    host.set("text", Function::new(ctx.clone(), text)?)?;
    let r = room.clone();
    let attr =
        move |c: Ctx<'js>, id: u32, name: String| or_throw(&c, r.pages.borrow().attr(id, &name));
    host.set("attr", Function::new(ctx.clone(), attr)?)?;
    let link = |address: String, base: String| {
        let whole = url::Url::parse(&base).and_then(|b| b.join(address.trim()));
        whole.ok().map(String::from)
    };
    host.set("link", Function::new(ctx.clone(), link)?)?;

    let mut options = EvalOptions::default();
    options.filename = Some("adm".into());
    let prelude: Function = ctx.eval_with_options(include_str!("prelude.js"), options)?;
    let settings = ctx.json_parse(serde_json::json!(settings).to_string())?;
    let made: Object = prelude.call((host, lang, settings))?;
    Ok(Tools {
        settle: made.get("settle")?,
        json: made.get("json")?,
        forget: made.get("forget")?,
    })
}

struct Run<'a, 'js, P: Pipe> {
    ctx: Ctx<'js>,
    pipe: &'a mut P,
    clock: Rc<Clock>,
    room: Rc<Room>,
    tools: Tools<'js>,
}

/// Why something ended; `None` when ADM itself is gone.
type Ended = Option<Stop>;

impl<'js, P: Pipe> Run<'_, 'js, P> {
    fn load(&mut self, code: String) -> std::result::Result<(Object<'js>, Vec<String>), Ended> {
        let module = self.work(|r| {
            let module = Module::declare(r.ctx.clone(), MAIN, code)?;
            let (module, promise) = module.eval()?;
            Ok((module, promise.into_value()))
        });
        let (module, promise) = module.map_err(Some)?;
        self.wait(promise)?;
        self.work(|_| {
            let own = module.namespace()?;
            let mut exports = Vec::new();
            for name in own.keys::<String>() {
                let name = name?;
                if own.get::<_, Value>(name.as_str())?.is_function() {
                    exports.push(name);
                }
            }
            Ok((own, exports))
        })
        .map_err(Some)
    }

    fn calls(&mut self, own: &Object<'js>) {
        while let Some(m) = self.pipe.next() {
            let ToBox::Call { name, args } = m else {
                continue;
            };
            self.clock.used.set(Duration::ZERO);
            self.room.clear();
            let end = match self.call(own, &name, &args) {
                Ok(value) => FromBox::Done { value },
                Err(Some(stop)) => FromBox::Failed { stop },
                Err(None) => return,
            };
            let last = matches!(
                end,
                FromBox::Failed {
                    stop: Stop::Slow | Stop::Memory
                }
            );
            self.pipe.send(end);
            if last {
                return;
            }
        }
    }

    fn call(
        &mut self,
        own: &Object<'js>,
        name: &str,
        args: &[serde_json::Value],
    ) -> std::result::Result<serde_json::Value, Ended> {
        let thrown = |message: String| {
            Some(Stop::Thrown {
                message,
                at: String::new(),
            })
        };
        let begun = self.work(|r| {
            r.tools.forget.call::<_, ()>(())?;
            let Ok(f) = own.get::<_, Function>(name) else {
                return Ok(None);
            };
            let mut all = Args::new(r.ctx.clone(), args.len());
            for a in args {
                all.push_arg(r.ctx.json_parse(a.to_string())?)?;
            }
            f.call_arg::<Value>(all).map(Some)
        });
        let begun = begun
            .map_err(Some)?
            .ok_or_else(|| thrown(format!("there is no function {name}")))?;
        let result = self.wait(begun)?;
        let text = self
            .work(|r| r.tools.json.call::<_, Option<String>>((result,)))
            .map_err(Some)?;
        if text.as_ref().is_some_and(|t| t.len() > MAX_RESULT) {
            return Err(thrown("the result is larger than 2 MB".into()));
        }
        serde_json::from_str(text.as_deref().unwrap_or("null"))
            .map_err(|e| thrown(format!("the result can't be read: {e}")))
    }

    /// Lets the code go on until this value is there.
    fn wait(&mut self, value: Value<'js>) -> std::result::Result<Value<'js>, Ended> {
        let Some(promise) = value.as_promise().cloned() else {
            return Ok(value);
        };
        loop {
            let done = self.work(|r| {
                while r.ctx.execute_pending_job() {
                    if r.clock.is_over() {
                        return Err(Error::Unknown);
                    }
                }
                promise.result::<Value>().transpose()
            });
            if let Some(value) = done.map_err(Some)? {
                return Ok(value);
            }
            if self.room.open.get() == 0 {
                return Err(Some(Stop::Thrown {
                    message: "it waits for a promise that never finishes".into(),
                    at: String::new(),
                }));
            }
            // Only answers are expected; what else comes belongs to nothing.
            if let ToBox::Answer { id, ok, error } = self.pipe.next().ok_or(None)? {
                self.room.open.set(self.room.open.get().saturating_sub(1));
                self.work(|r| {
                    let ctx = &r.ctx;
                    let (well, value) = match error {
                        Some(e) => (false, rquickjs::IntoJs::into_js(e, ctx)?),
                        None => (true, ctx.json_parse(ok.unwrap_or_default().to_string())?),
                    };
                    r.tools.settle.call::<_, ()>((id, well, value))
                })
                .map_err(Some)?;
            }
        }
    }

    /// One stretch of work: its time counts, and what it asked for goes out at its end.
    fn work<T>(&mut self, f: impl FnOnce(&Self) -> Result<T>) -> std::result::Result<T, Stop> {
        self.clock.go();
        let result = f(self);
        self.clock.rest();
        let result = result.map_err(|e| self.stop(e));
        for m in self.room.out.take() {
            self.pipe.send(m);
        }
        result
    }

    fn stop(&self, e: Error) -> Stop {
        if self.clock.is_over() {
            return Stop::Slow;
        }
        if matches!(e, Error::Allocation) {
            return Stop::Memory;
        }
        let (message, at) = if e.is_exception() {
            let thrown = self.ctx.catch();
            if thrown.is_null() || thrown.is_undefined() {
                return Stop::Memory;
            }
            match thrown.as_exception() {
                Some(x) => (
                    x.message().unwrap_or_default(),
                    place(&x.stack().unwrap_or_default()),
                ),
                None => {
                    let text = thrown.get::<rquickjs::Coerced<String>>();
                    (text.map(|t| t.0).unwrap_or_default(), String::new())
                }
            }
        } else {
            (e.to_string(), String::new())
        };
        if message == "out of memory" {
            return Stop::Memory;
        }
        Stop::Thrown {
            message: message.chars().take(500).collect(),
            at,
        }
    }
}

/// The first place in the add-on's own files: "main.js:3" out of "at search (main.js:3:10)".
/// Inside `return …` the engine knows only the place before it, often where the function starts.
fn place(stack: &str) -> String {
    let places = stack.lines().filter_map(|l| {
        let l = l.trim().trim_end_matches(')');
        let l = l.rsplit(['(', ' ']).next()?;
        let mut parts = l.rsplitn(3, ':');
        let (_, line, file) = (parts.next()?, parts.next()?, parts.next()?);
        file.ends_with(".js").then(|| format!("{file}:{line}"))
    });
    places.into_iter().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{FromBox, Limits, Need, Pipe, Stop, ToBox, serve};
    use crate::proto::Start;

    struct Lists {
        to: VecDeque<(ToBox, Duration)>,
        from: Rc<RefCell<Vec<FromBox>>>,
    }

    impl Pipe for Lists {
        fn send(&mut self, m: FromBox) {
            self.from.borrow_mut().push(m);
        }
        fn next(&mut self) -> Option<ToBox> {
            let (m, wait) = self.to.pop_front()?;
            std::thread::sleep(wait);
            Some(m)
        }
    }

    fn load(files: &[(&str, &str)]) -> ToBox {
        let modules = files
            .iter()
            .map(|(n, c)| (n.to_string(), c.to_string()))
            .collect();
        ToBox::Load(Start {
            modules,
            lang: "tr".into(),
            settings: [("dil".to_string(), json!("ug"))].into(),
        })
    }

    fn call(args: Value) -> ToBox {
        let Value::Array(args) = args else { panic!() };
        ToBox::Call {
            name: "search".into(),
            args,
        }
    }

    fn answer(id: u32, ok: Value) -> ToBox {
        ToBox::Answer {
            id,
            ok: Some(ok),
            error: None,
        }
    }

    fn page(body: &str) -> Value {
        json!({"status": 200, "url": "https://a.org/", "headers": {"content-type": "text/html"}, "body": body})
    }

    fn talk(to: Vec<ToBox>, wait: Duration) -> Vec<FromBox> {
        talk_for(to, wait, Duration::from_millis(200))
    }

    fn talk_for(to: Vec<ToBox>, wait: Duration, busy: Duration) -> Vec<FromBox> {
        let from = Rc::new(RefCell::new(Vec::new()));
        let to = to
            .into_iter()
            .map(|m| {
                let w = if matches!(m, ToBox::Answer { .. }) {
                    wait
                } else {
                    Duration::ZERO
                };
                (m, w)
            })
            .collect();
        let limits = Limits {
            busy,
            ..Default::default()
        };
        serve(
            Lists {
                to,
                from: from.clone(),
            },
            limits,
            true,
        );
        from.take()
    }

    /// What `search` gives for this body.
    fn run_with(body: &str, args: Value, answers: Vec<ToBox>) -> FromBox {
        let code = format!("export async function search(a, b) {{ {body} }}");
        let mut to = vec![load(&[("main.js", &code)]), call(args)];
        to.extend(answers);
        // Reading HTML is slow in a build for tests.
        let busy = if body.contains("adm.html") {
            20_000
        } else {
            200
        };
        talk_for(to, Duration::ZERO, Duration::from_millis(busy))
            .pop()
            .unwrap()
    }

    fn run(body: &str) -> FromBox {
        run_with(body, json!([]), vec![])
    }

    fn done(value: Value) -> FromBox {
        FromBox::Done { value }
    }

    fn thrown(m: FromBox) -> (String, String) {
        match m {
            FromBox::Failed {
                stop: Stop::Thrown { message, at },
            } => (message, at),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_add_on_searches_and_waits_for_its_answers() {
        let code = "export async function search(q, kind) {
            const [a, b] = await Promise.all([adm.get('https://a.org/?q=' + q), adm.get('https://a.org/b', {headers: {Accept: 1}})]);
            return [{title: a.text() + b.text() + kind + adm.lang}];
        }
        export const search2 = 1;";
        let out = talk(
            vec![
                load(&[("main.js", code)]),
                call(json!(["kedi", "video"])),
                answer(2, page("B")),
                answer(1, page("A")),
                call(json!(["x", "y"])),
                answer(3, page("C")),
                answer(4, page("D")),
            ],
            Duration::ZERO,
        );
        assert_eq!(
            out[0],
            FromBox::Ready {
                locked: true,
                exports: vec!["search".into()]
            }
        );
        let FromBox::Need {
            id: 1,
            need: Need::Fetch { method, url, .. },
        } = &out[1]
        else {
            panic!("{out:?}")
        };
        assert_eq!(
            (method.as_str(), url.as_str()),
            ("GET", "https://a.org/?q=kedi")
        );
        let FromBox::Need {
            id: 2,
            need: Need::Fetch { headers, .. },
        } = &out[2]
        else {
            panic!("{out:?}")
        };
        assert_eq!(headers["Accept"], "1");
        assert_eq!(out[3], done(json!([{"title": "ABvideotr"}])));
        assert_eq!(out.last().unwrap(), &done(json!([{"title": "CDytr"}])));
    }

    #[test]
    fn a_form_and_json_are_sent_and_the_store_is_asked() {
        let code = "export async function search() {
            await adm.post('https://a.org/', {form: {q: 'a b&ı', n: 1}});
            await adm.post('https://a.org/', {json: {q: 1}});
            await adm.store.set('k', {a: 1});
            const v = await adm.store.get('k');
            await adm.store.remove('k');
            return v;
        }";
        let out = talk(
            vec![
                load(&[("main.js", code)]),
                call(json!([])),
                answer(1, page("")),
                answer(2, page("")),
                answer(3, Value::Null),
                answer(4, json!({"a": 1})),
                answer(5, Value::Null),
            ],
            Duration::ZERO,
        );
        let sent = |n: usize| match &out[n] {
            FromBox::Need {
                need:
                    Need::Fetch {
                        method,
                        headers,
                        body,
                        ..
                    },
                ..
            } => (
                method.clone(),
                headers["content-type"].clone(),
                body.clone().unwrap(),
            ),
            o => panic!("{o:?}"),
        };
        assert_eq!(
            sent(1),
            (
                "POST".into(),
                "application/x-www-form-urlencoded".into(),
                "q=a%20b%26%C4%B1&n=1".into()
            )
        );
        assert_eq!(
            sent(2),
            ("POST".into(), "application/json".into(), "{\"q\":1}".into())
        );
        assert_eq!(
            out[3],
            FromBox::Need {
                id: 3,
                need: Need::StoreSet {
                    key: "k".into(),
                    value: json!({"a": 1})
                }
            }
        );
        assert_eq!(
            out[4],
            FromBox::Need {
                id: 4,
                need: Need::StoreGet { key: "k".into() }
            }
        );
        assert_eq!(
            out[5],
            FromBox::Need {
                id: 5,
                need: Need::StoreRemove { key: "k".into() }
            }
        );
        assert_eq!(out[6], done(json!({"a": 1})));
    }

    #[test]
    fn only_adm_is_there() {
        let names = "['fetch','require','process','std','os','XMLHttpRequest','WebAssembly','setTimeout','Deno','bjson']";
        assert_eq!(
            run(&format!(
                "return {names}.filter(n => typeof globalThis[n] !== 'undefined')"
            )),
            done(json!([]))
        );
        // Nor can it be changed.
        assert_eq!(
            run(
                "try { adm.get = 1 } catch {} try { globalThis.adm = 1 } catch {} return typeof adm.get"
            ),
            done(json!("function"))
        );
    }

    #[test]
    fn an_endless_loop_is_cut() {
        for body in [
            "for (;;) {}",
            "try { for (;;) {} } catch { return 1 } finally { return 2 }",
            "const f = async () => { for (;;) await null }; await f()",
            "return /(a+)+$/.test('a'.repeat(40) + 'b')",
        ] {
            assert_eq!(run(body), FromBox::Failed { stop: Stop::Slow }, "{body}");
        }
        let out = talk(vec![load(&[("main.js", "for (;;) {}")])], Duration::ZERO);
        assert_eq!(out, [FromBox::Failed { stop: Stop::Slow }]);
    }

    #[test]
    fn waiting_is_not_busy() {
        let out = talk(
            vec![
                load(&[(
                    "main.js",
                    "export async function search() { return (await adm.get('https://a.org')).text() }",
                )]),
                call(json!([])),
                answer(1, page("late")),
            ],
            Duration::from_millis(400),
        );
        assert_eq!(out.last().unwrap(), &done(json!("late")));
    }

    #[test]
    fn settings_can_be_read_and_not_changed() {
        let code = "try { adm.settings.dil = 'x' } catch {} return [adm.settings.dil, adm.settings.yok ?? null, Object.isFrozen(adm.settings)]";
        assert_eq!(run(code), done(json!(["ug", null, true])));
    }

    #[test]
    fn a_result_has_a_limit() {
        let (message, _) = thrown(run("return ['x'.repeat(2 * 1024 * 1024)]"));
        assert_eq!(message, "the result is larger than 2 MB");
        let FromBox::Done { .. } = run("return 'x'.repeat(1024 * 1024)") else {
            panic!("1 MB is fine");
        };
    }

    #[test]
    fn memory_and_stack_end_the_call() {
        assert_eq!(
            run("const l = []; for (;;) l.push(new Array(1e5).fill(7))"),
            FromBox::Failed { stop: Stop::Memory }
        );
        assert_eq!(
            run("return 'x'.repeat(2 ** 28).length"),
            FromBox::Failed { stop: Stop::Memory }
        );
        let (message, _) = thrown(run("const f = () => f() + 1; return f()"));
        assert!(
            message.contains("Maximum call stack size exceeded"),
            "{message}"
        );
    }

    #[test]
    fn an_error_says_where() {
        let code = "export async function search() {\n  const a = 1;\n  a.b.c;\n}";
        let out = talk(
            vec![load(&[("main.js", code)]), call(json!([])), call(json!([]))],
            Duration::ZERO,
        );
        // It can be called again.
        assert_eq!(out.len(), 3);
        for m in &out[1..] {
            assert_eq!(
                thrown(m.clone()),
                (
                    "cannot read property 'c' of undefined".into(),
                    "main.js:3".into()
                )
            );
        }
        let out = talk(
            vec![load(&[("main.js", "\nexport functio search")])],
            Duration::ZERO,
        );
        assert_eq!(thrown(out[0].clone()).1, "main.js:2");
        assert_eq!(thrown(run("throw 'yok'")).0, "yok");
        assert!(
            thrown(run_with(
                "return (await adm.get('https://b.org')).text()",
                json!([]),
                vec![ToBox::Answer {
                    id: 1,
                    ok: None,
                    error: Some("addon-site: b.org".into())
                }]
            ))
            .0
            .contains("addon-site: b.org")
        );
        let out = talk(
            vec![load(&[("main.js", "export const a = 1")]), call(json!([]))],
            Duration::ZERO,
        );
        assert!(thrown(out[1].clone()).0.contains("search"));
    }

    #[test]
    fn modules_come_from_the_package_only() {
        let out = talk(
            vec![
                load(&[
                    (
                        "main.js",
                        "import {a} from './oku.js'; import {b} from './a/b.js'; export const search = () => a + b",
                    ),
                    ("oku.js", "export const a = 1"),
                    (
                        "a/b.js",
                        "import {a} from '../oku.js'; export const b = a + 1",
                    ),
                ]),
                call(json!([])),
            ],
            Duration::ZERO,
        );
        assert_eq!(out[1], done(json!(3)));
        for from in [
            "fs",
            "../x.js",
            "https://a.org/x.js",
            "/oku.js",
            "./yok.js",
            "./a/../../oku.js",
        ] {
            let code = format!("import {{a}} from '{from}'; export const search = () => a");
            let out = talk(
                vec![load(&[
                    ("main.js", &code),
                    ("oku.js", "export const a = 1"),
                ])],
                Duration::ZERO,
            );
            assert!(thrown(out[0].clone()).0.contains(from), "{out:?}");
        }
    }

    #[test]
    fn a_promise_that_never_ends_waits_for_adm() {
        assert!(
            thrown(run("await new Promise(() => {})"))
                .0
                .contains("never finishes")
        );
        // Nothing is asked while the code is read.
        let out = talk(
            vec![load(&[(
                "main.js",
                "const r = await adm.get('https://a.org')",
            )])],
            Duration::ZERO,
        );
        assert!(thrown(out[0].clone()).0.contains("inside a function"));
    }

    #[test]
    fn html_is_read_by_selectors() {
        let page = "<ul><li class=k><a href='/1?a=1&amp;b=2'> Kedi\n  <b>ve</b> köpek &amp; kuş</a><li class=k>iki</ul>";
        let body = "const d = adm.html(a);
            const l = d.all('li.k');
            const one = l[0].one('a');
            return [l.length, one.text(), one.attr('href'), one.attr('title'), l[1].one('a'), d.one('table'), d.all('table')]";
        assert_eq!(
            run_with(body, json!([page]), vec![]),
            done(json!([
                2,
                "Kedi ve köpek & kuş",
                "/1?a=1&b=2",
                null,
                null,
                null,
                []
            ]))
        );
        assert!(thrown(run("adm.html('<p>').all('p[')")).0.contains("p["));
        assert!(
            thrown(run("adm.html('x'.repeat(4 * 1024 * 1024 + 1))"))
                .0
                .contains("4 MB")
        );
        assert!(
            thrown(run("adm.html('<div>'.repeat(1001))"))
                .0
                .contains("deep")
        );
        assert!(
            thrown(run(
                "for (let i = 0; i < 100; i++) adm.html('<p>'.repeat(50000))"
            ))
            .0
            .contains("too much")
        );
    }

    #[test]
    fn links_are_made_whole() {
        assert_eq!(
            run(
                "return [adm.link('../b?x=1', 'https://a.org/c/d'), adm.link('//c.org/x', 'https://a.org'), adm.link('x', 'yok')]"
            ),
            done(json!(["https://a.org/b?x=1", "https://c.org/x", null]))
        );
    }

    #[test]
    fn an_answer_reads_as_text_and_json() {
        let body = "const r = await adm.get('https://a.org'); return [r.status, r.ok, r.url, r.headers['x-a'], r.text(), r.json().a]";
        let page = json!({"status": 404, "url": "https://a.org/son", "headers": {"x-a": "1"}, "body": "{\"a\": \"ı\"}"});
        assert_eq!(
            run_with(body, json!([]), vec![answer(1, page)]),
            done(json!([
                404,
                false,
                "https://a.org/son",
                "1",
                "{\"a\": \"ı\"}",
                "ı"
            ]))
        );
    }

    #[test]
    fn half_a_letter_does_no_harm() {
        assert_eq!(
            run("adm.log('😀'.slice(0, 1)); return '😀'.slice(0, 1)"),
            done(json!("\u{fffd}"))
        );
    }

    #[test]
    fn the_log_and_the_wishes_have_an_end() {
        let out = talk(
            vec![
                load(&[(
                    "main.js",
                    "export function search() { adm.log('a', {b: 1}, null); for (let i = 0; i < 1000; i++) adm.log(i); }",
                )]),
                call(json!([])),
            ],
            Duration::ZERO,
        );
        assert_eq!(
            out[1],
            FromBox::Log {
                text: "a {\"b\":1} null".into()
            }
        );
        assert!(out.len() < 300);
        assert_eq!(out.last().unwrap(), &done(Value::Null));
        assert!(
            thrown(run(
                "await Promise.all(Array.from({length: 1000}, () => adm.get('https://a.org')))"
            ))
            .0
            .contains("too many")
        );
    }
}
