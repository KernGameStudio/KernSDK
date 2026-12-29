import {readRegistry,layoutRegistry,requireValue,checkField,digest,builtins} from './registry.mjs'
import {resolveScene} from './project.mjs'

export const orbitTarget={entities:32,nodes:12,velocities:32,sprites:32,atlas:[128,80],sceneBytes:4096,linear:65536,stack:8192}

// Standalone templates share the same wire format. Their first local row is
// always the instance root, even if no scene currently uses the asset.
export function compileProject(project,schema,options={}) {
  const result=compileAsset(project,schema,options)
  if(result.diagnostics.length)return result
  result.templates=[]
  for(const asset of project.prefabs){
    const scene={...project.scene,entities:[{objectId:1,prefab:asset.assetId,overrides:[]}],nextId:2}
    const template=compileAsset({...project,scene},schema,options)
    if(template.diagnostics.length)return {diagnostics:template.diagnostics.map(d=>({
      ...d,path:asset.path,assetId:asset.assetId,instanceId:undefined
    }))}
    const {binary,report}=template
    result.templates.push({assetId:asset.assetId,binary,used:report.used,pools:report.pools})
  }
  result.report.templates=result.templates.map(({binary,...t})=>({...t,bytes:binary.length}))
  return result
}

function compileAsset(project,schema,{target=orbitTarget,mode='debug',packSprites,emitMap=mode==='debug'}={}) {
  try {
    const registry=readRegistry(project.registry)
    const {rows,conflicts}=resolveScene(project,registry)
    if(conflicts.length)return {diagnostics:conflicts}
    requireValue(['debug','release'].includes(mode)&&schema.version===2,'FORMAT')
    const count=rows.length,layout=layoutRegistry(registry,target.entities)
    const used={entities:count,nodes:0,velocities:0,sprites:0}
    const fields=[],instances=[],usage=new Map()
    function capacity(pool,needed,available,location={}) {
      requireValue(needed<=available,'CAPACITY',{...location,pool,needed,available},
        pool+' needs '+needed+', available '+available)
    }
    capacity('entities',count,Math.min(65534,target.entities))
    // 资源坐标在合并预制体覆盖后确定，每个独立场景使用自己的图集。
    const atlasSize=packSprites?packSprites(rows):target.atlas
    const groupStart=32+24*count,fieldStart=groupStart+4*count
    const core=new Uint8Array(fieldStart),v=new DataView(core.buffer)
    const u16=(i,n)=>v.setUint16(i,n,true),u32=(i,n)=>v.setUint32(i,n,true)
    core.set([75,78,83,50])
    u16(4,2);u16(6,32);u32(8,registry.version);u32(12,registry.hash)
    u16(16,count);u32(20,32);u32(24,groupStart);u32(28,fieldStart)
    for(const {row,local,parent,source,group} of rows){
      const pos=32+(local-1)*24,g=groupStart+(local-1)*4
      if(!row.anonymous){u16(pos,local);used.nodes++}
      u16(pos+2,parent)
      if(group){
        const template=project.prefabs.findIndex(p=>p.assetId===source.prefab)+1
        capacity('template',template,65535)
        u16(g,group);u16(g+2,template)
        if(group===local)instances.push({instanceId:source.instanceId,template,root:group,entities:0,nodes:0,components:{}})
        const instance=instances.at(-1)
        instance.entities++
        instance.nodes++
        for(const c of row.components)instance.components[c.id]=(instance.components[c.id]??0)+1
      }
      let flags=0
      for(const [index,[name,...keys]] of builtins.entries()){
        const {flag,fields:spec}=schema.components[name]
        const data=row[name],at={...source,componentId:index+1}
        if(flag&&data===undefined)continue
        requireValue(data&&typeof data==='object'&&Object.keys(data).every(k=>keys.includes(k)),'BUILTIN',at)
        flags|=flag
        for(const [i,key] of keys.entries()){
          checkField({...spec[key],key},data[key],{...at,fieldId:i+1})
          u16(pos+spec[key].offset,data[key])
        }
      }
      u16(pos+4,flags)
      if(row.Velocity)used.velocities++
      const s=row.Sprite2D
      if(s){
        requireValue(s.sx+s.w<=atlasSize[0]&&s.sy+s.h<=atlasSize[1],'ATLAS',{...source,componentId:3})
        used.sprites++
      }
      for(const {id,version,values} of row.components){
        const c=layout.pools.find(c=>c.id===id)
        usage.set(id,(usage.get(id)??0)+1)
        capacity(c.key,usage.get(id),c.capacity,{...source,componentId:id})
        fields.push([local,version,id,0,0])
        for(const [key,value] of Object.entries(values))fields.push([local,version,id,+key,value])
      }
    }
    for(const [pool,n] of Object.entries(used))capacity(pool,n,target[pool])
    capacity('draw batch',used.sprites,32)
    capacity('fields',fields.length,65535)
    u16(18,fields.length)
    const size=fieldStart+12*fields.length
    capacity('scene',size,target.sceneBytes)
    const pools=layout.pools.map(c=>({id:c.id,key:c.key,storage:c.storage,capacity:c.capacity,
      used:usage.get(c.id)??0,bytes:c.bytes,debugBytes:mode==='debug'?c.debugBytes:0})).sort((a,b)=>b.bytes-a.bytes)
    const atlas=atlasSize[0]*atlasSize[1]*3
    const estimate={world:8*target.entities+6*target.entities+14*target.nodes+6*target.velocities+12*target.sprites+32,
      membership:4*target.entities,components:layout.words*2,stack:target.stack,pixels:atlas,
      scene:size,debug:mode==='debug'?target.sceneBytes+layout.revisions*4:0}
    const minimum=Object.values(estimate).reduce((a,b)=>a+b,0)
    capacity('linear',minimum,target.linear,{pools,estimate})
    const binary=new Uint8Array(size)
    binary.set(core)
    const out=new DataView(binary.buffer)
    for(const [i,[local,version,id,key,value]] of fields.entries()){
      const p=fieldStart+i*12
      out.setUint16(p,local,true);out.setUint16(p+2,version,true)
      out.setUint32(p+4,id,true);out.setUint16(p+8,key,true);out.setUint16(p+10,value,true)
    }
    const report={mode,used,pools,instances,estimate,minimum,linked:null,aotBytes:null,
      host:{atlasPayload:atlas,widgets:0}}
    return {binary,registry,layout,report,diagnostics:[],sceneHash:digest(binary),
      ...(emitMap?{map:rows,mapHash:digest(new TextEncoder().encode(JSON.stringify(rows)))}:{})}
  }catch(error){
    return {diagnostics:[{code:error.code??'INVALID_PROJECT',message:error.message,...error.location}]}
  }
}
