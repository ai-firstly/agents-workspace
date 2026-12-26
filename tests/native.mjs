// End-to-end native Orca (`orca://pair?code=...`) verification using isolated
// temporary ORCA_USER_DATA_PATH directories so the host's Orca profile is never touched.
// Never log passwords, pairing links, or device tokens.
import { chromium } from 'playwright'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import assert from 'node:assert/strict'

const execFileAsync = promisify(execFile)
const [base = 'http://localhost:18297', second] = process.argv.slice(2)
const orcaBin = process.env.ORCA_BIN || '/Applications/Orca.app/Contents/Resources/bin/orca'
const password = readFileSync(0, 'utf8').trim()
const wsOrigin = url => url.replace(/^http/, 'ws')

const tempProfiles = []
function makeProfile() {
  const dir = mkdtempSync(join(tmpdir(), 'orca-native-test-'))
  tempProfiles.push(dir)
  return dir
}

async function runOrca(profileDir, args, { expectFail = false } = {}) {
  const env = { ...process.env, ORCA_USER_DATA_PATH: profileDir }
  delete env.ORCA_PAIRING_CODE
  delete env.ORCA_ENVIRONMENT
  try {
    const { stdout } = await execFileAsync(orcaBin, args, { env, timeout: 30000 })
    if (expectFail) throw new Error(`Expected failure for orca ${args[0]}`)
    return JSON.parse(stdout)
  } catch (err) {
    if (expectFail) {
      return { failed: true, code: err.code }
    }
    throw new Error(`orca ${args[0]} failed (exit ${err.code})`)
  }
}

function decodeOffer(link) {
  assert(link.startsWith('orca://pair?code='), 'must start with orca://pair?code=')
  const b64 = link.slice('orca://pair?code='.length).replace(/-/g, '+').replace(/_/g, '/')
  const padded = b64 + '='.repeat((4 - (b64.length % 4)) % 4)
  return JSON.parse(Buffer.from(padded, 'base64').toString('utf8'))
}

function encodeOffer(obj) {
  const b64 = Buffer.from(JSON.stringify(obj), 'utf8')
    .toString('base64')
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/, '')
  return `orca://pair?code=${b64}`
}

const browser = await chromium.launch()
let step = 'startup'
const check = msg => { step = msg; console.log(msg) }
const createdDeviceIds = []
let domainChanged = false
let adminPage = null
let adminCtx = null

async function changeDomain(page, target) {
  await page.selectOption('select', target)
  await page.click('form.select button')
  await page.waitForFunction(url => document.querySelector('a.open')?.href === url, target + '/web-index.html')
}

async function generateNativeLink(page, expectedTarget) {
  const responsePromise = page.waitForResponse(r => r.url() === base + '/control/native-pair')
  await page.click('#generate-native')
  const res = await responsePromise
  assert.equal(res.status(), 200)
  const data = await res.json()
  assert.equal(data.target, expectedTarget)
  assert.equal(data.endpoint, wsOrigin(expectedTarget))
  assert(typeof data.deviceId === 'string' && data.deviceId.length > 0)
  const offer = decodeOffer(data.link)
  assert.equal(offer.v, 2)
  assert.equal(offer.endpoint, wsOrigin(expectedTarget))
  assert.equal(offer.scope, 'runtime')
  assert(typeof offer.deviceToken === 'string' && offer.deviceToken.length > 0)
  assert(typeof offer.publicKeyB64 === 'string' && offer.publicKeyB64.length > 0)
  assert.equal(offer.pairedDeviceId, data.deviceId)
  // Verify the UI shows destination address while keeping credentials hidden from DOM text
  const endpointText = await page.locator('#native-endpoint').innerText()
  assert(endpointText.includes(expectedTarget) && endpointText.includes(wsOrigin(expectedTarget)))
  const bodyText = await page.evaluate(() => document.body.innerText)
  assert(!bodyText.includes(offer.deviceToken), 'deviceToken must stay hidden in control UI')
  assert(!bodyText.includes(data.link), 'raw pairing secret must stay hidden in visible DOM text')
  createdDeviceIds.push(data.deviceId)
  return { ...data, offer }
}

async function revokeRuntimeDevice(page, deviceId) {
  await page.reload()
  const btn = page.locator(`.runtime-devices button[value="${deviceId}"]`)
  if ((await btn.count()) === 0) return false
  const details = page.locator('.runtime-devices details')
  if (!(await details.evaluate(el => el.open))) {
    await page.click('.runtime-devices summary')
  }
  await Promise.all([
    page.waitForURL(base + '/control'),
    btn.click()
  ])
  return true
}

try {
  check('1. Admin login and generate native orca://pair link for primary domain')
  adminCtx = await browser.newContext({ viewport: { width: 1366, height: 960 } })
  adminPage = await adminCtx.newPage()
  adminPage.setDefaultTimeout(30000)
  await adminPage.goto(base + '/login')
  await adminPage.fill('#pass', password)
  await adminPage.click('button')
  await adminPage.waitForURL(base + '/control')

  const first = await generateNativeLink(adminPage, base)

  check('2. Add server with real Orca CLI and run remote status/repo queries')
  const profile1 = makeProfile()
  const added1 = await runOrca(profile1, ['environment', 'add', '--name', 'e2e-primary', '--pairing-code', first.link, '--json'])
  assert.equal(added1.ok, true)
  assert.equal(added1.result.environment.endpoints[0].endpoint, wsOrigin(base))
  assert.equal(added1.result.environment.endpoints[0].deviceToken, undefined)

  const status1 = await runOrca(profile1, ['status', '--environment', 'e2e-primary', '--json'])
  assert.equal(status1.ok, true)
  assert(status1.result.runtime, 'expected runtime status object')
  console.log('Remote runtime:', JSON.stringify({
    appVersion: status1.result.runtime.appVersion,
    remoteUpdateSupport: status1.result.runtime.remoteUpdateSupport
  }))
  const repos1 = await runOrca(profile1, ['repo', 'list', '--environment', 'e2e-primary', '--json'])
  assert.equal(repos1.ok, true)
  assert(JSON.stringify(repos1.result).includes('workspace'))

  check('3. Reject replay of consumed pairing code and tampered pairing code')
  const profileReplay = makeProfile()
  const replayAdd = await runOrca(profileReplay, ['environment', 'add', '--name', 'e2e-replay', '--pairing-code', first.link, '--json'], { expectFail: true })
  assert.equal(replayAdd.failed, true)
  const replayStatus = await runOrca(profileReplay, ['status', '--pairing-code', first.link, '--json'], { expectFail: true })
  assert.equal(replayStatus.failed, true)

  const badLink = encodeOffer({ ...first.offer, deviceToken: 'invalid-token-000000000000000000000000' })
  const badStatus = await runOrca(profileReplay, ['status', '--pairing-code', badLink, '--json'], { expectFail: true })
  assert.equal(badStatus.failed, true)

  check('4. Verify paired native client cannot access admin routes or pairing admin RPC')
  const unauthCtx = await browser.newContext()
  try {
    const authHeaders = { Authorization: `Bearer ${first.offer.deviceToken}` }
    const ctrlRes = await unauthCtx.request.get(base + '/control', { maxRedirects: 0, headers: authHeaders })
    assert.equal(ctrlRes.status(), 303)
    assert.equal(ctrlRes.headers().location, '/login')
    const webRes = await unauthCtx.request.get(base + '/web-index.html', { maxRedirects: 0, headers: authHeaders })
    assert.equal(webRes.status(), 303)
    const csrf = await adminPage.locator('input[name=csrf]').first().inputValue()
    for (const path of ['/control/native-pair', '/control/revoke-runtime', '/control/domain', '/control/invite']) {
      const r = await unauthCtx.request.post(base + path, {
        headers: { Origin: base, ...authHeaders },
        form: { csrf, value: base }
      })
      assert.equal(r.status(), 403)
    }
  } finally {
    await unauthCtx.close()
  }
  const remoteAdminRpc = await runOrca(profile1, ['pair', 'devices', '--environment', 'e2e-primary', '--json'], { expectFail: true })
  assert.equal(remoteAdminRpc.failed, true)

  let secondOffer = null
  let profile2 = null
  if (second) {
    check('5. Verify domain switch invalidates unused native link and issues link for second domain')
    const unusedOnBase = await generateNativeLink(adminPage, base)
    await changeDomain(adminPage, second)
    domainChanged = true
    const unusedAfterSwitch = await runOrca(profileReplay, ['status', '--pairing-code', unusedOnBase.link, '--json'], { expectFail: true })
    assert.equal(unusedAfterSwitch.failed, true)

    secondOffer = await generateNativeLink(adminPage, second)
    profile2 = makeProfile()
    const added2 = await runOrca(profile2, ['environment', 'add', '--name', 'e2e-secondary', '--pairing-code', secondOffer.link, '--json'])
    assert.equal(added2.ok, true)
    assert.equal(added2.result.environment.endpoints[0].endpoint, wsOrigin(second))
    const status2 = await runOrca(profile2, ['status', '--environment', 'e2e-secondary', '--json'])
    assert.equal(status2.ok, true)

    check('6. Restore primary domain in control page')
    await changeDomain(adminPage, base)
    domainChanged = false
  }

  check('7. Revoke test native devices via /control and verify immediate disconnection/rejection')
  assert.equal(await revokeRuntimeDevice(adminPage, first.deviceId), true)
  const afterRevoke1 = await runOrca(profile1, ['status', '--environment', 'e2e-primary', '--json'], { expectFail: true })
  assert.equal(afterRevoke1.failed, true)
  if (secondOffer && profile2) {
    assert.equal(await revokeRuntimeDevice(adminPage, secondOffer.deviceId), true)
    const afterRevoke2 = await runOrca(profile2, ['status', '--environment', 'e2e-secondary', '--json'], { expectFail: true })
    assert.equal(afterRevoke2.failed, true)
  }

  // Logout test admin session
  await adminPage.click('header button')
  await adminPage.waitForURL(base + '/login')
  console.log('PASS: native Orca pairing, RPC, replay rejection, privilege isolation, domain switch, and revocation')
} catch (error) {
  console.error('FAIL', step, error.name, error.message)
  process.exitCode = 1
} finally {
  // Best-effort cleanup of domain selection and any remaining test device IDs
  try {
    if (adminPage && !adminPage.isClosed()) {
      if (domainChanged) {
        await adminPage.goto(base + '/control').catch(() => {})
        await changeDomain(adminPage, base).catch(() => {})
      }
      for (const id of createdDeviceIds) {
        await revokeRuntimeDevice(adminPage, id).catch(() => {})
      }
    }
  } catch {}
  await browser.close()
  for (const dir of tempProfiles) {
    rmSync(dir, { recursive: true, force: true })
  }
}
