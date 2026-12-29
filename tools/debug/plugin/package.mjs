import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import assert from 'node:assert/strict'
import AdmZip from 'adm-zip'
import {createCanvas,loadImage} from '@napi-rs/canvas'

process.chdir(fileURLToPath(new URL('.',import.meta.url)))
const meta=JSON.parse(fs.readFileSync('manifest.json'))
assert.equal(meta.api_level,4)
// Panic messages name their source files: no user name in them. The last prefix that fits counts.
const remap=[[os.homedir(),'~'],[process.cwd(),'.']].map(([from,to])=>'--remap-path-prefix='+from+'='+to)
execFileSync('cargo',['build','--locked','--release','--target','wasm32-wasip2'],
  {stdio:'inherit',env:{...process.env,CARGO_ENCODED_RUSTFLAGS:remap.join('\x1f')}})
const wasm=fs.readFileSync(path.resolve(process.env.CARGO_TARGET_DIR||'target','wasm32-wasip2/release',meta.entry))
assert.equal(wasm.subarray(0,8).toString('hex'),'0061736d0d000100')
for(const name of ['astrobox:psys-plugin-v4/event','astrobox:psys-host-v4/canopusconnect','astrobox:psys-host-v4/socket','astrobox:psys-plugin-v4/canopusconnect'])
  assert.ok(wasm.includes(name),name)
assert.ok(!wasm.includes(os.homedir()),'Host paths in the plugin')
const zip=new AdmZip()
zip.addFile(meta.entry,wasm)
const iconSvg=fs.existsSync('../../../assets/kern-circle.svg')?'../../../assets/kern-circle.svg':'../../../brand/kern-circle.svg'
const side=256,canvas=createCanvas(side,side),mark=await loadImage(fs.readFileSync(iconSvg))
canvas.getContext('2d').drawImage(mark,0,0,side,side)
zip.addFile(meta.icon,canvas.toBuffer('image/png'))
for(const file of ['manifest.json',...meta.additional_files])zip.addFile(file,fs.readFileSync(file==='WIT-LICENSE.txt'?'wit/LICENSE':file))
const out=path.resolve('../../../dist/Kern-Debug-Assistant.abp')
fs.mkdirSync(path.dirname(out),{recursive:true})
zip.writeZip(out)
const check=new AdmZip(out)
for(const entry of zip.getEntries())assert.deepEqual(check.readFile(entry.entryName),entry.getData())
console.log('AstroBox V4 · 已验证组件及归档 · '+out)
