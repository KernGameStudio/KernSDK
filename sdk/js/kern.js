// Kern for QuickApps. The page owns programs and views; the engine runs a
// program's AOT and paints each view inside the element the page names.
//
//   const runtime = connect(name => $app_require$(name))
//   const game = runtime.load('com.my.app', 'common/game.thumb.aot')
//   game.on('score', data => { this.score = text(data) })
//   const reply = game.invoke('setup', {level: 2})
//   const view = game.view(this.$element('stage'), {
//     background: '#2b2b2b',                     // the element's own color
//     color: css => { this.stageColor = css },   // bind to background-color
//     side: false,                               // held on its side: turns the start screen
//     state: s => {}                             // 1 mounted, 0 ended, < 0 failed
//   })
//   view.hide(); view.show(); view.close(); game.close()
//
// Always close programs in onDestroy: an engine still in use when the app goes
// away can take the firmware down. Call shutdown() in app.ux as a backstop.
import {fingers} from './touch.js'

const ABI = 2, BUSY = -11, TIMEOUT = -110, GONE = -13
const MOUNT_MS = 10000, RETRY_MS = 15, CLOSE_TRIES = 5

export class KernError extends Error {
  constructor(what, code) {
    super(what + ' ' + code)
    this.name = 'KernError'
    this.code = code
  }
}

// ---- Bytes. Vela's QuickJS has no TextEncoder or TextDecoder. ----
export function encode(value) {
  const s = String(value), out = []
  for (let i = 0; i < s.length; i++) {
    let c = s.charCodeAt(i)
    if (c >= 0xd800 && c < 0xe000) {
      const low = c < 0xdc00 ? s.charCodeAt(i + 1) : 0
      if (low >= 0xdc00 && low < 0xe000) { c = 0x10000 + ((c - 0xd800) << 10) + low - 0xdc00; i++ }
      else c = 0xfffd
    }
    if (c < 0x80) out.push(c)
    else if (c < 0x800) out.push(192 | c >> 6, 128 | c & 63)
    else if (c < 0x10000) out.push(224 | c >> 12, 128 | c >> 6 & 63, 128 | c & 63)
    else out.push(240 | c >> 18, 128 | c >> 12 & 63, 128 | c >> 6 & 63, 128 | c & 63)
  }
  return new Uint8Array(out).buffer
}
export function text(data) {
  const b = new Uint8Array(data)
  let out = ''
  for (let i = 0; i < b.length;) {
    const c = b[i++], n = c < 0x80 ? 0 : c >= 0xf0 ? 3 : c >= 0xe0 ? 2 : c >= 0xc0 ? 1 : -1
    if (n < 0 || i + n > b.length) { out += '�'; continue }
    let v = n === 3 ? c & 7 : n === 2 ? c & 15 : n ? c & 31 : c
    for (let k = 0; k < n; k++) v = v << 6 | b[i++] & 63
    out += String.fromCodePoint(v > 0x10ffff ? 0xfffd : v)
  }
  return out
}
function bytes(value) {
  if (Object.prototype.toString.call(value) === '[object ArrayBuffer]') return value
  if (ArrayBuffer.isView(value))
    return new Uint8Array(new Uint8Array(value.buffer, value.byteOffset, value.byteLength)).buffer
  return encode(typeof value === 'string' ? value : JSON.stringify(value))
}

// ---- One hub per QuickApp ----
// The engine has a single message callback per JS context, but every page and
// app.ux bundle their own copy of this file. They meet on the global object.
const HUB = '__kernHub2'
let local = null
const scope = typeof globalThis !== 'undefined' ? globalThis : typeof global !== 'undefined' ? global : null
function currentHub(api) { return scope && scope[HUB] || api && api[HUB] || local }
function hubFor(api) {
  const found = currentHub(api)
  if (found) {
    // A page may hold another wrapper of the same engine. Keep the one that
    // listens until everything is closed.
    if (!found.programs.size) found.api = api
    return found
  }
  local = createHub(api)
  // Some hosts give each bundle its own global; the engine object then links them.
  for (const place of [scope, api]) try { place[HUB] = local } catch (_) {}
  return local
}
function createHub(api) {
  const programs = new Map()
  const hub = {api, programs, listening: false, listen, settle}
  function receive(id, name, data) {
    const program = programs.get(id)
    if (!program) return
    if (name) program.message(name, data)
    else {
      const d = new DataView(data)
      program.viewState(d.getInt32(0, true), d.getInt32(4, true))
    }
  }
  // Before the first load, so no early message is lost.
  function listen() {
    if (hub.listening) return
    const rc = hub.api.listen(receive)
    if (rc < 0) throw new KernError('Listen', rc)
    hub.listening = true
  }
  // After the last close. The engine's hold on the app loop must not outlive it.
  function settle() {
    if (!hub.listening || programs.size) return
    hub.listening = false
    hub.api.listen(undefined)
  }
  return hub
}
// Closes whatever is still open in this app. Harmless when nothing is.
export function shutdown() {
  const hub = currentHub()
  if (!hub) return
  Array.from(hub.programs.values()).forEach(program => program.close())
  hub.settle()
}

// The caller supplies its page's feature resolver. A missing engine is
// recoverable: check status before using load.
export function connect(resolve) {
  // O66 has no Feature registry; its adapter publishes a context global.
  let api = typeof __canopusKernNative !== 'undefined' ? __canopusKernNative : null
  if (!api) try { api = resolve('@app-module/canopus.kern') } catch (_) {}
  if (!api) return {status: 'MISSING'}
  if (typeof api.abi !== 'function')
    return {status: typeof api.call === 'function' ? 'INCOMPATIBLE' : 'MISSING'}
  let word
  try { word = api.abi() } catch (_) { return {status: 'UNAVAILABLE'} }
  if (word < 0) return {status: 'UNAVAILABLE'}
  const abi = word & 255
  if (abi !== ABI) return {status: 'INCOMPATIBLE', abi}
  const hub = hubFor(api)
  function open(load) {
    hub.listen()
    let id
    try {
      id = load(hub.api)
      if (!(id > 0)) throw new KernError('AOT', id)
      const program = createProgram(hub, id)
      hub.programs.set(id, program)
      return program.handle
    } finally { hub.settle() }
  }
  return {
    status: 'READY', abi, debug: !!(word >> 8 & 1),
    // Debug kernels only, else null: inspect(op, ...arguments) sends one request
    // of runtime/debug/debug.h and returns the reply's words after the header.
    inspect: word >> 8 & 1 ? (op, ...args) => {
      const out = api.debug(new Uint32Array([0x3142444b, 1, op].concat(args)).buffer)
      return typeof out === 'number' ? {result: out, body: new Uint32Array(0)}
        : {result: new Int32Array(out)[3], body: new Uint32Array(out, 16)}
    } : null,
    // A line for `kern log`. Release kernels keep quiet.
    log(line) {
      if (!(word >> 8 & 1)) return
      const data = new Uint8Array(encode(line)), n = Math.min(data.length, 160)
      const out = new Uint32Array(4 + (n + 3 >> 2))
      out.set([0x3142444b, 1, 15, n])
      new Uint8Array(out.buffer, 16).set(data.subarray(0, n))
      api.debug(out.buffer)
    },
    // The engine reads <file> from the installed package <pkg> itself. The page
    // never touches the binary asset, which some firmware cannot read.
    load(pkg, file) {
      const ref = pkg + '/' + String(file).replace(/^\/+/, '')
      if (!/^[A-Za-z0-9_.-]+(\/[A-Za-z0-9_.-]+)+$/.test(ref) || /(^|\/)\.\.?(\/|$)/.test(ref))
        throw new KernError('AOT', -22)
      return open(engine => engine.loadPackage(encode(ref)))
    },
    loadBytes(aot) { return open(engine => engine.load(bytes(aot))) }
  }
}

function createProgram(hub, id) {
  const views = new Map(), handlers = new Map()
  let closed = false
  // Each try waits a while inside the engine. The first ones are synchronous
  // because timers may already be dead in onDestroy.
  function release() {
    let rc = BUSY
    for (let i = 0; i < CLOSE_TRIES && rc === BUSY; i++) rc = hub.api.close(id)
    if (rc === BUSY) setTimeout(release, RETRY_MS)
  }
  const handle = {
    id,
    // data: ArrayBuffer or typed array as is, string as UTF-8, else JSON.
    // Returns the guest's ArrayBuffer, or its non-negative result.
    invoke(name, data) {
      if (closed) throw new KernError('Invoke ' + name, GONE)
      const out = data === undefined ? hub.api.invoke(id, encode(name))
        : hub.api.invoke(id, encode(name), bytes(data))
      if (typeof out === 'number' && out < 0) throw new KernError('Invoke ' + name, out)
      return out
    },
    // fn(ArrayBuffer). See text() for UTF-8.
    on(name, fn) {
      if (!name || typeof fn !== 'function') throw new KernError('On', -22)
      if (!handlers.has(name)) handlers.set(name, [])
      handlers.get(name).push(fn)
      return handle
    },
    off(name, fn) {
      if (fn === undefined) handlers.delete(name)
      else if (handlers.has(name)) handlers.set(name, handlers.get(name).filter(f => f !== fn))
      return handle
    },
    view(element, options) {
      if (closed) throw new KernError('View', GONE)
      return createView(hub, id, views, element, options || {})
    },
    close() {
      if (closed) return
      closed = true
      Array.from(views.values()).forEach(view => view.drop())
      views.clear()
      handlers.clear()
      hub.programs.delete(id)
      try { release() } finally { hub.settle() }
    }
  }
  return {
    handle, close: handle.close,
    message(name, data) { (handlers.get(name) || []).slice().forEach(fn => { if (!closed) fn(data) }) },
    viewState(view, state) { if (views.has(view)) views.get(view).update(state) }
  }
}

// options: background is the element's own '#rrggbb'; color(css) gives it a
// barely different one while the engine looks for it; state(n) reports 1 mounted, 0 ended, < 0 failed; touch: the page
// forwards its touch events with view.touch(phase, event). The stock driver
// gives a page one finger; a program asks for two with KERN_VIEW_FINGERS.
function createView(hub, program, views, element, options) {
  let id = 0, state = null, done = false, wanted = true, sent = true
  let retry = null, guard = null, input = null
  const background = parseInt(String(options.background || '#000000').slice(1), 16) & 0xffffff
  const later = fn => { clearTimeout(retry); retry = setTimeout(fn, RETRY_MS) }

  function finish(code) {
    if (done) return
    drop()
    state = code
    if (options.state) options.state(code)
  }
  function drop() {
    done = true
    state = 0
    clearTimeout(retry)
    clearTimeout(guard)
    if (input) input.drop()
    if (id) views.delete(id)
  }
  function release() {
    if (hub.api.viewClose(id) === BUSY) setTimeout(release, RETRY_MS)
  }
  // Only a visible view is mounted, so only that time counts.
  function watch() {
    clearTimeout(guard)
    if (!done && wanted && state !== 1)
      guard = setTimeout(() => { if (id) release(); finish(TIMEOUT) }, MOUNT_MS)
  }
  function update(next) {
    if (done) return
    if (next <= 0) { finish(next); return }
    if (next === state) return
    state = next
    if (next === 1) {
      clearTimeout(guard)
      if (options.state) options.state(1)
    } else if (options.color) options.color('#' + ('000000' + next.toString(16)).slice(-6))
  }
  // The first color is asked for; every later change is pushed.
  function first() {
    if (done || state !== null) return
    const now = hub.api.viewState(id)
    if (now === BUSY) later(first)
    else update(now)
  }
  function sync() {
    if (done || !id) return
    if (wanted === sent) { if (state === null) first(); return }
    // A hidden view takes no touches: let the last releases through first.
    if (!wanted && input && input.pending()) { later(sync); return }
    const rc = hub.api.viewShow(id, wanted ? 1 : 0)
    if (rc === BUSY) later(sync)
    else if (rc < 0) finish(rc)
    else {
      sent = wanted
      if (state === null) first()
    }
  }
  function measured(rect) {
    if (done || id) return
    const x = Math.round(rect.left), y = Math.round(rect.top)
    const rw = Math.round(rect.width), rh = Math.round(rect.height)
    // On Redmi Watch 6 (3.100.031), designWidth: "device-width" reports the
    // 432x514 full-screen view as 436x519 while LVGL keeps its (2, 2) origin
    // and physical 432x514 size.
    const rw6Scaled = rw > 432 && rh > 514 && rw <= 448 && rh <= 530
    const w = rw6Scaled ? 432 : rw, h = rw6Scaled ? 514 : rh
    if (!(w > 0 && h > 0)) { finish(-22); return }
    const rc = hub.api.view(program, x, y, w, h, (options.touch ? 1 : 0) | (options.side ? 2 : 0), background)
    if (rc === BUSY) { later(() => measured(rect)); return }
    if (!(rc > 0)) { finish(rc || -22); return }
    id = rc
    views.set(id, self)
    if (options.touch)
      input = fingers((type, finger, px, py) => hub.api.touch(id, type, finger, px, py), {left: x, top: y})
    first()
    sync()
  }
  const self = {update, drop}

  watch()
  if (!element || !element.getBoundingClientRect) later(() => finish(-22))
  else element.getBoundingClientRect({success: measured, fail: () => finish(-22)})
  return {
    get id() { return id },
    // null until known, then the last engine state. 1 = on screen.
    get state() { return state },
    get ended() { return done },
    show() { if (!done) { wanted = true; watch(); sync() } },
    hide() {
      if (done) return
      wanted = false
      clearTimeout(guard)
      if (input) input.cancel()
      sync()
    },
    // phase: 'start' | 'move' | 'end' | 'cancel', event: the page's touch event.
    touch(phase, event) { if (input && wanted && state === 1) input.event(phase, event) },
    // Ends quietly: options.state is not called.
    close() {
      if (done) return
      drop()
      if (id) release()
    }
  }
}

// A short, user-facing reason for a connect() status other than READY.
export function connectionMessage(runtime) {
  switch (runtime && runtime.status) {
    case 'MISSING': return '请先启用 Kern'
    case 'UNAVAILABLE': return '引擎忙，请重试'
    case 'INCOMPATIBLE': return '引擎版本不匹配'
    default: return '引擎状态未知'
  }
}
// The same for a failed load.
export function loadMessage(error) {
  switch (error && error.code) {
    case -2: return '找不到程序文件，请重新安装'
    case BUSY: return '引擎忙，请重试'
    case -12: return '内存不足'
    case -22: return '程序文件路径无效'
    case -71: return '程序与引擎不匹配'
    default: return '载入失败 ' + (error && (error.code || error.message) || '')
  }
}
