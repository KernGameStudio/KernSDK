//! 电脑和手环之间的传话人。两边说什么它不管，线协议见 docs/protocol.md；
//! 电脑那头是 tools/debug/link.mjs。
//!
//! 连接：ws://<地址>:7340/?code=<配对码>
//! 字节消息：第一个字节 0 是和手环之间的一条消息，1 是正在上传的文件的一段。
//! 文字消息是 JSON。电脑问 {id, cmd, ...}，回答 {id, data} 或 {id, error}：
//!   use      addr        换一只手环
//!   install  name, size  后面跟着文件，收齐后排进 AstroBox 的安装队列，回答 {task}
//! 插件自己会说：
//!   {event: "hello", version, devices: [{name, addr}], addr}  连上后的第一条
//!   {event: "devices", devices, addr}
//!   {event: "install", task, status, progress, detail}
//!   {event: "refused", reason}                                消息没送到手环

use std::{
    collections::{BTreeMap, VecDeque},
    hash::{BuildHasher, Hasher, RandomState},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{
    astrobox::psys_host_v4::{canopusconnect, device, queue, socket, timer, ui},
    exports::astrobox::psys_plugin_v4::{canopusconnect as incoming, event, lifecycle},
    kdb::{self, Message},
    stats,
    ws::{self, Got, Socket},
};
use ui::{Element, ElementType as T, Event};

const MODULE: &str = "kern";
const PORT: u16 = 7340;
const PREFS: &str = "/data/prefs.json";
const GUESTS: usize = 4;
const BIGGEST: usize = 32 * 1024 * 1024;
/// 一次在路上几条。不同机型蓝牙通道缓冲深度不同，保守取较小上限。
const FAST: usize = 15;
const SLOW: usize = 3;
/// 页面开着时每秒一次：看手环、查超时。
const TICK: &str = "kern-tick";
/// 问了多久没有答就算丢了；还没发出去的等久一点。
const WAIT: Duration = Duration::from_millis(2500);
const UNSENT: Duration = Duration::from_secs(8);
const GIVE_UP: u32 = 3;
const FORGOTTEN: Duration = Duration::from_secs(600);
const LINES: usize = 200;
const SHOWN: usize = 300;
const NAMES: Duration = Duration::from_secs(10);

struct Upload {
    id: Value,
    name: String,
    size: usize,
    data: Vec<u8>,
}
#[derive(Default)]
struct Guest {
    socket: Socket,
    out: VecDeque<Vec<u8>>,
    writing: bool,
    ending: bool,
    open: bool,
    upload: Option<Upload>,
}
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Perf,
    Log,
    Nodes,
    Link,
}
impl Tab {
    const ALL: [(Tab, &'static str, &'static str); 4] =
        [(Tab::Perf, "perf", "性能"), (Tab::Log, "log", "日志"), (Tab::Nodes, "nodes", "节点"), (Tab::Link, "link", "连接")];
}
/// 插件自己问手环的事，收到答复时按它处理。
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Programs,
    Info,
    Views,
    Audio,
    Gpu(bool),
    Reset,
    Nodes(u32),
    Hide,
    Isolate,
}
struct Req {
    ask: Ask,
    op: u32,
    args: Vec<u32>,
}
struct Pending {
    token: u32,
    req: Req,
    /// 还没交出去的消息。
    bytes: Option<Vec<u8>>,
    deadline: Instant,
}
struct Row {
    view: kdb::View,
    /// 每秒几帧的十倍，和这一秒里平均每帧毫秒的十倍。
    fps: Option<u32>,
    cost: Option<u32>,
}
/// 上次看到的帧数和总耗时，和它的两条曲线。
struct Seen {
    frames: u32,
    total: u32,
    at: Instant,
    fps: stats::Trail,
    cost: stats::Trail,
}
/// 手机自己看手环：一次一问，答复在 `answered` 里收。
#[derive(Default)]
struct Watch {
    tab: Option<Tab>,
    visible: bool,
    /// 宿主报出过页面大小；没报过的话，隔很久没人碰就当它关了。
    sized: bool,
    touched: Option<Instant>,
    /// 页面多宽。图照着画。
    wide: u32,
    timer: Option<u64>,
    dirty: bool,
    queue: VecDeque<Req>,
    pending: Option<Pending>,
    token: u32,
    lost: u32,
    info: Option<kdb::Info>,
    programs: Vec<kdb::Program>,
    programs_at: Option<Instant>,
    rows: Vec<Row>,
    seen: BTreeMap<u32, Seen>,
    heap: stats::Trail,
    audio: Option<kdb::Audio>,
    program: Option<u32>,
    want_nodes: bool,
    nodes: Vec<kdb::Node>,
    reading: Vec<kdb::Node>,
    gone: bool,
    log: VecDeque<kdb::Event>,
}
impl Watch {
    /// 换了手环：旧的数字不作数，日志和页面的状态留着。
    fn forget(&mut self) {
        let keep = Watch { tab: self.tab, visible: self.visible, sized: self.sized, touched: self.touched, timer: self.timer, wide: self.wide, log: std::mem::take(&mut self.log), ..Watch::default() };
        *self = keep;
    }
    fn ask(&mut self, ask: Ask, op: u32, args: &[u32]) {
        self.queue.push_back(Req { ask, op, args: args.to_vec() });
    }
    fn round(&mut self) {
        self.ask(Ask::Views, kdb::VIEWS, &[]);
        self.ask(Ask::Info, kdb::INFO, &[]);
        self.ask(Ask::Audio, kdb::AUDIO, &[]);
    }
    fn read_nodes(&mut self, program: u32) {
        self.queue.retain(|r| !matches!(r.ask, Ask::Nodes(_)));
        self.reading.clear();
        self.gone = false;
        self.ask(Ask::Info, kdb::INFO, &[]);
        self.ask(Ask::Nodes(program), kdb::NODES, &[program, 0]);
    }
    fn list_nodes(&mut self) {
        self.want_nodes = true;
        self.ask(Ask::Programs, kdb::PROGRAMS, &[]);
    }
    /// 有一段没看着，曲线断开。
    fn gap(&mut self) {
        self.heap.gap();
        for seen in self.seen.values_mut() {
            seen.fps.gap();
            seen.cost.gap();
        }
    }
    fn give_up(&self) -> bool {
        self.lost >= GIVE_UP
    }
}

#[derive(Default)]
struct App {
    root: String,
    code: String,
    on: bool,
    lan: bool,
    listener: Option<u32>,
    guests: BTreeMap<u32, Guest>,
    devices: Vec<(String, String)>,
    addr: String,
    ready: bool,
    to_band: VecDeque<Vec<u8>>,
    flying: usize,
    tasks: Vec<String>,
    status: String,
    watch: Watch,
    /// 路上有几条是插件自己的（0 或 1），已经算在 `flying` 里。
    own_flying: usize,
}
static APP: Mutex<Option<App>> = Mutex::new(None);
struct Held(MutexGuard<'static, Option<App>>);
impl std::ops::Deref for Held {
    type Target = App;
    fn deref(&self) -> &App {
        self.0.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut App {
        self.0.as_mut().unwrap()
    }
}
fn app() -> Held {
    let mut held = APP.lock().unwrap();
    held.get_or_insert_default();
    Held(held)
}
fn spawn(work: impl Future<Output = ()> + 'static) {
    drop(wit_bindgen::spawn_local(work));
}

impl App {
    fn about(&self, event: &str) -> Value {
        let devices: Vec<Value> = self.devices.iter().map(|(name, addr)| json!({"name": name, "addr": addr})).collect();
        json!({"event": event, "version": env!("CARGO_PKG_VERSION"), "devices": devices, "addr": self.addr})
    }
    fn save(&self) {
        let _ = std::fs::write(PREFS, json!({"code": self.code, "on": self.on, "lan": self.lan}).to_string());
    }
    fn flight(&self) -> usize {
        let slow = self.devices.iter().any(|(name, addr)| *addr == self.addr && name.to_lowercase().contains("9 pro"));
        if slow { SLOW } else { FAST }
    }
}
fn new_code() -> String {
    format!("{:06}", RandomState::new().build_hasher().finish() % 1_000_000)
}

// ---- 往电脑 ----

fn send(id: u32, frame: Vec<u8>) {
    let mut app = app();
    let Some(guest) = app.guests.get_mut(&id).filter(|g| !g.ending) else { return };
    guest.out.push_back(frame);
    if !std::mem::replace(&mut guest.writing, true) {
        spawn(write(id));
    }
}
/// 发完已经排上的就断开。
fn end(id: u32, frame: Vec<u8>) {
    send(id, frame);
    if let Some(guest) = app().guests.get_mut(&id) {
        guest.ending = true;
    }
}
async fn write(id: u32) {
    loop {
        let next = {
            let mut app = app();
            let Some(guest) = app.guests.get_mut(&id) else { return };
            let next = guest.out.pop_front();
            guest.writing = next.is_some();
            if next.is_none() && !guest.ending {
                return;
            }
            next
        };
        let sent = match next {
            Some(frame) => socket::tcp_write(id, frame, None).await.is_ok(),
            None => false,
        };
        if !sent {
            return leave(id).await;
        }
    }
}
async fn leave(id: u32) {
    if app().guests.remove(&id).is_some() {
        let _ = socket::tcp_close(id).await;
        render();
    }
}
fn everyone(frame: &[u8]) {
    let ids: Vec<u32> = app().guests.iter().filter(|(_, g)| g.open).map(|(id, _)| *id).collect();
    ids.into_iter().for_each(|id| send(id, frame.to_vec()));
}
fn announce(event: Value) {
    everyone(&ws::text(&event.to_string()));
}
fn answer(guest: u32, id: Value, result: Result<Value, String>) {
    let words = match result {
        Ok(data) => json!({"id": id, "data": data}),
        Err(error) => json!({"id": id, "error": error}),
    };
    send(guest, ws::text(&words.to_string()));
}

// ---- 往手环 ----

/// 按来的顺序送，路上最多几条。电脑的先走；插件自己的一次一条，只在还剩一个空位时
/// 才送，电脑不会因为它慢下来。
fn deliver() {
    loop {
        let (addr, data, own) = {
            let mut app = app();
            let flight = app.flight();
            if app.flying >= flight {
                return;
            }
            let room = app.own_flying == 0 && app.flying + 1 < flight && !app.addr.is_empty();
            let (data, own) = if let Some(data) = app.to_band.pop_front() {
                (data, None)
            } else if let Some(p) = app.watch.pending.as_mut().filter(|p| room && p.bytes.is_some()) {
                (p.bytes.take().unwrap_or_default(), Some(p.token))
            } else {
                return;
            };
            app.flying += 1;
            app.own_flying += own.is_some() as usize;
            (app.addr.clone(), data, own)
        };
        spawn(async move {
            let sent = canopusconnect::send(addr, MODULE.into(), canopusconnect::Payload::Binary(data)).await;
            {
                let mut app = app();
                app.flying -= 1;
                if let Some(token) = own {
                    app.own_flying -= 1;
                    let w = &mut app.watch;
                    if w.pending.as_ref().is_some_and(|p| p.token == token) {
                        match &sent {
                            Ok(()) => w.pending.as_mut().unwrap().deadline = Instant::now() + WAIT,
                            Err(_) => {
                                w.pending = None;
                                w.lost += 1;
                            }
                        }
                    }
                }
            }
            if let (Err(reason), None) = (sent, own) {
                announce(json!({"event": "refused", "reason": reason}));
            }
            deliver();
            pump();
        });
    }
}

// ---- 手机自己问 ----

/// 排着的下一条交给 `deliver`。
fn pump() {
    {
        let mut app = app();
        let ready = app.ready && !app.addr.is_empty();
        let w = &mut app.watch;
        if !ready || w.pending.is_some() || w.give_up() {
            return;
        }
        let Some(req) = w.queue.pop_front() else { return };
        w.token = kdb::next_own(w.token);
        let bytes = kdb::request(w.token, req.op, &req.args);
        w.pending = Some(Pending { token: w.token, req, bytes: Some(bytes), deadline: Instant::now() + UNSENT });
    }
    deliver();
}
/// 超时没答的算丢了，连丢三次就停下来等人按重试。
fn expire(w: &mut Watch) {
    let Some(p) = &w.pending else { return };
    if Instant::now() < p.deadline {
        return;
    }
    let sent = p.bytes.is_none();
    w.pending = None;
    if sent {
        w.lost += 1;
        w.gap();
        if w.give_up() {
            w.queue.clear();
            w.dirty = true;
        }
    }
}
fn answered(r: kdb::Reply) {
    let mut guard = app();
    let App { watch: w, .. } = &mut *guard;
    let Some(sent) = w.pending.take_if(|p| p.token == r.token && p.bytes.is_none()) else { return };
    w.lost = 0;
    match sent.req.ask {
        Ask::Programs => {
            w.programs = kdb::programs(r.body);
            w.programs_at = Some(Instant::now());
            if !w.programs.iter().any(|p| Some(p.id) == w.program) {
                w.program = w.programs.first().map(|p| p.id);
                w.nodes.clear();
            }
            if std::mem::take(&mut w.want_nodes) {
                match w.program {
                    Some(id) => w.read_nodes(id),
                    None => w.gone = true,
                }
            }
        }
        Ask::Info => {
            w.info = kdb::info(r.body);
            w.heap.push(w.info.as_ref().map(|i| i.heap));
        }
        Ask::Views => {
            let now = Instant::now();
            let mut before = std::mem::take(&mut w.seen);
            let rows: Vec<Row> = kdb::views(r.body)
                .into_iter()
                .map(|view| {
                    let mut seen = before.remove(&view.id).unwrap_or(Seen { frames: u32::MAX, total: 0, at: now, fps: Default::default(), cost: Default::default() });
                    let fps = stats::fps10(seen.frames, view.frames, now.duration_since(seen.at).as_millis() as u64);
                    let cost = fps.and_then(|_| stats::avg10(view.total.wrapping_sub(seen.total), view.frames - seen.frames));
                    seen.fps.push(fps);
                    seen.cost.push(cost);
                    (seen.frames, seen.total, seen.at) = (view.frames, view.total, now);
                    w.seen.insert(view.id, seen);
                    Row { view, fps, cost }
                })
                .collect();
            let unnamed = rows.iter().any(|row| !w.programs.iter().any(|p| p.id == row.view.program));
            if unnamed && w.programs_at.is_none_or(|at| at.elapsed() > NAMES) {
                w.queue.push_front(Req { ask: Ask::Programs, op: kdb::PROGRAMS, args: Vec::new() });
            }
            w.rows = rows;
        }
        Ask::Audio => w.audio = if r.result < 0 { None } else { kdb::audio(r.body) },
        Ask::Gpu(on) => {
            if r.result >= 0 {
                w.info.get_or_insert_default().gpu = on;
            }
        }
        Ask::Reset => {
            w.gap();
            for seen in w.seen.values_mut() {
                seen.frames = u32::MAX;
            }
            w.ask(Ask::Views, kdb::VIEWS, &[]);
        }
        Ask::Nodes(program) => match kdb::nodes(r.result, r.body) {
            _ if w.program != Some(program) => {}
            None => {
                w.gone = true;
                w.nodes.clear();
                w.ask(Ask::Programs, kdb::PROGRAMS, &[]);
            }
            Some((page, next)) => {
                w.reading.extend(page);
                if next != 0 {
                    w.ask(Ask::Nodes(program), kdb::NODES, &[program, next]);
                } else {
                    w.nodes = std::mem::take(&mut w.reading);
                }
            }
        },
        Ask::Hide | Ask::Isolate => {
            if let Some(id) = w.program {
                w.read_nodes(id);
            }
        }
    }
    let idle = w.queue.is_empty() && w.pending.is_none();
    drop(guard);
    pump();
    if idle {
        render();
    }
}
/// 手环说的话：留在日志里，也给电脑看。
fn heard(event: kdb::Event) {
    let mut app = app();
    let w = &mut app.watch;
    if w.log.len() >= LINES {
        w.log.pop_front();
    }
    w.log.push_back(event);
    w.dirty = true;
}
fn tab(app: &App) -> Tab {
    app.watch.tab.unwrap_or(if app.ready { Tab::Perf } else { Tab::Link })
}
/// 这一页要的数，该问的排上。
fn want() {
    {
        let mut app = app();
        let which = tab(&app);
        let w = &mut app.watch;
        if !w.visible || w.give_up() {
            return;
        }
        match which {
            Tab::Perf if w.queue.is_empty() && w.pending.is_none() => w.round(),
            Tab::Nodes if w.nodes.is_empty() && w.queue.is_empty() && w.pending.is_none() && !w.gone => w.list_nodes(),
            _ => {}
        }
    }
    pump();
}
async fn shown() {
    let none = {
        let mut app = app();
        app.watch.visible = true;
        app.watch.touched = Some(Instant::now());
        app.watch.timer.is_none()
    };
    if none {
        let id = timer::set_interval(1000, TICK.into());
        app().watch.timer = Some(id);
    }
}
fn hidden() {
    let mut app = app();
    let w = &mut app.watch;
    w.visible = false;
    w.gap();
    w.queue.clear();
    w.pending = None;
    if let Some(id) = w.timer.take() {
        timer::clear_timer(id);
    }
}
async fn tick() {
    if app().watch.timer.is_none() {
        return;
    }
    // 页面关了，宿主报不出大小。
    let size = ui::get_render_size().await.width;
    let gone = {
        let w = &mut app().watch;
        w.sized |= size > 0;
        if size > 0 && w.wide != size {
            w.wide = size;
            w.dirty = true;
        }
        size == 0 && (w.sized || w.touched.is_none_or(|t| t.elapsed() > FORGOTTEN))
    };
    if gone {
        return hidden();
    }
    let dirty = {
        let mut app = app();
        expire(&mut app.watch);
        std::mem::take(&mut app.watch.dirty)
    };
    want();
    if dirty {
        render();
    }
}

async fn choose(addr: String) -> Result<(), String> {
    let old = {
        let mut app = app();
        app.to_band.clear();
        app.ready = false;
        app.watch.forget();
        std::mem::replace(&mut app.addr, addr.clone())
    };
    if !old.is_empty() && old != addr {
        let _ = canopusconnect::unlisten(old, MODULE.into()).await;
    }
    if addr.is_empty() {
        return Ok(());
    }
    let result = canopusconnect::listen(addr, MODULE.into()).await;
    let mut app = app();
    app.ready = result.is_ok();
    app.status = if result.is_ok() { String::new() } else { "手环上没有 Kern".into() };
    result
}
async fn refresh() {
    let list: Vec<(String, String)> = device::get_connected_device_list().await.into_iter().map(|d| (d.name, d.addr)).collect();
    let (changed, next) = {
        let mut app = app();
        let changed = app.devices != list;
        app.devices = list;
        let keep = app.ready && app.devices.iter().any(|(_, addr)| *addr == app.addr);
        let known = app.devices.iter().find(|(_, addr)| *addr == app.addr).or(app.devices.first());
        (changed, (!keep).then(|| known.map(|(_, addr)| addr.clone()).unwrap_or_default()))
    };
    if let Some(addr) = next {
        let _ = choose(addr).await;
    }
    if changed {
        let event = app().about("devices");
        announce(event);
    }
    render();
}

// ---- 从电脑 ----

async fn start() {
    let lan = {
        let mut app = app();
        if app.listener.is_some() {
            return;
        }
        app.on = true;
        app.save();
        app.lan
    };
    let options = socket::TcpListenOptions {
        port: PORT,
        bind_all_interfaces: lan,
        ipv6: false,
        backlog: None,
        event_name: None,
        connection_event_name: None,
        push_chunk_size: None,
        nodelay: true,
    };
    match socket::tcp_listen(options).await {
        Ok(info) => {
            {
                let mut app = app();
                app.listener = Some(info.id);
                app.status.clear();
            }
            spawn(accept(info.id));
        }
        Err(e) => app().status = format!("没有开成：{e}"),
    }
    render();
}
async fn stop() {
    let (listener, guests) = {
        let mut app = app();
        (app.listener.take(), std::mem::take(&mut app.guests))
    };
    if let Some(id) = listener {
        let _ = socket::tcp_listener_close(id).await;
    }
    for id in guests.into_keys() {
        let _ = socket::tcp_close(id).await;
    }
    render();
}
async fn accept(listener: u32) {
    while app().listener == Some(listener) {
        match socket::tcp_accept(listener, None, None, None).await {
            Ok(Some(info)) => {
                let full = {
                    let mut app = app();
                    let full = app.listener != Some(listener) || app.guests.len() >= GUESTS;
                    if !full {
                        app.guests.insert(info.id, Guest::default());
                    }
                    full
                };
                if full {
                    let _ = socket::tcp_close(info.id).await;
                } else {
                    spawn(serve(info.id));
                }
            }
            Ok(None) => {}
            Err(e) => {
                let mut app = app();
                if app.listener == Some(listener) {
                    app.listener = None;
                    app.status = format!("服务停了：{e}");
                    drop(app);
                    render();
                }
                return;
            }
        }
    }
}
async fn serve(id: u32) {
    while let Ok(read) = socket::tcp_read(id, 65536, None).await {
        let Some(read) = read else { continue };
        let got = {
            let mut app = app();
            let code = app.code.clone();
            let Some(guest) = app.guests.get_mut(&id) else { return };
            guest.socket.feed(&read.data, &code)
        };
        for got in got {
            match got {
                Got::Open(reply) => {
                    send(id, reply);
                    refresh().await;
                    let hello = {
                        let mut app = app();
                        let hello = app.about("hello");
                        let Some(guest) = app.guests.get_mut(&id) else { return };
                        guest.open = true;
                        hello
                    };
                    send(id, ws::text(&hello.to_string()));
                    render();
                }
                Got::Send(frame) => send(id, frame),
                Got::End(frame) => return end(id, frame),
                Got::Wrong(frame) => {
                    // 猜配对码的人每次都得等。
                    let _ = socket::tcp_read(id, 1, Some(1000)).await;
                    return end(id, frame);
                }
                Got::Text(words) => command(id, &words),
                Got::Binary(data) => match data.split_first() {
                    Some((0, data)) => {
                        app().to_band.push_back(data.to_vec());
                        deliver();
                    }
                    Some((1, data)) => receive(id, data),
                    _ => {}
                },
            }
        }
        if read.eof {
            break;
        }
    }
    leave(id).await;
}
fn command(guest: u32, words: &str) {
    let Ok(ask) = serde_json::from_str::<Value>(words) else { return };
    let id = ask["id"].clone();
    match ask["cmd"].as_str() {
        Some("use") => {
            let addr = ask["addr"].as_str().unwrap_or_default().to_owned();
            if !app().devices.iter().any(|(_, a)| *a == addr) {
                return answer(guest, id, Err("没有这只手环".into()));
            }
            spawn(async move {
                let done = choose(addr).await;
                answer(guest, id, done.map(|_| Value::Null));
                render();
            });
        }
        Some("install") => {
            let size = ask["size"].as_u64().unwrap_or(0) as usize;
            if size == 0 || size > BIGGEST {
                return answer(guest, id, Err("文件太大或是空的".into()));
            }
            let name = ask["name"].as_str().unwrap_or("应用").to_owned();
            if let Some(g) = app().guests.get_mut(&guest) {
                g.upload = Some(Upload { id, name, size, data: Vec::new() });
            }
        }
        _ => answer(guest, id, Err("不认识的命令，请更新插件".into())),
    }
}
fn receive(guest: u32, data: &[u8]) {
    let (upload, addr) = {
        let mut app = app();
        let addr = app.addr.clone();
        let Some(g) = app.guests.get_mut(&guest) else { return };
        let Some(upload) = g.upload.as_mut() else { return };
        upload.data.extend(data);
        if upload.data.len() < upload.size {
            return;
        }
        (g.upload.take().unwrap(), addr)
    };
    let Upload { id, name, size, data } = upload;
    if data.len() != size || addr.is_empty() {
        return answer(guest, id, Err(if addr.is_empty() { "手机没有连着手环" } else { "文件没有传完整" }.into()));
    }
    spawn(async move {
        let task = queue::InstallTask {
            name,
            description: Some("来自 kern install".into()),
            icon: None,
            device_addr: addr,
            res_type: queue::ResourceType::Quickapp,
            source: queue::InstallSource::Bytes(data),
            watchface_id: None,
        };
        let result = queue::enqueue_install(task).await;
        if let Ok(task) = &result {
            app().tasks.push(task.clone());
        }
        answer(guest, id, result.map(|task| json!({"task": task})));
    });
}
fn installing(payload: &str) {
    let Ok(outer) = serde_json::from_str::<Value>(payload) else { return };
    // 只有宿主自己发的才带这个标记，别的插件冒充不了。
    if outer["host"] != true || outer["eventName"] != "queue.task" {
        return;
    }
    let inner = outer["payload"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or_else(|| outer["payload"].clone());
    let status = inner["status"].as_str().unwrap_or_default();
    announce(json!({
        "event": "install", "task": inner["taskId"], "status": status,
        "progress": inner["progress"], "detail": inner["errorDetail"]
    }));
    if matches!(status, "succeeded" | "failed" | "canceled") {
        app().tasks.retain(|t| inner["taskId"] != t.as_str());
    }
}

// ---- 界面 ----

fn payload_value(raw: &str) -> String {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.as_str().or(v["value"].as_str()).map(str::to_owned))
        .unwrap_or_else(|| raw.to_owned())
}
/// 开关被拨到哪一边。宿主有的给 true，有的包在 value 或 checked 里。
fn payload_on(raw: &str) -> Option<bool> {
    let on = |v: &Value| v.as_bool().or_else(|| v.as_str()?.parse().ok());
    let v = serde_json::from_str::<Value>(raw).ok()?;
    on(&v).or_else(|| on(&v["value"])).or_else(|| on(&v["checked"]))
}
fn el(kind: T, text: Option<&str>) -> Element {
    Element::new(kind, text)
}
fn row(gap: u32) -> Element {
    el(T::Div, None).flex().align_center().gap(gap).width_full()
}
fn column(gap: u32) -> Element {
    el(T::Div, None).flex().flex_direction(ui::FlexDirection::Column).gap(gap).width_full()
}
fn span(text: &str, size: u32) -> Element {
    el(T::Span, Some(text)).size(size)
}
fn small(text: &str) -> Element {
    span(text, 12).opacity(0.72)
}
/// 间距和靠左都交给里面那一列：有的宿主不管卡片自己的排法。
fn card(key: &str, body: Element) -> Element {
    el(T::Card, None).prop("key", key).width_full().padding(14).child(body)
}
fn button(text: &str, action: &str) -> Element {
    el(T::Button, Some(text)).prop("key", action).on(Event::Click, action)
}
fn switch(name: &str, action: &str, on: bool) -> Element {
    el(T::Switch, None).prop("key", action).prop("checked", if on { "true" } else { "false" }).prop("aria-label", name).on(Event::Change, action)
}
/// 左边的占满剩下的地方，其余的按自己的大小靠右排。
fn ends(left: Element, right: Vec<Element>) -> Element {
    right.into_iter().fold(row(8).child(left.flex_grow(1.).min_width(0)), |row, e| row.child(e.flex_shrink(0.)))
}
fn line(name: &str, value: &str) -> Element {
    ends(span(name, 14), vec![span(value, 14)])
}
fn select(action: &str, value: &str, options: &[(String, String)]) -> Element {
    options.iter().fold(el(T::Select, None).prop("key", action).prop("value", value).on(Event::Change, action), |s, (v, text)| {
        s.child(el(T::Option, Some(text)).prop("value", v))
    })
}
fn heading(text: &str) -> Element {
    el(T::P, Some(text)).size(15).prop("class", "font-semibold break-words")
}
/// 图当图片放：有的宿主把 SVG 元素画成单色，还不按宽度铺开。
fn picture(name: &str, svg: &str, wide: u32, high: u32) -> Element {
    el(T::Image, None)
        .prop("src", &format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)))
        .prop("alt", name)
        .prop("aria-label", name)
        .prop("fit", "fill")
        .prop("width", &wide.to_string())
        .width_full()
        .height(high)
}
/// 卡片里面多宽：页面两边各留 16，卡片两边各留 14，再宽的页面宿主自己限在 1000。
fn inner(app: &App) -> u32 {
    let page = if app.watch.wide == 0 { 390 } else { app.watch.wide };
    page.min(1000).saturating_sub(60).max(200)
}
/// 名字和现在的数，下面是曲线，再下面一行小字。
fn chart(name: &str, now: &str, trail: &stats::Trail, top: fn(u32) -> u32, color: &str, words: fn(u32) -> String, wide: u32) -> Element {
    let range = trail.range();
    let svg = stats::curve(trail, top(range.map_or(1, |r| r.1)), color, wide);
    let said = range.map_or(String::new(), |(low, high)| format!("最低 {} · 最高 {}", words(low), words(high)));
    column(6).child(line(name, now)).child(picture(name, &svg, wide, stats::CURVE)).child(ends(small("最近 60 秒"), vec![small(&said)]))
}
/// 每一页上面都有：哪只手环，连上没有。
fn band(app: &App) -> Element {
    let mut right = Vec::new();
    if !app.devices.is_empty() {
        right.push(el(T::Badge, Some(if app.ready { "使用中" } else { "没有 Kern" })));
    }
    right.push(button("刷新", "refresh"));
    let left = match app.devices.as_slice() {
        [] => span("未检测到已连接设备", 14),
        [(name, _)] => heading(name),
        all => {
            let options: Vec<(String, String)> = all.iter().map(|(name, addr)| (addr.clone(), name.clone())).collect();
            select("device", &app.addr, &options)
        }
    };
    let mut c = column(10).child(ends(left, right));
    if app.ready && app.watch.give_up() {
        c = c.child(ends(span("手环没有回应", 14), vec![button("重试", "retry")]));
    }
    card("band", c)
}

fn perf(app: &App) -> Element {
    let (w, wide) = (&app.watch, inner(app));
    let mut page = column(12);
    let mut views = column(10).child(ends(heading("画面"), vec![button("重新统计", "reset")]));
    if w.rows.is_empty() {
        views = views.child(small("没有在运行的程序"));
    }
    for Row { view, fps, cost } in &w.rows {
        let name = w.programs.iter().find(|p| p.id == view.program).map_or("", |p| stats::package(&p.name));
        let tenths = |n: Option<u32>, unit: &str| n.map_or("-".into(), |n| format!("{} {unit}", stats::tenths(n)));
        let Some(seen) = w.seen.get(&view.id) else { continue };
        views = views.child(
            column(12)
                .prop("key", &format!("view-{}", view.id))
                .child(
                    column(2)
                        .child(span(if name.is_empty() { "页面自己载入的程序" } else { name }, 14))
                        .child(small(&format!("#{} · {}×{}", view.program, view.w, view.h))),
                )
                .child(chart("帧率", &tenths(*fps, "帧/秒"), &seen.fps, stats::top, "#27a89a", stats::tenths, wide))
                .child(chart("每帧耗时", &tenths(*cost, "ms"), &seen.cost, stats::top, "#e0a03a", stats::tenths, wide))
                .child(line("平均", &tenths(stats::avg10(view.total, view.frames), "ms")))
                .child(line("最慢", &format!("{} ms", view.longest)))
                .child(column(6).child(span("耗时分布 ms", 14)).child(picture("耗时分布", &stats::histogram(&view.by_ms, wide), wide, stats::HISTOGRAM))),
        );
    }
    page = page.child(card("views", views));
    let mut engine = column(10).child(heading("引擎"));
    if let Some(info) = &w.info {
        engine = engine
            .child(chart("引擎内存", &stats::size(info.heap), &w.heap, |n| n.checked_next_power_of_two().unwrap_or(u32::MAX), "#9380e5", stats::size, wide))
            .child(ends(span("GPU", 14), vec![switch("GPU", "gpu", info.gpu)]));
    } else {
        engine = engine.child(small("还没有数据"));
    }
    page = page.child(card("engine", engine));
    let mut audio = column(10).child(heading("蓝牙音频"));
    audio = match &w.audio {
        None => audio.child(small("没有")),
        Some(a) => audio
            .child(line("状态", &stats::playing(a.state)))
            .child(line("已发包", &a.packets.to_string()))
            .child(line("欠载", &a.underruns.to_string()))
            .child(line("重发", &a.retries.to_string()))
            .child(line("最长间隔", &format!("{} ms", a.gap))),
    };
    page.child(card("audio", audio))
}
fn logs(app: &App) -> Element {
    let w = &app.watch;
    let c = column(10).child(ends(heading("日志"), vec![small(&format!("{} 行", w.log.len())), button("清空", "clear")]));
    if w.log.is_empty() {
        return card("log", c.child(small("还没有日志")));
    }
    let mut list = column(6);
    for e in w.log.iter().rev() {
        let words = match e.kind {
            kdb::Kind::Loaded => format!("载入 {}", e.text),
            kdb::Kind::Closed => format!("关闭 {}", e.text),
            kdb::Kind::Failed => format!("出错 {}", e.text),
            kdb::Kind::Text => e.text.clone(),
        };
        let who = if e.program > 0 { format!(" #{}", e.program) } else { String::new() };
        if e.lost > 0 {
            list = list.child(small(&format!("漏了 {} 行", e.lost)));
        }
        list = list.child(span(&format!("{}{who}  {words}", stats::clock(e.time)), 12));
    }
    card("log", c.child(list))
}
fn nodes(app: &App) -> Element {
    let w = &app.watch;
    let mut c = column(10).child(ends(heading("节点"), vec![button("刷新", "nodes")]));
    if !w.programs.is_empty() {
        let options: Vec<(String, String)> =
            w.programs.iter().map(|p| (p.id.to_string(), format!("{} #{}", if p.name.is_empty() { "页面自己载入的程序" } else { stats::package(&p.name) }, p.id))).collect();
        c = c.child(select("program", &w.program.map(|p| p.to_string()).unwrap_or_default(), &options).width_full());
    }
    let program = w.program.unwrap_or(0);
    let solo = w.info.as_ref().and_then(|i| i.programs.iter().find(|p| p.0 == program)).map_or(0, |p| p.2);
    if w.gone {
        c = c.child(small("程序已退出"));
    } else if w.nodes.is_empty() {
        c = c.child(small(if w.programs.is_empty() { "没有在运行的程序" } else { "没有节点" }));
    }
    for (i, depth) in stats::tree(&w.nodes).into_iter().take(SHOWN) {
        let n = &w.nodes[i];
        let name = if n.name.is_empty() { format!("#{}", n.id) } else { n.name.clone() };
        let name = if n.hidden { span(&name, 14).opacity(0.5) } else { span(&name, 14) };
        let hide = button(if n.hidden { "显示" } else { "隐藏" }, &format!("hide:{program}:{}:{}", n.id, !n.hidden as u8));
        let alone = if solo == n.id {
            button("取消单独", &format!("solo:{program}:0"))
        } else {
            button("单独显示", &format!("solo:{program}:{}", n.id))
        };
        c = c.child(ends(name, vec![hide, alone]).padding_left(depth.min(8) as u32 * 12));
    }
    if w.nodes.len() > SHOWN {
        c = c.child(small(&format!("只列出前 {SHOWN} 个，共 {} 个", w.nodes.len())));
    }
    card("nodes", c)
}
fn link(app: &App) -> Element {
    let on = app.listener.is_some();
    let open = app.guests.values().filter(|g| g.open).count();
    let state = if !on { "未开启" } else if open > 0 { "已连接" } else { "等待连接" };
    let mut c = column(10)
        .child(ends(heading("连接电脑"), vec![el(T::Badge, Some(state)), switch("连接电脑", "link", on)]))
        .child(ends(span("谁可以连", 14), vec![button(if app.lan { "同一 Wi-Fi" } else { "仅本机" }, "lan")]));
    if on {
        c = c
            .child(ends(span("配对码", 14), vec![el(T::P, Some(&app.code)).size(20), button("更换", "code")]))
            .child(column(6).child(span("在电脑上运行", 14)).child(el(T::Code, Some(&format!("kern link {}", app.code)))));
    }
    if !app.status.is_empty() {
        c = c.child(small(&app.status));
    }
    card("link", c)
}
fn render() {
    let app = app();
    if app.root.is_empty() || !app.watch.visible {
        return;
    }
    let now = tab(&app);
    let mut list = el(T::TabsList, None).prop("key", "tabs").width_full();
    let mut tabs = el(T::TabsRoot, None).prop("key", "pages").width_full();
    for (t, name, text) in Tab::ALL {
        list = list.child(el(T::TabsTrigger, Some(text)).prop("key", name).prop("value", name).on(Event::Click, &format!("tab:{name}")));
        if t == now {
            tabs = tabs.prop("value", name);
        }
    }
    tabs = tabs.child(list);
    for (t, name, _) in Tab::ALL {
        let mut pane = el(T::TabsContent, None).prop("key", name).prop("value", name).width_full();
        if t == now {
            // 标签和下面的卡片之间也留 12。
            pane = pane.child(column(12).padding_top(12).child(match t {
                Tab::Link => link(&app),
                Tab::Log => logs(&app),
                _ if !app.ready => card("none", small(if app.devices.is_empty() { "没有手环" } else { "手环上没有 Kern" })),
                Tab::Perf => perf(&app),
                Tab::Nodes => nodes(&app),
            }));
        }
        tabs = tabs.child(pane);
    }
    let page = column(12).prop("key", "kern").child(band(&app)).child(tabs);
    let root = app.root.clone();
    drop(app);
    ui::render(&root, page);
}

struct Plugin;
impl lifecycle::Guest for Plugin {
    async fn on_load() {
        let prefs = std::fs::read(PREFS).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok()).unwrap_or_default();
        let on = {
            let mut app = app();
            app.code = prefs["code"].as_str().map_or_else(new_code, str::to_owned);
            app.lan = prefs["lan"] == true;
            app.on = prefs["on"] == true;
            app.save();
            app.on
        };
        spawn(async move {
            refresh().await;
            if on {
                start().await;
            }
        });
    }
}
impl event::Guest for Plugin {
    async fn on_event(kind: event::EventType, payload: String) -> String {
        match kind {
            event::EventType::PluginMessage => installing(&payload),
            event::EventType::Timer if payload.contains(TICK) => tick().await,
            event::EventType::DeviceAction => spawn(async {
                // 重新连上的手环要重新登记。
                app().ready = false;
                refresh().await;
            }),
            _ => {}
        }
        String::new()
    }
    async fn on_ui_event(id: String, event: Event, payload: String) -> String {
        // 点得动，页面就开着。
        shown().await;
        if matches!(event, Event::Change) && id == "program" {
            let program = payload_value(&payload).parse().ok();
            {
                let mut app = app();
                let w = &mut app.watch;
                w.program = program;
                w.nodes.clear();
                if let Some(id) = program {
                    w.read_nodes(id);
                }
            }
            pump();
            render();
            return String::new();
        }
        // 开关给的是拨到哪边，已经在那边就不用动。
        let id = match (event, id.as_str()) {
            (Event::Click, _) => id,
            (Event::Change, "device") => {
                let addr = payload_value(&payload);
                let known = {
                    let app = app();
                    addr != app.addr && app.devices.iter().any(|d| d.1 == addr)
                };
                if !known {
                    return String::new();
                }
                format!("use:{addr}")
            }
            (Event::Change, "link") => {
                let on = payload_on(&payload).unwrap_or(app().listener.is_none());
                if on { "start" } else { "stop" }.to_owned()
            }
            (Event::Change, "gpu") => {
                let now = app().watch.info.as_ref().is_some_and(|i| i.gpu);
                if payload_on(&payload) == Some(now) {
                    return String::new();
                }
                id
            }
            _ => return String::new(),
        };
        match id.as_str() {
            "start" => spawn(start()),
            "stop" => {
                {
                    let mut app = app();
                    app.on = false;
                    app.save();
                }
                spawn(stop());
            }
            "lan" => {
                let on = {
                    let mut app = app();
                    app.lan = !app.lan;
                    app.save();
                    app.listener.is_some()
                };
                spawn(async move {
                    if on {
                        stop().await;
                        start().await;
                    }
                });
            }
            "code" => {
                {
                    let mut app = app();
                    app.code = new_code();
                    app.save();
                }
                // 用旧码连着的也断开。
                spawn(async {
                    stop().await;
                    start().await;
                });
            }
            "refresh" => spawn(async {
                app().ready = false;
                refresh().await;
            }),
            "clear" => app().watch.log.clear(),
            "gpu" | "reset" | "retry" | "nodes" => {
                {
                    let mut app = app();
                    let on = app.watch.info.as_ref().is_some_and(|i| i.gpu);
                    let which = tab(&app);
                    let w = &mut app.watch;
                    w.lost = 0;
                    match id.as_str() {
                        "gpu" => w.ask(Ask::Gpu(!on), kdb::GPU, &[!on as u32]),
                        "reset" => w.ask(Ask::Reset, kdb::RESET, &[]),
                        "nodes" => w.list_nodes(),
                        _ if which == Tab::Nodes => w.list_nodes(),
                        _ => w.round(),
                    }
                }
                pump();
            }
            _ => {
                if let Some(which) = id.strip_prefix("tab:") {
                    {
                        let w = &mut app().watch;
                        w.gap();
                        w.tab = Tab::ALL.iter().find(|t| t.1 == which).map(|t| t.0);
                    }
                    want();
                } else if let Some(args) = id.strip_prefix("hide:") {
                    let n: Vec<u32> = args.split(':').filter_map(|v| v.parse().ok()).collect();
                    if let [program, node, on] = n[..] {
                        app().watch.ask(Ask::Hide, kdb::HIDE, &[program, node, on]);
                        pump();
                    }
                } else if let Some(args) = id.strip_prefix("solo:") {
                    let n: Vec<u32> = args.split(':').filter_map(|v| v.parse().ok()).collect();
                    if let [program, node] = n[..] {
                        app().watch.ask(Ask::Isolate, kdb::ISOLATE, &[program, node]);
                        pump();
                    }
                } else if let Some(addr) = id.strip_prefix("use:").map(str::to_owned) {
                    spawn(async move {
                        let _ = choose(addr).await;
                        let event = app().about("devices");
                        announce(event);
                        render();
                    });
                }
            }
        }
        render();
        String::new()
    }
    async fn on_ui_render(id: String) {
        app().root = id;
        shown().await;
        let wide = ui::get_render_size().await.width;
        if wide > 0 {
            app().watch.wide = wide;
        }
        want();
        render();
    }
    async fn on_card_render(_: String) {}
}
impl incoming::Guest for Plugin {
    async fn on_message(addr: String, module: String, payload: canopusconnect::Payload) {
        let canopusconnect::Payload::Binary(data) = payload else { return };
        if module == MODULE && addr == app().addr {
            match kdb::parse(&data) {
                // 自己问的，答复不给电脑。
                Some(Message::Reply(reply)) if kdb::is_own(reply.token) => return answered(reply),
                Some(Message::Event(event)) => heard(event),
                _ => {}
            }
            let mut message = vec![0];
            message.extend(data);
            everyone(&ws::frame(2, &message));
        }
    }
}
crate::export!(Plugin with_types_in crate);
