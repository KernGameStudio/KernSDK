// A desktop stand-in for the watch: a clock, a page runner for packaged RPKs,
// and an engine with the argument rules, errors and message order of
// runtime/bridge/bridge.c. Programs may be real guests in tools/preview.
import assert from 'node:assert/strict'
import vm from 'node:vm'
import AdmZip from 'adm-zip'

const isBuffer=v=>Object.prototype.toString.call(v)==='[object ArrayBuffer]'
const decode=b=>new TextDecoder('utf-8',{fatal:true}).decode(new Uint8Array(b))
const own=bytes=>Uint8Array.from(bytes).buffer
export const BUSY=-11

/** Timers that run only when told to. */
export function createClock() {
  let now=0,serial=0
  const timers=new Map()
  return {
    setTimeout(fn,ms=0) {timers.set(++serial,{fn,at:now+ms});return serial},
    clearTimeout(id) {timers.delete(id)},
    get pending() {return timers.size},
    run(ms) {
      const end=now+ms
      for(;;) {
        const next=[...timers].filter(([,t])=>t.at<=end).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0]
        if(!next) break
        timers.delete(next[0])
        now=Math.max(now,next[1].at)
        next[1].fn()
      }
      now=end
    }
  }
}

/** options: guests {ref: guest}, where a guest has invoke(name, Uint8Array) and may be a
    preview host; abi: the word abi() returns. */
export function createEngine({guests={},abi=2}={}) {
  const programs=new Map(),views=new Map(),queue=[],log=[],busy={}
  let serial=0,listener=null
  const say=(...entry)=>log.push(entry)
  // busy.close=2 makes the next two close() calls report -11.
  const blocked=name=>busy[name]>0&&busy[name]--
  const push=(program,name,data)=>{if(listener) queue.push([program,name,own(data)])}
  const state=(id,value)=>{
    const v=views.get(id)
    v.state=value
    push(v.program,'',new Uint8Array(new Int32Array([id,value]).buffer))
    if(value<=0) views.delete(id)
  }
  const start=guest=>{
    const id=++serial
    programs.set(id,{guest,taken:guest.emitted?.length??0})
    return id
  }
  const ints=(args,n)=>args.length===n&&args.every(Number.isInteger)
  const api={
    abi() {return abi},
    listen(...args) {
      if(args.length!==1) return -22
      if(args[0]===undefined) {listener=null;queue.length=0;say('listen',false);return undefined}
      if(typeof args[0]!=='function') return -22
      listener=args[0]
      say('listen',true)
      return 0
    },
    loadPackage(...args) {
      if(args.length!==1||!isBuffer(args[0])) return -22
      const ref=decode(args[0])
      say('load',ref)
      assert.ok(listener,'load before listen: early messages would be lost')
      if(blocked('load')) return BUSY
      const guest=guests[ref]
      return guest===undefined?-2:typeof guest==='number'?guest:start(guest)
    },
    load(...args) {
      if(args.length!==1||!isBuffer(args[0])) return -22
      say('load',args[0].byteLength)
      return start({})
    },
    close(...args) {
      if(!ints(args,1)) return -22
      say('close',args[0])
      if(blocked('close')) return BUSY
      const p=programs.get(args[0])
      if(!p) return -13
      for(const [id,v] of views) if(v.program===args[0]) {
        if(v.shown) p.guest.close?.(v.shown)
        views.delete(id)
      }
      programs.delete(args[0])
      return 0
    },
    invoke(...args) {
      const [id,name,data]=args
      if(args.length<2||args.length>3||!Number.isInteger(id)||!isBuffer(name)) return -22
      if(data!==undefined&&!isBuffer(data)) return -22
      say('invoke',id,decode(name))
      if(blocked('invoke')) return BUSY
      const p=programs.get(id)
      if(!p) return -13
      if(!p.guest.invoke) return -95
      try {
        const out=p.guest.invoke(decode(name),new Uint8Array(data??new ArrayBuffer(0)))
        return typeof out==='number'?out:out.length?own(out):0
      } catch(error) {
        const rc=/: (-\d+)$/.exec(error.message)
        if(!rc) throw error
        return Number(rc[1])
      }
    },
    view(...args) {
      if(!ints(args,6)&&!ints(args,7)) return -22
      const [program,x,y,w,h,touch,background=0]=args
      if(w<1||h<1||touch<0||touch>3||background<0||background>0xffffff) return -22
      say('view',program,x,y,w,h,touch,background)
      if(blocked('view')) return BUSY
      if(!programs.has(program)) return -13
      const id=++serial
      views.set(id,{program,w,h,touch:touch&1,side:touch>>1,background,state:background^0x010101,on:true,shown:0,fingers:new Set()})
      return id
    },
    viewState(...args) {
      if(!ints(args,1)) return -22
      if(blocked('viewState')) return BUSY
      return views.get(args[0])?.state??-13
    },
    viewShow(...args) {
      if(!ints(args,2)||(args[1]!==0&&args[1]!==1)) return -22
      say('show',...args)
      if(blocked('viewShow')) return BUSY
      const v=views.get(args[0])
      if(!v) return -13
      if(!args[1]) assert.equal(v.fingers.size,0,'view hidden with a finger down')
      v.on=!!args[1]
      if(v.shown) programs.get(v.program).guest.pause?.(v.shown,!v.on)
      return 0
    },
    viewClose(...args) {
      if(!ints(args,1)) return -22
      say('viewClose',args[0])
      if(blocked('viewClose')) return BUSY
      const v=views.get(args[0])
      if(!v) return -13
      if(v.shown) programs.get(v.program).guest.close?.(v.shown)
      views.delete(args[0])
      return 0
    },
    touch(...args) {
      if(!ints(args,5)) return -22
      const [id,type,finger]=args,v=views.get(id)
      if(blocked('touch')) return BUSY
      if(!v) return -13
      if(type<1||type>4||finger<0||finger>1||!v.touch) return -22
      say('touch',...args)
      if(type===1) assert.ok(!v.fingers.has(finger),'finger pressed twice')
      else assert.ok(v.fingers.has(finger),'finger is not down')
      if(type===1) v.fingers.add(finger)
      if(type>2) v.fingers.delete(finger)
      return 0
    }
  }
  return {
    api,log,busy,programs,views,state,
    emit:(program,name,data)=>push(program,name,data),
    get listening() {return !!listener},
    calls:name=>log.filter(e=>e[0]===name),
    /** Delivers queued messages the way kern_bridge_deliver does. */
    pump() {
      for(const [id,p] of programs) for(const e of p.guest.emitted?.slice(p.taken)??[]) {p.taken++;push(id,e.name,e.data)}
      while(queue.length&&listener) listener(...queue.shift())
    },
    /** The two color steps of a real mount, then the guest's kern_open. Returns the colors. */
    mount(id) {
      const v=views.get(id),seen=[v.state]
      state(id,v.background^0x020202)
      seen.push(v.state)
      this.pump()
      const {guest}=programs.get(v.program)
      if(guest.open) v.shown=guest.open(v.w,v.h)
      state(id,1)
      this.pump()
      return seen
    },
    idle() {assert.deepEqual([programs.size,views.size,!!listener,queue.length],[0,0,false,0],'engine still in use')}
  }
}

/** Runs the compiled pages of an RPK. options: engine (null = Kern is not installed),
    global: publish it as O66 does, clock, stored: saved strings, storage: false. */
export function openPackage(file,{engine=null,global=false,clock=createClock(),stored=new Map(),storage=true,size=[336,480]}={}) {
  const archive=new AdmZip(file)
  const manifest=JSON.parse(archive.readAsText('manifest.json'))
  const features=new Set(manifest.features.map(f=>'@app-module/'+f.name))
  const routes=[]
  let back=0
  const modules={
    '@app-module/system.router':{back() {back++},push(to) {routes.push(to.uri)}},
    '@app-module/system.storage':storage&&{
      get({key,success}) {clock.setTimeout(()=>success(stored.get(key)??''),1)},
      set({key,value,success}) {stored.set(key,value);success?.()}
    },
    '@app-module/canopus.kern':global?null:engine?.api
  }
  const context={ArrayBuffer,console,setTimeout:clock.setTimeout,clearTimeout:clock.clearTimeout,
    $app_require$(name) {
      assert.ok(features.has(name),'undeclared feature '+name)
      if(!modules[name]) throw Error('No feature '+name)
      return modules[name]
    }}
  if(global&&engine) context.__canopusKernNative=engine.api
  vm.createContext(context)
  function run(path) {
    const source=archive.readAsText(path)
    assert.ok(source,'missing '+path)
    const launch=vm.runInContext(source.replace('export default function(','(function(')+'\n)',context)
    const js={},out={}
    launch(context,context,context,js)
    // A page fills in its exports when it is created, app.js at once.
    if(!js.entry) return js.default
    js.entry(out)
    return out.default
  }
  return {
    archive,manifest,clock,stored,routes,app:run('app.js'),
    get backs() {return back},
    /** rects: {elementId: [left,top,width,height]}; false = measuring fails. */
    page(name='index',rects={stage:[0,0,...size]}) {
      const page=run(`pages/${name}/index.js`)
      Object.assign(page,page.data,page.private)
      page.$element=id=>({getBoundingClientRect({success,fail}) {
        const r=rects[id]
        if(!r) return fail?.('no layout',200)
        success({left:r[0],top:r[1],width:r[2],height:r[3]})
      }})
      page.onInit?.()
      return page
    }
  }
}
