import assert from 'node:assert/strict'
import path from 'node:path'
import {load} from './host.mjs'
import {compileC,root} from './build.mjs'

const wasm=compileC([path.join(root,'tools/preview/selftest.c')],path.join(root,'build/preview/selftest.wasm'))
for(const [w,h] of [[212,520],[336,480]]) {
  const host=await load(wasm),id=host.open(w,h),v=host.view(id)
  const at=(x,y)=>host.pixels(id)[y*w+x]
  assert.ok(host.pixels(id).every(p=>!p))
  host.advance(600)
  const logo=host.pixels(id)
  assert.ok(logo.some(p=>p))
  host.pause(id);host.advance(5000);host.pause(id,false)
  host.advance(100)
  assert.deepEqual(host.pixels(id),logo)
  host.advance(200)
  assert.equal(v.opened,true)
  host.advance();host.advance()
  assert.equal(v.errors,0)
  assert.equal(v.submits,2)
  assert.equal(at(0,0),0x1108)
  assert.equal(at(48,h-50),0x250c)
  assert.equal(at(20,h-54),0x1108,'rounded corner')
  const green=[...host.pixels(id)].filter(p=>p===0x250c).length
  assert.ok(green>(w-40)*30&&green<(w-40)*44,'label drawn over button')
  host.touch(id,'down',w/2,h-20);host.accel(id,0,0,9807)
  host.advance()
  assert.deepEqual(host.emitted.map(e=>e.name),['tap','accel'])
  assert.deepEqual([...host.emitted[0].data],[1,0,0,0])
  assert.notEqual(at(48,h-50),0x250c,'layer opacity')
  assert.equal(new TextDecoder().decode(host.invoke('echo',new TextEncoder().encode('星'))),'星')
  assert.throws(()=>host.invoke('nope'),/-2/)
  // Hiding the parent hides the button through the node table.
  assert.deepEqual(host.nodes.get(2),{id:2,parent:1,name:'button'})
  host.hide(1)
  assert.equal(at(48,h-50),0x1108)
  host.hide(1,false)
  assert.notEqual(at(48,h-50),0x1108)
  host.pause(id);const n=v.submits;host.advance();assert.equal(v.submits,n);host.pause(id,false)
  host.advance(5);assert.equal(v.submits,n);host.advance(15);assert.equal(v.submits,n+1)
  assert.equal(host.png(id).subarray(1,4).toString(),'PNG')
  host.close(id)
}
console.log('Preview OK · all ABI 2 imports, both screens')
