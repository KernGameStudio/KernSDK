import fs from 'node:fs'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import {warnF64} from './f64.mjs'

const root=fileURLToPath(new URL('../..',import.meta.url))
const windows=process.platform==='win32'
// Architecture of AOT for the desktop runner, or null when it has none.
const hostArch=process.arch==='x64'?'x86_64':process.arch==='arm64'&&!windows?'aarch64v8':null
const fallback=path.join(root,windows?'build/win-tools/wamrc.exe':'build/kern/wamrc')

// A program that needs a symbol the engine lacks would only fail on the band.
const helpers=()=>new Set([...fs.readFileSync(path.join(root,'tools/packaging/helpers.def'),'utf8')
  .matchAll(/^HELPER\((\w+),/gm)].map(m=>m[1]))
// Names in the native symbol section: custom section 100, kind 1.
export function nativeSymbols(aot) {
  const names=[]
  for(let p=8;p+8<=aot.length;) {
    const type=aot.readUInt32LE(p),size=aot.readUInt32LE(p+4)
    let at=p+8
    if(type===100&&aot.readUInt32LE(at)===1) {
      let count=aot.readUInt32LE(at+4)
      for(at+=8;count--;) {
        const bytes=aot.readUInt16LE(at)
        names.push(aot.toString('latin1',at+2,at+2+bytes).replace(/\0$/,''))
        at=at+2+bytes+1&~1
      }
    }
    p=p+8+size+3&~3
  }
  return names
}
function checkSymbols(aot,output) {
  const known=helpers()
  // Constants such as f32#… need no engine symbol.
  const missing=nativeSymbols(aot).filter(name=>name&&!name.includes('#')&&!known.has(name))
  if(missing.length) throw Error(output+' needs symbols the engine does not provide: '+missing.join(', '))
}

export function compileAot(wasm,output,target) {
  const compiler=process.env.WAMRC || (fs.existsSync(fallback)?fallback:'wamrc')
  if(execFileSync(compiler,['--version'],{encoding:'utf8'}).trim()!=='wamrc 2.4.6')
    throw Error('Expected wamrc 2.4.6')
  const flags=['--bounds-checks=1','--stack-bounds-checks=1','--disable-simd','--disable-ref-types','--disable-llvm-jump-tables']
  // XIP alone turns every float into a call. Name only what the M33's
  // single-precision FPU lacks; runtime/platform/arm/xip.c provides those.
  if(target==='thumb') warnF64(fs.readFileSync(wasm),path.basename(wasm))
  if(target==='thumb') flags.push('--target=thumbv8m.main','--target-abi=eabi','--cpu=cortex-m33','--xip',
    '--enable-builtin-intrinsics=f64.common,f64xi32,f32xi64,f64xi64,f32_demote_f64,f64_promote_f32,'+
    'i64.div_s,i64.div_u,i64.rem_s,i64.rem_u')
  else if(target!=='host'||!hostArch) throw Error('Expected thumb, or an x64 or arm64 Unix host')
  // Host-specific codegen in wamrc 2.4.6 corrupts the last two MIDI
  // arguments on some Windows machines. Use the portable x64 baseline.
  if(target==='host' && windows) flags.push('--target=x86_64','--target-abi=msvc','--cpu=x86-64')
  // Name the arm64 baseline instead of letting wamrc pick the host CPU.
  // macOS keeps x18 for itself and may clear it at any context switch.
  if(target==='host' && hostArch==='aarch64v8') flags.push('--target=aarch64v8','--target-abi=gnu','--cpu=generic','--cpu-features=+reserve-x18')
  const tmp=fs.mkdtempSync(path.join(path.dirname(output),'aot-'))
  try {
    const file=path.join(tmp,'out.aot')
    execFileSync(compiler,[...flags,'-o',file,wasm],{stdio:['inherit',2,2]})  // stdout belongs to --json
    const buf=fs.readFileSync(file)
    if(buf.length<64 || buf.readUInt32LE(0)!==0x746f6100 || buf.readUInt32LE(4)!==5 ||
      !buf.subarray(48,64).toString().startsWith(target==='thumb'?'thumbv8m.main':hostArch))
      throw Error('Unexpected AOT format or architecture for '+output)
    if(target==='thumb') checkSymbols(buf,output)
    fs.renameSync(file,output)
  } finally {
    fs.rmSync(tmp,{recursive:true,force:true})
  }
}
export function compileDevice(wasm,output) { compileAot(wasm,output,'thumb') }
export function compilePair(wasm,base) {
  // Hosts without a desktop runner still build the device artifact.
  if (hostArch) compileAot(wasm,base+'.host.aot','host')
  compileAot(wasm,base+'.thumb.aot','thumb')
}
if(process.argv[1] && path.resolve(process.argv[1])===fileURLToPath(import.meta.url)) {
  if(process.argv.length!==4) throw Error('Usage: node aot.mjs input.wasm outputBase')
  compilePair(process.argv[2],process.argv[3])
}
