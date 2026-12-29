import {digest,validId,requireValue} from './registry.mjs'
import {orbitTarget} from './compile.mjs'
import {createHost} from '../js/preview.mjs'

// Synchronous, local transport. Requests run between guest calls, including
// while paused. The editor never receives the underlying WebAssembly.Instance.
// `renderer` is the rasterizer that createHost describes.
export function openPreview({wasm,build,compiled,renderer,canvas,surface,now=()=>performance.now()}) {
  const {binary,map,registry,sceneHash}=compiled
  requireValue(map&&digest(binary)===sceneHash&&digest(wasm)===build.id&&
    digest(new TextEncoder().encode(JSON.stringify(map)))===compiled.mapHash&&
    (build.sceneHash===undefined||build.sceneHash===sceneHash&&build.mapHash===compiled.mapHash)&&
    registry.hash===build.registry,'BUILD_MISMATCH')
  const host=createHost({guest:wasm,renderer,canvas,surface,now})
  const guest=host.debug
  requireValue(guest.registry&&guest.registry()>>>0===registry.hash,'REGISTRY_MISMATCH')
  const bytes=new DataView(binary.buffer,binary.byteOffset,binary.byteLength)
  for(let i=0;i<binary.length;i+=4)requireValue(guest.stage(bytes.getInt32(i,true))===0,'CAPACITY')
  host.inspectScene()
  host.paint()
  const world=crypto.randomUUID(),subscriptions=new Map(),events=[],replies=new Map()
  const handles=map.map(r=>guest.handle(r.local-1)>>>0)
  const frame=()=>guest.stat(0)>>>0
  let session=null,writable=false,last=0,sequence=0,closed=false,changes=0,dropped=0
  const systems=['World.step','Orbit.wrap','World.draw'].map(name=>({name,calls:0,processed:0,total:0,max:0}))
  let overflow=0
  function profile(reset=false){
    const sprites=guest.stat(4),drawn=guest.stat(5)
    const result={entities:guest.stat(1),nodes:guest.stat(2),moving:guest.stat(3),sprites,drawn,
      culled:sprites-drawn,overflow,peak:guest.stat(6),spawned:guest.stat(7),destroyed:guest.stat(8),
      space:guest.stat(9),worldBytes:guest.stat(10),paused:!!guest.stat(11),dropped,
      pools:registry.components.map(({id,capacity,storage})=>{
        const n=guest.pool(id)
        return {id,capacity:storage==='dense'?orbitTarget.entities:capacity,used:n&65535,peak:n>>>16}
      }),systems:systems.map(({name,calls,processed,total,max})=>({
        name,calls,processed,totalMs:total||null,maxMs:max||null,resolutionMs:1
      }))}
    if(reset){
      for(const s of systems)s.calls=s.processed=s.total=s.max=0
      overflow=0
    }
    return result
  }
  function read(q,write=false){
    const {entity,componentId,fieldId,value,expected}=q
    if(!validId(entity)||guest.handle(entity&65535)>>>0!==entity)return {error:'STALE_HANDLE'}
    const component=registry.components.find(c=>c.id===componentId)
    const field=component?.fields.find(f=>f.id===fieldId)
    if(!field)return {error:'UNKNOWN_FIELD'}
    if(write){
      if(!writable)return {error:'VERSION'}
      if(!Number.isInteger(value)||!Number.isInteger(expected)||expected<0||expected>0xffffffff)return {error:'TYPE'}
      if(value<field.min||value>field.max)return {error:'RANGE'}
    }
    const result=guest.field(entity,componentId,fieldId,write,write?value:0,write?expected:0)
    if(result===-4n)return {...read(q),error:'CONFLICT'}
    if(result<0n)return {error:['','STALE_HANDLE','READ_ONLY','RANGE','CONFLICT','MISSING_COMPONENT'][Number(-result)]}
    if(write)changes++
    return {value:Number(BigInt.asIntN(field.type==='i16'?16:32,result&65535n)),revision:Number(result>>16n)}
  }
  function sample(){
    const time=now()
    for(const [id,sub] of subscriptions){
      if(time<sub.next)continue
      sub.next=time+sub.interval
      const value=read(sub)
      if(value.error){subscriptions.delete(id);continue}
      if(value.revision===sub.revision)continue
      sub.revision=value.revision
      if(events.length===32){events.shift();dropped++}
      events.push({id,frame:frame(),...value})
    }
  }
  function advance(step){
    const before=frame()
    if(host.closing)return false
    if(step){
      const rc=guest.step()
      if(rc!==0){if(rc===-28)overflow++;return false}
    }else{
      host.update()
      // A failed frame ends the view. The reason is only in the debug guest.
      const rc=guest.stat(15)
      if(rc!==0){
        if(rc===-28)overflow++
        throw Error('Kern frame / '+rc)
      }
    }
    if(frame()===before)return false
    for(const [i,s] of systems.entries()){
      const ms=guest.stat(12+i)>>>0
      s.calls++
      s.processed+=guest.stat(i===2?4:3)
      s.total+=ms
      s.max=Math.max(s.max,ms)
    }
    sample()
    host.paint()
    return true
  }
  function disconnect(){
    subscriptions.clear()
    events.length=0
    replies.clear()
    guest.pause(false)
    session=null
  }
  function execute(q){
    switch(q.command){
      case 'WORLD_INFO':return profile()
      case 'PROFILE':return profile(q.reset===true)
      case 'QUERY_ENTITIES':case 'LIST_NODES':{
        const snapshot=[frame(),changes,guest.stat(7),guest.stat(8)].join('-')
        const {offset=0,limit=16,componentId}=q
        if(!Number.isInteger(offset)||offset<0||!validId(limit,32))return {error:'PAGE'}
        if((offset||q.snapshot!==undefined)&&q.snapshot!==snapshot)return {error:'REFRESH'}
        if(componentId!==undefined&&!validId(componentId))return {error:'COMPONENT'}
        const items=[]
        for(let i=0;i<orbitTarget.entities;i++){
          const entity=guest.handle(i)>>>0
          if(!entity)continue
          const parent=guest.parent(i)>>>0
          if(q.command==='LIST_NODES'&&(parent===0xffffffff||(q.parent!==undefined&&q.parent!==parent)))continue
          if(componentId!==undefined&&!guest.has(entity,componentId))continue
          const source=handles[i]===entity?{...map[i].source}:null
          items.push({entity,parent:parent===0xffffffff?null:parent,source,version:snapshot})
        }
        return {items:items.slice(offset,offset+limit),total:items.length,snapshot}
      }
      case 'GET_COMPONENT':{
        if(q.fieldId!==undefined)return read(q)
        const c=registry.components.find(c=>c.id===q.componentId)
        if(!c)return {error:'COMPONENT'}
        const fields=[]
        for(const f of c.fields)if(f.debug!=='none'){
          const item=read({...q,fieldId:f.id})
          if(item.error)return item
          fields.push({fieldId:f.id,...item})
        }
        return {fields}
      }
      case 'SET_PROPERTY':{
        const result=read(q,true)
        if(!result.error)sample()
        return result
      }
      case 'SUBSCRIBE':{
        if(subscriptions.size>=8)return {error:'QUEUE_FULL'}
        const item=read(q)
        if(item.error)return item
        const interval=q.interval??100
        if(!Number.isFinite(interval)||interval<40)return {error:'FREQUENCY'}
        subscriptions.set(q.seq,{...q,interval,next:now()+interval,revision:item.revision})
        return {id:q.seq,...item}
      }
      case 'UNSUBSCRIBE':
        subscriptions.delete(q.id)
        for(let i=events.length-1;i>=0;i--)if(events[i].id===q.id)events.splice(i,1)
        return {}
      case 'POLL':sample();return {events:events.splice(0)}
      case 'PAUSE':guest.pause(true);return {}
      case 'STEP':return advance(true)?{}:{error:'NOT_PAUSED'}
      case 'RESUME':guest.pause(false);return {}
      default:return {error:'UNSUPPORTED'}
    }
  }
  function request(q){
    if(closed)return {error:'CLOSED'}
    if(q.command==='HELLO'){
      disconnect()
      last=sequence=0
      session=crypto.randomUUID()
      writable=q.version===1&&q.build===build.id&&q.registry===registry.hash
      return {version:1,build:build.id,registry:registry.hash,session,world,frame:frame(),
        capabilities:{write:writable,subscribe:true,step:true},capacity:orbitTarget}
    }
    if(!session||q.session!==session)return {error:'STALE_SESSION'}
    if(q.world!==world)return {error:'STALE_WORLD'}
    if(!validId(q.seq))return {error:'SEQUENCE'}
    if(replies.has(q.seq)){
      const previous=replies.get(q.seq)
      return previous.command===q.command?structuredClone(previous.result):{error:'SEQUENCE'}
    }
    if(q.seq<=last)return {error:'SEQUENCE'}
    last=q.seq
    sequence=Math.max(sequence,last)
    const result={...execute(q),seq:q.seq,frame:frame(),session,world}
    replies.set(q.seq,{command:q.command,result:structuredClone(result)})
    if(replies.size>32)replies.delete(replies.keys().next().value)
    return result
  }
  function send(command,args={}){return request({...args,command,seq:++sequence,session,world})}
  const hello=request({command:'HELLO',version:1,registry:registry.hash,build:build.id})
  return {hello,textures:host.textures,request,send,disconnect,update:()=>!closed&&advance(false),
    // The guest sees it in its next frame. type: down, move, up or cancel.
    pointer(type,x,y){if(!closed)host.touch(type,x,y)},
    close(){if(!closed){disconnect();host.close();closed=true}}}
}
export function debugRequest(preview,request){return preview.request(request)}
