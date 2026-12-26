// Use an isolated test service for domain changes. No trace, HAR, credential
// screenshots or raw Playwright exceptions (they can include invitation URLs).
import { chromium } from 'playwright'
import { readFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'
const [base = 'http://localhost:18297', second] = process.argv.slice(2)
const password = readFileSync(0,'utf8').trim()
const browser = await chromium.launch()
let step = 'startup'
const check = msg => { step = msg; console.log(msg) }
const ws = url => url.replace(/^http/, 'ws')
const book = '/web-index.html'
async function change(admin, target) {
  await admin.selectOption('select',target)
  await admin.click('form.select button')
  await admin.waitForFunction(url => document.querySelector('a.open')?.href === url, target+book)
}
async function invite(admin,target) {
  const response = admin.waitForResponse(r => r.url()===base+'/control/invite')
  await admin.click('#generate')
  const res = await response
  assert.equal(res.status(),200)
  const {link} = await res.json()
  assert(link.startsWith(target+'/join#') && !link.includes('?'))
  await admin.waitForFunction(()=>document.querySelector('#qr')?.naturalWidth>0)
  return link
}
async function terminal(page) {
  check('Open workspace and send a real shell command')
  await page.keyboard.press('Escape')
  const rows = page.getByText('workspace',{exact:true})
  await rows.nth(1).click()
  const terminal=page.locator('.xterm').first()
  await terminal.waitFor()
  await page.waitForFunction(()=>document.body.innerText.includes('projects/workspace$'))
  await page.getByRole('button',{name:'Close',exact:true}).last().click({timeout:800}).catch(()=>{})
  await page.keyboard.press('Escape')
  await terminal.click({force:true})
  const marker = 'ok'+randomUUID().slice(0,7)
  const command = 'test -z "$ORCA_ADMIN_PASSWORD$RAILWAY_PROJECT_ID" && test "$(id -un)" = orca && printf "verified-%s\\n" '+marker
  await page.locator('.xterm-helper-textarea').first().focus()
  await page.keyboard.type('  ',{delay:160})
  await page.keyboard.insertText(command)
  await page.keyboard.press('Enter')
  await page.waitForFunction(text=>document.body.innerText.includes(text),'verified-'+marker)
}
async function testGuest(admin,target,runShell) {
  check('Generate and redeem a short-lived link in an isolated browser')
  const ids = () => admin.locator('.devices button').evaluateAll(ns=>ns.map(n=>n.value))
  const previous = await ids()
  const link = await invite(admin,target)
  const ctx = await browser.newContext({viewport:{width:1440,height:960}})
  const page = await ctx.newPage()
  page.setDefaultTimeout(40000)
  const sockets=[]
  let pairs = 0
  page.on('response',r=>{
    if (r.url()===target+'/pair') {pairs++; console.log('Pair POST',r.status())}
  })
  page.on('websocket',socket=>{
    sockets.push({url:socket.url(),rx:0,tx:0})
    const record=sockets.at(-1)
    socket.on('framereceived',()=>record.rx++)
    socket.on('framesent',()=>record.tx++)
  })
  const ticket = new URL(link).hash.slice(1)
  if (second) {
    const wrong = target===second ? base : second
    const bad = await ctx.request.post(wrong+'/redeem',{headers:{Origin:wrong},form:{ticket}})
    assert.equal(bad.status(),403)
  }
  await page.goto(link)
  await page.waitForURL(target+book)
  await page.getByText('workspace',{exact:true}).first().waitFor()
  assert(page.url()===target+book)
  const saved = await page.evaluate(()=>JSON.parse(localStorage.getItem('orca.web.runtimeEnvironment.v1')).endpoints.map(e=>e.endpoint))
  assert.deepEqual(saved,[ws(target)])
  assert(sockets.length && sockets.every(s=>s.url===ws(target)+'/?orca-client=web'))
  assert(sockets.some(s=>s.tx>2 && s.rx>2))
  check('Reject ticket replay, management access and foreign origins')
  const r = await browser.newContext()
  assert.equal((await r.request.post(target+'/redeem',{headers:{Origin:target},form:{ticket}})).status(),403)
  await r.close()
  assert.equal((await ctx.request.get(target+'/control')).status(),403)
  const form = {csrf:await admin.locator('input[name=csrf]').first().inputValue(),value:target}
  assert.equal((await ctx.request.post(target+'/control/domain',{headers:{Origin:target}, form})).status(),403)
  assert.equal((await ctx.request.post(target+'/control/invite',{headers:{Origin:target}, form})).status(),403)
  assert.equal((await ctx.request.post(target+'/control/native-pair',{headers:{Origin:target}, form})).status(),403)
  assert.equal((await ctx.request.post(target+'/control/revoke-runtime',{headers:{Origin:target}, form})).status(),403)
  check('Reload clean bookmark and verify RPC traffic without a second pairing')
  sockets.length=0
  await page.reload()
  await page.getByText('workspace',{exact:true}).first().waitFor()
  assert(page.url()===target+book)
  assert.equal(pairs,1)
  assert(sockets.some(s=>s.rx>2 && s.tx>2))
  if (runShell) await terminal(page)
  check('Revoke the exact new browser and verify its bookmark loses access')
  await admin.reload()
  const added = (await ids()).filter(id=>!previous.includes(id))
  assert.equal(added.length,1)
  await admin.click('.devices summary')
  await admin.click('.devices button[value="'+added[0]+'"]')
  const revoked = await ctx.request.get(target+book,{maxRedirects:0})
  assert.equal(revoked.status(),303)
  assert.equal(revoked.headers().location,'/login')
  await ctx.close()
}
try {
  check('Health, anonymous access and origin protection')
  const ctx=await browser.newContext({viewport:{width:1366,height:960}})
  const get=(path,headers={})=>ctx.request.get(base+path,{maxRedirects:0,headers})
  assert.equal((await get('/healthz')).status(),200)
  for (const url of ['/control',book]) {
    const res=await get(url)
    assert.equal(res.status(),303)
    assert.equal(res.headers().location,'/login')
  }
  assert.equal((await get('/assets/anything.js')).status(),401)
  assert.equal((await get('/control',{Origin:'https://other.invalid'})).status(),403)
  assert.equal((await ctx.request.post(base+'/control/invite',{form:{csrf:'invalid'}})).status(),403)
  const admin=await ctx.newPage()
  admin.setDefaultTimeout(30000)
  check('Administrator authentication and desktop/mobile layout')
  await admin.goto(base+'/login')
  await admin.fill('#pass',password)
  await admin.click('button')
  await admin.waitForURL(base+'/control')
  for (const width of [1366,390,320]) {
    await admin.setViewportSize({width,height:844})
    assert(await admin.evaluate(()=>document.documentElement.scrollWidth<=innerWidth))
  }
  const csrf=await admin.locator('input[name=csrf]').first().inputValue()
  const form={csrf,value:'https://other.invalid'}
  const post = origin=>ctx.request.post(base+'/control/domain',{headers:{Origin:origin},form})
  assert.equal((await post('https://other.invalid')).status(),403)
  assert.equal((await post(base)).status(),400)
  assert.equal((await post(base)).status(),403)
  await admin.reload()
  await testGuest(admin,base,true)
  if(second) {
    check('Switch public domain, redeem there and restore original domain')
    const cancelled = await invite(admin,base)
    await change(admin,second)
    try {
      const res=await get(book)
      assert.equal(res.headers().location.replace(/#$/,''),second+book)
      await testGuest(admin,second,false)
    } finally {await change(admin,base)}
    assert.equal((await ctx.request.post(base+'/redeem',{headers:{Origin:base},form:{ticket:new URL(cancelled).hash.slice(1)}})).status(),403)
  }
  check('Administrator logout')
  await admin.click('header button')
  await admin.waitForURL(base+'/login')
  assert.equal((await get('/control')).status(),303)
  console.log('PASS')
} catch(error) {
  console.error('FAIL',step,error.name,String(error.stack).match(/browser\.mjs:\d+/)?.[0])
  process.exitCode=1
} finally {await browser.close()}
