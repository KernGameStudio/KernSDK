import fs from 'node:fs'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'

export const root=fileURLToPath(new URL('../..',import.meta.url))
const from=(...p)=>path.join(root,...p)

// Apple's clang has no wasm backend. Homebrew's llvm and lld do.
function find(name,override,...places) {
  const all=[process.env[override],...places,name].filter(Boolean)
  for(const tool of all) {
    try {
      const out=execFileSync(tool,[name==='clang'?'--print-targets':'--version'],{encoding:'utf8',stdio:['ignore','pipe','ignore']})
      if(name!=='clang' || /wasm32/.test(out)) return tool
    } catch {}
  }
  throw Error(`No ${name} with WebAssembly support. Set ${override}`)
}
export function compileC(sources,output,flags=[],{limits=['-zstack-size=65536']}={}) {
  const clang=find('clang','PREVIEW_CLANG','/opt/homebrew/opt/llvm/bin/clang','/usr/local/opt/llvm/bin/clang')
  const lld=find('wasm-ld','PREVIEW_WASM_LD','/opt/homebrew/opt/lld/bin/wasm-ld','/usr/local/opt/lld/bin/wasm-ld')
  fs.mkdirSync(path.dirname(output),{recursive:true})
  // 1.0 means 1.0f: the band has no f64 hardware. Declared doubles stay double.
  const single=['-Xclang','-cl-single-precision-constant']
  const objects=sources.map((file,i)=>{
    const object=output+'.'+i+'.o'
    execFileSync(clang,['--target=wasm32','-std=c11','-O2','-Wall','-Wextra','-Werror','-ffreestanding','-mbulk-memory',...single,
      '-I'+from('sdk/include'),...flags,'-c',file,'-o',object],{stdio:'inherit'})
    return object
  })
  try { execFileSync(lld,['--no-entry','--gc-sections','--strip-debug','--export=__heap_base','--export=__data_end',...limits,...objects,'-o',output],{stdio:'inherit'}) }
  finally { for(const o of objects) fs.rmSync(o,{force:true}) }
  return output
}
export function renderer() {
  const prebuilt=from('prebuilt/render.wasm')
  if(!fs.existsSync(from('runtime/graphics/render.c'))) {
    if(fs.existsSync(prebuilt)) return prebuilt
    const legacy=from('build/preview/render.wasm')
    if(fs.existsSync(legacy)) return legacy
    throw Error('Missing prebuilt preview renderer: '+prebuilt)
  }
  const output=from('build/preview/render.wasm')
  const sources=['tools/preview/shim.c','runtime/graphics/render.c','runtime/gfx3d/scene.c'].map(p=>from(p))
  const inputs=[...sources,...['tools/preview/build.mjs','runtime/graphics/render.h','runtime/graphics/startup.h',
    'runtime/graphics/wordmark.h','runtime/gfx3d/scene.h','runtime/hal/hal.h','sdk/include/kern_abi2.h'].map(p=>from(p))]
  if(!fs.existsSync(output) || inputs.some(p=>fs.statSync(p).mtimeMs>fs.statSync(output).mtimeMs))
    compileC(sources,output,['-DKERN_DEBUG=1','-I'+from('runtime/hal'),'-I'+from('runtime/graphics')])
  return output
}
