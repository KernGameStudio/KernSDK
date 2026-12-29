// Runs an ABI 2 guest .wasm in Node. Pixels come from runtime/graphics/render.c,
// the same rasterizer the device uses; only glyph shapes come from the desktop.
import fs from 'node:fs'
import {createCanvas,GlobalFonts} from '@napi-rs/canvas'
import {renderer} from './build.mjs'

const EVENT={down:1,move:2,up:3,cancel:4,accel:5}
const INTERVAL=1,AWAKE=2,ACCEL=3,CLOSE=4,FINGERS=5

function fontSource(family) {
  const canvas=createCanvas(8,8),cache=new Map()
  const context=size=>{const c=canvas.getContext('2d');c.font=`${size}px ${family}`;return c}
  return {
    metrics(size) {
      if(!size||size>512) return null
      const m=context(size).measureText('Hg')
      const ascent=Math.ceil(m.fontBoundingBoxAscent),descent=Math.ceil(m.fontBoundingBoxDescent)
      return {ascent,line:ascent+descent}
    },
    glyph(size,code) {
      const key=size+':'+code
      if(cache.has(key)) return cache.get(key)
      const text=String.fromCodePoint(code),m=context(size).measureText(text)
      const left=Math.floor(-m.actualBoundingBoxLeft)-1,top=Math.ceil(m.actualBoundingBoxAscent)+1
      const w=Math.ceil(m.actualBoundingBoxRight)+1-left,h=Math.ceil(m.actualBoundingBoxDescent)+1+top
      const out={advance:Math.round(m.width),left,top,w:0,h:0,alpha:null}
      if(code>32&&w>0&&h>0) {
        const c=createCanvas(w,h).getContext('2d')
        c.font=`${size}px ${family}`
        c.fillText(text,-left,top)
        const rgba=c.getImageData(0,0,w,h).data
        out.alpha=Uint8Array.from({length:w*h},(_,i)=>rgba[i*4+3])
        out.w=w;out.h=h
      }
      cache.set(key,out)
      return out
    }
  }
}

/** options: background ('#rrggbb', the page's), font (CSS family), fontFile, log(line), audio(op,a..e), buffer(op,arg,bytes) */
export async function load(wasm,options={}) {
  const module=await WebAssembly.compile(typeof wasm==='string'?fs.readFileSync(wasm):wasm)
  if(options.fontFile) GlobalFonts.registerFromPath(options.fontFile,'KernPreview')
  const font=fontSource(options.fontFile?'KernPreview':options.font||'"MiSans","PingFang SC","Noto Sans CJK SC",sans-serif')
  const back=parseInt(String(options.background||'#000000').slice(1),16)
  const views=new Map(),queue=[],nodes=new Map(),hidden=new Set(),emitted=[],calls=[],glyphs=new Map()
  let now=1000,guest=null,serial=0,reply=null

  // ---- Rasterizer instance ----
  let r
  const mem=()=>new DataView(r.memory.buffer)
  const place=bytes=>{
    const p=r.alloc(bytes.length||1)
    if(!p) throw Error('Preview renderer is out of memory')
    new Uint8Array(r.memory.buffer).set(bytes,p)
    return p
  }
  const shown=node=>{
    for(let id=node,n=0;id&&n<=nodes.size;id=nodes.get(id)?.parent,n++) if(hidden.has(id)) return 0
    return 1
  }
  r=(await WebAssembly.instantiate(await WebAssembly.compile(fs.readFileSync(renderer())),{host:{
    metrics(size,a,l) {
      const m=font.metrics(size)
      if(!m) return -22
      mem().setInt32(a,m.ascent,true);mem().setInt32(l,m.line,true)
      return 0
    },
    glyph(size,code,out) {
      const key=size+':'+code,g=font.glyph(size,code)
      if(!glyphs.has(key)) glyphs.set(key,g.alpha?place(g.alpha):0)
      const d=mem()
      ;[g.advance,g.left,g.top].forEach((v,i)=>d.setInt16(out+i*2,v,true))
      ;[g.w,g.h,g.w].forEach((v,i)=>d.setUint16(out+6+i*2,v,true))
      d.setUint32(out+12,glyphs.get(key),true);d.setUint32(out+16,0,true)
      return 0
    },
    visible:(view,node)=>shown(node),
    bounds(view,node,x,y,w,h) {views.get(view)?.bounds.push({node,x,y,w,h})}
  }})).exports
  const scratch=r.alloc(64)

  // ---- Guest imports. Every range is checked, like the device does. ----
  const bytes=(p,n)=>{
    p>>>=0;n>>>=0
    return p+n<=guest.memory.buffer.byteLength?new Uint8Array(guest.memory.buffer,p,n):null
  }
  const string=(p,n)=>{const b=bytes(p,n);return b&&new TextDecoder().decode(b)}
  const pass=(p,n,use)=>{
    const b=bytes(p,n)
    if(!b) return -22
    const at=place(b)
    try { return use(at) } finally { r.free(at) }
  }
  const paint=(v,run)=>{
    v.bounds=[]
    const rc=run()
    if(rc>=0) {
      v.submits++
      v.dirty=Array.from({length:rc},(_,i)=>{
        const d=mem(),p=scratch+i*8
        return {x:d.getInt16(p,true),y:d.getInt16(p+2,true),w:d.getUint16(p+4,true),h:d.getUint16(p+6,true)}
      })
    }
    return rc
  }
  const kern={
    submit(view,p,n) {
      const v=views.get(view)
      if(!v?.opened) return -13
      const rc=pass(p,n,at=>paint(v,()=>r.submit(v.state,at,n,v.pixels,v.width,v.height,scratch)))
      if(rc<0) {v.errors++;options.log?.(`submit ${rc}`)}
      return Math.min(rc,0)
    },
    texture_create:(f,w,h,p,n)=>pass(p,n,at=>r.texture_create(f,w,h,at,n)),
    texture_update:(id,x,y,w,h,p,n)=>pass(p,n,at=>r.texture_update(id,x,y,w,h,at,n)),
    texture_destroy:id=>r.texture_destroy(id),
    mesh_create:(p,n,q,m)=>pass(p,n*16,at=>pass(q,m*2,to=>r.mesh_create(at,n,to,m))),
    mesh_destroy:id=>r.mesh_destroy(id),
    sync:()=>0,
    text_width:(size,p,n)=>pass(p,n,at=>r.text_width(size,at,n)),
    events(p,capacity) {
      const n=Math.min(capacity>>>0,queue.length)
      if(!bytes(p,n*20)) return -22
      const d=new DataView(guest.memory.buffer)
      queue.splice(0,n).forEach((e,i)=>{
        const q=(p>>>0)+i*20
        d.setUint32(q,e.at,true);d.setUint16(q+4,e.type,true);d.setUint16(q+6,e.view,true)
        d.setInt32(q+8,e.a,true);d.setInt32(q+12,e.b,true);d.setInt32(q+16,e.c,true)
      })
      return n
    },
    view_info(view,p) {
      const v=views.get(view)
      if(!v) return -13
      if(!bytes(p,12)) return -22
      new Uint16Array([v.width,v.height,0,0,v.width,v.height]).forEach((x,i)=>
        new DataView(guest.memory.buffer).setUint16((p>>>0)+i*2,x,true))
      return 0
    },
    view_set(view,option,value) {
      const v=views.get(view)
      if(!v) return -13
      if(option===INTERVAL) {if(value&&(value<1||value>60000)) return -22;v.interval=value}
      else if(option===AWAKE) v.awake=!!value
      else if(option===ACCEL) {if(value<0) return -22;v.accel=value}
      else if(option===CLOSE) v.closing=true
      else if(option===FINGERS) {if(value!==1&&value!==2) return -22;v.fingers=value;return value}
      else return -22
      return 0
    },
    now:()=>now|0,
    emit(np,nn,p,n) {
      const name=string(np,nn),data=bytes(p,n)
      if(!name||!data) return -22
      emitted.push({at:now,name,data:data.slice()})
      return 0
    },
    reply(p,n) {
      const b=bytes(p,n)
      if(!reply) return -13
      if(!b) return -22
      reply.data=b.slice()
      return 0
    },
    debug_node(id,parent,p,n) {
      const name=string(p,n)
      if(name===null) return -22
      if(!(id>>>=0)) {if(name) (options.log||console.log)(name);return 0}
      if(name) nodes.set(id,{id,parent:parent>>>0,name})
      else nodes.delete(id)
      return 0
    },
    audio(...a) {calls.push(['audio',...a]);return options.audio?.(...a)??0},
    buffer(op,arg,p,n) {
      const b=bytes(p,n)
      if(!b) return -22
      calls.push(['buffer',op,arg,n>>>0])
      return options.buffer?.(op,arg,b)??0
    }
  }
  const missing=WebAssembly.Module.imports(module).filter(i=>i.module!=='kern'||!kern[i.name])
  if(missing.length) throw Error('Not an ABI 2 guest. Unknown imports: '+missing.map(i=>i.module+'.'+i.name).join(', '))
  guest=(await WebAssembly.instantiate(module,{kern})).exports
  const required=['memory','kern_abi','kern_open','kern_close','kern_pause','kern_frame'].filter(n=>!guest[n])
  if(required.length) throw Error('Guest does not export '+required.join(', '))
  guest._initialize?.()
  if(guest.kern_abi()!==2) throw Error('Guest ABI is '+guest.kern_abi())

  const view=id=>{const v=views.get(id);if(!v) throw Error('No view '+id);return v}
  const host={
    emitted,calls,nodes,guest,
    get now() {return now},
    get pending() {return queue.length},
    view,
    open(width,height,{side=false}={}) {
      const id=++serial,pixels=r.alloc(width*height*2)
      const v={id,width,height,pixels,state:r.state_new(id),interval:-1,last:now,paused:false,opened:false,
        awake:true,side,accel:0,closing:false,submits:0,errors:0,dirty:[],bounds:[]}
      views.set(id,v)
      r.startup(v.state,pixels,width,height,0,scratch,back,+side)
      return id
    },
    drop(id) {const v=view(id);r.state_free(v.state);r.free(v.pixels);views.delete(id)},
    close(id) {if(view(id).opened) guest.kern_close(id);host.drop(id)},
    pause(id,paused=true) {
      const v=view(id)
      if(v.paused===paused) return
      v.paused=paused;v.last=now
      if(v.opened) guest.kern_pause(id,paused?1:0)
    },
    /** Moves the clock and runs the views that are due. Without an interval a view runs every time. */
    advance(ms=20) {
      now+=ms
      for(const v of [...views.values()]) {
        const dt=now-v.last,waiting=queue.some(e=>e.view===v.id)
        if(!v.opened) {
          if(v.paused) continue
          v.last=now
          if(r.startup(v.state,v.pixels,v.width,v.height,dt,scratch,back,+v.side)>=0) continue
          v.opened=true
          const rc=guest.kern_open(v.id,v.width,v.height)
          if(rc<0) {host.drop(v.id);throw Error('kern_open refused the view: '+rc)}
          continue
        }
        if(v.paused||!(waiting||v.interval<0||(v.interval&&dt>=v.interval))) continue
        v.last=now
        guest.kern_frame(v.id,dt)
      }
    },
    touch(id,type,x=0,y=0,finger=0) {
      if(!(EVENT[type]>=1&&EVENT[type]<=4)) throw Error('Unknown touch '+type)
      if(!view(id).opened||finger>=(view(id).fingers||1)) return
      queue.push({at:now,type:EVENT[type],view:id,a:x,b:y,c:finger})
    },
    accel(id,x,y,z) {if(view(id).accel) queue.push({at:now,type:EVENT.accel,view:id,a:x,b:y,c:z})},
    /** Returns the reply as Uint8Array, or throws with the negative result. */
    invoke(name,data=new Uint8Array()) {
      if(!guest.kern_invoke||!guest.kern_alloc) throw Error('Guest has no kern_invoke/kern_alloc')
      const put=b=>{
        const p=guest.kern_alloc(b.length)>>>0,to=p&&bytes(p,b.length)
        if(!to) throw Error('kern_alloc failed')
        to.set(b)
        return p
      }
      const n=new TextEncoder().encode(name),np=put(n),dp=put(data)
      reply={data:new Uint8Array()}
      try {
        const rc=guest.kern_invoke(np,n.length,dp,data.length)
        if(rc<0) throw Error(`invoke ${name}: ${rc}`)
        return reply.data
      } finally { reply=null }
    },
    /** Debug kernel behaviour: skip a node and everything below it. */
    hide(node,on=true) {
      if(on) hidden.add(node)
      else hidden.delete(node)
      for(const v of views.values()) if(v.opened) paint(v,()=>r.resubmit(v.state,v.pixels,v.width,v.height,scratch))
    },
    /** RGB565 copy of the view. */
    pixels(id) {const v=view(id);return new Uint16Array(r.memory.buffer.slice(v.pixels,v.pixels+v.width*v.height*2))},
    png(id) {
      const v=view(id),px=host.pixels(id),c=createCanvas(v.width,v.height),ctx=c.getContext('2d')
      const image=ctx.createImageData(v.width,v.height)
      px.forEach((p,i)=>{
        const R=p>>11,G=(p>>5)&63,B=p&31
        image.data.set([R<<3|R>>2,G<<2|G>>4,B<<3|B>>2,255],i*4)
      })
      ctx.putImageData(image,0,0)
      return c.toBuffer('image/png')
    }
  }
  return host
}
