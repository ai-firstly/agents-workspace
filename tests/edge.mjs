// No passwords required. Restrict host overrides to the local container.
import assert from 'node:assert/strict'
import http from 'node:http'
import https from 'node:https'
import { randomBytes } from 'node:crypto'
const base = process.argv[2] || 'http://localhost:18297'
const local = new URL(base).protocol === 'http:'
const probe = (headers, path = '/?orca-client=web') => new Promise((resolve,reject)=>{
  const request=(local ? http : https).get(base+path,{headers,timeout:12000},res=>{
    res.resume()
    resolve(res.statusCode)
  })
  request.on('upgrade',(_,ws)=>{ws.destroy(); resolve(101)})
  request.on('error',reject)
  request.on('timeout',()=>request.destroy(Error('probe timed out')))
})
const ws={
  Connection:'Upgrade',Upgrade:'websocket',
  'Sec-WebSocket-Key':randomBytes(16).toString('base64'),'Sec-WebSocket-Version':'13'
}
assert.equal(await probe({...ws,Origin:base}),401)
assert.equal(await probe({...ws,Origin:'https://foreign.invalid'}),403)
assert.equal(await probe(ws),403)
assert.equal(await probe({...ws,Origin:base},'/'),400)
assert.equal(await probe({...ws,Origin:'https://foreign.invalid'},'/'),403)
assert.equal(await probe({...ws,Origin:base},'/?unexpected=1'),400)
assert.equal(await probe({Origin:'https://foreign.invalid'},'/control'),403)
assert.equal(await probe({Authorization:'Bearer fake-native-token'},'/control'),303)
assert.equal((await fetch(base+'/control/native-pair',{
  method:'POST',headers:{Origin:base,Authorization:'Bearer fake-native-token'},
  body:new URLSearchParams({csrf:'invalid',value:base})
})).status,403)
assert.equal((await fetch(base+'/control/revoke-runtime',{
  method:'POST',headers:{Origin:base,Authorization:'Bearer fake-native-token'},
  body:new URLSearchParams({csrf:'invalid',value:'fake'})
})).status,403)

// Native WS probe with invalid first frame must be rejected with close code 4001
const nativeWsUrl = base.replace(/^http/,'ws') + '/'
const closeCode = await new Promise((resolve, reject) => {
  const socket = new WebSocket(nativeWsUrl)
  const timer = setTimeout(() => { socket.close(); reject(Error('native WS probe timed out')) }, 12000)
  socket.addEventListener('open', () => {
    socket.send(JSON.stringify({ method: 'status.get' }))
  })
  socket.addEventListener('close', ev => {
    clearTimeout(timer)
    resolve(ev.code)
  })
  socket.addEventListener('error', () => {})
})
assert.equal(closeCode, 4001)

if(local) {
  assert.equal(await probe({Host:'foreign.invalid','X-Forwarded-Host':new URL(base).host},'/login'),421)
  assert.equal(await probe({...ws,Host:'foreign.invalid'},'/'),421)
  assert.equal(await probe({Host:'healthcheck.railway.app'},'/healthz'),200)
  assert.equal(await probe({Host:'healthcheck.railway.app'},'/control'),421)
  const html=await (await fetch(base+'/login',{headers:{
    'X-Forwarded-Host':'foreign.invalid',Forwarded:'host=foreign.invalid;proto=https'
  }})).text()
  assert(!html.includes('foreign.invalid') && html.includes(base))
}
console.log('PASS: unauthorized WebSocket, native gate, Origin, query and routing checks')
