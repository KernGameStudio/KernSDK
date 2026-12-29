import path from 'node:path'
import fs from 'node:fs'
import {execFileSync} from 'node:child_process'

// A path inside the package: plain segments, never "." or "..". The engine
// applies the same rule before it prefixes the firmware's QuickApp root.
const SEGMENT=/^[A-Za-z0-9_.-]+$/
export function packagePath(file) {
  const parts=String(file).replace(/^\/+/,'').split('/')
  if(!parts.length||parts.some(p=>!SEGMENT.test(p)||/^\.{1,2}$/.test(p)))
    throw Error('Invalid path inside the package: '+file)
  return parts.join('/')
}

// Stage a Kern AOT inside the QuickApp source tree. The page passes the same
// path to runtime.loadPackage(); the engine reads the installed file itself,
// because some firmware (O66) only lets a QuickApp read META-INF.
export function stageAot(src, aot, file) {
  const inPackage=packagePath(file)
  const dest=path.join(src,inPackage)
  fs.mkdirSync(path.dirname(dest),{recursive:true})
  fs.copyFileSync(aot,dest)
  return inPackage
}

// The project's own certificate, sign/private.pem and sign/certificate.pem in
// the folder the command runs in, makes a release package. Without one the
// tool's debug certificate signs it, which no store takes.
export function buildRpk(cli,dir,id,version,dest) {
  const names=['private.pem','certificate.pem'],own=names.map(n=>path.resolve('sign',n))
  const release=own.every(f=>fs.existsSync(f))
  if(release) {
    fs.mkdirSync(path.join(dir,'sign'))
    names.forEach((n,i)=>fs.copyFileSync(own[i],path.join(dir,'sign',n)))
  }
  execFileSync(process.execPath,[cli,release?'release':'build'],{cwd:dir,stdio:'inherit'})
  fs.mkdirSync(path.dirname(dest),{recursive:true})
  fs.copyFileSync(path.join(dir,'dist',`${id}.${release?'release':'debug'}.${version}.rpk`),dest)
  return dest
}
