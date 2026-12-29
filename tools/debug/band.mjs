// The tool's side of a debug kernel: runtime/debug/debug.h for questions and
// events, runtime/sync/inbox.h for files. What carries the bytes is the caller's
// affair: send(Uint8Array) puts one message on its way, receive(Uint8Array)
// takes one that came. Messages may get lost or overtake each other.
const KDB=0x3142444b,EVENT=0x100
export const OP={INFO:1,VIEWS:2,NODES:3,HIDE:4,ISOLATE:5,SET:6,GPU:7,RESET:8,AUDIO:9,GPU_TEST:10,
  PROGRAMS:11,PACKAGED:12,RELOAD:13,INVOKE:14}
const HELLO=1,OPEN=2,BEGIN=3,WRITE=4,END=5,REMOVE=7,INBOX_OFFSET=3
const KINDS=['text','loaded','closed','failed']
const s16=v=>v<<16>>16
const bytesOf=v=>typeof v==='string'?new TextEncoder().encode(v):new Uint8Array(v.buffer??v,v.byteOffset??0,v.byteLength)
const textOf=b=>new TextDecoder().decode(b)

export class BandError extends Error {
  constructor(message,code) {super(message);this.code=code}
}
const lost=why=>new BandError('手环没有回应'+(why?'：'+why:'。确认装的是调试内核，并且手机连着手环'),'LOST')
const refusals={1:'手环没有接受这个文件',2:'手环上没有这个应用，先用 kern install 装上',4:'传输出错，请重试',5:'手环空间不足',7:'手环写入失败',8:'应用正在使用这个文件'}

export function createBand(send,{timeout=2500,patience=12000,tries=3,onEvent=()=>{}}={}) {
  let serial=Math.random()*0x7fffffff>>>0,chain=Promise.resolve(),lastEvent=0
  let why=''
  const waiting=new Map()
  const once=(message,key,wait)=>new Promise((resolve,reject)=>{
    const end=()=>{clearTimeout(timer);waiting.delete(key)}
    const timer=setTimeout(()=>{end();reject(lost(why))},wait)
    waiting.set(key,data=>{end();data?resolve(data):reject(lost(why))})
    Promise.resolve().then(()=>send(message)).catch(e=>{end();reject(e)})
  })
  // One thing at a time: the link is slow, and files need their order.
  const queued=run=>{
    const result=chain.then(run)
    chain=result.catch(()=>{})
    return result
  }
  async function ask(op,args,tail,left=tries) {
    for(;;) try {
      const token=serial=serial+1>>>0,head=Uint32Array.from([KDB,token,op,...args])
      const message=new Uint8Array(head.byteLength+Math.ceil(tail.length/4)*4)
      message.set(new Uint8Array(head.buffer))
      message.set(tail,head.byteLength)
      const reply=await once(message,'k'+token,timeout),words=new Uint32Array(reply.slice().buffer)
      return {result:words[3]|0,body:words.subarray(4),bytes:reply.subarray(16)}
    } catch(e) {
      if(e.code!=='LOST'||--left<1) throw e
    }
  }
  const request=(op,...args)=>queued(()=>ask(op,args,new Uint8Array(0)))

  // ---- Files ----
  async function file(op,body,{quiet=false,wait=patience}={}) {
    const token=serial=serial+1>>>0,message=new Uint8Array(8+body.length)
    message.set([0x4b,1,op,quiet?1:0])
    new DataView(message.buffer).setUint32(4,token,true)
    message.set(body,8)
    if(quiet) {await send(message);return null}
    const reply=await once(message,'f'+token,wait),view=new DataView(reply.buffer,reply.byteOffset)
    const status=view.getUint16(8,true)
    if(status) throw new BandError(refusals[status]||'手环没有接受（'+status+'）',status)
    return reply.subarray(10)
  }
  // For what may be done twice without harm.
  async function sure(op,body,how) {
    for(let left=tries;;) try {return await file(op,body,how)} catch(e) {if(e.code!=='LOST'||--left<1) throw e}
  }
  const u32=(...v)=>new Uint8Array(Uint32Array.from(v).buffer)
  const join=(...parts)=>{
    const out=new Uint8Array(parts.reduce((n,p)=>n+p.length,0))
    let at=0
    for(const p of parts) {out.set(p,at);at+=p.length}
    return out
  }
  const number=b=>new DataView(b.buffer,b.byteOffset).getUint32(0,true)
  async function open(name) {
    const hello=new DataView((await sure(HELLO,new Uint8Array(0),{wait:timeout})).slice().buffer)
    await sure(OPEN,bytesOf(name))
    return {chunk:hello.getUint16(0,true),window:hello.getUint16(2,true)}
  }
  // Goes on where an earlier try stopped, and with fewer messages on their way
  // when some got lost.
  async function upload(app,name,data,crc,progress) {
    const {chunk,window}=await open(app)
    let flight=Math.max(1,Math.floor(window/chunk)),failed=0
    const begin=async()=>number(await sure(BEGIN,join(u32(data.length,crc),bytesOf(name))))
    let at=await begin()
    while(at<data.length) {
      progress?.(at,data.length)
      const end=Math.min(at+flight*chunk,data.length)
      try {
        let from=at
        for(;from+chunk<end;from+=chunk) await file(WRITE,join(u32(from),data.subarray(from,from+chunk)),{quiet:true})
        at=number(await file(WRITE,join(u32(from),data.subarray(from,end))))
        failed=0
      } catch(e) {
        if(e.code!=='LOST'&&e.code!==INBOX_OFFSET||++failed>4) throw e
        flight=Math.max(1,Math.floor(flight/3))
        at=await begin()
      }
    }
    progress?.(at,data.length)
    try {await file(END,new Uint8Array(0))} catch(e) {
      if(e.code!=='LOST') throw e
      // Nothing left to end: the first one got there. The kernel checks the code itself.
      await sure(END,new Uint8Array(0)).catch(e=>{if(e.code!==INBOX_OFFSET) throw e})
    }
  }

  return {
    request,
    // The phone could not hand a message over. It is as good as lost, but the
    // reason is worth telling.
    refused(reason) {why=reason;for(const wait of [...waiting.values()]) wait(null)},
    receive(message) {
      if(message[0]===0x4b&&message[1]===1&&message.length>=10) {
        waiting.get('f'+new DataView(message.buffer,message.byteOffset).getUint32(4,true))?.(message)
        return
      }
      if(message.length<16||message.length%4) return
      const words=new Uint32Array(message.slice().buffer)
      if(words[0]!==KDB) return
      if(words[2]!==EVENT) {waiting.get('k'+words[1])?.(message);return}
      const [,number,,time,program,kind,missed,n]=words
      onEvent({serial:number,late:lastEvent>number,time,program,kind:KINDS[kind]||'text',missed,text:textOf(message.subarray(32,32+n))})
      lastEvent=Math.max(lastEvent,number)
    },
    async info() {
      const {body:[heap,gpu,count]}=await request(OP.INFO)
      return {heap,gpu,count}
    },
    async programs() {
      const {body,bytes}=await request(OP.PROGRAMS),all=[]
      for(let i=0;i+5<=body.length;) {
        const [id,size,crc,patched,n]=body.subarray(i,i+5)
        all.push({id,size,crc,patched:!!patched,ref:textOf(bytes.subarray((i+5)*4,(i+5)*4+n))})
        i+=5+Math.ceil(n/4)
      }
      return all
    },
    async views() {
      const {body}=await request(OP.VIEWS),views=[]
      for(let i=0;i+16<=body.length;i+=16) {
        const [program,id,w,h,frames,last,total,longest]=body.subarray(i,i+8)
        views.push({program,id,w,h,frames,last,total,longest,byMs:[...body.subarray(i+8,i+16)]})
      }
      return views
    },
    async nodes(program) {
      const all=[]
      for(let start=0;;) {
        const {result,body,bytes}=await request(OP.NODES,program,start)
        if(result<0) throw new BandError('程序已退出',result)
        for(let i=0;i+7<=body.length;) {
          const [id,parent,view,at,size,flags,n]=body.subarray(i,i+7)
          all.push({id,parent,view,x:s16(at),y:at>>16,w:size&65535,h:size>>>16,hidden:!!(flags&1),
            name:textOf(bytes.subarray((i+7)*4,(i+7)*4+n))})
          i+=7+Math.ceil(n/4)
        }
        if(!result) return all
        start=result
      }
    },
    async audio() {
      const {body}=await request(OP.AUDIO)
      if(body.length<14) return null
      const [state,sent,packets,underruns,retries,gap]=body
      return {state:state|0,sent,packets,underruns,retries,gap}
    },
    // {size, crc} of the AOT in the installed package, or null.
    async packaged(ref) {
      const text=bytesOf(ref),{result,body}=await queued(()=>ask(OP.PACKAGED,[text.length],text))
      if(result===-38) throw new BandError('手环上的调试内核太旧，请更新',result)
      return result<0?null:{size:body[0],crc:body[1]}
    },
    reload:program=>request(OP.RELOAD,program),
    // Not repeated when the answer is lost: it may have been done.
    async invoke(program,name,data='') {
      const a=bytesOf(name),b=bytesOf(data),gap=Math.ceil(a.length/4)*4
      if(24+gap+b.length>480) throw new BandError('参数太长，最多约 440 字节','LONG')
      const {result,body,bytes}=await queued(()=>ask(OP.INVOKE,[program,a.length,b.length],join(a,new Uint8Array(gap-a.length),b),1))
      const size=body[0]||0
      return {result,size,reply:bytes.slice(4,4+size)}
    },
    upload:(app,name,data,crc,progress)=>queued(()=>upload(app,name,data,crc,progress)),
    remove:(app,name)=>queued(async()=>{await open(app);await sure(REMOVE,bytesOf(name))})
  }
}
