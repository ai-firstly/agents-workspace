// End-to-end verification for T3 Code running alongside Orca on a dedicated host.
// Never log passwords, pairing links, or session tokens.
import { chromium } from 'playwright'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const [base = 'http://localhost:18297', t3Base = 'http://t3.localhost:18297'] = process.argv.slice(2)
const password = readFileSync(0, 'utf8').trim()
const t3WsOrigin = t3Base.replace(/^http/, 'ws')

const browser = await chromium.launch()
let step = 'startup'
const check = msg => { step = msg; console.log(msg) }

async function generateT3Link(admin) {
  const resPromise = admin.waitForResponse(r => r.url() === base + '/control/t3/pair')
  await admin.click('#generate-t3')
  const res = await resPromise
  assert.equal(res.status(), 200)
  const data = await res.json()
  assert(typeof data.id === 'string' && data.id.length > 0)
  assert.equal(data.target, t3Base)
  assert(data.pairUrl.startsWith(t3Base + '/pair#token='))
  assert(data.appUrl.startsWith('t3code://pair?pairingUrl='))
  await admin.waitForFunction(() => document.querySelector('#t3-qr')?.naturalWidth > 0)
  const token = new URL(data.pairUrl).hash.slice('#token='.length)
  const bodyText = await admin.evaluate(() => document.body.innerText)
  assert(!bodyText.includes(token), 'T3 pairing token must stay hidden in visible DOM')
  assert(!bodyText.includes(data.pairUrl), 'raw T3 pairUrl must stay hidden in visible DOM')
  assert(!bodyText.includes(data.appUrl), 'raw T3 appUrl must stay hidden in visible DOM')
  return data
}

async function openT3Details(admin) {
  const details = admin.locator('.t3-sessions details')
  if (!(await details.evaluate(el => el.open))) {
    await admin.click('.t3-sessions summary')
  }
}

try {
  check('1. Health and T3 host security isolation checks')
  const anon = await browser.newContext()
  assert.equal((await anon.request.get(base + '/healthz')).status(), 200)
  assert.equal((await anon.request.get(t3Base + '/healthz')).status(), 200)
  const envRes = await anon.request.get(t3Base + '/.well-known/t3/environment')
  assert.equal(envRes.status(), 200)
  const envJson = await envRes.json()
  assert.equal(envJson.serverVersion, '0.1.18')

  // T3 host must never route to Orca /control login redirect
  const t3Control = await anon.request.get(t3Base + '/control', { maxRedirects: 0 })
  assert.equal(t3Control.status(), 200)
  assert(!(await t3Control.text()).includes('Agents Workspace'))

  // CSRF/CSWSH defenses on T3 host
  const badLogin = await anon.request.post(t3Base + '/api/auth/browser-session', {
    headers: { Origin: 'https://foreign.invalid', 'Content-Type': 'application/json' },
    data: { credential: 'invalid' }
  })
  assert.equal(badLogin.status(), 403)
  const badCookie = await anon.request.post(t3Base + '/api/auth/logout', {
    headers: { Origin: 'https://foreign.invalid', Cookie: 't3_session_3773_test=abc' }
  })
  assert.equal(badCookie.status(), 403)

  // Orca control T3 API rejects unauthenticated access
  assert.equal((await anon.request.get(base + '/control/t3/status')).status(), 403)
  assert.equal((await anon.request.post(base + '/control/t3/pair', {
    headers: { Origin: base },
    form: { csrf: 'invalid', value: t3Base }
  })).status(), 403)
  await anon.close()

  check('2. Admin login, T3 live status badge, layout check and pairing generation')
  const adminCtx = await browser.newContext({ viewport: { width: 1366, height: 960 } })
  const admin = await adminCtx.newPage()
  admin.setDefaultTimeout(30000)
  await admin.goto(base + '/login')
  await admin.fill('#pass', password)
  await admin.click('button')
  await admin.waitForURL(base + '/control')

  const statusRes = await adminCtx.request.get(base + '/control/t3/status')
  assert.equal(statusRes.status(), 200)
  assert.deepEqual(await statusRes.json(), { enabled: true, ready: true })
  await admin.waitForFunction(() => document.querySelector('#t3-live')?.classList.contains('online'))
  for (const width of [1366, 390, 320]) {
    await admin.setViewportSize({ width, height: 844 })
    assert(await admin.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  }

  const offer = await generateT3Link(admin)

  check('3. Redeem T3 pairing link in isolated browser and verify real WebSocket')
  const guestCtx = await browser.newContext({ viewport: { width: 1440, height: 960 } })
  const guest = await guestCtx.newPage()
  guest.setDefaultTimeout(40000)
  const sockets = []
  guest.on('websocket', sock => {
    const rec = { url: sock.url(), rx: 0, tx: 0 }
    sockets.push(rec)
    sock.on('framereceived', () => rec.rx++)
    sock.on('framesent', () => rec.tx++)
  })
  await guest.goto(offer.pairUrl)
  await guest.waitForFunction(() => !location.hash.includes('token='))
  await guest.waitForTimeout(3000)
  const cookies = await guestCtx.cookies(t3Base)
  assert(cookies.some(c => c.name.startsWith('t3_session_') && c.httpOnly), 'expected t3_session HttpOnly cookie')
  assert(sockets.some(s => s.url.startsWith(t3WsOrigin + '/ws') && (s.rx > 0 || s.tx > 0)), 'expected live T3 WS connection')
  const sessionInfo = await (await guestCtx.request.get(t3Base + '/api/auth/session')).json()
  assert.equal(sessionInfo.authenticated, true)

  check('4. Reject replay of consumed T3 pairing token')
  const replayCtx = await browser.newContext()
  const replayPage = await replayCtx.newPage()
  await replayPage.goto(offer.pairUrl)
  await replayPage.waitForTimeout(2000)
  const replaySession = await (await replayCtx.request.get(t3Base + '/api/auth/session')).json()
  assert.equal(replaySession.authenticated, false)
  await replayCtx.close()

  check('5. Create and revoke an unused T3 pairing link via /control')
  const unused = await generateT3Link(admin)
  await admin.reload()
  await openT3Details(admin)
  const revokePairingBtn = admin.locator(`.t3-sessions form[action="/control/t3/revoke-pairing"] button[value="${unused.id}"]`)
  assert.equal(await revokePairingBtn.count(), 1)
  await Promise.all([admin.waitForURL(base + '/control'), revokePairingBtn.click()])
  await admin.reload()
  await openT3Details(admin)
  assert.equal(await admin.locator(`.t3-sessions form[action="/control/t3/revoke-pairing"] button[value="${unused.id}"]`).count(), 0)

  const unusedCtx = await browser.newContext()
  const unusedPage = await unusedCtx.newPage()
  await unusedPage.goto(unused.pairUrl)
  await unusedPage.waitForTimeout(2000)
  const unusedSession = await (await unusedCtx.request.get(t3Base + '/api/auth/session')).json()
  assert.equal(unusedSession.authenticated, false)
  await unusedCtx.close()

  check('6. Revoke active T3 session via /control and confirm session loses access')
  const revokeSessionBtn = admin.locator('.t3-sessions form[action="/control/t3/revoke-session"] button').first()
  assert.equal(await revokeSessionBtn.count(), 1)
  await Promise.all([admin.waitForURL(base + '/control'), revokeSessionBtn.click()])
  const afterRevoke = await (await guestCtx.request.get(t3Base + '/api/auth/session')).json()
  assert.equal(afterRevoke.authenticated, false)
  await guestCtx.close()

  // Logout test admin session
  await admin.click('header button')
  await admin.waitForURL(base + '/login')
  await adminCtx.close()
  console.log('PASS: T3 Code dual-host isolation, pairing, WS, replay rejection, and session revocation')
} catch (err) {
  console.error('FAIL', step, err.name, err.message)
  process.exitCode = 1
} finally {
  await browser.close()
}
