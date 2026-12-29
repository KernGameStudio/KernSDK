// Package a QuickApp that carries Kern programs. Descriptor fields:
//   id, title, version, versionCode, output, icon?
//   aot        one file, or {name: file, ...} for several programs
//   aotPath?   where a single AOT goes inside the package
//   mode?      page template: replace (default, the whole app is the program),
//              embed or route (a menu around it)
//   page?      your own index page instead of a template
//   pages?     several pages, {index: ..., name: ...}. Each is your own .ux
//              file, or {aot: name, touch?, swipeBack?} for a full view of one
//              program. Go there with router.push({uri: '/pages/<name>'})
//   colors?    a template's {background, text, title, accent}, each "#rrggbb"
//   touch?     true: the page forwards touches, one finger, instead of the
//              engine. Two fingers: leave it out and call set_fingers(2)
//   side?      true: played on its side unless the program saved "side=0"
//   swipeBack? false: the back swipe is held until the program allows it
// Your own pages find {package, title, aots} in ../../common/config.js.
// "source", "memory" and "stack" are for `kern build`, see tools/cli.mjs.
// All paths belong to the calling app.
import fs from 'node:fs'
import path from 'node:path'
import {fileURLToPath} from 'node:url'
import {createRequire} from 'node:module'
import {createCanvas,Image,Path2D} from '@napi-rs/canvas'
import {buildRpk,stageAot,packagePath} from '../layout.mjs'

const sdk=fileURLToPath(new URL('../..',import.meta.url))
const cli=createRequire(import.meta.url).resolve('aiot-toolkit/lib/bin.js')
// What the page templates are written in: Kern's own colours, see brand/.
const theme={background:'#2b2b2b',text:'#f4f1df',title:'#e3db8a',accent:'#e3db8a'}
const markFile=fs.existsSync(sdk+'/assets/kern-mark.svg')?sdk+'/assets/kern-mark.svg':sdk+'/brand/kern-mark.svg'
const mark=[...fs.readFileSync(markFile,'utf8').matchAll(/ d="([^"]+)"/g)].map(m=>new Path2D(m[1]))
const templates={embed:{index:'embed.ux'},replace:{index:'replace.ux'},route:{index:'route.ux',view:'replace.ux'}}

const mix=(rgb,k)=>'#'+rgb.map(v=>Math.round(v*k).toString(16).padStart(2,'0')).join('')
function paint(text,colors) {
  for(const [name,value] of Object.entries(colors))
    if(!Object.hasOwn(theme,name)||!/^#[0-9a-f]{6}$/i.test(value)) throw Error('Invalid color '+name+': '+value)
  // A light page needs dark words, whatever else its app chose.
  const [r,g,b]=[1,3,5].map(i=>parseInt((colors.background||theme.background).slice(i,i+2),16))
  const light=r*3+g*6+b>1400,dark=light?{text:'#2b2b2b',title:'#2b2b2b',accent:'#2b2b2b'}:{}
  text=text.replace(/#42413a/g,light?mix([r,g,b],.86):'#42413a')
  const {background,text:ink,title,accent}={...theme,...dark,...colors}
  return text.replace(/(\.title \{[^}]*color:)#e3db8a|#2b2b2b|#f4f1df|#e3db8a/g,(found,head)=>
    head?head+title:found===theme.background?background:found===theme.text?ink:accent)
}

export function pack(descriptor,assets={}) {
  const base=path.dirname(path.resolve(descriptor))
  const app=JSON.parse(fs.readFileSync(descriptor))
  const {id,title,version,versionCode,swipeBack=true,touch=false,side=false,mode='replace',page,pages,aot,aotPath,output,icon,colors={}}=app
  if(!/^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/.test(id)||!title||!/^\d+\.\d+\.\d+$/.test(version)||
     !Number.isInteger(versionCode)||versionCode<1) throw Error('Invalid app metadata: '+descriptor)
  if(!Object.hasOwn(templates,mode)) throw Error('Unknown mode "'+mode+'": use '+Object.keys(templates).join(', '))
  if(app.requires) throw Error('Drop "requires": every ABI 2 engine has these. Call set_fingers(2) for two fingers')
  const programs=typeof aot==='string'?{main:aot}:aot
  if(!programs||!Object.keys(programs).length) throw Error('Missing "aot" in '+descriptor)
  if(aotPath&&typeof aot!=='string') throw Error('"aotPath" places a single "aot" only')
  // name -> own file, or a template and what it shows
  const views={}
  if(page||pages) {
    for(const [name,p] of Object.entries(pages||{index:page})) {
      if(!/^[a-z][a-z0-9_]*$/.test(name)) throw Error('Invalid page name '+name)
      if(typeof p==='string') {views[name]={own:path.resolve(base,p)};continue}
      if(!Object.hasOwn(programs,p.aot)) throw Error(`Page ${name}: no program "${p.aot}" in "aot"`)
      views[name]={template:'replace.ux',touch:false,side:false,swipeBack:true,...p}
    }
    if(!views.index) throw Error('"pages" needs an "index"')
  } else for(const [name,template] of Object.entries(templates[mode]))
    views[name]={template,touch,side,swipeBack,aot:Object.keys(programs)[0]}
  const routes=Object.fromEntries(Object.keys(views).map(name=>['pages/'+name,{component:'index',launchMode:'singleTask'}]))
  const manifest={
    package:id,name:title,versionName:version,versionCode,minPlatformVersion:1000,
    icon:'/common/art/icon.png',deviceTypeList:['watch'],
    features:['system.router','system.storage','canopus.kern'].map(name=>({name})),
    config:{designWidth:'device-width',logLevel:'warn'},
    router:{entry:'pages/index',pages:routes}
  }
  // AIoT excludes paths with a build/ or dist/ component.
  const stage=fs.mkdtempSync(path.resolve('kern-rpk-'))
  const dir=path.join(stage,'app')
  try {
    fs.mkdirSync(dir+'/src/common/art',{recursive:true})
    fs.writeFileSync(dir+'/package.json',JSON.stringify({name:id,version,private:true}))
    // A page that never got its onDestroy must not leave the engine attached.
    fs.writeFileSync(dir+'/src/app.ux',"<script>\nimport {shutdown} from './common/kern.js'\n"+
      'export default {onDestroy() {shutdown()}}\n</script>')
    // Each AOT keeps its own file name unless the descriptor places it.
    const aots={}
    for(const [name,file] of Object.entries(programs)) {
      const to=stageAot(dir+'/src',path.resolve(base,file),aotPath||'common/'+path.basename(file))
      if(Object.values(aots).includes(to)) throw Error('Two programs share the path '+to)
      aots[name]=to
    }
    const config=more=>'export default '+JSON.stringify({title,version,package:id,...more})
    fs.writeFileSync(dir+'/src/common/config.js',config({aot:Object.values(aots)[0],aots}))
    for(const [name,v] of Object.entries(views)) {
      const to=dir+'/src/pages/'+name
      fs.mkdirSync(to,{recursive:true})
      if(v.own) {fs.copyFileSync(v.own,to+'/index.ux');continue}
      fs.writeFileSync(to+'/index.ux',paint(fs.readFileSync(sdk+'/tools/packaging/'+v.template,'utf8'),colors))
      fs.writeFileSync(to+'/config.js',config({aot:aots[v.aot],touch:v.touch,side:v.side,swipeBack:v.swipeBack}))
    }
    for(const file of ['kern.js','touch.js']) fs.copyFileSync(sdk+'/sdk/js/'+file,dir+'/src/common/'+file)
    fs.copyFileSync(sdk+'/tools/packaging/stage.js',dir+'/src/common/stage.js')
    // License texts that have to travel with the app.
    // 额外资源在签名前进入包，禁止覆盖程序及页面文件。
    for(const [name,file] of Object.entries(assets)) {
      const dest=path.join(dir,'src',packagePath(name))
      fs.mkdirSync(path.dirname(dest),{recursive:true})
      fs.copyFileSync(path.resolve(base,file),dest,fs.constants.COPYFILE_EXCL)
    }
    if(app.notice) fs.copyFileSync(path.resolve(base,app.notice),dir+'/src/common/NOTICE.txt')
    fs.writeFileSync(dir+'/src/manifest.json',JSON.stringify(manifest))
    // mark.png is for pages: the default one has no background of its own,
    // which Vela would show a shade off the page's.
    const art=dir+'/src/common/art/',own=icon&&new Image()
    if(own) own.src=fs.readFileSync(path.resolve(base,icon))
    for(const name of ['icon','mark']) {
      const side=own?own.width:120,ctx=createCanvas(side,side).getContext('2d')
      // The band's own icons are full circles, and the launcher shows an icon as
      // it is: it has to be cut here.
      ctx.beginPath()
      ctx.arc(side/2,side/2,side/2,0,2*Math.PI)
      ctx.clip()
      if(own) ctx.drawImage(own,0,0,side,side)
      else {
        ctx.fillStyle=theme.background
        if(name==='icon') ctx.fillRect(0,0,side,side)
        // The mark is 96 of 128 units wide; .9 keeps it inside a round icon.
        const scale=side/128*.9
        ctx.setTransform(scale,0,0,scale,side/2-64*scale,side/2-64*scale)
        ctx.fillStyle=theme.accent
        for(const petal of mark) ctx.fill(petal)
      }
      fs.writeFileSync(art+name+'.png',ctx.canvas.toBuffer('image/png'))
    }
    return buildRpk(cli,dir,id,version,path.resolve(base,output))
  } finally {
    fs.rmSync(stage,{recursive:true,force:true})
  }
}

if(process.argv[1] && path.resolve(process.argv[1])===fileURLToPath(import.meta.url)) pack(process.argv[2])
