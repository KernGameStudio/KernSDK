// Prepare WAMR 2.4.6 wamrc for building Cortex-M33 device AOT binaries.
// - Windows x64 / Intel macOS: downloads official WAMR 2.4.6 release tarball.
// - Apple Silicon macOS: compiles native arm64 wamrc from pinned WAMR 2.4.6 source using LLVM 18.
import fs from 'node:fs'
import path from 'node:path'
import {createHash} from 'node:crypto'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
process.chdir(root)
const windows = process.platform === 'win32'
const run = (cmd, args, opts = {}) => execFileSync(cmd, args, {stdio: 'inherit', ...opts})
const read = (cmd, ...args) => execFileSync(cmd, args, {encoding: 'utf8'}).trim()

const SRC_SHA = '6a8de3f74671a72698b4bd61a96c1ce8966db077b2adad7b720757cfd9caff62'
const MAC_X64_SHA = 'fad5adc9c22338a5454ddd7558482310ae2e19a7b7843a3cea16726e8df85556'
const WIN_X64_SHA = '1984c7f03958dc041812ca4e1b099aca315cf8dccecdefee7b00dfbbedd04127'
const REPO = 'bytecodealliance/wasm-micro-runtime'

function download(archive, sha, dest, args, extraTar = []) {
  fs.mkdirSync(path.dirname(archive), {recursive: true})
  if (!fs.existsSync(archive)) {
    run('gh', ['release', 'download', 'WAMR-2.4.6', '--repo', REPO, ...args, '-O', archive])
  }
  const got = createHash('sha256').update(fs.readFileSync(archive)).digest('hex')
  if (got !== sha) throw Error(`Checksum mismatch for ${archive}: ${got}`)
  fs.mkdirSync(dest, {recursive: true})
  run('tar', ['-xzf', archive, '-C', dest, ...extraTar])
}

if (process.env.WAMRC) {
  const ver = read(process.env.WAMRC, '--version')
  if (ver !== 'wamrc 2.4.6') throw Error(`Expected wamrc 2.4.6, got: ${ver}`)
  console.log('Using WAMRC:', process.env.WAMRC)
  process.exit(0)
}

if (windows) {
  if (process.arch !== 'x64') throw Error('Windows x64 is required for prebuilt wamrc.exe')
  const compiler = 'build/win-tools/wamrc.exe'
  if (!fs.existsSync(compiler)) {
    download('build/win-tools/wamrc-2.4.6.tar.gz', WIN_X64_SHA, 'build/win-tools',
      ['--pattern', 'wamrc-2.4.6-x86_64-windows*.tar.gz'], ['wamrc.exe'])
  }
  if (read(compiler, '--version') !== 'wamrc 2.4.6') throw Error('Expected wamrc 2.4.6')
  console.log('WAMR 2.4.6 ready:', path.resolve(compiler))
} else if (process.platform === 'darwin' && process.arch === 'x64') {
  const compiler = 'build/kern/wamrc'
  if (!fs.existsSync(compiler)) {
    download('build/kern/wamrc-2.4.6-x86_64-macos-15-intel.tar.gz', MAC_X64_SHA, 'build/kern',
      ['--pattern', 'wamrc-2.4.6-x86_64-macos-15-intel.tar.gz'], ['wamrc'])
  }
  if (read(compiler, '--version') !== 'wamrc 2.4.6') throw Error('Expected wamrc 2.4.6')
  console.log('WAMR 2.4.6 ready:', path.resolve(compiler))
} else if (process.platform === 'darwin' && process.arch === 'arm64') {
  const wamr = 'build/kern/wamr', compiler = 'build/kern/wamrc'
  if (!fs.existsSync(path.join(wamr, 'wamr-compiler/CMakeLists.txt'))) {
    download('build/kern/wamr-src.tar.gz', SRC_SHA, wamr, ['--archive', 'tar.gz'], ['--strip-components', '1'])
  }
  const native = () => fs.existsSync(compiler) && read('file', '-b', compiler).includes('arm64')
  if (!native()) {
    const llvm = process.env.LLVM18_ROOT || '/opt/homebrew/opt/llvm@18'
    const dir = path.join(llvm, 'lib/cmake/llvm')
    if (!fs.existsSync(path.join(dir, 'LLVMConfig.cmake'))) {
      throw Error('Install LLVM 18 first (`brew install llvm@18 cmake`), or set LLVM18_ROOT')
    }
    const out = 'build/kern/wamrc-build'
    fs.rmSync(out, {recursive: true, force: true})
    run(process.env.CMAKE || 'cmake', ['-S', path.join(wamr, 'wamr-compiler'), '-B', out,
      '-DCMAKE_BUILD_TYPE=Release', '-DWAMR_BUILD_WITH_CUSTOM_LLVM=1', '-DLLVM_DIR=' + dir])
    run(process.env.CMAKE || 'cmake', ['--build', out, '--parallel'])
    fs.copyFileSync(path.join(out, 'wamrc-2.4.6'), compiler)
  }
  if (read(compiler, '--version') !== 'wamrc 2.4.6') throw Error('Expected wamrc 2.4.6')
  console.log('WAMR 2.4.6 arm64 ready:', path.resolve(compiler))
} else {
  console.log('Linux/other host: download or build WAMR 2.4.6 wamrc and set WAMRC=/path/to/wamrc.')
}
