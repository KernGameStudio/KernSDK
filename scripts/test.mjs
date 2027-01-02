// Standalone KernSDK test suite: Rust SDK unit tests, example guests,
// prebuilt preview renderer, debug plugin tests, and CLI end-to-end smoke tests.
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
process.chdir(root)
const run = (cmd, args, opts = {}) => execFileSync(cmd, args, {stdio: 'inherit', ...opts})

// 0. JS bridge unit tests
run(process.execPath, ['scripts/test-js.mjs'])

// 1. Rust SDK unit tests + example guest suite
run('cargo', ['test', '--manifest-path', 'sdk/rust/Cargo.toml'])
run(process.execPath, ['sdk/rust/tests/examples.mjs'])

// 2. Preview renderer self-test (using prebuilt/render.wasm)
run(process.execPath, ['tools/preview/selftest.mjs'])

// 3. Debug assistant host unit tests (kdb/ws/stats)
run('cargo', ['test', '--lib', '--manifest-path', 'tools/debug/plugin/Cargo.toml'])

// 4. End-to-end CLI smoke test: kern new + preview (+ build if wamrc is available)
const hasWamrc = (() => {
  const candidates = [process.env.WAMRC, path.join(root, 'build/kern/wamrc'), path.join(root, 'build/win-tools/wamrc.exe'), 'wamrc'].filter(Boolean)
  for (const c of candidates) {
    try {
      if (execFileSync(c, ['--version'], {encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore']}).trim() === 'wamrc 2.4.6') return c
    } catch {}
  }
  return null
})()

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'kern-sdk-smoke-'))
try {
  for (const [name, flags] of [['hello-rs', []], ['hello-c', ['--c']]]) {
    const dir = path.join(tmp, name)
    run(process.execPath, [path.join(root, 'tools/cli.mjs'), 'new', dir, ...flags])
    run(process.execPath, [path.join(root, 'tools/cli.mjs'), 'preview', path.join(dir, 'app.json')], {cwd: dir})
    const previewDir = path.join(dir, 'build/preview')
    const pngs = fs.readdirSync(previewDir).filter(f => f.endsWith('.png') && fs.statSync(path.join(previewDir, f)).size > 100)
    if (pngs.length < 2) throw Error(`Missing preview PNGs in ${previewDir}: ${pngs.join(', ')}`)
    if (hasWamrc) {
      run(process.execPath, [path.join(root, 'tools/cli.mjs'), 'build', path.join(dir, 'app.json')], {
        cwd: dir,
        env: {...process.env, WAMRC: hasWamrc},
      })
      const rpk = path.join(dir, `dist/${name}.rpk`)
      if (!fs.existsSync(rpk) || fs.statSync(rpk).size < 1000) throw Error(`Missing built RPK: ${rpk}`)
    }
  }
} finally {
  fs.rmSync(tmp, {recursive: true, force: true})
}

console.log(`KernSDK OK · Rust SDK, preview (prebuilt render.wasm), debug plugin, CLI ${hasWamrc ? '(with AOT/RPK build)' : '(preview only; set WAMRC for AOT build)'}`)
