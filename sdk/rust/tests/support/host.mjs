// Headless Kern ABI 2 host for guest tests. It checks every record a guest
// submits against kern_abi2.h, then exposes the frame as plain objects.
// Pixels are not its job: tools/preview renders with the real rasterizer.
import assert from 'node:assert/strict'

const encoder=new TextEncoder(), decoder=new TextDecoder('utf-8',{fatal:true})
export const EV={DOWN:1,MOVE:2,UP:3,CANCEL:4,ACCEL:5,LOST:6}
const pixelBytes={1:2,2:3,3:4,4:1,5:1}

export function createHost(bytes,{width=336,height=480,usable,now=()=>0}={}) {
  const state={textures:new Map(),meshes:new Map(),events:[],emitted:[],nodes:new Map(),shown:null,repaints:[],
    interval:undefined,awake:true,accel:0,closing:false,submits:0}
  const area=usable??{x:0,y:0,w:width,h:height}
  let serial=0,reply=null,guest
  const view=(p,n)=>{
    assert.ok(p+n<=guest.memory.buffer.byteLength,'pointer outside guest memory')
    return new DataView(guest.memory.buffer,p,n)
  }
  const text=(p,n)=>decoder.decode(new Uint8Array(view(p,n).buffer,p,n))
  const copy=(p,n)=>new Uint8Array(view(p,n).buffer,p,n).slice()

  function parse(ptr,len) {
    assert.equal(ptr%4,0)
    const d=view(ptr,len), out={background:0,draws:[],layers:new Map(),transforms:new Map(),scenes:0}
    const box=i=>({x:d.getInt16(i,true),y:d.getInt16(i+2,true),w:d.getUint16(i+4,true),h:d.getUint16(i+6,true)})
    const u16=i=>d.getUint16(i,true),u32=i=>d.getUint32(i,true),s32=i=>d.getInt32(i,true)
    const zero=(...at)=>at.forEach(i=>assert.equal(d.getUint8(i),0,'reserved byte '+i))
    let at=0
    while(at<len) {
      const op=u16(at),size=u16(at+2)
      assert.ok(size>=4&&size%4===0&&at+size<=len,'record size '+size)
      const head=op>=4?{layer:u16(at+4),transform:u16(at+6),clip:box(at+8),node:u32(at+16),
        color:u32(at+20),alpha:d.getUint8(at+24)}:null
      if(head) {
        zero(at+25,at+26,at+27)
        assert.ok(!head.layer||out.layers.has(head.layer),'undeclared layer')
        assert.ok(!head.transform||out.transforms.has(head.transform),'undeclared transform')
        assert.ok(head.color<=0xffffff)
        head.dst=box(at+28)
        assert.ok(head.dst.w&&head.dst.h,'empty draw')
      }
      if(op===1) {assert.equal(size,8);assert.equal(at,0);out.background=u32(at+4)}
      else if(op===2) {
        assert.equal(size,32)
        const id=u16(at+4)
        assert.ok(id&&!out.transforms.has(id))
        out.transforms.set(id,[0,1,2,3,4,5].map(i=>s32(at+8+4*i)))
      } else if(op===3) {
        assert.equal(size,24)
        const id=u16(at+4),parent=u16(at+6)
        assert.ok(id&&!out.layers.has(id)&&(!parent||out.layers.has(parent)))
        out.layers.set(id,{parent,bounds:box(at+8),alpha:d.getUint8(at+16),node:u32(at+20)})
      } else if(op===4) {assert.equal(size,40);zero(at+38,at+39);out.draws.push({kind:'fill',...head,radius:u16(at+36)})}
      else if(op===5) {
        assert.equal(size,48)
        const src=box(at+36),id=s32(at+44),t=state.textures.get(id)
        assert.ok(t,'texture '+id+' does not exist')
        assert.ok(src.x>=0&&src.y>=0&&src.w&&src.h&&src.x+src.w<=t.w&&src.y+src.h<=t.h,'source outside texture')
        out.draws.push({kind:'image',...head,src,texture:id})
      } else if(op===6) {
        const n=u16(at+38)
        assert.ok(n&&size===44+Math.ceil(n/4)*4,'text size')
        zero(at+41,at+42,at+43)
        for(let i=n;i%4;i++) zero(at+44+i)
        assert.ok(d.getUint8(at+40)<=2)
        out.draws.push({kind:'text',...head,size:u16(at+36),align:d.getUint8(at+40),text:text(ptr+at+44,n)})
      } else if(op===7) {
        assert.equal(size,72,'quad size')
        assert.ok(state.textures.has(s32(at+36)),'texture does not exist')
        out.draws.push({kind:'quad',...head,texture:s32(at+36),corners:Array.from({length:4},(_,i)=>[s32(at+40+4*i),s32(at+56+4*i)])})
      } else if(op===8) {
        const count=u16(at+40),f32=i=>d.getFloat32(i,true),width=u16(at+36),height=u16(at+38)
        assert.equal(size,88+64*count,'scene size')
        assert.ok(width&&height&&width<=1024&&height<=1024&&u16(at+42)<=7)
        assert.ok(f32(at+48)>0&&f32(at+52)>0&&f32(at+56)>0,'camera')
        assert.ok(Math.abs(Math.hypot(...[60,64,68].map(i=>f32(at+i)))-1)<.01,'light has length 1')
        assert.ok(f32(at+72)>=0&&f32(at+72)<=1)
        const meshes=Array.from({length:count},(_,i)=>{
          const q=at+88+64*i,pose=Array.from({length:12},(_,j)=>f32(q+16+4*j))
          assert.ok(state.meshes.has(s32(q)),'mesh does not exist')
          assert.ok(!s32(q+4)||state.textures.has(s32(q+4)))
          assert.ok(u32(q+8)<=0xffffff&&u32(q+12)<=1&&pose.every(Number.isFinite))
          return {mesh:s32(q),texture:s32(q+4),color:u32(q+8),twoSided:!!u32(q+12),pose}
        })
        assert.ok(++out.scenes<=4,'scenes in a frame')
        out.draws.push({kind:'scene',...head,width,height,meshes})
      } else assert.fail('unknown record '+op)
      at+=size
    }
    return out
  }
  const imports={
    submit(v,p,n) {assert.equal(v,1);state.shown=parse(p,n);state.submits++;return 0},
    texture_create(format,w,h,p,n) {
      if(!pixelBytes[format]||!w||!h||n!==w*h*pixelBytes[format]+(format===5?1024:0)) return -22
      state.textures.set(++serial,{format,w,h,data:copy(p,n)})
      return serial
    },
    texture_update(id,x,y,w,h,p,n) {
      const t=state.textures.get(id)
      const rc=!t?-13:x<0||y<0||x+w>t.w||y+h>t.h||n!==w*h*pixelBytes[t.format]+(t.format===5?1024:0)?-22:0
      if(!rc) state.repaints.push([id,x,y,w,h])
      return rc
    },
    texture_destroy(id) {return state.textures.delete(id)?0:-13},
    mesh_create(p,n,q,m) {
      if(!n||n>16384||!m||m%3) return -22
      const indices=view(q,m*2)
      view(p,n*16)
      for(let i=0;i<m;i++) if(indices.getUint16(i*2,true)>=n) return -22
      state.meshes.set(++serial,{vertices:copy(p,n*16),indices:copy(q,m*2)})
      return serial
    },
    mesh_destroy(id) {return state.meshes.delete(id)?0:-13},
    sync() {return 0},
    text_width(size,p,n) {return Math.round([...text(p,n)].reduce((w,c)=>w+(c>' '?size:size*0.55),0))},
    events(p,capacity) {
      const batch=state.events.splice(0,capacity),d=view(p,capacity*20)
      batch.forEach(([at,type,a,b,c],i)=>{
        d.setUint32(i*20,at,true);d.setUint16(i*20+4,type,true);d.setUint16(i*20+6,1,true)
        ;[a,b,c].forEach((v,j)=>d.setInt32(i*20+8+4*j,v,true))
      })
      return batch.length
    },
    view_info(v,p) {
      const d=view(p,12)
      ;[width,height,area.x,area.y,area.w,area.h].forEach((n,i)=>d.setInt16(i*2,n,true))
      return 0
    },
    view_set(v,option,value) {
      if(option===1) state.interval=value
      else if(option===2) state.awake=!!value
      else if(option===3) state.accel=value
      else if(option===4) state.closing=true
      else if(option===5) {state.fingers=value;return value}
      else return -22
      return 0
    },
    now:()=>now()|0,
    emit(np,nn,p,n) {state.emitted.push([text(np,nn),decoder.decode(copy(p,n))]);return 0},
    reply(p,n) {if(!reply) return -13;reply.data=copy(p,n);return 0},
    debug_node(id,parent,p,n) {
      if(!id) return 0
      if(!n) return state.nodes.delete(id)?0:-13
      assert.ok(!parent||state.nodes.has(parent),'parent announced after child')
      state.nodes.set(id,{parent,name:text(p,n)})
      return 0
    },
    audio:()=>-19,buffer:()=>-19,view:()=>-22
  }
  const module=new WebAssembly.Module(bytes)
  guest=new WebAssembly.Instance(module,{kern:imports}).exports
  assert.equal(guest.kern_abi(),2)
  const put=data=>{
    if(!data.length) return 0
    const p=guest.kern_alloc(data.length)
    assert.ok(p,'inbox full')
    new Uint8Array(guest.memory.buffer).set(data,p)
    return p
  }
  const api={guest,
    open:()=>guest.kern_open(1,width,height),
    close:()=>guest.kern_close(1),
    pause:on=>guest.kern_pause(1,on?1:0),
    // A real host calls frame on its interval, or only for events when it is 0.
    frame(dt=20) {
      if(state.interval===0&&!state.events.length) return false
      guest.kern_frame(1,dt)
      return true
    },
    touch(type,x,y,finger=0) {state.events.push([now(),type,x,y,finger])},
    invoke(name,data='') {
      const n=encoder.encode(name),b=typeof data==='string'?encoder.encode(data):data
      const np=put(n),p=put(b)
      reply={data:null}
      const rc=guest.kern_invoke(np,n.length,p,b.length)
      const {data:out}=reply
      reply=null
      return {rc,data:out}
    },
    // The debug kernel's view: "ui/panel/title" for every node.
    get tree() {
      const path=id=>{const n=state.nodes.get(id);return (n.parent?path(n.parent)+'/':'')+n.name}
      return [...state.nodes.keys()].map(path)
    },
    texts:()=>state.shown.draws.filter(d=>d.kind==='text').map(d=>d.text)
  }
  return Object.defineProperties(state,Object.getOwnPropertyDescriptors(api))
}
