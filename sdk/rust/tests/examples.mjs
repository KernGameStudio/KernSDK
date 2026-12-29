// Every example guest, compiled and driven through ABI 2 at both screen sizes.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import {fileURLToPath} from 'node:url'
import {compileGuest,memoryFlags} from '../../../tools/packaging/rust.mjs'
import {createHost,EV} from './support/host.mjs'

process.chdir(fileURLToPath(new URL('../../..',import.meta.url)))
const out='build/examples/'
fs.mkdirSync(out,{recursive:true})
const pick=(...files)=>files.find(f=>fs.existsSync(f))
const guests={
  sprites:pick('tests/guests/sprites.rs','sdk/rust/tests/fixtures/sprites.rs'),
  panel:pick('apps/demo/src/tree.rs','examples/demo/src/tree.rs'),
}
const chordSource=pick('tools/examples/chord/src/lib.rs')
if(chordSource) guests.chord=chordSource
const wasm={}
for(const [name,source] of Object.entries(guests)) {
  compileGuest(source,out+name+'.wasm')
  wasm[name]=fs.readFileSync(out+name+'.wasm')
}
for(const screen of [{width:336,height:480},{width:212,height:520},
  // A view partly off screen: content belongs in the usable area.
  {width:336,height:480,usable:{x:20,y:30,w:300,h:420}}]) {
  const {x=0,y=0,w=screen.width,h=screen.height}=screen.usable??{}

  const sprites=createHost(wasm.sprites,screen)
  assert.equal(sprites.open(),0)
  const stars=()=>sprites.shown.draws.filter(d=>d.kind==='image'&&d.clip.w===w).map(d=>d.dst.x-x)
  assert.deepEqual(stars(),[-16,w])
  sprites.frame(100)
  assert.deepEqual(stars(),[-6,w-10])
  for(let i=0;i<500;i++) sprites.frame()
  const [cx,cy]=[x+w/2,y+h-66]
  sprites.touch(EV.DOWN,cx,cy);sprites.touch(EV.UP,cx,cy);sprites.frame()
  assert.ok(sprites.closing)
  sprites.close()
  assert.equal(sprites.textures.size,0)

  const panel=createHost(wasm.panel,screen)
  assert.equal(panel.open(),0)
  assert.deepEqual(panel.tree.sort(),['ui','ui/button','ui/button/caption','ui/leave','ui/leave/leave text','ui/panel','ui/panel/badge',
    'ui/panel/badge/badge text','ui/panel/bar','ui/panel/bar/level','ui/panel/hint','ui/panel/title'])
  const id=name=>[...panel.nodes].find(([,n])=>n.name===name)[0]
  const drawn=()=>new Set(panel.shown.draws.map(d=>panel.nodes.get(d.node).name))
  // The cover it opens with is no part of the tree.
  for(let i=0;i<40;i++) panel.frame()
  assert.equal(drawn().size,11)
  const [bx,by]=[x+w/2,y+h-(h>=2*w?154:126)]
  const click=()=>{panel.touch(EV.DOWN,bx,by);panel.touch(EV.UP,bx,by);panel.frame()}
  click()
  // One switch on "panel" removed all seven nodes beneath and including it.
  assert.deepEqual([...drawn()],['button','caption','leave','leave text'])
  assert.deepEqual(panel.texts(),['显示面板','返回'])
  assert.equal(panel.nodes.size,12)
  click()
  assert.equal(drawn().size,11)
  // Dragging the panel carries its children.
  const at=name=>panel.shown.draws.find(d=>d.node===id(name)).dst
  const [before,bar]=[at('panel'),at('bar')]
  panel.touch(EV.DOWN,before.x+5,before.y+5);panel.touch(EV.MOVE,before.x+35,before.y+25)
  panel.touch(EV.UP,before.x+35,before.y+25);panel.frame()
  assert.deepEqual([at('panel').x-before.x,at('bar').x-bar.x,at('bar').y-bar.y],[30,30,20])
  // The IDE hides a node by id.
  assert.equal(panel.guest.kern_debug_set(id('badge'),1,0),0)
  panel.frame()
  assert.ok(!drawn().has('badge text')&&drawn().has('title'))
  assert.equal(panel.guest.kern_debug_set(id('badge')+65536,1,0),-13)
  panel.close()
  assert.equal(panel.nodes.size,0)
  assert.equal(panel.open(),0)
  assert.equal(panel.nodes.size,12)
}
assert.deepEqual(memoryFlags(),['-zstack-size=8192','--max-memory=65536'])
assert.deepEqual(memoryFlags({memory:512,stack:32}),['-zstack-size=32768','--max-memory=524288'])
for(const bad of [{memory:100},{memory:0},{memory:'64'},{stack:0},{stack:64}]) assert.throws(()=>memoryFlags(bad),/KiB/)
if(wasm.chord) {
  const chord=createHost(wasm.chord)
  assert.equal(chord.open(),-95)
  assert.equal(chord.invoke('chord',new Uint8Array([200,0,0,0])).rc,-22)
  assert.equal(chord.invoke('chord',new Uint8Array([60,0,0,0])).rc,-19)
  assert.equal(chord.invoke('unknown').rc,-22)
  // Far more messages than the inbox holds at once.
  for(let i=0;i<100;i++) assert.equal(chord.invoke('samples').rc,-19)
}
console.log(`Examples OK · sprites, tree${wasm.chord?', chord':''} on three view shapes`)
