// The only private IPC operation is an official CLI pairing for the gateway.
// stdout may contain credentials even when serve starts with --no-pairing.
import { spawn, execFileSync, execFile } from 'node:child_process'
import { chmodSync, mkdirSync, existsSync, rmSync, writeFileSync } from 'node:fs'
import { createInterface } from 'node:readline'
import { createServer } from 'node:net'
import { promisify } from 'node:util'

const cli = '/opt/orca/resources/bin/orca-ide'
const home = '/data/home'
const workspace = home + '/projects/workspace'
const socket = '/run/pair/cli'
process.chdir(home)
process.on('uncaughtException', () => { console.error('Runtime supervisor failed'); process.exit(1) })
if (!existsSync('.gitconfig')) {
  execFileSync('/usr/bin/git', ['config','--global','user.name','Orca'])
  execFileSync('/usr/bin/git', ['config','--global','user.email','orca@localhost'])
}

const serve = spawn(cli, ['serve','--supervise','--bind','127.0.0.1','--port','6768','--refuse-public','--no-pairing','--json'],
  {stdio:['ignore','pipe','ignore']})
let stopping = false
const stop = () => { stopping = true; serve.kill('SIGTERM') }
process.on('SIGTERM',stop)
process.on('SIGINT',stop)
serve.on('exit',code => {
  if (!stopping) console.error('Orca stopped',code)
  process.exit(stopping ? 0 : 1)
})

const run = async args => {
  const { stdout } = await promisify(execFile)(cli, [...args,'--json'], {timeout:15000})
  return JSON.parse(stdout).result
}
async function ready() {
  if (!existsSync('.workspace-ready')) {
    mkdirSync(workspace,{recursive:true})
    const projects = await run(['repo','list'])
    if (!JSON.stringify(projects).includes(workspace))
      await run(['repo','add','--kind','folder','--path',workspace])
    writeFileSync('.workspace-ready','1')
  }
  rmSync(socket,{force:true})
  const server = createServer(stream => {
    stream.on('error',()=>{})
    stream.setTimeout(18000,()=>stream.destroy())
    let input = ''
    stream.on('data', async chunk => {
      input += chunk
      if (input.length > 512) return stream.destroy()
      if (!input.endsWith('\n')) return
      stream.pause()
      try {
        const req = JSON.parse(input)
        if (req?.action === 'pair') {
          const address = typeof req.address === 'string' ? req.address.trim() : ''
          if (!/^https?:\/\/[a-z0-9.:-]+$/.test(address)) throw Error()
          const result = await run(['pair','--rotate','--address',address])
          if (!result?.available || result.scope !== 'runtime' || !result.pairingUrl || !result.endpoint || !result.deviceId) throw Error()
          stream.end(JSON.stringify({
            pairingUrl: result.pairingUrl,
            endpoint: result.endpoint,
            deviceId: result.deviceId,
          }))
        } else if (req?.action === 'devices') {
          const result = await run(['pair','devices'])
          if (!Array.isArray(result?.devices)) throw Error()
          stream.end(JSON.stringify({ devices: result.devices }))
        } else if (req?.action === 'revoke') {
          const deviceId = typeof req.deviceId === 'string' ? req.deviceId.trim() : ''
          if (!/^[A-Za-z0-9._-]{1,128}$/.test(deviceId)) throw Error()
          const result = await run(['pair','revoke',deviceId])
          stream.end(JSON.stringify({ status: result?.status ?? 'unknown' }))
        } else {
          throw Error()
        }
      } catch { stream.end() }
    })
  })
  server.listen(socket, () => { chmodSync(socket,0o660); console.log('Orca ready on loopback') })
}

const watchdog = setTimeout(()=>{console.error('Runtime startup timeout'); serve.kill()}, 120000)
let initialized = false
createInterface({input:serve.stdout}).on('line', line => {
  let msg
  try { msg=JSON.parse(line) } catch { return }
  if (msg.type !== 'orca_server_ready') return
  if (msg.boundEndpoint !== 'ws://127.0.0.1:6768' || msg.health?.terminalDaemon?.selfTest?.ok === false)
    throw Error()
  if (initialized) return
  initialized = true
  clearTimeout(watchdog)
  ready().catch(()=>{console.error('Workspace initialization failed'); serve.kill()})
})
