// WebSocket to the Kern 调试助手 plugin in AstroBox, which passes messages on to
// the band. See the protocol in tools/debug/plugin/src/relay.rs.
import fs from 'node:fs'
import os from 'node:os'
import net from 'node:net'
import path from 'node:path'
import {createBand} from './band.mjs'

export const PORT=7340
const file=()=>process.env.KERN_LINK||path.join(os.homedir(),'.kern','link.json')
export function savedLink() {
  try {return JSON.parse(fs.readFileSync(file()))} catch(_) {return null}
}
export function saveLink(link) {
  fs.mkdirSync(path.dirname(file()),{recursive:true,mode:0o700})
  fs.writeFileSync(file(),JSON.stringify(link)+'\n',{mode:0o600})
}
export function address(text) {
  const m=/^(?:ws:\/\/)?(\[[0-9a-f:]+\]|[\w.-]+)(?::(\d+))?\/?$/i.exec(text||'')
  if(!m) throw Error('地址不对：'+text+'，例如 192.168.1.5:'+PORT)
  return m[1]+':'+(m[2]||PORT)
}

const opens=(host,ms)=>new Promise(done=>{
  const s=net.connect({host,port:PORT}),end=ok=>{s.destroy();done(ok)}
  s.setTimeout(ms,()=>end(false)).on('connect',()=>end(true)).on('error',()=>end(false))
})
// Where the plugin may be listening: on this computer, or in the same Wi-Fi.
export async function search() {
  if(await opens('127.0.0.1',500)) return ['127.0.0.1:'+PORT]
  const hosts=new Set()
  for(const list of Object.values(os.networkInterfaces())) for(const a of list)
    if(a.family==='IPv4'&&!a.internal&&/^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(a.address)) {
      const net=a.address.slice(0,a.address.lastIndexOf('.')+1)
      for(let i=1;i<255;i++) if(net+i!==a.address) hosts.add(net+i)
    }
  const found=await Promise.all([...hosts].map(async h=>await opens(h,1500)?h+':'+PORT:null))
  return found.filter(Boolean)
}

export async function openLink({at,code},{onEvent=()=>{},onNotice=()=>{},onClose=()=>{}}={}) {
  const socket=new WebSocket(`ws://${at}/?code=${encodeURIComponent(code)}`)
  socket.binaryType='arraybuffer'
  const asked=new Map()
  let serial=0,greet,refuse,open=false
  const hello=new Promise((resolve,reject)=>{greet=resolve;refuse=reject})
  const timer=setTimeout(()=>{refuse(Error('连不上 '+at));socket.close()},8000)
  const frame=(kind,data)=>{const b=new Uint8Array(data.length+1);b[0]=kind;b.set(data,1);return b}
  const send=data=>{
    if(socket.readyState!==1) throw Error('和手机的连接断了')
    socket.send(data)
  }
  const band=createBand(message=>send(frame(0,message)),{onEvent})
  socket.onmessage=({data})=>{
    if(typeof data!=='string') {const b=new Uint8Array(data);if(b[0]===0) band.receive(b.slice(1));return}
    const m=JSON.parse(data)
    if(m.event==='hello') {clearTimeout(timer);open=true;greet(m)}
    else if(m.event==='refused') band.refused(m.reason)
    else if(m.event) onNotice(m)
    else {
      const wait=asked.get(m.id)
      asked.delete(m.id)
      if(wait) m.error?wait.reject(Error(m.error)):wait.resolve(m.data)
    }
  }
  socket.onerror=()=>refuse(Error(`连不上 ${at}。看看插件里的服务开着没有，配对码和地址对不对`))
  socket.onclose=()=>{
    clearTimeout(timer)
    refuse(Error('插件拒绝了连接'))
    for(const wait of asked.values()) wait.reject(Error('和手机的连接断了'))
    asked.clear()
    if(open) onClose()
  }
  const about=await hello
  const command=(cmd,args={})=>new Promise((resolve,reject)=>{
    const id=++serial
    asked.set(id,{resolve,reject})
    try {send(JSON.stringify({id,cmd,...args}))} catch(e) {asked.delete(id);reject(e)}
  })
  return {
    about,band,command,
    async install(name,data) {
      const ready=command('install',{name,size:data.length})
      for(let at=0;at<data.length;at+=65536) send(frame(1,data.subarray(at,at+65536)))
      return ready
    },
    close() {open=false;socket.close()}
  }
}
