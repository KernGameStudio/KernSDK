import fs from 'node:fs'
import {compileProject} from '../../sdk/scene/compile.mjs'

const [input,output]=process.argv.slice(2)
if(!input||!output) throw Error('Usage: node tools/scene/compile.mjs input.json output.kns')
const read=name=>JSON.parse(fs.readFileSync(name,'utf8'))
const result=compileProject(read(input),read(new URL('../../sdk/scene/schema.json',import.meta.url)))
if(result.diagnostics.length){
  console.error(JSON.stringify(result.diagnostics))
  process.exitCode=1
}else fs.writeFileSync(output,result.binary)
