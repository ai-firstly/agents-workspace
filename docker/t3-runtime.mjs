// Supervise the loopback T3 Code server under the unprivileged `orca` user.
// Never forward `t3 serve` stdout/stderr: startup output contains pairing tokens.
import { spawn, execFile } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { promisify } from 'node:util'

const cli = '/opt/t3/t3'
const home = '/data/home'
const baseDir = home + '/.t3'
const workspace = home + '/projects/workspace'
const readyMarker = home + '/.t3-workspace-ready'
const socket = '/run/pair/t3'
const loopback = 'http://127.0.0.1:3773'
const execFileAsync = promisify(execFile)

process.chdir(home)
mkdirSync(baseDir, { recursive: true, mode: 0o700 })
mkdirSync(workspace, { recursive: true })

let stopping = false
let child = null
let ipcServer = null
let restartTimer = null
let attempt = 0
let healthySince = 0

function closeIpc() {
  if (ipcServer) {
    try { ipcServer.close() } catch {}
    ipcServer = null
  }
  try { rmSync(socket, { force: true }) } catch {}
}

function stop() {
  if (stopping) return
  stopping = true
  if (restartTimer) clearTimeout(restartTimer)
  closeIpc()
  if (child) {
    try { child.kill('SIGTERM') } catch {}
  } else {
    process.exit(0)
  }
}

process.on('SIGTERM', stop)
process.on('SIGINT', stop)
process.on('uncaughtException', () => {
  console.error('T3 Code supervisor failed')
  stop()
  process.exit(1)
})

const runJson = async args => {
  const { stdout } = await execFileAsync(cli, [...args, '--base-dir', baseDir, '--json'], { timeout: 15000 })
  return JSON.parse(stdout)
}

const runPlain = async args => {
  await execFileAsync(cli, [...args, '--base-dir', baseDir], { timeout: 15000 })
}

async function waitForLoopback(proc) {
  const deadline = Date.now() + 120000
  while (!stopping && child === proc && Date.now() < deadline) {
    try {
      const res = await fetch(loopback + '/.well-known/t3/environment', { signal: AbortSignal.timeout(2000) })
      if (res.ok) return true
    } catch {}
    await new Promise(r => setTimeout(r, 500))
  }
  return false
}

function sanitizeLabel(raw) {
  if (typeof raw !== 'string') return 'Control panel'
  const cleaned = raw.trim().replace(/[^\x20-\x7E]/g, '').slice(0, 64)
  return cleaned || 'Control panel'
}

function validId(raw) {
  return typeof raw === 'string' && /^[A-Za-z0-9._-]{1,128}$/.test(raw.trim())
}

function openIpc() {
  closeIpc()
  const server = createServer(stream => {
    stream.on('error', () => {})
    stream.setTimeout(18000, () => stream.destroy())
    let input = ''
    stream.on('data', async chunk => {
      input += chunk
      if (input.length > 1024) return stream.destroy()
      if (!input.endsWith('\n')) return
      stream.pause()
      try {
        const req = JSON.parse(input)
        if (req?.action === 'pair') {
          const address = typeof req.address === 'string' ? req.address.trim() : ''
          if (!/^https?:\/\/[a-z0-9.:-]+$/.test(address)) throw Error()
          const label = sanitizeLabel(req.label)
          const result = await runJson(['auth', 'pairing', 'create', '--base-url', address, '--ttl', '10m', '--label', label])
          if (!result?.id || !result?.pairUrl || !result?.expiresAt) throw Error()
          const appUrl = 't3code://pair?pairingUrl=' + encodeURIComponent(result.pairUrl)
          stream.end(JSON.stringify({
            id: result.id,
            pairUrl: result.pairUrl,
            appUrl,
            expiresAt: result.expiresAt,
            label: result.label ?? label,
          }))
        } else if (req?.action === 'pairings') {
          const result = await runJson(['auth', 'pairing', 'list'])
          if (!Array.isArray(result)) throw Error()
          stream.end(JSON.stringify({ pairings: result }))
        } else if (req?.action === 'revoke_pairing') {
          if (!validId(req.id)) throw Error()
          await runPlain(['auth', 'pairing', 'revoke', req.id.trim()])
          stream.end(JSON.stringify({ status: 'revoked' }))
        } else if (req?.action === 'sessions') {
          const result = await runJson(['auth', 'session', 'list'])
          if (!Array.isArray(result)) throw Error()
          stream.end(JSON.stringify({ sessions: result }))
        } else if (req?.action === 'revoke_session') {
          if (!validId(req.id)) throw Error()
          await runPlain(['auth', 'session', 'revoke', req.id.trim()])
          stream.end(JSON.stringify({ status: 'revoked' }))
        } else {
          throw Error()
        }
      } catch {
        stream.end()
      }
    })
  })
  server.on('error', () => {
    console.error('T3 Code IPC socket error')
    closeIpc()
  })
  server.listen(socket, () => {
    chmodSync(socket, 0o660)
    console.log('T3 Code ready on loopback')
  })
  ipcServer = server
}

async function ensureWorkspace() {
  if (existsSync(readyMarker)) return
  mkdirSync(workspace, { recursive: true })
  try {
    await runPlain(['project', 'add', '--title', 'workspace', workspace])
  } catch {
    // Non-fatal if the project was already registered before marker creation.
  }
  writeFileSync(readyMarker, '1')
}

function scheduleRestart() {
  if (stopping) {
    process.exit(0)
    return
  }
  const stayedHealthy = healthySince > 0 && Date.now() - healthySince >= 60000
  if (stayedHealthy) attempt = 0
  healthySince = 0
  const delayMs = Math.min(15000, 1000 * Math.pow(2, attempt))
  attempt = Math.min(attempt + 1, 6)
  console.error('T3 Code restarting in ms:', delayMs)
  restartTimer = setTimeout(start, delayMs)
}

async function start() {
  if (stopping) return
  const proc = spawn(
    cli,
    ['serve', '--base-dir', baseDir, '--host', '127.0.0.1', '--port', '3773', '--log-level', 'error', workspace],
    { cwd: workspace, stdio: ['ignore', 'ignore', 'ignore'] }
  )
  child = proc
  let exited = false
  proc.on('exit', code => {
    exited = true
    if (child === proc) child = null
    closeIpc()
    if (!stopping) {
      console.error('T3 Code stopped', code)
      scheduleRestart()
    } else {
      process.exit(0)
    }
  })
  const ok = await waitForLoopback(proc)
  if (exited || stopping || child !== proc) return
  if (!ok) {
    console.error('T3 Code startup timeout')
    try { proc.kill('SIGTERM') } catch {}
    return
  }
  await ensureWorkspace()
  if (exited || stopping || child !== proc) return
  healthySince = Date.now()
  openIpc()
}

start()
