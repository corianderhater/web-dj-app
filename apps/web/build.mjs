// Builds the browser version into ui/dist-web. Needs wasi-sdk for the C and C++ parts:
// unpack https://github.com/WebAssembly/wasi-sdk/releases and set WASI_SDK_PATH to it.
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { gzipSync } from 'node:zlib'

const root = fileURLToPath(new URL('../..', import.meta.url))
const exe = process.platform === 'win32' ? '.exe' : ''
const sdk = (process.env.WASI_SDK_PATH ?? join(homedir(), '.wasi-sdk', '35')).replaceAll('\\', '/')
if (!existsSync(`${sdk}/bin/clang${exe}`)) {
  console.error(`There is no wasi-sdk in ${sdk}. See the top of apps/web/build.mjs.`)
  process.exit(1)
}
const TARGET = 'wasm32-wasip1-threads'
const t = TARGET.replaceAll('-', '_')
const env = {
  ...process.env,
  WASI_SYSROOT: `${sdk}/share/wasi-sysroot`,
  [`CC_${t}`]: `${sdk}/bin/clang${exe}`,
  [`CXX_${t}`]: `${sdk}/bin/clang++${exe}`,
  [`AR_${t}`]: `${sdk}/bin/llvm-ar${exe}`,
  // Several threads use SQLite at once.
  LIBSQLITE3_FLAGS: '-USQLITE_THREADSAFE -DSQLITE_THREADSAFE=1',
}

function run(command) {
  console.log(`> ${command}`)
  const r = spawnSync(command, { cwd: root, env, stdio: 'inherit', shell: true })
  if (r.status !== 0) process.exit(r.status ?? 1)
}

// `--fast` is for working on it: a larger file, but built in a fraction of the time.
const profile = process.argv.includes('--fast') ? 'release' : 'web'
run(`cargo build -p app-web --profile ${profile} --locked --target ${TARGET}`)
mkdirSync(join(root, 'ui/src/wasm'), { recursive: true })
const wasm = join(root, 'ui/src/wasm/offline_dj_web.wasm')
copyFileSync(join(root, `target/${TARGET}/${profile}/offline-dj-web.wasm`), wasm)
if (!process.argv.includes('--keep-waveforms')) run('npm run wasm')
run('npm run build --workspace ui -- --mode web --emptyOutDir')
const mb = (n) => (n / 1e6).toFixed(1)
console.log(`The app is ${mb(statSync(wasm).size)} MB, ${mb(gzipSync(readFileSync(wasm)).length)} MB compressed.`)
