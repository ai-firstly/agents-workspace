'use strict'
const byId = id => document.getElementById(id)
const post = (url, fields) => fetch(url, {
  method: 'POST', redirect: 'error', body: new URLSearchParams(fields)
})
if (location.pathname === '/join') {
  const ticket = location.hash.slice(1)
  history.replaceState(null, '', '/join')
  document.addEventListener('DOMContentLoaded', async () => {
    if (document.prerendering) await new Promise(resolve => document.addEventListener('prerenderingchange', resolve, {once: true}))
    try {
      if (!/^[A-Za-z0-9_-]{43}$/.test(ticket)) throw Error()
      if (!(await post('/redeem', { ticket })).ok) throw Error()
      location.replace('/web-index.html')
    } catch {
      byId('status').textContent = '链接无效、已过期或已使用。请管理员重新生成。'
    }
  })
} else if (location.pathname === '/control') {
  let timer, notice, link = '', nativeLink = '', t3PairUrl = '', t3AppUrl = ''
  const toast = text => {
    clearTimeout(notice)
    byId('toast').textContent = text
    byId('toast').hidden = false
    notice = setTimeout(() => { byId('toast').hidden = true }, 3000)
  }
  async function copy(value) {
    try {
      await navigator.clipboard.writeText(value)
      toast('已复制到剪贴板')
    } catch { window.prompt('请手动复制，勿分享给他人', value) }
  }
  document.querySelectorAll('[data-copy]').forEach(button => {
    button.onclick = () => copy(button.parentElement.querySelector('a').href)
  })
  function clear() {
    clearInterval(timer)
    byId('ticket').hidden = true
    byId('qr').removeAttribute('src')
    link = ''
  }
  function clearNative() {
    byId('native-offer').hidden = true
    byId('native-endpoint').textContent = ''
    nativeLink = ''
  }
  function clearT3() {
    const offer = byId('t3-offer')
    if (!offer) return
    offer.hidden = true
    byId('t3-qr').removeAttribute('src')
    byId('t3-endpoint').textContent = ''
    t3PairUrl = ''
    t3AppUrl = ''
  }
  window.addEventListener('pagehide', () => { clear(); clearNative(); clearT3() })
  window.addEventListener('pageshow', e => { if (e.persisted) location.reload() })
  byId('copy').onclick = () => { if (link) copy(link) }
  byId('copy-native').onclick = () => { if (nativeLink) copy(nativeLink) }
  const copyT3Url = byId('copy-t3-url')
  if (copyT3Url) copyT3Url.onclick = () => { if (t3PairUrl) copy(t3PairUrl) }
  const copyT3App = byId('copy-t3-app')
  if (copyT3App) copyT3App.onclick = () => { if (t3AppUrl) copy(t3AppUrl) }
  const generate = byId('generate')
  generate.onclick = async () => {
    clear()
    generate.disabled = true
    try {
      const response = await post('/control/invite', {
        csrf: document.querySelector('[name=csrf]').value, value: generate.dataset.base
      })
      if (!response.ok) throw Error()
      const data = await response.json()
      document.querySelectorAll('[name=csrf]').forEach(t => { t.value = data.csrf })
      link = data.link
      byId('qr').src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(data.qr)
      byId('ticket').hidden = false
      const until = Date.now() + 120000
      const update = () => {
        const seconds = Math.ceil((until - Date.now()) / 1000)
        if (seconds <= 0) { clear(); toast('链接已过期') }
        else byId('remaining').textContent = seconds + ' 秒后失效'
      }
      timer = setInterval(update, 1000)
      update()
    } catch { toast('请刷新控制台后重试') }
    finally { generate.disabled = false }
  }
  const generateNative = byId('generate-native')
  generateNative.onclick = async () => {
    clearNative()
    generateNative.disabled = true
    try {
      const response = await post('/control/native-pair', {
        csrf: document.querySelector('[name=csrf]').value, value: generateNative.dataset.base
      })
      if (!response.ok) throw Error()
      const data = await response.json()
      document.querySelectorAll('[name=csrf]').forEach(t => { t.value = data.csrf })
      nativeLink = data.link
      byId('native-endpoint').textContent = data.target + '（' + data.endpoint + '）'
      byId('native-offer').hidden = false
      toast('已生成原生 Orca 访问链接')
    } catch { toast('生成失败，请刷新控制台或待运行时就绪后重试') }
    finally { generateNative.disabled = false }
  }
  const generateT3 = byId('generate-t3')
  if (generateT3) {
    generateT3.onclick = async () => {
      clearT3()
      generateT3.disabled = true
      try {
        const response = await post('/control/t3/pair', {
          csrf: document.querySelector('[name=csrf]').value, value: generateT3.dataset.base
        })
        if (!response.ok) throw Error()
        const data = await response.json()
        document.querySelectorAll('[name=csrf]').forEach(t => { t.value = data.csrf })
        t3PairUrl = data.pairUrl
        t3AppUrl = data.appUrl
        byId('t3-qr').src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(data.qr)
        byId('t3-endpoint').textContent = data.target
        byId('t3-offer').hidden = false
        toast('已生成 T3 Code 配对链接')
      } catch { toast('生成失败，请刷新控制台或待 T3 Code 就绪后重试') }
      finally { generateT3.disabled = false }
    }
  }
  byId('all').onsubmit = () => confirm('退出包括当前浏览器在内的所有网关浏览器会话，并作废未使用的浏览器邀请？（不影响已配对的原生 Orca 或 T3 Code 设备）')
  const t3Live = byId('t3-live')
  fetch('/healthz').then(r => {
    byId('live').textContent = t3Live ? (r.ok ? 'Orca 在线' : 'Orca 正在启动') : (r.ok ? '服务在线' : '正在启动')
    byId('live').classList.toggle('online', r.ok)
  }).catch(() => { byId('live').textContent = t3Live ? 'Orca 连接中断' : '连接中断' })
  if (t3Live) {
    fetch('/control/t3/status').then(r => r.ok ? r.json() : Promise.reject()).then(data => {
      t3Live.textContent = data.ready ? 'T3 Code 在线' : 'T3 Code 正在启动'
      t3Live.classList.toggle('online', Boolean(data.ready))
    }).catch(() => { t3Live.textContent = 'T3 Code 连接中断'; t3Live.classList.remove('online') })
  }
}
