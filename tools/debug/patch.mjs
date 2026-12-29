// The difference between two AOTs, for the hot reload of a debug kernel.
// The format is in runtime/debug/patch.h.
export function crc32(data) {
  let crc=~0
  for(const byte of data) crc=crc>>>8^TABLE[(crc^byte)&255]
  return ~crc>>>0
}
const TABLE=Int32Array.from({length:256},(_,n)=>{
  for(let k=0;k<8;k++) n=n>>>1^(n&1?0xedb88320:0)
  return n
})
const LEAST=16,KEEP=8,TRIES=12

// `base` is the AOT in the installed package, or just its {size, crc}: then the
// new code travels whole.
export function makePatch(base,next) {
  const known=base instanceof Uint8Array?base:new Uint8Array(0)
  const size=known.length||base.size,crc=known.length?crc32(known):base.crc
  const word=(b,i)=>b[i]|b[i+1]<<8|b[i+2]<<16|b[i+3]<<24
  // Every second place of the base by its first eight bytes, newest first.
  const heads=new Map(),before=new Int32Array(known.length>>1)
  const key=(b,i)=>word(b,i)*31^word(b,i+4)
  for(let i=known.length-9&~1;i>=0;i-=2) {
    const k=key(known,i)
    before[i>>1]=heads.has(k)?heads.get(k)+1:0
    heads.set(k,i)
  }
  const match=(from,at)=>{
    let n=0
    while(from+n<known.length&&at+n<next.length&&known[from+n]===next[at+n]) n++
    return n
  }
  const out=[],number=v=>{for(v>>>=0;v>127;v>>>=7) out.push(v&127|128);out.push(v)}
  let start=0,last=0
  const flush=(at,from,n)=>{
    number(at-start)
    for(let i=start;i<at;i++) out.push(next[i])
    number(n)
    if(n) {number((from-last)*2^(from-last)>>31);last=from+n}
    start=at+n
  }
  for(let at=0;at+8<=next.length;) {
    // The likeliest place is where the last copy would have gone on.
    let from=last+at-start,best=from<known.length?match(from,at):0
    if(best<KEEP) best=0
    if(best<256) for(let i=heads.get(key(next,at))??-1,left=TRIES;i>=0&&left--;i=before[i>>1]-1) {
      const n=match(i,at)
      if(n>best+4&&n>=LEAST) {best=n;from=i}
    }
    if(!best) {at++;continue}
    while(at>start&&from>0&&known[from-1]===next[at-1]) {at--;from--;best++}
    flush(at,from,best)
    at=start
  }
  if(start<next.length) flush(next.length,0,0)
  const head=new Uint8Array(new Uint32Array([0x3150444b,size,crc,next.length,crc32(next)]).buffer)
  return Buffer.concat([head,Uint8Array.from(out)])
}
// What the kernel makes of it; null when the base is another one.
export function applyPatch(base,patch) {
  const [magic,size,crc,length,want]=new Uint32Array(Uint8Array.from(patch.subarray(0,20)).buffer)
  if(magic!==0x3150444b||base.length!==size||crc32(base)!==crc) return null
  let p=20,at=0,from=0,copies=0
  const out=new Uint8Array(length),number=()=>{let v=0,shift=0,b;do {b=patch[p++];v|=(b&127)<<shift;shift+=7} while(b&128);return v>>>0}
  while(at<length) {
    const n=number();out.set(patch.subarray(p,p+n),at);p+=n;at+=n
    const m=number()
    if(m) {const move=number();from+=move>>>1^-(move&1);out.set(base.subarray(from,from+m),at);from+=m;at+=m;copies++}
  }
  return crc32(out)===want?Object.assign(out,{copies}):null
}
