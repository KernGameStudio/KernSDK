import {execFileSync} from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import {fileURLToPath} from 'node:url'

const root=fileURLToPath(new URL('../..',import.meta.url))
const run=(tool,args)=>execFileSync(tool,args,{stdio:'inherit'})

// An app's own memory in KiB: `memory` is the most it can use, in steps of 64;
// `stack` comes out of it. Both are paid for from the band's heap.
export function memoryFlags({memory=64,stack=8}={}) {
  if(!Number.isInteger(memory)||memory<64||memory%64) throw Error('"memory" is in KiB, in steps of 64: '+memory)
  if(!Number.isInteger(stack)||stack<1||stack>=memory) throw Error('"stack" is in KiB and smaller than "memory": '+stack)
  return ['-zstack-size='+stack*1024,'--max-memory='+memory*1024]
}
export function compileGuest(source,wasm,guestFlags=[],limits={}) {
  const out=path.dirname(wasm)
  fs.mkdirSync(out,{recursive:true})
  const name=path.basename(wasm,'.wasm').replace(/[-.]/g,'_')
  const target='wasm32-unknown-unknown'
  const flags=['--edition=2021','--target',target,'-Copt-level=s','-Cpanic=abort','-Ctarget-feature=-reference-types,-multivalue',
    // Panic messages name their source files. The last prefix that fits counts.
    '--remap-path-prefix='+os.homedir()+'=~','--remap-path-prefix='+path.resolve(root)+'=.']
  const installed=execFileSync('rustc',['--print','target-libdir','--target',target],{encoding:'utf8'}).trim()
  const local=process.env.KERN_WASM_LIB||path.join(root,'build/canvas-guest')
  if(process.env.KERN_WASM_LIB||(!fs.existsSync(installed)&&fs.existsSync(path.join(local,'libcore.rlib'))))
    flags.push('-L',local)
  run('rustc',[...flags,'--crate-name=kern','--crate-type=rlib',path.join(root,'sdk/rust/src/lib.rs'),'-o',out+'/libkern.rlib'])
  run('rustc',[...flags,...guestFlags,'-Clto=fat','-Cstrip=debuginfo',...memoryFlags(limits).map(flag=>'-Clink-arg='+flag),
    '-Clink-arg=--compress-relocations','-Clink-arg=--export=__heap_base','-Clink-arg=--export=__data_end','-Clink-arg=--export-memory',
    '--crate-name='+name,'--crate-type=cdylib','--extern','kern='+out+'/libkern.rlib',source,'-o',wasm])
}

export {compileDevice} from './aot.mjs'
