// Runs one view of an ABI 2 guest in a browser or in Node, without any file or
// DOM access of its own. `renderer` is build/preview/render.wasm, the device's
// rasterizer compiled for the desktop (see tools/preview/build.mjs), so there is
// no second renderer to keep in step. Only glyph shapes come from the canvas.
// Audio is not simulated: a guest that plays something gets -19.
//
//   const host=createHost({guest,renderer,canvas,surface,now})
// `background` is the page's color, on which the start is shown.
//   host.open(); each display frame: host.update(); host.paint()
//
// Both functions are self-contained: a build can inline them with toString().
export function createHost({guest:bytes,renderer,canvas,surface,now,
  width=canvas?.width,height=canvas?.height,family='"MiSans","PingFang SC","Microsoft YaHei",sans-serif',background='#000000',onEmit}) {
  const back=parseInt(background.slice(1),16)
  const EVENT={down:1,move:2,up:3,cancel:4,accel:5},LOST=6,CAPACITY=64
  const encoder=new TextEncoder(),decoder=new TextDecoder()
  const time=()=>Math.floor(now())>>>0
  const queue=[],nodes=new Map(),hidden=new Set(),textures=new Map(),emitted=[],glyphs=new Map(),fonts=new Map()
  let bounds=[],serial=0,lost=0,reply=null,query=null
  let view=null,interval=33,anchor=0,last=0,wake=false,paused=false,closing=false,awake=false,accel=0,fingers=1,dirty=false

  // ---- Rasterizer ----
  const instance=(wasm,imports)=>new WebAssembly.Instance(new WebAssembly.Module(wasm),imports).exports
  const draw=(w,h,size)=>{
    const c=surface(w,h).getContext('2d',{willReadFrequently:true})
    c.font=`${size}px ${family}`
    return c
  }
  const font=size=>{
    if(!fonts.has(size)) {
      const c=draw(1,1,size),m=c.measureText('Hg')
      const ascent=Math.ceil(m.fontBoundingBoxAscent)
      fonts.set(size,{c,ascent,line:ascent+Math.ceil(m.fontBoundingBoxDescent)})
    }
    return fonts.get(size)
  }
  const memory=()=>new DataView(raster.memory.buffer)
  const place=data=>{
    const p=raster.alloc(data.length||1)
    if(!p) throw Error('Preview renderer is out of memory')
    new Uint8Array(raster.memory.buffer).set(data,p)
    return p
  }
  function glyph(size,code) {
    const text=String.fromCodePoint(code),m=font(size).c.measureText(text)
    const left=Math.floor(-m.actualBoundingBoxLeft)-1,top=Math.ceil(m.actualBoundingBoxAscent)+1
    const w=Math.ceil(m.actualBoundingBoxRight)+1-left,h=Math.ceil(m.actualBoundingBoxDescent)+1+top
    const advance=Math.round(m.width)
    if(code<=32||w<=0||h<=0) return {advance,left,top,w:0,h:0,at:0}
    const c=draw(w,h,size)
    c.fillText(text,-left,top)
    const {data}=c.getImageData(0,0,w,h)
    return {advance,left,top,w,h,at:place(Uint8Array.from({length:w*h},(_,i)=>data[i*4+3]))}
  }
  const raster=instance(renderer,{host:{
    metrics(size,ascent,line) {
      if(!size||size>512) return -22
      const f=font(size),d=memory()
      d.setInt32(ascent,f.ascent,true)
      d.setInt32(line,f.line,true)
      return 0
    },
    glyph(size,code,out) {
      const key=size+':'+code
      if(!glyphs.has(key)) glyphs.set(key,glyph(size,code))
      const g=glyphs.get(key),d=memory()
      ;[g.advance,g.left,g.top,g.w,g.h,g.w].forEach((v,i)=>d.setInt16(out+2*i,v,true))
      d.setUint32(out+12,g.at,true)
      d.setUint32(out+16,0,true)
      return 0
    },
    visible(_,node) {
      for(let id=node,n=0;id&&n<=nodes.size;id=nodes.get(id)?.parent,n++) if(hidden.has(id)) return 0
      return 1
    },
    bounds(_,node,x,y,w,h) {bounds.push({node,x,y,w,h})}
  }})
  const rects=raster.alloc(64),pixels=raster.alloc(width*height*2)
  const fresh=()=>new Uint8Array(raster.memory.buffer,pixels,width*height*2).fill(0)
  function show(run) {
    bounds=[]
    const rc=run()
    if(rc>0) dirty=true
    return Math.min(rc,0)
  }

  // ---- Guest imports. Every range is checked, as on the device. ----
  const range=(p,n)=>{
    p>>>=0;n>>>=0
    return p+n<=guest.memory.buffer.byteLength?new Uint8Array(guest.memory.buffer,p,n):null
  }
  const string=(p,n)=>{const b=range(p,n);return b&&decoder.decode(b.slice())}
  const pass=(p,n,use)=>{
    const b=range(p,n)
    if(!b) return -22
    const at=place(b)
    try {return use(at)} finally {raster.free(at)}
  }
  // Compute keeps the ABI 1 imports: 12 starts a job, 13 collects it.
  function buffer(op,arg,p,n) {
    const b=range(p,n)
    if(!b||op!==12&&op!==13) return b?-19:-22
    const d=new DataView(b.buffer,b.byteOffset,b.length),u=i=>d.getUint16(i,true),s=i=>d.getInt16(i,true)
    if(op===13) {
      if(query?.ticket!==arg) return -13
      if(query.masks.byteLength!==n) return -22
      query.masks.forEach((v,i)=>d.setUint32(i*4,v,true))
      query=null
      return 0
    }
    if(!n||n%8||n>256||p%2||(arg!==0&&arg!==1)) return -22
    if(query) return -16
    const masks=new Uint32Array(n/8)
    for(let i=0;i<n;i+=8) {
      if(!u(i+4)||!u(i+6)) return -22
      for(let j=0;j<i;j+=8) {
        if(s(i)>=s(j)+u(j+4)||s(j)>=s(i)+u(i+4)||s(i+2)>=s(j+2)+u(j+6)||s(j+2)>=s(i+2)+u(i+6)) continue
        masks[i/8]|=1<<(j/8)
        masks[j/8]|=1<<(i/8)
      }
    }
    query={ticket:++serial,masks}
    return serial
  }
  // RGBA of uploaded pixels, for tools that show an atlas.
  const decode=(format,w,h,data)=>{
    const out=new Uint8ClampedArray(w*h*4),v=new DataView(data.buffer,data.byteOffset,data.byteLength)
    const argb=(i,c)=>{out[i]=c>>16;out[i+1]=c>>8;out[i+2]=c;out[i+3]=c>>>24}
    for(let n=0,i=0;n<w*h;n++,i+=4) {
      if(format===3) argb(i,v.getUint32(n*4,true))
      else if(format===5) argb(i,v.getUint32(data[1024+n]*4,true))
      else if(format===4) {out[i]=out[i+1]=out[i+2]=255;out[i+3]=data[n]}
      else {
        const c=v.getUint16(n*2,true)
        out[i]=(c>>11)*255/31;out[i+1]=(c>>5&63)*255/63;out[i+2]=(c&31)*255/31
        out[i+3]=format===2?data[w*h*2+n]:255
      }
    }
    return out
  }
  const uploaded=(p,n)=>new Uint8Array(guest.memory.buffer,p,n)
  const kern={
    submit:(id,p,n)=>!view||starting||id!==1?-13:pass(p,n,at=>
      show(()=>raster.submit(view,at,n,pixels,width,height,rects))),
    texture_create:(format,w,h,p,n)=>pass(p,n,at=>{
      const id=raster.texture_create(format,w,h,at,n)
      if(id>0) textures.set(id,{format,width:w,height:h,data:decode(format,w,h,uploaded(p,n))})
      return id
    }),
    texture_update:(id,x,y,w,h,p,n)=>pass(p,n,at=>{
      const rc=raster.texture_update(id,x,y,w,h,at,n),t=textures.get(id)
      if(!rc) {
        const part=decode(t.format,w,h,uploaded(p,n))
        for(let row=0;row<h;row++) t.data.set(part.subarray(row*w*4,(row+1)*w*4),((y+row)*t.width+x)*4)
      }
      return rc
    }),
    texture_destroy(id) {textures.delete(id);return raster.texture_destroy(id)},
    mesh_create:(p,n,q,m)=>pass(p,n*16,at=>pass(q,m*2,to=>raster.mesh_create(at,n,to,m))),
    mesh_destroy:id=>raster.mesh_destroy(id),
    sync:()=>0,
    text_width:(size,p,n)=>pass(p,n,at=>raster.text_width(size,at,n)),
    events(p,capacity) {
      if(lost&&capacity>>>0) {queue.unshift({at:time(),type:LOST,a:lost,b:0,c:0});lost=0}
      const n=Math.min(capacity>>>0,queue.length)
      if(!range(p,n*20)) return -22
      const d=new DataView(guest.memory.buffer,p>>>0,n*20)
      queue.splice(0,n).forEach((e,i)=>{
        d.setUint32(i*20,e.at,true)
        d.setUint16(i*20+4,e.type,true)
        d.setUint16(i*20+6,1,true)
        ;[e.a,e.b,e.c].forEach((v,j)=>d.setInt32(i*20+8+4*j,v,true))
      })
      return n
    },
    view_info(id,p) {
      if(id!==1) return -13
      if(!range(p,12)) return -22
      const d=new DataView(guest.memory.buffer,p>>>0,12)
      ;[width,height,0,0,width,height].forEach((v,i)=>d.setUint16(i*2,v,true))
      return 0
    },
    view_set(id,option,value) {
      if(id!==1) return -13
      if(option===1) {
        if(value<0||value>60000) return -22
        if(interval!==value) {interval=value;anchor=time()}
      } else if(option===2) awake=!!value
      else if(option===3) {if(value<0) return -22;accel=value}
      else if(option===4) closing=true
      else if(option===5) {if(value!==1&&value!==2) return -22;fingers=value;return value}
      else return -22
      return 0
    },
    now:()=>time()|0,
    emit(np,nn,p,n) {
      const name=string(np,nn),b=range(p,n)
      if(!name||!b) return -22
      const event={name,data:b.slice()}
      emitted.push(event)
      if(emitted.length>64) emitted.shift()
      onEmit?.(event)
      return 0
    },
    reply(p,n) {
      const b=range(p,n)
      if(!reply) return -13
      if(!b) return -22
      reply.data=b.slice()
      return 0
    },
    debug_node(id,parent,p,n) {
      const name=string(p,n)
      if(name===null) return -22
      if(!(id>>>=0)) {if(name) console.log(name);return 0}
      if(name) nodes.set(id,{id,parent:parent>>>0,name})
      else nodes.delete(id)
      return 0
    },
    audio:()=>-19,
    buffer,
    view(op,ticket) {
      if(op!==11) return -22
      if(query?.ticket!==ticket) return -13
      query=null
      return 0
    }
  }
  const guest=instance(bytes,{kern})
  if(guest.kern_abi?.()!==2) throw Error('Not a Kern ABI 2 guest')

  function push(type,a,b,c) {
    if(queue.length===CAPACITY) {queue.splice(Math.max(0,queue.findIndex(e=>e.type===2||e.type===5)),1);lost++}
    queue.push({at:time(),type,a,b,c})
    wake=true
  }
  const running=()=>{if(!view) throw Error('View is not open')}
  let starting=false
  function mount() {
    const rc=guest.kern_open(1,width,height)
    if(rc<0) {
      raster.state_free(view)
      view=null
      throw Error('kern_open refused the view: '+rc)
    }
    anchor=last=time()
    wake=dirty=true
  }
  function begin() {
    if(view) throw Error('View is already open')
    queue.length=lost=accel=0
    interval=33
    paused=closing=awake=starting=false
    fresh()
    view=raster.state_new(1)
  }
  return {
    // textures: id -> {format,width,height,data}, data in RGBA.
    nodes,emitted,textures,
    // Named debug functions only. Linear memory never leaves this function.
    debug:Object.fromEntries(Object.entries(guest)
      .filter(([name,value])=>name.startsWith('kern_debug_')&&typeof value==='function')
      .map(([name,value])=>[name.slice('kern_debug_'.length),value])),
    get closing() {return closing},
    get awake() {return awake},
    get interval() {return starting?20:interval},
    get starting() {return starting},
    get bounds() {return bounds},
    open() {
      begin()
      starting=dirty=true
      raster.startup(view,pixels,width,height,0,rects,back)
      last=time()
    },
    // 场景编辑器的静态检查需要立即读取对象，不启动游戏时间线。
    inspectScene() {
      if(!Object.keys(guest).some(name=>name.startsWith('kern_debug_'))) throw Error('Scene inspection requires a debug module')
      begin()
      mount()
    },
    close() {
      if(!view) return
      if(!starting) guest.kern_close(1)
      starting=false
      raster.state_free(view)
      view=query=null
    },
    pause(on=true) {
      running()
      if(paused===on) return
      paused=on
      if(!starting) guest.kern_pause(1,on?1:0)
      if(on) query=null
      anchor=last=time()
      wake=true
    },
    /** Runs one frame if the interval has passed or an event is waiting. */
    update() {
      if(!view||paused||closing) return false
      const at=time(),elapsed=(at-anchor)>>>0,due=interval>0&&elapsed>=interval
      if(starting) {
        const rc=raster.startup(view,pixels,width,height,(at-last)>>>0,rects,back)
        last=at
        if(rc<0) {starting=false;mount()}
        else if(rc>0) dirty=true
        return true
      }
      if(due) anchor=(at-elapsed%interval)>>>0
      if(!due&&!wake) return false
      wake=false
      const dt=(at-last)>>>0
      last=at
      guest.kern_frame(1,dt)
      return true
    },
    touch(type,x=0,y=0,finger=0) {
      if(!(EVENT[type]<=4)) throw Error('Unknown touch '+type)
      if(view&&!starting&&!paused&&!closing&&finger<fingers) push(EVENT[type],x|0,y|0,finger)
    },
    accelerate(x,y,z) {if(view&&accel) push(EVENT.accel,x|0,y|0,z|0)},
    /** Returns the reply, or throws with the guest's negative result. */
    invoke(name,data=new Uint8Array()) {
      if(!guest.kern_invoke||!guest.kern_alloc) throw Error('Guest takes no messages')
      const put=b=>{
        if(!b.length) return 0
        const p=guest.kern_alloc(b.length),to=p&&range(p,b.length)
        if(!to) throw Error('kern_alloc failed')
        to.set(b)
        return p
      }
      const n=encoder.encode(name),np=put(n),p=put(data)
      reply={data:new Uint8Array()}
      try {
        const rc=guest.kern_invoke(np,n.length,p,data.length)
        if(rc<0) throw Object.assign(Error('invoke '+name+': '+rc),{rc})
        return reply.data
      } finally {
        reply=null
        wake=true
      }
    },
    /** What a debug kernel does: leave out a node and all beneath it. */
    hide(node,on=true) {
      running()
      if(on) hidden.add(node)
      else hidden.delete(node)
      if(!starting) show(()=>raster.resubmit(view,pixels,width,height,rects))
    },
    /** Shows the last frame on the canvas, if it changed. */
    paint() {
      if(!dirty||!canvas) return
      dirty=false
      const c=canvas.getContext('2d'),image=c.createImageData(width,height)
      const from=new Uint16Array(raster.memory.buffer,pixels,width*height),to=image.data
      for(let i=0;i<from.length;i++) {
        const p=from[i],r=p>>11,g=p>>5&63,b=p&31
        to[4*i]=r<<3|r>>2
        to[4*i+1]=g<<2|g>>4
        to[4*i+2]=b<<3|b>>2
        to[4*i+3]=255
      }
      c.putImageData(image,0,0)
    }
  }
}

/** A whole page: one <canvas> and one <button> that reopens the view. Guest and
    renderer are base64. Values the guest saves are kept under `id`, with the
    same "save"/"restore" convention as the packaged QuickApp page. */
export function boot({guest,renderer,id}) {
  const decode=s=>Uint8Array.from(atob(s),c=>c.charCodeAt(0))
  const canvas=document.querySelector('canvas'),button=document.querySelector('button')
  const key='kern.save.'+id,values=new Map(),fingers=[]
  const lines=()=>[...values].map(([k,v])=>k+'='+v+'\n').join('')
  const keep=line=>{const at=line.indexOf('=');if(at>0) values.set(line.slice(0,at),line.slice(at+1))}
  // Storage can be missing or forbidden. The game still runs.
  try {(localStorage.getItem(key)||'').split('\n').forEach(keep)} catch {}
  const host=createHost({guest:decode(guest),renderer:decode(renderer),canvas,now:()=>performance.now(),
    surface:(width,height)=>Object.assign(document.createElement('canvas'),{width,height}),
    onEmit({name,data}) {
      if(name!=='save') return
      keep(new TextDecoder().decode(data))
      try {localStorage.setItem(key,lines())} catch {}
    }})
  if(values.size) try {host.invoke('restore',new TextEncoder().encode(lines()))} catch {}
  function frame() {
    if(host.closing) {
      host.close()
      button.hidden=false
      return
    }
    host.update()
    host.paint()
    requestAnimationFrame(frame)
  }
  function open() {
    button.hidden=true
    fingers.length=0
    host.open()
    frame()
  }
  function pointer(e) {
    if(!button.hidden) return
    let finger=fingers.indexOf(e.pointerId)
    if(e.type==='pointerdown') {
      if(finger>=0||e.button!==0) return
      finger=[...fingers,undefined].indexOf(undefined)
      fingers[finger]=e.pointerId
      canvas.setPointerCapture(e.pointerId)
    }
    if(finger<0) return
    const r=canvas.getBoundingClientRect()
    const type={pointerdown:'down',pointermove:'move',pointerup:'up'}[e.type]??'cancel'
    host.touch(type,Math.floor((e.clientX-r.left)*canvas.width/r.width),
      Math.floor((e.clientY-r.top)*canvas.height/r.height),finger)
    if(type==='up'||type==='cancel') fingers[finger]=undefined
  }
  for(const name of ['pointerdown','pointermove','pointerup','pointercancel','lostpointercapture'])
    canvas.addEventListener(name,pointer)
  addEventListener('blur',()=>{if(button.hidden) host.pause()})
  addEventListener('focus',()=>{if(button.hidden) host.pause(false)})
  button.onclick=open
  open()
}
