// Generate plain source so consumers do not need a proc-macro or a C build plugin.
export function generateBindings({registry,layout},debug=true) {
  const rust=['use kern::framework::{Component,Field,Registry};',
    'pub const WORDS:usize='+layout.words+';',
    'pub const REVISIONS:usize='+(debug?layout.revisions:0)+';']
  const header=['#pragma once','#include "kern_scene.h"']
  const definitions=[],table=[]
  for(const c of layout.pools) {
    const name='Nl'+c.id+'_'+c.key.replaceAll('.','_')
    const fields=c.fields.map(f=>({...f,name:'f'+f.id+'_'+f.key.replaceAll('.','_'),ct:f.type==='u16'?'uint16_t':'int16_t'}))
    definitions.push('Component{id:'+c.id+',version:'+c.version+',offset:'+c.offset+',revision:'+c.revision+
      ',capacity:'+c.capacity+',dense:'+(c.storage==='dense')+',fields:&['+fields.map(f=>
        'Field{id:'+f.id+',signed:'+(f.type==='i16')+',min:'+f.min+',max:'+f.max+',default:'+f.default+
        ',transient:'+!!f.transient+',access:'+(debug?['none','read','write'].indexOf(f.debug):0)+'}').join(',')+']}')
    rust.push('#[allow(non_camel_case_types,non_snake_case)]','pub struct '+name+'{'+fields.map(f=>'pub '+f.name+':'+f.type).join(',')+'}',
      'impl '+name+'{pub fn get(&self,id:u16)->Option<i32>{match id{'+fields.map(f=>f.id+'=>Some(self.'+f.name+' as i32),').join('')+'_=>None}}',
      'pub fn set(&mut self,id:u16,v:i32)->bool{match id{'+fields.map(f=>f.id+' if ('+f.min+'..='+f.max+').contains(&v)=>self.'+f.name+'=v as '+f.type+',').join('')+'_=>return false}true}}')
    table.push('{'+c.id+'u,'+c.version+',0,0,0,0}')
    header.push('typedef struct { '+fields.map(f=>f.ct+' '+f.name+';').join(' ')+' } '+name+';',
      'static inline int '+name+'_set('+name+' *s,unsigned id,int32_t v){switch(id){')
    for(const f of fields) {
      if(!f.transient)table.push('{'+[c.id+'u',c.version,f.id,f.min,f.max,+(f.type==='i16')].join(',')+'}')
      header.push('case '+f.id+': if(v<'+f.min+' || v>'+f.max+') return -22; s->'+f.name+'=('+f.ct+')v; return 0;')
    }
    header.push('default:return -22;}}',
      'static inline int '+name+'_read(const uint8_t *p,size_t len,unsigned row,'+name+' *out){',
      'if(!out || kern_project_validate(p,len,1024,1024)) return -22;',
      name+' s={'+fields.map(f=>f.default).join(',')+'}; int found=0;',
      'for(const uint8_t *q=p+kern_scene_long(p+28);q<p+len;q+=12){',
      'if(kern_scene_word(q)!=row || kern_scene_long(q+4)!='+c.id+'u)continue;',
      'switch(kern_scene_word(q+8)){case 0:found=1;break;')
    for(const f of fields)if(!f.transient)header.push('case '+f.id+':s.'+f.name+'=('+f.ct+')kern_scene_word(q+10);break;')
    header.push('default:return -22;}}','if(!found)return -2;','*out=s;return 0;}')
  }
  header.splice(2,0,'static inline int kern_project_validate(const uint8_t *p,size_t len,unsigned w,unsigned h){',
    'static const KernField fields[]={'+(table.join(',')||'{0}')+'};',
    'return kern_scene_validate(p,len,'+registry.version+'u,'+registry.hash+'u,fields,'+table.length+',w,h);}')
  rust.push('pub const REGISTRY:Registry=Registry{version:'+registry.version+',hash:'+registry.hash+',components:&['+definitions.join(',')+']};')
  return {rust:rust.join('\n')+'\n',header:header.join('\n')+'\n'}
}
