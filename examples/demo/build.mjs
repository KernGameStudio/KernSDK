// Kern 测试: six small programs behind one QuickApp. --device also packages it.
import {fileURLToPath} from 'node:url'
import {compileGuest} from '../../tools/packaging/rust.mjs'
import {compilePair} from '../../tools/packaging/aot.mjs'
import {pack} from '../../tools/packaging/pack.mjs'

process.chdir(fileURLToPath(new URL('../..',import.meta.url)))
for(const name of ['bench','world','physics','sensors','tree','duo']) {
  // The benchmark holds what all its tests need at once.
  compileGuest(`examples/demo/src/${name}.rs`,`build/demo/${name}.wasm`,[],name==='bench'?{memory:128}:{})
  if(process.argv.includes('--device')) compilePair(`build/demo/${name}.wasm`,'build/demo/'+name)
}
if(process.argv.includes('--device')) pack('examples/demo/app.json')
