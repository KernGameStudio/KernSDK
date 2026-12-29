//! A host that accepts everything and records what the tests look at.
#![allow(dead_code)]
use std::{cell::RefCell, slice, str};

/// A draw record, decoded just far enough for assertions.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub op: u16,
    pub node: u32,
    pub transform: u16,
    pub alpha: u8,
    pub color: u32,
    pub dst: [i32; 4],
    pub text: String,
}
#[derive(Default)]
pub struct Host {
    pub frame: Vec<u32>,
    pub nodes: Vec<(u32, u32, String)>,
    pub live_textures: Vec<i32>,
    pub events: Vec<[i32; 5]>,
    serial: i32,
}
thread_local!(static HOST: RefCell<Host> = RefCell::default());
pub fn host<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with_borrow_mut(f)
}
pub fn records(words: &[u32]) -> Vec<&[u32]> {
    let mut out = vec![];
    let mut at = 0;
    while at < words.len() {
        let n = (words[at] >> 18) as usize;
        assert!(n > 0 && at + n <= words.len());
        out.push(&words[at..at + n]);
        at += n;
    }
    out
}
pub fn draws() -> Vec<Draw> {
    host(|h| {
        records(&h.frame)
            .into_iter()
            .filter(|r| r[0] as u16 >= 4)
            .map(|r| Draw {
                op: r[0] as u16,
                transform: (r[1] >> 16) as u16,
                node: r[4],
                color: r[5],
                alpha: r[6] as u8,
                dst: [
                    (r[7] as i16).into(),
                    ((r[7] >> 16) as i16).into(),
                    (r[8] as u16).into(),
                    (r[8] >> 16) as i32,
                ],
                text: if r[0] as u16 == 6 {
                    let bytes: Vec<u8> = r[11..].iter().flat_map(|w| w.to_le_bytes()).collect();
                    String::from_utf8(bytes[..(r[9] >> 16) as usize].to_vec()).unwrap()
                } else {
                    String::new()
                },
            })
            .collect()
    })
}

#[no_mangle]
extern "C" fn buffer(_: i32, _: i32, _: *const u8, _: u32) -> i32 {
    -22
}
#[no_mangle]
extern "C" fn view(_: i32, _: i32) -> i32 {
    -22
}
#[no_mangle]
extern "C" fn audio(_: i32, _: i32, _: i32, _: i32, _: i32, _: i32) -> i32 {
    -22
}
#[no_mangle]
extern "C" fn submit(_: i32, words: *const u32, bytes: u32) -> i32 {
    host(|h| h.frame = unsafe { slice::from_raw_parts(words, bytes as usize / 4) }.to_vec());
    0
}
#[no_mangle]
extern "C" fn texture_create(_: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    host(|h| {
        h.serial += 1;
        h.live_textures.push(h.serial);
        h.serial
    })
}
#[no_mangle]
extern "C" fn texture_update(_: i32, _: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
#[no_mangle]
extern "C" fn texture_destroy(id: i32) -> i32 {
    host(|h| h.live_textures.retain(|&t| t != id));
    0
}
#[no_mangle]
extern "C" fn mesh_create(_: *const u8, _: u32, _: *const u16, _: u32) -> i32 {
    host(|h| {
        h.serial += 1;
        h.serial
    })
}
#[no_mangle]
extern "C" fn mesh_destroy(_: i32) -> i32 {
    0
}
#[no_mangle]
extern "C" fn sync() -> i32 {
    0
}
#[no_mangle]
extern "C" fn text_width(size: u32, _: *const u8, bytes: u32) -> i32 {
    (size * bytes) as i32
}
#[no_mangle]
extern "C" fn events(out: *mut [i32; 5], capacity: u32) -> i32 {
    host(|h| {
        let n = h.events.len().min(capacity as usize);
        for (i, e) in h.events.drain(..n).enumerate() {
            unsafe { *out.add(i) = e }
        }
        n as i32
    })
}
#[no_mangle]
extern "C" fn debug_node(id: u32, parent: u32, name: *const u8, bytes: u32) -> i32 {
    let name = if bytes == 0 {
        ""
    } else {
        str::from_utf8(unsafe { slice::from_raw_parts(name, bytes as usize) }).unwrap()
    };
    if id != 0 {
        host(|h| h.nodes.push((id, parent, name.into())));
    }
    0
}
