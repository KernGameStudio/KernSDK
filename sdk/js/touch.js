// Forwards two fingers of one view to the engine. kern.js creates this when a
// view opens with {touch: true}; the page passes it every touch event.
const DOWN = 1, MOVE = 2, UP = 3, CANCEL = 4, BUSY = -11, RETRY_MS = 5
const PHASES = {start: DOWN, move: MOVE, end: UP, cancel: CANCEL}

// send(type, finger, x, y) returns the engine's result.
export function fingers(send, rect) {
  // Slots keep their finger until it lifts, even when Vela reorders the list.
  const ids = [null, null], last = [[0, 0], [0, 0]], queue = []
  let retry = null
  function flush() {
    retry = null
    while (queue.length) {
      const rc = send(...queue[0])
      if (rc === BUSY) { retry = setTimeout(flush, RETRY_MS); return }
      if (rc < 0) { drop(); return }
      queue.shift()
    }
  }
  function drop() {
    clearTimeout(retry)
    retry = null
    queue.length = 0
    ids[0] = ids[1] = null
  }
  function push(type, finger) {
    const entry = [type, finger, last[finger][0], last[finger][1]]
    // While the engine is busy only the newest move matters. Every press and
    // release is kept, so a finger never stays down.
    if (type === MOVE) for (let i = queue.length - 1; i >= 0; i--) if (queue[i][1] === finger) {
      if (queue[i][0] === MOVE) { queue[i] = entry; return }
      break
    }
    queue.push(entry)
    if (retry === null) flush()
  }
  function end(type, finger) {
    ids[finger] = null
    push(type, finger)
  }
  function key(point) { return point.identifier == null ? 0 : point.identifier }
  function place(finger, point) {
    const x = point.clientX == null ? point.offsetX : point.clientX - rect.left
    const y = point.clientY == null ? point.offsetY : point.clientY - rect.top
    if (x != null && y != null) last[finger] = [Math.round(x), Math.round(y)]
  }
  return {
    event(phase, e) {
      if (e.stopPropagation) e.stopPropagation()
      if (e.preventDefault) e.preventDefault()
      const type = PHASES[phase], changed = e.changedTouches || []
      if (type >= UP && !changed.length) {
        // Some hosts list only the fingers that stay down.
        const left = Array.from(e.touches || []).map(key)
        for (let f = 0; f < 2; f++) if (ids[f] !== null && left.indexOf(ids[f]) < 0) end(type, f)
        return
      }
      const points = changed.length ? changed : e.touches || []
      // A finger that lands again, or is missing from the list of those that are
      // down, left without a word. It would keep its slot and take every tap.
      if (type === DOWN) {
        const on = Array.from(e.touches || []).map(key), fresh = Array.from(changed).map(key)
        for (let f = 0; f < 2; f++) if (ids[f] !== null &&
          (fresh.indexOf(ids[f]) >= 0 || (on.length && on.indexOf(ids[f]) < 0))) end(CANCEL, f)
      }
      for (let i = 0; i < points.length; i++) {
        let f = ids.indexOf(key(points[i]))
        if (type === DOWN) {
          if (f >= 0) continue
          f = ids.indexOf(null)
          if (f >= 0) ids[f] = key(points[i])
        }
        if (f < 0) continue
        place(f, points[i])
        if (type >= UP) end(type, f)
        else push(type, f)
      }
    },
    // Lifts whatever is down, for example before the view hides.
    cancel() { for (let f = 0; f < 2; f++) if (ids[f] !== null) end(CANCEL, f) },
    pending() { return queue.length > 0 },
    drop
  }
}
