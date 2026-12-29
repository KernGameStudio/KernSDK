import {builtins,checkField,readRegistry,requireValue,validId} from './registry.mjs'

function validateAsset(asset,ids) {
  const at={assetId:asset.assetId,path:asset.path}
  requireValue(/^[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12}$/.test(asset.assetId)&&!ids.has(asset.assetId),'ASSET_ID',at)
  ids.add(asset.assetId)
  const objects=new Set()
  requireValue(Array.isArray(asset.entities)&&Number.isInteger(asset.nextId)&&asset.nextId<=0x100000000&&asset.nextId>0,'ASSET',at)
  for(const row of asset.entities){
    const id=row.objectId
    requireValue(validId(id)&&id<asset.nextId&&!objects.has(id),'OBJECT_ID',{...at,objectId:id})
    objects.add(id)
  }
}

// Iterative topological order keeps local record numbers identical to the debug map.
function ordered(asset,prefab=false) {
  const seen=new Set(),rows=[],byId=new Map(asset.entities.map(r=>[r.objectId,r]))
  let roots=0
  for(const row of asset.entities){
    const at={assetId:asset.assetId,path:asset.path,objectId:row.objectId}
    if(row.prefab!==undefined) {
      requireValue(!prefab,'NESTED_PREFAB',at,'Nested Prefab is unsupported. Unpack it first.')
      requireValue(Object.keys(row).every(k=>['objectId','prefab','overrides'].includes(k))&&
        typeof row.prefab==='string'&&row.prefab.length&&Array.isArray(row.overrides),'INSTANCE_STRUCTURE',at)
    } else {
      requireValue(Object.keys(row).every(k=>['objectId','name','parent','anonymous','components',...builtins.map(b=>b[0])].includes(k)),'UNKNOWN_MEMBER',at)
      requireValue((row.name===undefined||typeof row.name==='string')&&
        (row.anonymous===undefined||typeof row.anonymous==='boolean')&&
        (row.components===undefined||Array.isArray(row.components)),'OBJECT',at)
      requireValue(!row.anonymous||(!prefab&&row.parent===undefined&&row.name===undefined),'ANONYMOUS',at)
      if(row.parent===undefined)roots++
    }
    const stack=[],visiting=new Set()
    let p=row
    while(!seen.has(p)){
      requireValue(!visiting.has(p),'CYCLE',at)
      stack.push(p)
      visiting.add(p)
      if(p.parent===undefined)break
      p=byId.get(p.parent)
      requireValue(p&&!p.anonymous&&!p.prefab,'PARENT',at)
    }
    while(stack.length){const r=stack.pop();seen.add(r);rows.push(r)}
  }
  requireValue(!prefab||roots===1,'PREFAB_ROOT',{assetId:asset.assetId})
  return rows
}

function fieldTarget(row,registry,change,at) {
  const {componentId,fieldId}=change
  requireValue(validId(componentId)&&validId(fieldId,65535),'FIELD_ID',at)
  const spec=builtins[componentId-1]
  if(spec){
    // 第六个字段只在编辑态引用精灵资源。图集位置由编译器分配，不能单独覆盖。
    if(componentId===3 && row?.Sprite2D?.texture!==undefined) {
      requireValue(fieldId===5||fieldId===6,'READ_ONLY',at)
      return [row.Sprite2D,fieldId===6?'texture':'layer']
    }
    requireValue(row?.[spec[0]]&&spec[fieldId],'REMOVED_FIELD',at)
    return [row[spec[0]],spec[fieldId]]
  }
  const c=registry.components.find(c=>c.id===componentId)
  const f=c?.fields.find(f=>f.id===fieldId)
  const data=row?.components?.find(v=>v.id===componentId)
  requireValue(data&&f,'REMOVED_FIELD',at)
  requireValue(f.editable&&!f.transient,'READ_ONLY',at)
  checkField(f,change.value,at)
  return [data.values??={},fieldId]
}

function materialize(row,registry,location) {
  const components=[],seen=new Set()
  for(const item of row.components??[]){
    const c=registry.components.find(c=>c.id===item.id)
    const at={...location,componentId:item.id,sourceVersion:item.version}
    requireValue(c&&!seen.has(c.id),'COMPONENT',at)
    seen.add(c.id)
    requireValue(item.values===undefined||item.values&&typeof item.values==='object'&&!Array.isArray(item.values),'VALUES',at)
    requireValue(item.version===c.version,'MIGRATION_REQUIRED',{...at,fieldId:Number(Object.keys(item.values??{})[0])||undefined})
    const values={}
    for(const [k,v] of Object.entries(item.values??{})){
      const f=c.fields.find(f=>String(f.id)===k)
      const loc={...at,fieldId:Number(k)}
      requireValue(f&&!f.transient,'REMOVED_OR_TRANSIENT',loc)
      checkField(f,v,loc)
      values[k]=v
    }
    for(const f of c.fields)if(!f.transient&&!(f.id in values))values[f.id]=f.default
    components.push({id:c.id,version:c.version,values})
  }
  return {...structuredClone(row),components:components.sort((a,b)=>a.id-b.id)}
}

export function resolveScene(project,registry=readRegistry(project.registry)) {
  requireValue(project.version===2,'PROJECT_VERSION')
  requireValue(Number.isSafeInteger(project.revision)&&project.revision>=0,'REVISION')
  const {scene,prefabs}=project,ids=new Set(),templates=new Map(),rows=[],conflicts=[]
  validateAsset(scene,ids)
  for(const asset of prefabs){
    validateAsset(asset,ids)
    templates.set(asset.assetId,ordered(asset,true))
  }
  const locals=new Map()
  for(const item of ordered(scene)){
    const instanceId=item.prefab?item.objectId:undefined
    const location={assetId:scene.assetId,path:scene.path,instanceId,prefab:item.prefab}
    const source=item.prefab!==undefined?templates.get(item.prefab):[item]
    if(!source){
      conflicts.push({...location,objectId:item.objectId,code:'MISSING_PREFAB'})
      continue
    }
    const map=instanceId?new Map():locals
    const group=instanceId?rows.length+1:0
    const members=new Map()
    for(const original of source){
      const objectId=original.objectId
      const at={...location,objectId}
      const row=materialize(original,registry,at)
      const local=rows.length+1
      map.set(objectId,local)
      const defaults=[]
      for(const c of row.components){
        const raw=original.components.find(item=>item.id===c.id)
        for(const key of Object.keys(c.values))if(!Object.hasOwn(raw.values??{},key))defaults.push(c.id+'.'+key)
      }
      const entry={row,local,group,parent:map.get(row.parent)??0,source:at,
        origin:group?'prefab':'scene',defaults,overridden:[]}
      members.set(objectId,entry)
      rows.push(entry)
    }
    for(const change of item.overrides??[]){
      const {objectId,componentId,fieldId,value}=change
      const at={...location,objectId,componentId,fieldId}
      try {
        const entry=members.get(objectId)
        const [data,key]=fieldTarget(entry?.row,registry,change,at)
        const id=componentId+'.'+fieldId
        requireValue(!entry.overridden.includes(id),'DUPLICATE_OVERRIDE',at)
        data[key]=value
        entry.overridden.push(id)
      }catch(e){conflicts.push({...at,code:e.code??'OVERRIDE'})}
    }
  }
  return {rows,conflicts}
}

function allocate(asset) {
  requireValue(validId(asset.nextId),'ID_EXHAUSTED',{assetId:asset.assetId})
  return asset.nextId++
}
function remap(rows,allocateId) {
  const map=new Map(rows.map(r=>[r.objectId,allocateId()]))
  return rows.map(r=>{
    const copy={...structuredClone(r),objectId:map.get(r.objectId)}
    if(map.has(r.parent))copy.parent=map.get(r.parent)
    return copy
  })
}
function subtree(scene,root) {
  const ids=new Set([root])
  return ordered(scene).filter(r=>{
    if(ids.has(r.parent))ids.add(r.objectId)
    return ids.has(r.objectId)
  })
}
function sameField(a,b) {
  return a.objectId===b.objectId&&a.componentId===b.componentId&&a.fieldId===b.fieldId
}

// All mutations operate on a copy. Inverses restore the whole multi-asset transaction.
export function applyEdit(project,revision,op) {
  requireValue(project.revision===revision,'PROJECT_CONFLICT')
  const next=structuredClone(op.type==='restore'?op.snapshot:project)
  const {scene,prefabs}=next,registry=readRegistry(next.registry)
  const object=scene.entities.find(r=>r.objectId===(op.instanceId??op.objectId))
  const template=prefabs.find(p=>p.assetId===object?.prefab)
  const affected=new Set([scene.assetId])
  const at={assetId:scene.assetId,...op}
  if(op.type==='restore'){
    scene.nextId=Math.max(scene.nextId,project.scene.nextId)
    for(const p of [...prefabs,...project.prefabs])affected.add(p.assetId)
  }else if(op.type==='add'){
    const objectId=allocate(scene)
    scene.entities.push({objectId,name:op.name??'Node '+objectId,
      Transform2D:{x:op.x??0,y:op.y??0},...(op.sprite?{Sprite2D:structuredClone(op.sprite)}:{})})
  }else if(op.type==='create'){
    requireValue(object&&!object.parent&&!object.anonymous&&!object.prefab,'PREFAB_ROOT',at)
    const members=subtree(scene,object.objectId)
    const assetId=crypto.randomUUID()
    let nextId=1
    const entities=remap(members,()=>nextId++)
    prefabs.push({assetId,path:(object.name||'Node '+object.objectId)+'.prefab',nextId,entities})
    affected.add(assetId)
    scene.entities=scene.entities.filter(r=>!members.includes(r)||r===object)
    scene.entities[scene.entities.indexOf(object)]={objectId:object.objectId,prefab:assetId,overrides:[]}
  }else if(op.type==='copy'||op.type==='remove'){
    requireValue(object,'OBJECT',at)
    const members=subtree(scene,object.objectId)
    if(op.type==='copy')scene.entities.push(...remap(members,()=>allocate(scene)))
    else scene.entities=scene.entities.filter(r=>!members.includes(r))
  }else if(op.type==='unpack'){
    requireValue(template,'MISSING_PREFAB',at)
    const result=resolveScene(next,registry)
    requireValue(!result.conflicts.some(c=>c.instanceId===op.instanceId),'OVERRIDE',at)
    const members=result.rows.filter(r=>r.source.instanceId===op.instanceId).map(r=>r.row)
    scene.entities.splice(scene.entities.indexOf(object),1,...remap(members,()=>allocate(scene)))
  }else if(op.type==='position'){
    requireValue(object,'OBJECT',at)
    const x=applyEdit(project,revision,{...op,type:'set',componentId:1,fieldId:1,value:op.x})
    const y=applyEdit(x.project,x.project.revision,{...op,type:'set',componentId:1,fieldId:2,value:op.y})
    next.scene=y.project.scene
  }else if(op.type==='revert'||op.type==='apply'||op.type==='set'){
    requireValue(object&&Boolean(object.prefab)===Boolean(op.instanceId),'OBJECT',at)
    const override=object.overrides?.find(o=>sameField(o,op))
    if(op.type!=='set')requireValue(override,'NO_OVERRIDE',at)
    if(op.type!=='revert'){
      const change=override&&op.type==='apply'?override:op
      const target=template?template.entities.find(r=>r.objectId===op.objectId):object
      const [data,key]=fieldTarget(target,registry,change,at)
      if(template&&op.type==='set'){
        if(override)override.value=op.value
        else object.overrides.push({objectId:op.objectId,componentId:op.componentId,fieldId:op.fieldId,value:op.value})
      }else{
        data[key]=change.value
        if(template)affected.add(template.assetId)
      }
    }
    if(op.type!=='set')object.overrides.splice(object.overrides.indexOf(override),1)
  }else if(op.type==='node'){
    requireValue(object&&!object.prefab&&!object.anonymous,'UNPACK_FIRST',at)
    if(op.name!==undefined)object.name=op.name
    if(op.parent===null)delete object.parent
    else if(op.parent!==undefined)object.parent=op.parent
  }else if(op.type==='builtin'){
    requireValue(object&&!object.prefab&&[2,3].includes(op.componentId),'UNPACK_FIRST',at)
    const key=builtins[op.componentId-1][0]
    if(op.remove)delete object[key]
    else object[key]=op.componentId===2?{dx:0,dy:0}:{sx:0,sy:0,w:1,h:1,layer:0}
  }else if(op.type==='component'){
    requireValue(object&&!object.prefab,'UNPACK_FIRST',at)
    const c=registry.components.find(c=>c.id===op.componentId)
    requireValue(c,'COMPONENT',at)
    object.components??=[]
    const index=object.components.findIndex(x=>x.id===c.id)
    if(op.remove){requireValue(index>=0,'COMPONENT',at);object.components.splice(index,1)}
    else {requireValue(index<0,'COMPONENT',at);object.components.push({id:c.id,version:c.version,values:{}})}
  }else requireValue(false,'OPERATION',at)
  next.revision=revision+1
  return {project:next,affected:[...affected],inverse:{type:'restore',snapshot:project}}
}

export function migrateProject(project,definition) {
  let registry
  try{registry=readRegistry(definition,project.registry)}
  catch(error){
    if(error.code==='MIGRATION_REQUIRED'){
      for(const asset of [project.scene,...project.prefabs]){
        const row=asset.entities.find(r=>r.components?.some(c=>c.id===error.location.componentId))
        if(row){
          Object.assign(error.location,{assetId:asset.assetId,path:asset.path,objectId:row.objectId})
          break
        }
      }
    }
    throw error
  }
  const next=structuredClone(project)
  next.registry=structuredClone(definition)
  for(const asset of [next.scene,...next.prefabs])for(const row of asset.entities)for(const item of row.components??[]){
    const c=registry.components.find(x=>x.id===item.id)
    if(c?.version===item.version)continue
    const loc={assetId:asset.assetId,path:asset.path,objectId:row.objectId,componentId:item.id,sourceVersion:item.version}
    const rules=c?.migrations?.filter(m=>m.from===item.version&&m.op==='checkedCast')
    requireValue(rules?.length,'MIGRATION_REQUIRED',loc)
    item.version=c.version
    materialize({components:[item]},registry,loc)
  }
  const {conflicts}=resolveScene(next,registry)
  requireValue(!conflicts.length,'OVERRIDE',conflicts[0])
  next.revision++
  return next
}
