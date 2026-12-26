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
  let timer, notice, link = '', nativeLink = ''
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
  window.addEventListener('pagehide', () => { clear(); clearNative() })
  window.addEventListener('pageshow', e => { if (e.persisted) location.reload() })
  byId('copy').onclick = () => { if (link) copy(link) }
  byId('copy-native').onclick = () => { if (nativeLink) copy(nativeLink) }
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
  byId('all').onsubmit = () => confirm('退出包括当前浏览器在内的所有网关浏览器会话，并作废未使用的浏览器邀请？（不影响已配对的原生 Orca 设备）')
  fetch('/healthz').then(r => {
    byId('live').textContent = r.ok ? '服务在线' : '正在启动'
    byId('live').classList.toggle('online', r.ok)
  }).catch(() => { byId('live').textContent = '连接中断' })
}
