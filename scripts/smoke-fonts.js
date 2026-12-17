const http = require('node:http');

const getJson = (url) => new Promise((resolve, reject) => {
  http.get(url, (response) => {
    let body = '';
    response.on('data', (chunk) => { body += chunk; });
    response.on('end', () => { try { resolve(JSON.parse(body)); } catch (error) { reject(error); } });
  }).on('error', reject);
});

const assert = (condition, message) => { if (!condition) throw new Error(message); };

async function main() {
  const targets = await getJson('http://127.0.0.1:9223/json');
  const target = targets.find((entry) => entry.title === 'Pulse' && entry.type === 'page');
  assert(target, 'Pulse DevTools target was not found.');

  const socket = new WebSocket(target.webSocketDebuggerUrl);
  const pending = new Map();
  let nextId = 0;
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (!message.id || !pending.has(message.id)) return;
    const handlers = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) handlers.reject(new Error(message.error.message));
    else handlers.resolve(message.result);
  };
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });

  const evaluate = async (expression) => {
    const id = ++nextId;
    const response = await new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
    });
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text);
    return response.result.value;
  };

  const result = await evaluate(`(async () => {
    navigate('settings');
    const ids=['fontSize','tableTextSize','navigationTextSize','secondaryTextSize'];
    const controls=ids.map((id) => ({
      id,
      values:[...document.getElementById(id).options].map((option) => option.value),
      labels:[...document.getElementById(id).options].map((option) => option.textContent.trim())
    }));
    const previous={font:state.settings.fontSize,table:state.settings.tableTextSize,navigation:state.settings.navigationTextSize,secondary:state.settings.secondaryTextSize};
    applyFontSize('16',false);
    applyTextAreaSize('table','16',false);
    applyTextAreaSize('navigation','16',false);
    applyTextAreaSize('secondary','16',false);
    const settingsSizes={
      overall:parseFloat(getComputedStyle(document.querySelector('.setting-row strong')).fontSize),
      navigation:parseFloat(getComputedStyle(document.querySelector('.nav-item')).fontSize),
      secondary:parseFloat(getComputedStyle(document.querySelector('.setting-row span')).fontSize),
      controlHeight:document.querySelector('#fontSize').getBoundingClientRect().height,
      rowHeight:document.querySelector('#fontSize').closest('.setting-row').getBoundingClientRect().height,
      switchWidth:document.querySelector('.switch').getBoundingClientRect().width,
      switchHeight:document.querySelector('.switch').getBoundingClientRect().height,
      buttonHeight:document.querySelector('.button').getBoundingClientRect().height
    };
    navigate('processes');
    renderProcesses();
    const steamClassification=state.snapshot.processes.filter((process)=>/^steam(?:#\d+)?$/i.test(process.name)).map((process)=>({pid:process.pid,name:process.name,isApp:process.isApp}));
    const started=performance.now();
    for(let index=0;index<5;index+=1) renderProcesses();
    const averageRenderMs=(performance.now()-started)/5;
    const processSizes={
      table:parseFloat(getComputedStyle(document.querySelector('#processRows td')).fontSize),
      secondary:parseFloat(getComputedStyle(document.querySelector('#processRows .process-text span')).fontSize),
      rowHeight:document.querySelector('#processRows tr').getBoundingClientRect().height,
      viewportOverflow:document.documentElement.scrollWidth-innerWidth,
      cpuBars:document.querySelectorAll('#processRows .usage-bar').length,
      appIconLefts:[...document.querySelectorAll('#processRows tr[data-process-group="apps"] .process-icon')].map((icon)=>Math.round(icon.getBoundingClientRect().left)),
      expandable:document.querySelectorAll('#processRows tr[data-process-group="apps"] .process-group-toggle:not(.is-placeholder)').length,
      placeholders:document.querySelectorAll('#processRows tr[data-process-group="apps"] .process-group-toggle.is-placeholder').length
    };
    const legacy={
      overall:(applyFontSize('xlarge',false),document.documentElement.dataset.fontSize),
      table:(applyTextAreaSize('table','46',false),document.documentElement.dataset.tableTextSize)
    };
    applyFontSize(previous.font,false);
    applyTextAreaSize('table',previous.table,false);
    applyTextAreaSize('navigation',previous.navigation,false);
    applyTextAreaSize('secondary',previous.secondary,false);
    renderProcesses();
    return {controls,settingsSizes,processSizes,steamClassification,legacy,averageRenderMs,runtimeVersion:state.behavior.version,displayedVersion:document.querySelector('#aboutVersion').textContent};
  })()`);

  const expected = JSON.stringify(['4', '6', '8', '10', '12', '14', '16']);
  assert(result.controls.length === 4 && result.controls.every((control) => JSON.stringify(control.values) === expected && control.labels.every((label) => label.endsWith('px'))), `Font choices are incorrect: ${JSON.stringify(result.controls)}`);
  assert([result.settingsSizes.overall,result.settingsSizes.navigation,result.settingsSizes.secondary].every((size) => size === 16), `Settings typography did not reach 16px: ${JSON.stringify(result.settingsSizes)}`);
  assert(result.settingsSizes.controlHeight >= 34 && result.settingsSizes.controlHeight <= 40 && result.settingsSizes.rowHeight >= 60 && result.settingsSizes.switchWidth === 34 && result.settingsSizes.switchHeight === 18 && result.settingsSizes.buttonHeight === 34, `16px controls changed shape or became clipped: ${JSON.stringify(result.settingsSizes)}`);
  assert(result.processSizes.table === 16 && result.processSizes.secondary === 16 && result.processSizes.rowHeight >= 55 && result.processSizes.cpuBars === 0, `Process rows or CPU cells are incorrect at 16px: ${JSON.stringify(result.processSizes)}`);
  assert(result.processSizes.appIconLefts.length > 0 && new Set(result.processSizes.appIconLefts).size === 1 && result.processSizes.expandable > 0 && result.processSizes.placeholders > 0, `App rows do not reserve a consistent expander slot: ${JSON.stringify(result.processSizes)}`);
  assert(result.processSizes.viewportOverflow <= 2, `Large fonts overflowed the app viewport: ${JSON.stringify(result.processSizes)}`);
  assert(result.steamClassification.every((process) => process.isApp), `Steam was classified as a background process: ${JSON.stringify(result.steamClassification)}`);
  assert(result.legacy.overall === '16' && result.legacy.table === '16', `Legacy font choices were not migrated: ${JSON.stringify(result.legacy)}`);
  assert(result.runtimeVersion === '0.9.22' && result.displayedVersion === 'Preview 0.9.22', `Packaged version metadata is incorrect: ${JSON.stringify({runtimeVersion:result.runtimeVersion,displayedVersion:result.displayedVersion})}`);
  socket.close();
  process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
}

main().catch((error) => {
  process.stderr.write(`${error.stack || error.message}\n`);
  process.exitCode = 1;
});
