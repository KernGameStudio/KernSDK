// Unit tests for JS bridge view rect normalization across Band 11 and RW6.
import assert from 'node:assert/strict'
import {connect} from '../sdk/js/kern.js'

function checkRect(rect, expected) {
  const viewCalls = []
  let nextProgram = 1, nextView = 1
  const api = {
    abi: () => 2,
    listen: () => 0,
    load: () => nextProgram++,
    close: () => 0,
    view(program, x, y, w, h, flags, bg) {
      viewCalls.push([program, x, y, w, h, flags, bg])
      return nextView++
    },
    viewState: () => 1,
    viewShow: () => 0,
    viewClose: () => 0,
  }
  const runtime = connect(name => name === '@app-module/canopus.kern' ? api : null)
  assert.equal(runtime.status, 'READY')
  const program = runtime.loadBytes(new ArrayBuffer(0))
  const view = program.view({
    getBoundingClientRect({success}) { success(rect) }
  }, {background: '#2b2b2b'})
  assert.deepEqual(viewCalls, [[program.id, ...expected, 0, 0x2b2b2b]])
  view.close()
  program.close()
}

// Redmi Watch 6 (3.100.031) scaled full-screen rect preserves (2, 2) origin and physical 432x514 size.
checkRect({left: 2, top: 2, width: 436, height: 519}, [2, 2, 432, 514])
// Exact physical RW6 rect (with or without origin offset) stays unchanged.
checkRect({left: 2, top: 2, width: 432, height: 514}, [2, 2, 432, 514])
checkRect({left: 0, top: 0, width: 432, height: 514}, [0, 0, 432, 514])
// Band 11 full-screen rect stays unchanged.
checkRect({left: 0, top: 0, width: 212, height: 520}, [0, 0, 212, 520])

console.log('JS bridge view rect tests OK')
