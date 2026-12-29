// Stable wire IDs. Built-in names and field order are part of the v2 contract.
export const builtins=[
  ['Transform2D','x','y'], ['Velocity','dx','dy'], ['Sprite2D','sx','sy','w','h','layer']
]
export function requireValue(ok,code,location={},message=code) {
  if(!ok) throw Object.assign(new Error(message),{code,location})
}
export function validId(id,max=0xffffffff) {
  return Number.isInteger(id)&&id>0&&id<=max
}
export function checkField(f,value,location) {
  requireValue(Number.isInteger(value)&&value>=f.min&&value<=f.max,'RANGE',location,
    f.key+' must be an integer in '+f.min+'..'+f.max)
}
export function digest(bytes) {
  let n=2166136261
  for(const b of bytes)n=Math.imul(n^b,16777619)
  return n>>>0
}
export function readRegistry(input,previous) {
  const {version,components,retired=[]}=structuredClone(input)
  requireValue(validId(version)&&Array.isArray(components)&&Array.isArray(retired),'REGISTRY')
  function unique(items,reserved,max,loc) {
    const ids=new Set(),keys=new Set()
    for(const id of [...reserved,...items.map(x=>x.id)]){
      requireValue(validId(id,max)&&!ids.has(id),'DUPLICATE_OR_INVALID_ID',loc,'Invalid or reused ID '+id)
      ids.add(id)
    }
    for(const {key} of items) {
      requireValue(typeof key==='string'&&/^[a-zA-Z_]\w*(\.\w+)*$/.test(key)&&!keys.has(key),'KEY',loc)
      keys.add(key)
    }
    items.sort((a,b)=>a.id-b.id)
  }
  unique(components,[1,2,3,...retired],0xffffffff,{})
  for(const c of components) {
    const loc={componentId:c.id}
    requireValue(validId(c.version,65535)&&['dense','sparse'].includes(c.storage)&&
      (c.storage==='dense'||validId(c.capacity,65534))&&Array.isArray(c.fields)&&c.fields.length&&
      Array.isArray(c.retired??[]),'COMPONENT',loc)
    unique(c.fields,c.retired??[],65535,loc)
    for(const f of c.fields) {
      const at={...loc,fieldId:f.id}
      requireValue(['u16','i16'].includes(f.type)&&['read','write','none'].includes(f.debug)&&
        typeof f.editable==='boolean'&&typeof (f.transient??false)==='boolean'&&!(f.transient&&f.editable),'FIELD',at)
      const [lo,hi]=f.type==='u16'?[0,65535]:[-32768,32767]
      f.min??=lo
      f.max??=hi
      requireValue(Number.isInteger(f.min)&&Number.isInteger(f.max)&&f.min>=lo&&f.max<=hi,'BOUNDS',at)
      checkField(f,f.default,at)
    }
  }
  if(previous) {
    requireValue(version>=previous.version&&previous.retired?.every(id=>retired.includes(id))!==false,'VERSION')
    for(const old of previous.components) {
      const c=components.find(x=>x.id===old.id),loc={componentId:old.id,sourceVersion:old.version}
      if(!c){requireValue(retired.includes(old.id),'NOT_RETIRED',loc);continue}
      requireValue(c.version>=old.version&&old.retired?.every(id=>c.retired?.includes(id))!==false,'VERSION',loc)
      for(const f of old.fields){
        const next=c.fields.find(x=>x.id===f.id)
        const at={...loc,fieldId:f.id}
        if(!next) requireValue(c.retired?.includes(f.id),'NOT_RETIRED',at)
        else if(next.type!==f.type) requireValue(c.version>old.version&&
          c.migrations?.some(m=>m.from===old.version&&m.fieldId===f.id&&m.op==='checkedCast'),'MIGRATION_REQUIRED',at)
      }
    }
  }
  const normalized={version,components,retired:retired.sort((a,b)=>a-b)}
  // Property order in the input JSON must not affect the guest contract.
  const canonical=JSON.stringify(normalized,(_,v)=>v&&typeof v==='object'&&!Array.isArray(v)?
    Object.fromEntries(Object.keys(v).sort().map(k=>[k,v[k]])):v)
  return {...normalized,hash:digest(new TextEncoder().encode(canonical))}
}

export function layoutRegistry(registry,entities) {
  let words=0,revisions=0
  const pools=registry.components.map(c=>{
    const capacity=c.storage==='dense'?entities:c.capacity
    const offset=words,revision=revisions
    // length, high water, slot index (dense uses a presence word), sparse owners, values
    words+=2+entities+(c.storage==='dense'?0:capacity)+capacity*c.fields.length
    revisions+=capacity*c.fields.length
    return {...c,capacity,offset,revision,bytes:(words-offset)*2,debugBytes:(revisions-revision)*4}
  })
  return {words,revisions,pools}
}
