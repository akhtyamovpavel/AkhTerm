// Node >=22. Run against trusted local AkhTerm sources. No network or real input.
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'
import { runInNewContext } from 'node:vm'
const html = readFileSync(new URL('../src/remote/pwa.html', import.meta.url), 'utf8')
function extract(from, to) {
  const start = html.indexOf(from)
  const end = html.indexOf(to, start)
  if (start < 0 || end < 0) throw new Error('Missing PWA handlers')
  return html.slice(start, end)
}
const items = new Map()
function widget(name) {
  if (!items.has(name)) {
    const element = { value: '', textContent: '' }
    element.classList = { contains(key) { return key === 'hide' && element.hidden }, add(key) { this.toggle(key, true) }, toggle(key, hide) { if (key === 'hide') element.hidden = hide } }
    items.set(name, element)
  }
  return items.get(name)
}
const requests = []
const client = {
  $: widget, activePaneId: null, pendingFile: null, sendingPrompt: false,
  statusData: { panes: [
    { pane_id: '1', tab_title: 'A', state: 'waiting' },
    { pane_id: '2', tab_title: 'B', state: 'waiting' }
  ] },
  clearPendingUpload() {}, closeLightbox() {}, startStream() {}, loadPaneArtifacts() {},
  api(path, body) {
    const request = Promise.withResolvers()
    requests.push({ path, body, ...request })
    return request.promise
  }
}
runInNewContext(extract('async function loadPaneDiff()', 'function fmtBytes(')
  + extract('function renderPaneHeader()', 'function clearPendingUpload('), client)
const opening = client.openPane('1')
client.renderTail({ pane_id: '1', seq: 9, state: 'working', lines: ['A working'] })
requests[0].resolve({ pane_id: '1', seq: 8, state: 'waiting', approval_id: 'old', lines: ['A?'] })
await opening
assert.equal(widget('paneTail').textContent, 'A working')
assert.equal(widget('approvalBar').hidden, true)
client.renderTail({ pane_id: '1', seq: 10, state: 'waiting', approval_id: 'A1', lines: ['Approve A?'] })
assert.equal(widget('approvalBar').hidden, false)
widget('promptInput').value = 'Draft for A'
client.closePane()
const next = client.openPane('2')
assert.equal(widget('paneTail').textContent, '')
assert.equal(widget('promptInput').value, '')
requests[1].reject(new Error('offline'))
await next
await client.approve('yes')
assert.equal(requests.length, 2)
assert.equal(widget('approvalBar').hidden, true)
const again = client.openPane('1')
assert.equal(widget('promptInput').value, 'Draft for A')
requests[2].resolve({ pane_id: '1', seq: 11, state: 'waiting', approval_id: 'A2', lines: ['New A?'] })
await again
const reply = client.approve('yes')
assert.equal(requests[3].path, '/api/v1/panes/1/approve')
assert.equal(requests[3].body.approval_id, 'A2')
await client.approve('yes')
assert.equal(requests.length, 4)
requests[3].resolve({})
await reply
const sending = client.sendPrompt()
widget('promptInput').value = 'Second draft'
requests[4].reject(new Error('offline'))
await sending
assert.equal(widget('promptInput').value, 'Second draft')
const pending = client.openPane('1')
client.closePane()
const latest = client.openPane('1')
requests[6].resolve({ pane_id: '1', seq: 12, state: 'working', lines: ['current'] })
await latest
requests[5].resolve({ pane_id: '1', seq: 13, state: 'working', lines: ['old visit'] })
await pending
assert.equal(widget('paneTail').textContent, 'current')
const loading = client.loadPaneDiff()
client.closePane()
const other = client.openPane('2')
requests[7].resolve({ diff: 'file for pane 1' })
await loading
assert.equal(widget('paneDiffPre').hidden, true)
assert.equal(widget('paneDiffPre').textContent, '')
requests[8].resolve({ pane_id: '2', seq: 1, state: 'idle', lines: ['B'] })
await other
