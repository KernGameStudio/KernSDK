#!/usr/bin/env node
// kern new <folder> [--c]     a small app to start from
// kern build [app.json]       source -> WASM -> AOT -> RPK
// kern preview [app.json] ... source -> WASM -> pictures, no device needed;
//                             more options in tools/preview/run.mjs
//
// With a debug kernel on the band and the Kern 调试助手 plugin in AstroBox 2.2.7:
// kern link [address] <code>  once; finds the phone in the same Wi-Fi by itself
// kern dev [app.json]         build, bring what changed to the band, go on with
//                             every save. --once; --build "command" for an app
//                             that builds itself, --watch <folder> with it
// kern log                    what the program and the kernel say
// kern inspect [--nodes]      programs, views, frame times, nodes
// kern call <name> [data]     invoke. --program <id or package>
// kern install <app.rpk>      through AstroBox
// kern devices
// All take --json (one object a line), --at, --code and --device.
// app.json: see tools/packaging/pack.mjs. "source" is a .rs or .c file; "aot"
// is then made from it and may be left out. "memory" and "stack", in KiB, are
// what the program may use: 64 and 8 unless you say more.
import fs from 'node:fs'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import {compileGuest,memoryFlags} from './packaging/rust.mjs'
import {compileAot} from './packaging/aot.mjs'
import {compileC} from './preview/build.mjs'
import {warnF64} from './packaging/f64.mjs'
import * as debug from './debug/commands.mjs'

const here=path.dirname(fileURLToPath(import.meta.url))
const [command,...rest]=process.argv.slice(2)

function wasm(descriptor) {
  const app=JSON.parse(fs.readFileSync(descriptor))
  if(!app.source) throw Error(`"source" is missing in ${descriptor}`)
  const base=path.dirname(path.resolve(descriptor)),source=path.resolve(base,app.source)
  const out=path.join(base,'build',app.id.split('.').pop()+'.wasm')
  fs.mkdirSync(path.dirname(out),{recursive:true})
  if(source.endsWith('.rs')) compileGuest(source,out,[],app)
  else compileC([source],out,[],{limits:memoryFlags(app)})
  return {app,base,out}
}
function create(folder,c) {
  if(!folder) throw Error('Usage: kern new <folder> [--c]')
  if(fs.existsSync(folder)&&fs.readdirSync(folder).length) throw Error(folder+' is not empty')
  const name=path.basename(path.resolve(folder)),id=name.toLowerCase().replace(/[^a-z0-9_]/g,'')
  fs.mkdirSync(folder,{recursive:true})
  const source=c?'main.c':'main.rs'
  fs.copyFileSync(path.join(here,'template',source),path.join(folder,source))
  fs.writeFileSync(path.join(folder,'app.json'),JSON.stringify({
    id:'com.example.'+(/^[a-z]/.test(id)?id:'app'+id),title:name,version:'0.1.0',versionCode:1,
    source,output:`dist/${name}.rpk`
  },null,2)+'\n')
  console.log(`Created ${folder}. Next: cd ${folder}, kern preview, kern build`)
}
async function build(descriptor) {
  const {app,base,out}=wasm(descriptor),aot=out.replace(/wasm$/,'aot')
  compileAot(out,aot,'thumb')
  const {pack}=await import('./packaging/pack.mjs')
  const {source,...rest}=app,full=path.join(base,'build/app.json')
  // Paths in the generated descriptor are relative to it.
  const lift=file=>path.isAbsolute(file)?file:path.join('..',file)
  for(const key of ['output','page','icon']) if(rest[key]) rest[key]=lift(rest[key])
  for(const [name,p] of Object.entries(rest.pages||{})) if(typeof p==='string') rest.pages[name]=lift(p)
  fs.writeFileSync(full,JSON.stringify({...rest,output:rest.output||lift(`dist/${app.title}.rpk`),aot:path.basename(aot)}))
  pack(full)
}

try {
  if(debug.names.includes(command)) {
    await debug.run(command,rest,{prepare(descriptor) {
      const {out}=wasm(descriptor),aot=out.replace(/wasm$/,'aot')
      compileAot(out,aot,'thumb')
      return aot
    }})
    process.exit()
  }
  const descriptor=rest[0]&&!rest[0].startsWith('--')?rest.shift():'app.json'
  if(command==='new') create(descriptor==='app.json'?null:descriptor,rest.includes('--c'))
  else if(command==='build') await build(descriptor)
  else if(command==='preview') {
    const {base,out}=wasm(descriptor)
    warnF64(fs.readFileSync(out),path.basename(out))
    execFileSync(process.execPath,[path.join(here,'preview/run.mjs'),out,'--out',path.join(base,'build/preview'),...rest],{stdio:'inherit'})
  } else {
    console.log('kern new <folder> [--c] | kern build [app.json] | kern preview [app.json]\nkern link <配对码> | kern dev [app.json] | kern log | kern inspect [--nodes] | kern call <名字> [内容] | kern install <应用.rpk> | kern devices')
    process.exitCode=command?1:0
  }
} catch(error) {
  if(rest.includes('--json')) console.log(JSON.stringify({type:'error',message:error.message}))
  else console.error('kern: '+error.message)
  process.exit(1)
}
