//! WebSocket 的服务端（RFC 6455），只管字节，不碰网络。

use base64::{Engine, engine::general_purpose::STANDARD};

const HEAD: usize = 8 * 1024;
const MESSAGE: usize = 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Got {
    /// 握手通过，先把这些发回去。
    Open(Vec<u8>),
    Text(String),
    Binary(Vec<u8>),
    /// 原样发回去。
    Send(Vec<u8>),
    /// 发完这些就断开。后面不会再有别的。
    End(Vec<u8>),
    /// 同上，因为配对码不对。
    Wrong(Vec<u8>),
}
#[derive(Default)]
pub struct Socket {
    input: Vec<u8>,
    open: bool,
    over: bool,
    message: Vec<u8>,
    /// 正在拼的消息：1 文字，2 字节，0 没有。
    kind: u8,
}

pub fn frame(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | kind];
    match data.len() {
        n @ 0..126 => out.push(n as u8),
        n @ 126..65536 => {
            out.push(126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    out.extend(data);
    out
}
pub fn text(data: &str) -> Vec<u8> {
    frame(1, data.as_bytes())
}
fn closing(code: u16) -> Got {
    Got::End(frame(8, &code.to_be_bytes()))
}
fn refuse(status: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").into_bytes()
}

impl Socket {
    /// 收到的字节按来的顺序交进来。`code` 是配对码。
    pub fn feed(&mut self, data: &[u8], code: &str) -> Vec<Got> {
        let mut out = Vec::new();
        if self.over {
            return out;
        }
        self.input.extend(data);
        if !self.open {
            match self.handshake(code) {
                Some(got) => {
                    self.open = matches!(got, Got::Open(_));
                    self.over = !self.open;
                    out.push(got);
                }
                None => return out,
            }
        }
        while !self.over {
            let Some(got) = self.next() else { break };
            self.over = matches!(got, Some(Got::End(_)));
            out.extend(got);
        }
        out
    }
    fn handshake(&mut self, code: &str) -> Option<Got> {
        let Some(end) = self.input.windows(4).position(|w| w == b"\r\n\r\n") else {
            return (self.input.len() > HEAD).then(|| Got::End(refuse("431 Request Header Fields Too Large")));
        };
        let head = String::from_utf8_lossy(&self.input[..end]).into_owned();
        self.input.drain(..end + 4);
        let mut lines = head.split("\r\n");
        let target = lines.next().and_then(|l| l.strip_prefix("GET ")?.split(' ').next()).unwrap_or("");
        let header = |name: &str| {
            head.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim())
        };
        let upgrade = header("Upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
        let (Some(key), true, Some("13")) = (header("Sec-WebSocket-Key"), upgrade, header("Sec-WebSocket-Version")) else {
            return Some(Got::End(refuse("426 Upgrade Required")));
        };
        let given = target.split_once('?').map_or("", |(_, q)| q).split('&').find_map(|p| p.strip_prefix("code="));
        if code.is_empty() || given != Some(code) {
            return Some(Got::Wrong(refuse("401 Unauthorized")));
        }
        let mut hash = sha1_smol::Sha1::new();
        hash.update(key.as_bytes());
        hash.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = STANDARD.encode(hash.digest().bytes());
        Some(Got::Open(
            format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")
                .into_bytes(),
        ))
    }
    /// 外层 None：还不够一帧。内层 None：这一帧没有要交出去的。
    fn next(&mut self) -> Option<Option<Got>> {
        let b = &self.input;
        let (&first, &second) = (b.first()?, b.get(1)?);
        let (last, kind) = (first & 0x80 != 0, first & 15);
        // 保留位、没有掩码、控制帧太长或分了段，都不合规矩。
        if first & 0x70 != 0 || second & 0x80 == 0 || (kind >= 8 && (!last || second & 127 > 125)) {
            return Some(Some(closing(1002)));
        }
        let (size, at) = match second & 127 {
            126 => (u16::from_be_bytes(b.get(2..4)?.try_into().ok()?) as u64, 4),
            127 => (u64::from_be_bytes(b.get(2..10)?.try_into().ok()?), 10),
            n => (n as u64, 2),
        };
        if size > (MESSAGE - self.message.len().min(MESSAGE)) as u64 {
            return Some(Some(closing(1009)));
        }
        let end = at + 4 + size as usize;
        let mask: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        let mut data = b.get(at + 4..end)?.to_vec();
        data.iter_mut().enumerate().for_each(|(i, v)| *v ^= mask[i & 3]);
        self.input.drain(..end);
        Some(match kind {
            0 | 1 | 2 => {
                if (kind == 0) == (self.kind == 0) {
                    return Some(Some(closing(1002)));
                }
                if kind != 0 {
                    self.kind = kind;
                }
                self.message.extend(data);
                if !last {
                    return Some(None);
                }
                let whole = std::mem::take(&mut self.message);
                match std::mem::take(&mut self.kind) {
                    1 => Some(String::from_utf8(whole).map_or_else(|_| closing(1007), Got::Text)),
                    _ => Some(Got::Binary(whole)),
                }
            }
            8 => Some(Got::End(frame(8, data.get(..2).unwrap_or(&[])))),
            9 => Some(Got::Send(frame(10, &data))),
            10 => None,
            _ => Some(closing(1002)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ASK: &str = "GET /?code=123456 HTTP/1.1\r\nHost: x\r\nupgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
    fn masked(first: u8, data: &[u8]) -> Vec<u8> {
        let mut out = frame(0, data);
        out[0] = first;
        out[1] |= 0x80;
        let at = out.len() - data.len();
        let mask = [7, 99, 3, 200];
        out.splice(at..at, mask);
        out[at + 4..].iter_mut().enumerate().for_each(|(i, v)| *v ^= mask[i & 3]);
        out
    }
    fn opened() -> Socket {
        let mut s = Socket::default();
        assert!(matches!(&s.feed(ASK.as_bytes(), "123456")[..], [Got::Open(_)]));
        s
    }
    #[test]
    fn shakes_hands() {
        let mut s = Socket::default();
        let (a, b) = ASK.split_at(40);
        assert!(s.feed(a.as_bytes(), "123456").is_empty());
        let got = s.feed(b.as_bytes(), "123456");
        let [Got::Open(reply)] = &got[..] else { panic!("{got:?}") };
        // RFC 6455 自带的例子。
        assert!(String::from_utf8_lossy(reply).contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
        for (ask, code) in [(ASK, "123457"), (ASK, ""), (&ASK.replace("?code=123456", ""), "123456"), (&ASK.replace("code=1", "code=01"), "123456")] {
            assert!(matches!(&Socket::default().feed(ask.as_bytes(), code)[..], [Got::Wrong(_)]));
        }
        assert!(matches!(&Socket::default().feed(b"GET / HTTP/1.1\r\n\r\n", "1")[..], [Got::End(_)]));
        assert!(matches!(&Socket::default().feed(&[b'a'; 9000], "1")[..], [Got::End(_)]));
    }
    #[test]
    fn reads_frames_however_they_arrive() {
        for size in [0, 1, 125, 126, 480, 65535, 65536, 70001] {
            let data: Vec<u8> = (0..size).map(|i| i as u8).collect();
            let mut bytes = masked(0x82, &data);
            bytes.extend(masked(0x81, "你好".as_bytes()));
            for step in [1, 7, 1000, bytes.len()] {
                if size > 1000 && step == 1 {
                    continue;
                }
                let mut s = opened();
                let got: Vec<Got> = bytes.chunks(step).flat_map(|c| s.feed(c, "")).collect();
                assert_eq!(got, [Got::Binary(data.clone()), Got::Text("你好".into())]);
            }
        }
    }
    #[test]
    fn joins_parts_and_answers_pings() {
        let mut s = opened();
        let mut b = masked(0x02, b"ab");
        b.extend(masked(0x89, b"hi"));
        b.extend(masked(0x00, b"cd"));
        b.extend(masked(0x8a, b""));
        b.extend(masked(0x80, b"e"));
        assert_eq!(s.feed(&b, ""), [Got::Send(frame(10, b"hi")), Got::Binary(b"abcde".to_vec())]);
        assert_eq!(s.feed(&masked(0x88, &[3, 232, b'x']), ""), [Got::End(frame(8, &[3, 232]))]);
        assert!(s.feed(&masked(0x82, b"late"), "").is_empty());
    }
    #[test]
    fn refuses_nonsense() {
        let huge = [0x82, 0xff, 0, 0, 0, 1, 0, 0, 0, 0];
        for (bytes, code) in [
            (frame(2, b"unmasked"), 1002),
            (masked(0x80, b"nothing to go on with"), 1002),
            (masked(0xc2, b"reserved"), 1002),
            (masked(0x09, b"ping in parts"), 1002),
            (masked(0x83, b"no such kind"), 1002),
            (masked(0x81, &[0xff]), 1007),
            (huge.to_vec(), 1009),
        ] {
            assert_eq!(opened().feed(&bytes, ""), [closing(code)], "{bytes:?}");
        }
        let mut s = opened();
        assert!(s.feed(&masked(0x02, &[0; 700_000]), "").is_empty());
        assert_eq!(s.feed(&masked(0x80, &[0; 700_000]), ""), [closing(1009)]);
    }
}
