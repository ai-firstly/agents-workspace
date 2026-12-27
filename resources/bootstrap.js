// Ignore fragments supplied by third parties. Only an authenticated same-origin
// POST can supply the official client with a matching runtime offer.
history.replaceState(null, '', '/web-index.html')
const endpoint = location.origin.replace(/^http/, 'ws')
const key = 'orca.web.runtimeEnvironment.v1'
try {
  let saved
  try { saved = JSON.parse(localStorage.getItem(key)) } catch {}
  if (!saved?.endpoints?.length || !saved.endpoints.every(e => e.endpoint === endpoint)) {
    const response = await fetch('/pair', {
      method: 'POST', body: new URLSearchParams({csrf: '@nonce'}), redirect: 'error'
    })
    if (!response.ok) throw Error()
    const offer = await response.text()
    history.replaceState(null, '', '#pairing=' + encodeURIComponent(offer))
  }
  await import('@asset_base@entry')
} catch {
  history.replaceState(null, '', '/web-index.html')
  document.body.textContent = '无法连接工作区。请稍后刷新，或向管理员获取新链接。'
}
