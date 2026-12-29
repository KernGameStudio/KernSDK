// The band's FPU is single precision: every f64 operation is a slow library
// call. Finds them in a finished WASM, whatever language it came from.
// Moving f64 values about costs nothing extra and is not reported.
const LOADS=[0x28,0x3e],MEMORY=0xfc,SIMD=0xfd,ATOMIC=0xfe
// Comparisons, arithmetic, and conversions from or to f64.
const SLOW=new Set([0xaa,0xab,0xb0,0xb1,0xb6,0xb7,0xb8,0xb9,0xba,0xbb])
for(let op=0x61;op<=0x66;op++) SLOW.add(op)
for(let op=0x99;op<=0xa6;op++) SLOW.add(op)

/** [{name, count}] of the functions that calculate with f64, busiest first. */
export function findF64(wasm) {
  let at=8,end=0
  const u=()=>{let r=0,s=0,b;do {b=wasm[at++];r+=(b&127)*2**s;s+=7} while(b&128);return r}
  const leb=()=>{while(wasm[at++]&128);}
  const text=()=>{const n=u();at+=n;return wasm.subarray(at-n,at).toString('utf8')}
  const limits=()=>{const flags=u();u();if(flags&1) u()}
  const names=new Map(),found=[]
  let imported=0
  function body(index) {
    const stop=u()+at
    let count=0
    for(let n=u();n--;) {u();leb()}
    while(at<stop) {
      const op=wasm[at++]
      if(SLOW.has(op)) count++
      else if(op>=0x02&&op<=0x04||op===0x0c||op===0x0d||op===0x10||op===0x12||op===0x41||op===0x42||
        op===0x3f||op===0x40||op>=0x20&&op<=0x26||op===0xd0||op===0xd2) leb()
      else if(op===0x0e) {for(let n=u()+1;n--;) leb()}
      else if(op===0x11||op===0x13) {leb();leb()}
      else if(op===0x1c) {for(let n=u();n--;) leb()}
      else if(op===0x43) at+=4
      else if(op===0x44) at+=8
      else if(op>=LOADS[0]&&op<=LOADS[1]) {
        const align=u()
        if(align&64) leb()
        leb()
      } else if(op===MEMORY) {
        const sub=u()
        if(sub===2||sub===3||sub===6||sub===7) count++
        if(sub===8||sub===10||sub===12||sub===14) {leb();leb()}
        else if(sub===9||sub===11||sub===13||sub>=15&&sub<=17) leb()
      } else if(op===SIMD||op===ATOMIC) throw Error('Unexpected instruction prefix 0x'+op.toString(16))
    }
    at=stop
    if(count) found.push({index,count})
  }
  if(wasm.readUInt32LE(0)!==0x6d736100) throw Error('Not a WASM file')
  while(at<wasm.length) {
    const id=wasm[at++]
    end=u()+at
    if(id===2) for(let n=u();n--;) {
      text();text()
      const kind=wasm[at++]
      if(kind===0) {imported++;u()}
      else if(kind===1) {at++;limits()}
      else if(kind===2) limits()
      else at+=2
    }
    if(id===7) for(let n=u();n--;) {
      const name=text(),kind=wasm[at++],index=u()
      if(kind===0&&!names.has(index)) names.set(index,name)
    }
    if(id===10) for(let i=0,n=u();i<n;i++) body(imported+i)
    if(id===0&&text()==='name') while(at<end) {
      const kind=wasm[at++],stop=u()+at
      if(kind===1) for(let n=u();n--;) names.set(u(),text())
      at=stop
    }
    at=end
  }
  return found.map(({index,count})=>({name:readable(names.get(index)||'函数 '+index),count})).sort((a,b)=>b.count-a.count)
}

/** foo::bar from a Rust symbol; anything else as it is. */
function readable(name) {
  if(!/^_(R|ZN)/.test(name)) return name
  const parts=[]
  for(let rest=name.slice(2).replace(/s[0-9a-zA-Z]*_(?=\d)/g,'');rest;) {
    const [,digits]=/^(\d+)/.exec(rest)||[]
    if(!digits) {rest=rest.slice(1);continue}
    const from=digits.length+(rest[digits.length]==='_'&&name[1]==='R'?1:0)
    parts.push(rest.slice(from,from+Number(digits)))
    rest=rest.slice(from+Number(digits))
  }
  return parts.filter(p=>!/^h[0-9a-f]{16}$/.test(p)).join('::')||name
}

/** Says so on stderr. Never stops a build: once at start-up is harmless. */
export function warnF64(wasm,file) {
  const found=findF64(wasm)
  if(!found.length) return
  const lines=found.slice(0,8).map(({name,count})=>`  ${name}（${count} 处）`)
  if(found.length>8) lines.push(`  另有 ${found.length-8} 个函数`)
  console.warn(`警告：${file} 用到了 f64 运算。手环只有单精度浮点硬件，f64 靠软件模拟，会慢很多。\n${lines.join('\n')}\n`+
    '每帧都算的地方请改用 f32（C 的 float）。只在启动时算一次可以不管。')
}
