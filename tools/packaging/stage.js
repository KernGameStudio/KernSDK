// What every packaged Kern page does with one full view: connect, load, restore
// saved values, open the view, follow the page, and release everything once.
// The .ux templates only bind the results. Copied to /common/stage.js.
import {connect, connectionMessage, loadMessage, encode, text} from './kern.js'

const SAVED_WAIT_MS = 400

// Saved values: the guest emits "save" with "key=value"; the page keeps them
// and sends them all back as lines with invoke("restore") after loading.
export function savedValues(storage, name) {
  const key = 'kern.save.' + name, values = {}
  let ready = !storage, waiting = []
  function done(stored) {
    if (ready) return
    ready = true
    // A value saved while reading is newer than the stored one.
    String(stored || '').split('\n').forEach(line => {
      const at = line.indexOf('=')
      if (at > 0 && !(line.slice(0, at) in values)) values[line.slice(0, at)] = line.slice(at + 1)
    })
    waiting.forEach(fn => fn())
    waiting = []
  }
  const lines = () => Object.keys(values).map(k => k + '=' + values[k] + '\n').join('')
  if (storage) {
    // Storage must never keep the program from starting.
    setTimeout(() => done(''), SAVED_WAIT_MS)
    try { storage.get({key, success: done, fail: () => done('')}) } catch (_) { done('') }
  }
  return {
    then(fn) { if (ready) fn(); else waiting.push(fn) },
    lines,
    get(name) { return values[name] },
    save(line) {
      const at = line.indexOf('=')
      if (at < 1 || line.indexOf('\n') >= 0) return
      values[line.slice(0, at)] = line.slice(at + 1)
      if (storage) try { storage.set({key, value: lines()}) } catch (_) {}
    }
  }
}

// options:
//   config            {package, aot, touch, swipeBack, side}. side: held on its side
//                     until the program saves "side=0" or "side=1"
//   resolve(name)     the page's $app_require$
//   element()         the element that shows the view, or null
//   color(css)        its background-color
//   background        the color it has before and after, '#rrggbb'
//   back(allowed)     optional: may the back swipe leave the page now?
//   ended(message)    the view is over; '' = the program closed it
//   ready(program, runtime)  optional: loaded, before restore
export function createStage(options) {
  const config = options.config
  let program = null, view = null, saved = null, shown = false, destroyed = false, opening = false

  function storage() {
    try { return options.resolve('@app-module/system.storage') || null } catch (_) { return null }
  }
  function release() {
    const p = program
    program = null
    view = null
    if (p) p.close()
  }
  function back(allowed) { if (options.back) options.back(allowed) }
  function over(message) {
    opening = false
    back(true)
    view = null
    options.ended(message)
  }
  function restore() {
    const lines = saved.lines()
    // Each busy answer already waited inside the engine.
    for (let tries = 5; lines && tries > 0; tries--) {
      try { program.invoke('restore', encode(lines)); return } catch (error) {
        // -95: this program saves nothing. Any other failure only means defaults.
        if (error.code !== -11) return
      }
    }
  }
  function load() {
    const runtime = connect(options.resolve)
    if (runtime.status !== 'READY') return connectionMessage(runtime)
    try { program = runtime.load(config.package, config.aot) } catch (error) { return loadMessage(error) }
    program.on('save', data => saved.save(text(data)))
    // The program decides while it runs: a game holds the swipe during play.
    program.on('back', data => back(new Uint8Array(data)[0] !== 0))
    program.on('reload', reload)
    if (options.ready) options.ready(program, runtime)
    restore()
    return ''
  }
  // `kern dev` brought newer code. The engine frees the old program a moment
  // after it is closed, and the new one may need its memory.
  function reload() {
    if (destroyed || !view) return
    release()
    opening = true
    setTimeout(start, 200)
  }
  function start() {
    if (destroyed || !opening) return
    const failure = program ? '' : load()
    if (failure) { over(failure); return }
    const side = saved.get('side')
    view = program.view(options.element(), {
      touch: !!config.touch,
      side: side === undefined ? !!config.side : side === '1',
      color: options.color,
      background: options.background,
      state: state => {
        opening = false
        if (state === 1) return
        view = null
        // A failed program cannot run again: load it afresh next time.
        if (state < 0) release()
        over(state ? '出错了，请重新打开（' + state + '）' : '')
      }
    })
    // Measuring can fail before view() even returns.
    if (view.ended) view = null
    else if (!shown) view.hide()
  }
  return {
    get program() { return program },
    get running() { return opening || !!view },
    open() {
      if (destroyed || opening || view) return
      opening = true
      back(config.swipeBack !== false)
      saved = saved || savedValues(storage(), config.aot)
      saved.then(start)
    },
    show() { shown = true; if (view) view.show() },
    hide() { shown = false; if (view) view.hide() },
    touch(phase, event) { if (view) view.touch(phase, event) },
    // The back swipe while the program holds it: it may go up one of its own
    // pages. A program that does not know "back" simply ignores it.
    back() { if (view) try { program.invoke('back') } catch (_) {} },
    destroy() {
      if (destroyed) return
      destroyed = true
      opening = false
      release()
    }
  }
}
