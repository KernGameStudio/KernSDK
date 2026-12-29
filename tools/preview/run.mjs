// node tools/preview/run.mjs guest.wasm|guest.c [--size 336x480] [--frames N] [--step ms]
//   [--script file.json] [--every N] [--font file.ttf] [--out dir]
// Repeat --size for more screens; the default is both devices.
// Script: a list of {frame,type,...}. Types: down|move|up|cancel|tap {x,y,finger},
//   accel {x,y,z}, invoke {name,text|json|base64}, pause, resume, hide|show {node}, shot {name}.
import fs from 'node:fs'
import path from 'node:path'
import {load} from './host.mjs'
import {compileC,root} from './build.mjs'

const options={size:[],frames:'135',step:'20',out:'build/preview/out'}
let file=null
for(let i=2;i<process.argv.length;i++) {
  const arg=process.argv[i]
  if(!arg.startsWith('--')) {file=arg;continue}
  const key=arg.slice(2),value=process.argv[++i]
  if(!['size','frames','step','script','every','font','out'].includes(key)||value===undefined) throw Error('Bad option '+arg)
  if(key==='size') options.size.push(value)
  else options[key]=value
}
if(!file) throw Error('Usage: node tools/preview/run.mjs guest.wasm --size 336x480 --frames N --script file.json --out dir')
if(file.endsWith('.c')) file=compileC([path.resolve(file)],path.join(root,'build/preview',path.basename(file,'.c')+'.wasm'))
const script=options.script?JSON.parse(fs.readFileSync(options.script,'utf8')):[]
const frames=Number(options.frames),step=Number(options.step),every=Number(options.every||0)
const text=data=>{try{return new TextDecoder('utf-8',{fatal:true}).decode(data)}catch{return 'base64:'+Buffer.from(data).toString('base64')}}
const payload=e=>e.base64?Buffer.from(e.base64,'base64'):Buffer.from(e.text??(e.json===undefined?'':JSON.stringify(e.json)))

fs.mkdirSync(options.out,{recursive:true})
const report={}
for(const size of options.size.length?options.size:['212x520','336x480']) {
  const [w,h]=size.split('x').map(Number)
  if(!(w>0&&h>0)) throw Error('Bad size '+size)
  const host=await load(file,{fontFile:options.font,log:line=>console.error(size,line)})
  const id=host.open(w,h),replies=[]
  const shot=name=>fs.writeFileSync(path.join(options.out,`${size}-${name}.png`),host.png(id))
  const later=[]
  for(let frame=0;frame<frames;frame++) {
    const now=[...later.filter(e=>e.frame===frame),...script.filter(e=>(e.frame||0)===frame)],shots=[]
    for(const e of now) switch(e.type) {
      case 'tap':host.touch(id,'down',e.x,e.y,e.finger);later.push({...e,type:'up',frame:frame+1});break
      case 'down':case 'move':case 'up':case 'cancel':host.touch(id,e.type,e.x,e.y,e.finger);break
      case 'accel':host.accel(id,e.x,e.y,e.z);break
      case 'invoke':replies.push({name:e.name,reply:text(host.invoke(e.name,payload(e)))});break
      case 'pause':host.pause(id);break
      case 'resume':host.pause(id,false);break
      case 'hide':host.hide(e.node);break
      case 'show':host.hide(e.node,false);break
      case 'shot':shots.push(e.name);break
      default:throw Error('Unknown script type '+e.type)
    }
    host.advance(step)
    shots.forEach(shot)
    if(every&&frame%every===0) shot(String(frame).padStart(5,'0'))
  }
  shot('final')
  const v=host.view(id)
  report[size]={submits:v.submits,errors:v.errors,closing:v.closing,replies,nodes:[...host.nodes.values()],
    emitted:host.emitted.map(e=>({at:e.at,name:e.name,data:text(e.data)})),audioCalls:host.calls.length}
  host.close(id)
}
fs.writeFileSync(path.join(options.out,'report.json'),JSON.stringify(report,null,2)+'\n')
console.log(JSON.stringify(report))
if(Object.values(report).some(r=>r.errors)) process.exitCode=1
