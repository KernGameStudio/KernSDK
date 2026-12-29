// The commands of `kern` that talk to a band. --json prints one JSON object a
// line on stdout, for tools; words for people then go nowhere.
import fs from 'node:fs'
import path from 'node:path'
import {spawnSync} from 'node:child_process'
import AdmZip from 'adm-zip'
import {crc32,makePatch} from './patch.mjs'
import {address,openLink,saveLink,savedLink,search} from './link.mjs'

const clock=()=>new Date().toTimeString().slice(0,8)
const size=n=>n<1024?n+' B':n<1048576?(n/1024).toFixed(1)+' KB':(n/1048576).toFixed(1)+' MB'
const sleep=ms=>new Promise(done=>setTimeout(done,ms))

export function printer(json) {
  return {
    json,
    // `words` is null when there is nothing to tell a person.
    say(type,data,words) {
      if(json) console.log(JSON.stringify({type,...data}))
      else if(words) console.log(words)
    }
  }
}
export function options(args,flags) {
  const out={rest:[]}
  for(let i=0;i<args.length;i++) {
    const name=args[i].startsWith('--')?args[i].slice(2):null
    if(!name) out.rest.push(args[i])
    else if(!(name in flags)) throw Error('不认识的选项 '+args[i])
    else if(flags[name]) {
      if(args[i+1]===undefined) throw Error(args[i]+' 后面缺一个值')
      out[name]=args[++i]
    } else out[name]=true
  }
  return out
}
const common={json:0,at:1,code:1,device:1}

async function connect(o,events={}) {
  const saved=savedLink(),at=o.at?address(o.at):saved?.at,code=o.code||saved?.code
  if(!at||!code) throw Error('还没有配对。打开 AstroBox 里的 Kern 调试助手，按上面的配对码运行 kern link <配对码>')
  const link=await openLink({at,code},events)
  try {
    if(o.device) {
      const d=link.about.devices.find(d=>d.addr===o.device||d.name.includes(o.device))
      if(!d) throw Error('没有连着叫 '+o.device+' 的手环')
      await link.command('use',{addr:d.addr})
    }
  } catch(e) {link.close();throw e}
  return link
}
const needBand=link=>{if(!link.about.devices.length) throw Error('手机没有连着手环')}

// ---- What the packaged AOTs were, by crc: a patch needs the bytes. ----
const cache=()=>path.join(process.env.KERN_CACHE||'build','kern-aot')
const cached=crc=>path.join(cache(),crc.toString(16).padStart(8,'0')+'.aot')
function remember(aot) {
  const file=cached(crc32(aot))
  if(fs.existsSync(file)) return
  fs.mkdirSync(cache(),{recursive:true})
  fs.writeFileSync(file,aot)
}
function rememberPackage(rpk) {
  for(const e of new AdmZip(rpk).getEntries()) if(e.entryName.endsWith('.aot')) remember(e.getData())
}
export const packageOf=rpk=>JSON.parse(new AdmZip(rpk).readAsText('manifest.json'))

// Brings one program up to date. `ref` is "<package>/<path in the package>".
export async function push(band,ref,aot,{progress,wait=8000}={}) {
  const base=await band.packaged(ref)
  if(!base) throw Error('手环上没有 '+ref+'，先用 kern install 装上')
  const app=ref.slice(0,ref.indexOf('/')),file=path.posix.basename(ref)+'.kdp',crc=crc32(aot)
  const old=fs.existsSync(cached(base.crc))?fs.readFileSync(cached(base.crc)):null
  const patch=base.size===aot.length&&base.crc===crc?null:makePatch(old||base,aot)
  if(patch) await band.upload(app,file,patch,crc32(patch),progress)
  else await band.remove(app,file)
  const running=(await band.programs()).filter(p=>p.ref===ref)
  const result={ref,sent:patch?.length??0,whole:!!patch&&!old,size:aot.length,running:false}
  if(!running.length) return result
  if(running.every(p=>p.crc===crc)) return {...result,running:true}
  for(const p of running) await band.reload(p.id)
  for(const end=Date.now()+wait;Date.now()<end;) {
    await sleep(200)
    const now=(await band.programs()).filter(p=>p.ref===ref)
    if(now.some(p=>p.crc===crc)) return {...result,running:true}
  }
  return {...result,stale:true}
}

function show(out,e) {
  const words={loaded:'载入 '+e.text,closed:'关闭 '+e.text,failed:'出错 '+e.text,text:e.text}[e.kind]
  out.say('log',{kind:e.kind,time:e.time,program:e.program,text:e.text,missed:e.missed},
    `${clock()} ${e.program?'#'+e.program+' ':''}${words}${e.missed?`（前面漏了 ${e.missed} 行）`:''}`)
}
const forever=()=>new Promise(()=>{})
function notices(out) {
  return m=>{
    if(m.event==='devices') out.say('devices',{devices:m.devices},m.devices.length?'手环已连接：'+m.devices.map(d=>d.name).join('、'):'手环断开了')
  }
}

const commands={
  async link(args) {
    const o=options(args,common),out=printer(o.json),code=o.rest.at(-1)
    if(!code||o.rest.length>2) throw Error('用法：kern link [地址] <配对码>')
    const places=o.rest.length===2?[address(o.rest[0])]:await search()
    if(!places.length) throw Error('没有找到手机。手机和电脑要在同一个 Wi-Fi，插件里打开服务并选「同一 Wi-Fi」。也可以写上手机的地址：kern link 192.168.1.5 '+code)
    let link,at,failure
    for(at of places) try {link=await openLink({at,code});break} catch(e) {failure=e}
    if(!link) throw failure
    saveLink({at,code})
    link.close()
    out.say('linked',{at,devices:link.about.devices},'连上了。'+(link.about.devices.length?'手环：'+link.about.devices.map(d=>d.name).join('、'):'手机还没有连着手环'))
  },
  async devices(args) {
    const o=options(args,common),out=printer(o.json),link=await connect(o)
    link.close()
    out.say('devices',{devices:link.about.devices},link.about.devices.map(d=>`${d.name}  ${d.addr}`).join('\n')||'手机没有连着手环')
  },
  async install(args) {
    const o=options(args,common),out=printer(o.json),rpk=o.rest[0]
    if(!rpk) throw Error('用法：kern install <应用.rpk>')
    const app=packageOf(rpk)
    let finish,fail
    const done=new Promise((resolve,reject)=>{finish=resolve;fail=reject})
    done.catch(()=>{})
    const early=[]
    let task=null
    const progress=m=>{
      if(m.task!==task) return
      out.say('install',{status:m.status,progress:m.progress},null)
      if(m.status==='succeeded') finish()
      else if(m.status==='failed'||m.status==='canceled') fail(Error('安装没有成功'+(m.detail?'：'+m.detail:'')))
    }
    const link=await connect(o,{onNotice:m=>{if(m.event==='install') task===null?early.push(m):progress(m)},onClose:()=>fail(Error('和手机的连接断了'))})
    try {
      needBand(link)
      out.say('sending',{package:app.package,version:app.versionName},`正在安装 ${app.name} ${app.versionName}`)
      task=(await link.install(path.basename(rpk),fs.readFileSync(rpk))).task
      early.forEach(progress)
      await done
      rememberPackage(rpk)
      out.say('installed',{package:app.package,version:app.versionName},'装好了')
    } finally {link.close()}
  },
  async log(args) {
    const o=options(args,common),out=printer(o.json)
    let ended
    const closed=new Promise((_,reject)=>{ended=()=>reject(Error('和手机的连接断了'))})
    await connect(o,{onEvent:e=>show(out,e),onNotice:notices(out),onClose:ended})
    out.say('ready',{},'等日志，Ctrl+C 退出')
    await Promise.race([closed,forever()])
  },
  async inspect(args) {
    const o=options(args,{...common,nodes:0}),out=printer(o.json),link=await connect(o)
    try {
      needBand(link)
      const {band}=link,info=await band.info(),programs=await band.programs(),views=await band.views()
      for(const p of programs) {
        p.views=views.filter(v=>v.program===p.id)
        if(o.nodes) p.nodes=await band.nodes(p.id)
      }
      out.say('state',{heap:info.heap,gpu:!!info.gpu,programs},[`内存 ${size(info.heap)}，GPU ${info.gpu?'开':'关'}`,
        ...programs.flatMap(p=>[`#${p.id} ${p.ref||'页面自己载入的程序'}  ${size(p.size)}${p.patched?'  热重载':''}`,
          ...p.views.map(v=>`   画面 ${v.w}x${v.h}，每帧平均 ${(v.total/(v.frames||1)).toFixed(1)} 毫秒，最慢 ${v.longest} 毫秒`),
          ...(p.nodes||[]).map(n=>`   ${n.id}<${n.parent} ${n.name}  ${n.x},${n.y} ${n.w}x${n.h}${n.hidden?'  已隐藏':''}`)])
      ].join('\n')+(programs.length?'':'\n没有在运行的程序'))
    } finally {link.close()}
  },
  async call(args) {
    const o=options(args,{...common,program:1}),out=printer(o.json),[name,data='']=o.rest
    if(!name) throw Error('用法：kern call <名字> [内容] [--program 编号或包名]')
    const link=await connect(o)
    try {
      needBand(link)
      const all=await link.band.programs(),wanted=o.program
      const found=wanted?all.filter(p=>String(p.id)===wanted||p.ref.startsWith(wanted+'/')):all
      if(found.length!==1) throw Error(found.length?'有好几个程序在运行，用 --program 选一个：'+found.map(p=>'#'+p.id+' '+p.ref).join('，'):'没有在运行的程序')
      const {result,reply,size:length}=await link.band.invoke(found[0].id,name,data),text=new TextDecoder().decode(reply)
      out.say('reply',{result,size:length,text,base64:Buffer.from(reply).toString('base64')},length?text+(length>reply.length?`\n（共 ${length} 字节，只取回前 ${reply.length}）`:''):'返回 '+result)
      if(result<0) process.exitCode=1
    } finally {link.close()}
  }
}

// kern dev: builds, brings the difference over, and does so again whenever a
// source changes. `prepare(descriptor)` compiles an app with a "source".
commands.dev=async (args,{prepare})=>{
  const o=options(args,{...common,once:0,build:1,watch:1}),out=printer(o.json)
  const descriptor=path.resolve(o.rest[0]||'app.json'),base=path.dirname(descriptor)
  const app=JSON.parse(fs.readFileSync(descriptor))
  if(!app.id||!app.source&&!app.aot) throw Error('app.json 里要有 id，还要有 source 或 aot')
  const files=()=>{
    if(app.source) return {[app.aotPath||'common/'+app.id.split('.').pop()+'.aot']:prepare(descriptor)}
    const aots=typeof app.aot==='string'?{main:app.aot}:app.aot
    return Object.fromEntries(Object.values(aots).map(f=>[typeof app.aot==='string'&&app.aotPath||'common/'+path.basename(f),path.resolve(base,f)]))
  }
  const build=()=>{
    if(o.build) {
      const done=spawnSync(o.build,{shell:true,stdio:['ignore',o.json?2:1,2]})
      if(done.status) throw Error('构建失败')
    }
    return files()
  }
  // The code of the last `kern build` is what most likely is on the band.
  const seen=[app.output||`dist/${app.title}.rpk`].map(f=>path.resolve(base,f)).filter(f=>fs.existsSync(f))
  seen.forEach(rememberPackage)

  let lostLink
  const closed=new Promise((_,reject)=>{lostLink=()=>reject(Error('和手机的连接断了'))})
  closed.catch(()=>{})
  const link=await connect(o,{onEvent:e=>show(out,e),onNotice:notices(out),onClose:lostLink})
  try {
    needBand(link)
    const pushed=new Map()
    const round=async()=>{
      const began=Date.now()
      out.say('building',{},null)
      for(const [name,file] of Object.entries(build())) {
        const aot=fs.readFileSync(file),ref=app.id+'/'+name,crc=crc32(aot)
        if(pushed.get(ref)===crc) continue
        const r=await push(link.band,ref,aot,{progress:(at,all)=>out.say('progress',{ref,at,all},null)})
        pushed.set(ref,crc)
        out.say('pushed',{...r,ms:Date.now()-began},`${clock()} ${path.basename(name)} 传了 ${size(r.sent)}${r.whole?'（整份）':''}，${((Date.now()-began)/1000).toFixed(1)} 秒，`+
          (r.running?'已换上新代码':r.stale?'重新打开应用后生效':'下次打开时生效'))
      }
    }
    await round()
    if(o.once) return
    const watched=o.watch?path.resolve(o.watch):app.source?path.dirname(path.resolve(base,app.source)):o.build?base:null
    const outputs=watched?[]:Object.values(files())
    const stamp=()=>{
      let last=''
      if(watched) for(const f of fs.readdirSync(watched,{recursive:true}).sort()) {
        if(/(^|[\\/])(build|dist|target|node_modules|\.[^\\/]*)([\\/]|$)/.test(f)) continue
        const s=fs.statSync(path.join(watched,f),{throwIfNoEntry:false})
        if(s?.isFile()) last+=f+s.mtimeMs+s.size+'\n'
      } else for(const f of outputs) {const s=fs.statSync(f,{throwIfNoEntry:false});last+=s?s.mtimeMs+'/'+s.size:'-'}
      return last
    }
    out.say('watching',{path:watched||outputs},'改了就传，Ctrl+C 退出')
    let was=stamp()
    for(;;) {
      await Promise.race([sleep(300),closed])
      const now=stamp()
      if(now===was) continue
      await sleep(150)                 // an editor may still be writing
      was=stamp()
      try {await Promise.race([round(),closed])} catch(e) {
        if(/连接断了/.test(e.message)) throw e
        out.say('error',{message:e.message},'没有传成：'+e.message)
      }
    }
  } finally {link.close()}
}
export const names=Object.keys(commands)
export const run=(name,args,tools)=>commands[name](args,tools)
