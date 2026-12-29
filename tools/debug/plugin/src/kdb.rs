//! 调试内核的问和答，协议见 docs/protocol.md，电脑那头是 tools/debug/band.mjs。
//! 都是小端的 32 位字：问 'KDB1'、序号、操作、参数；答 'KDB1'、序号、操作、结果、内容。
//! 内核原样把问的序号带回来，插件自己的问题用 OWN 以上的序号，和电脑的分开。

pub const MAGIC: u32 = 0x3142444b;
pub const EVENT: u32 = 0x100;
/// 插件自己的序号从这里到 u32 的头。电脑从随机数往上数，到不了这里。
pub const OWN: u32 = 0xC000_0000;
pub const MAX: usize = 480;

pub const INFO: u32 = 1;
pub const VIEWS: u32 = 2;
pub const NODES: u32 = 3;
pub const HIDE: u32 = 4;
pub const ISOLATE: u32 = 5;
pub const GPU: u32 = 7;
pub const RESET: u32 = 8;
pub const AUDIO: u32 = 9;
pub const PROGRAMS: u32 = 11;

pub fn is_own(token: u32) -> bool {
    token >= OWN
}
/// 下一个自己的序号。
pub fn next_own(token: u32) -> u32 {
    if token < OWN || token == u32::MAX { OWN } else { token + 1 }
}
pub fn request(token: u32, op: u32, args: &[u32]) -> Vec<u8> {
    [MAGIC, token, op].iter().chain(args).flat_map(|w| w.to_le_bytes()).collect()
}

#[derive(Debug, PartialEq)]
pub struct Event {
    pub serial: u32,
    /// 手环开机后的毫秒。
    pub time: u32,
    pub program: u32,
    pub kind: Kind,
    /// 前面漏了几行。
    pub lost: u32,
    pub text: String,
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Text,
    Loaded,
    Closed,
    Failed,
}
#[derive(Debug, PartialEq)]
pub struct Reply<'a> {
    pub token: u32,
    pub op: u32,
    pub result: i32,
    pub body: &'a [u8],
}
#[derive(Debug, PartialEq)]
pub enum Message<'a> {
    Reply(Reply<'a>),
    Event(Event),
}

fn word(b: &[u8], i: usize) -> Option<u32> {
    b.get(i * 4..i * 4 + 4).map(|w| u32::from_le_bytes(w.try_into().unwrap()))
}
fn text(b: &[u8], at: usize, n: usize) -> Option<String> {
    b.get(at..at.checked_add(n)?).map(|t| String::from_utf8_lossy(t).into_owned())
}
/// 不是调试内核的消息（比如传文件的）就是 None。
pub fn parse(m: &[u8]) -> Option<Message<'_>> {
    if m.len() < 16 || m.len() % 4 != 0 || word(m, 0)? != MAGIC {
        return None;
    }
    let (token, op) = (word(m, 1)?, word(m, 2)?);
    if op != EVENT {
        return Some(Message::Reply(Reply { token, op, result: word(m, 3)? as i32, body: &m[16..] }));
    }
    let n = word(m, 7)? as usize;
    Some(Message::Event(Event {
        serial: token,
        time: word(m, 3)?,
        program: word(m, 4)?,
        kind: match word(m, 5)? {
            1 => Kind::Loaded,
            2 => Kind::Closed,
            3 => Kind::Failed,
            _ => Kind::Text,
        },
        lost: word(m, 6)?,
        text: text(m, 32, n.min(m.len().saturating_sub(32)))?,
    }))
}

#[derive(Debug, PartialEq, Default, Clone)]
pub struct Info {
    pub heap: u32,
    pub gpu: bool,
    /// 程序、节点数、单独显示的节点（0 没有）。
    pub programs: Vec<(u32, u32, u32)>,
}
pub fn info(body: &[u8]) -> Option<Info> {
    let count = word(body, 2)? as usize;
    let programs = (0..count).map_while(|i| Some((word(body, 3 + i * 3)?, word(body, 4 + i * 3)?, word(body, 5 + i * 3)?))).collect();
    Some(Info { heap: word(body, 0)?, gpu: word(body, 1)? != 0, programs })
}

#[derive(Debug, PartialEq, Clone)]
pub struct Program {
    pub id: u32,
    pub size: u32,
    pub patched: bool,
    /// "<包名>/<路径>"，页面自己载入的是空的。
    pub name: String,
}
pub fn programs(body: &[u8]) -> Vec<Program> {
    let mut all = Vec::new();
    let mut at = 0;
    while let (Some(id), Some(size), Some(patched), Some(n)) = (word(body, at), word(body, at + 1), word(body, at + 3), word(body, at + 4)) {
        let Some(name) = text(body, (at + 5) * 4, n as usize) else { break };
        all.push(Program { id, size, patched: patched != 0, name });
        at += 5 + (n as usize).div_ceil(4);
    }
    all
}

#[derive(Debug, PartialEq, Clone)]
pub struct View {
    pub program: u32,
    pub id: u32,
    pub w: u32,
    pub h: u32,
    pub frames: u32,
    pub last: u32,
    pub total: u32,
    pub longest: u32,
    /// 帧耗时 ≤1 ≤2 ≤4 ≤8 ≤12 ≤16 ≤32 更慢 毫秒的帧数。
    pub by_ms: [u32; 8],
}
pub fn views(body: &[u8]) -> Vec<View> {
    (0..body.len() / 64)
        .map(|i| {
            let w = |k| word(body, i * 16 + k).unwrap_or(0);
            View {
                program: w(0),
                id: w(1),
                w: w(2),
                h: w(3),
                frames: w(4),
                last: w(5),
                total: w(6),
                longest: w(7),
                by_ms: std::array::from_fn(|k| w(8 + k)),
            }
        })
        .collect()
}

#[derive(Debug, PartialEq, Clone)]
pub struct Node {
    pub id: u32,
    pub parent: u32,
    pub view: u32,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    pub hidden: bool,
    pub name: String,
}
/// 这一页的节点，和下一页从哪个序号开始（0 没有了）。结果是负数：程序已经退出。
pub fn nodes(result: i32, body: &[u8]) -> Option<(Vec<Node>, u32)> {
    if result < 0 {
        return None;
    }
    let mut all = Vec::new();
    let mut at = 0;
    while let (Some(id), Some(parent), Some(view), Some(pos), Some(size), Some(flags), Some(n)) =
        (word(body, at), word(body, at + 1), word(body, at + 2), word(body, at + 3), word(body, at + 4), word(body, at + 5), word(body, at + 6))
    {
        let Some(name) = text(body, (at + 7) * 4, n as usize) else { break };
        all.push(Node { id, parent, view, x: pos as i16, y: (pos >> 16) as i16, w: size as u16, h: (size >> 16) as u16, hidden: flags & 1 != 0, name });
        at += 7 + (n as usize).div_ceil(4);
    }
    Some((all, result as u32))
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Audio {
    pub state: i32,
    pub sent: u32,
    pub packets: u32,
    pub underruns: u32,
    pub retries: u32,
    /// 最长间隔，毫秒。
    pub gap: u32,
}
/// 没有蓝牙音频的内核答得空空的。
pub fn audio(body: &[u8]) -> Option<Audio> {
    Some(Audio {
        state: word(body, 0)? as i32,
        sent: word(body, 1)?,
        packets: word(body, 2)?,
        underruns: word(body, 3)?,
        retries: word(body, 4)?,
        gap: word(body, 5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
    /// 名字补零到四的倍数，和 debug.c 一样。
    fn padded(name: &str) -> Vec<u8> {
        let mut b = name.as_bytes().to_vec();
        b.resize(name.len().div_ceil(4) * 4, 0);
        b
    }
    fn reply(op: u32, result: i32, body: &[u8]) -> Vec<u8> {
        [words(&[MAGIC, OWN + 5, op, result as u32]), body.to_vec()].concat()
    }
    fn body_of(m: &[u8]) -> (i32, &[u8]) {
        let Some(Message::Reply(r)) = parse(m) else { panic!("not a reply") };
        (r.result, r.body)
    }

    #[test]
    fn asks_in_words() {
        let m = request(OWN + 1, NODES, &[3, 40]);
        assert_eq!(m, words(&[0x3142444b, OWN + 1, 3, 3, 40]));
        assert_eq!(&m[..4], b"KDB1");
        assert!(m.len() <= MAX);
    }
    #[test]
    fn own_tokens_stay_in_their_range() {
        assert!(is_own(OWN) && is_own(u32::MAX) && !is_own(0x7fff_ffff) && !is_own(OWN - 1));
        assert_eq!(next_own(0), OWN);
        assert_eq!(next_own(OWN), OWN + 1);
        assert_eq!(next_own(u32::MAX), OWN);
    }
    #[test]
    fn tells_replies_from_events_and_files() {
        assert_eq!(parse(&words(&[MAGIC, 7, 2, 0])), Some(Message::Reply(Reply { token: 7, op: 2, result: 0, body: &[] })));
        let m = words(&[MAGIC, 7, 4, (-13i32) as u32]);
        let Some(Message::Reply(r)) = parse(&m) else { panic!() };
        assert_eq!(r.result, -13);
        assert_eq!(parse(&[0x4b, 1, 0x82, 0, 1, 0, 0, 0, 0, 0]), None);
        assert_eq!(parse(&words(&[MAGIC, 7, 2])), None);
        assert_eq!(parse(&words(&[1, 7, 2, 0])), None);
        assert_eq!(parse(&[0; 17]), None);
    }
    #[test]
    fn reads_an_event() {
        let m = [words(&[MAGIC, 9, EVENT, 61_234, 3, 3, 2, 8]), padded("出错 a")].concat();
        let Some(Message::Event(e)) = parse(&m) else { panic!() };
        assert_eq!(e, Event { serial: 9, time: 61_234, program: 3, kind: Kind::Failed, lost: 2, text: "出错 a".into() });
        // 字数说的比消息长，也不越界
        let short = [words(&[MAGIC, 9, EVENT, 1, 0, 0, 0, 99]), padded("abc")].concat();
        let Some(Message::Event(e)) = parse(&short) else { panic!() };
        assert_eq!(e.text, "abc\0");
        assert_eq!(e.kind, Kind::Text);
    }
    #[test]
    fn reads_info() {
        let m = reply(INFO, 0, &words(&[123_456, 1, 2, 4, 30, 0, 5, 7, 12]));
        let (_, body) = body_of(&m);
        assert_eq!(info(body), Some(Info { heap: 123_456, gpu: true, programs: vec![(4, 30, 0), (5, 7, 12)] }));
        // 说有两个程序却只有一个的位置
        assert_eq!(info(&words(&[1, 0, 2, 4, 30, 0])).unwrap().programs, vec![(4, 30, 0)]);
        assert_eq!(info(&words(&[1, 0])), None);
    }
    #[test]
    fn reads_programs() {
        let body = [
            words(&[4, 1000, 0xabcd, 1, 26]),
            padded("com.kern.game/common/g.aot"),
            words(&[5, 90, 7, 0, 0]),
            words(&[6, 10, 7, 0, 3]),
            padded("a/b"),
        ]
        .concat();
        let all = programs(&body);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], Program { id: 4, size: 1000, patched: true, name: "com.kern.game/common/g.aot".into() });
        assert_eq!(all[1], Program { id: 5, size: 90, patched: false, name: String::new() });
        assert_eq!(all[2].name, "a/b");
        // 名字被截断的消息：读到哪算哪
        assert_eq!(programs(&body[..28]).len(), 0);
    }
    #[test]
    fn reads_views() {
        let body = words(&[4, 11, 192, 256, 300, 5, 1500, 40, 100, 120, 50, 20, 5, 3, 2, 0, 4, 12, 336, 480, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let all = views(&body);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], View { program: 4, id: 11, w: 192, h: 256, frames: 300, last: 5, total: 1500, longest: 40, by_ms: [100, 120, 50, 20, 5, 3, 2, 0] });
        assert_eq!((all[1].id, all[1].w, all[1].frames), (12, 336, 0));
        // 不满一行的尾巴不算
        assert_eq!(views(&body[..100]).len(), 1);
    }
    #[test]
    fn reads_nodes_and_where_the_next_page_starts() {
        let body = [
            words(&[1, 0, 11, 0, 192 | 256 << 16, 0, 4]),
            padded("root"),
            words(&[2, 1, 11, (5u16 as u32) | ((-3i16 as u16 as u32) << 16), 20 | 10 << 16, 1, 8]),
            padded("按钮 a"),
        ]
        .concat();
        let (all, next) = nodes(2, &body).unwrap();
        assert_eq!(next, 2);
        assert_eq!(all[0], Node { id: 1, parent: 0, view: 11, x: 0, y: 0, w: 192, h: 256, hidden: false, name: "root".into() });
        assert_eq!(all[1], Node { id: 2, parent: 1, view: 11, x: 5, y: -3, w: 20, h: 10, hidden: true, name: "按钮 a".into() });
        assert_eq!(nodes(0, &body).unwrap().1, 0);
        assert_eq!(nodes(-13, &[]), None);
        assert_eq!(nodes(0, &[]), Some((vec![], 0)));
    }
    #[test]
    fn reads_audio() {
        let mut body = words(&[4, 1000, 800, 2, 5, 120]);
        body.extend(words(&[0; 8]));
        assert_eq!(audio(&body), Some(Audio { state: 4, sent: 1000, packets: 800, underruns: 2, retries: 5, gap: 120 }));
        assert_eq!(audio(&[]), None);
        assert_eq!(audio(&words(&[(-1i32) as u32, 0, 0, 0, 0, 0])).unwrap().state, -1);
    }
}
