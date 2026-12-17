const http = require('node:http');
const { version } = require('../package.json');

const getJson = (url) => new Promise((resolve, reject) => {
  http.get(url, (response) => {
    let body = '';
    response.on('data', (chunk) => { body += chunk; });
    response.on('end', () => {
      try { resolve(JSON.parse(body)); } catch (error) { reject(error); }
    });
  }).on('error', reject);
});

const assert = (condition, message) => { if (!condition) throw new Error(message); };
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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

  const backup = await evaluate(`JSON.stringify({
    page: state.page,
    settings: state.settings,
    performanceResource: state.performanceResource,
    processFilter: state.processFilter,
    processSort: state.sort,
    historySort: state.historySort,
    detailSort: state.detailSort
  })`);

  try {
    const identity = await evaluate(`({ version: state.behavior.version, packaged: state.behavior.packaged })`);
    assert(identity.version === version, `Expected version ${version}, received ${identity.version}.`);
    if (process.env.PULSE_ALLOW_DEV !== '1') assert(identity.packaged, 'The focused table smoke test must run against a packaged build.');

    await evaluate(`navigate('performance')`);
    const hardware = await evaluate(`(async () => {
      const deadline = performance.now() + 15000;
      while (performance.now() < deadline) {
        if ((state.staticInfo.disks || []).length && (state.staticInfo.gpu || []).length) break;
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
      return {
        disks: (state.staticInfo.disks || []).length,
        gpus: (state.staticInfo.gpu || []).length,
        diskButtons: document.querySelectorAll('#diskResources [data-resource^="disk-"]').length,
        gpuButtons: document.querySelectorAll('#gpuResources [data-resource^="gpu-"]').length
      };
    })()`);
    assert(hardware.disks > 0 && hardware.gpus > 0 && hardware.diskButtons === hardware.disks && hardware.gpuButtons === hardware.gpus, `Performance hardware discovery failed: ${JSON.stringify(hardware)}`);
    await evaluate(`(() => {
      state.settings.historyColumns = [...defaultHistoryColumns];
      state.settings.detailColumns = [...defaultDetailColumns];
      state.settings.tableColumnWidths.history = {};
      state.settings.tableColumnWidths.details = {};
      renderTableHeader('history');
      renderTableHeader('details');
      renderHistory();
      renderDetails();
    })()`);

    await evaluate(`navigate('details')`);
    const details = await evaluate(`(async () => {
      const header = document.querySelector('#detailHeader th');
      header.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 300, clientY: 220 }));
      const opened = state.columnManagerTable === 'details' && !document.querySelector('#columnManager').classList.contains('hidden');
      const options = document.querySelectorAll('#columnOptions .column-option').length;
      const gpu = document.querySelector('[data-column-id="gpu"] input');
      gpu.checked = true;
      gpu.dispatchEvent(new Event('change', { bubbles: true }));
      const added = Boolean(document.querySelector('#detailHeader [data-table-column="gpu"]'));
      const memory = document.querySelector('#detailHeader [data-table-column="memory"]');
      const before = memory.getBoundingClientRect().width;
      memory.querySelector('[data-column-resizer]').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: 100 }));
      document.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 140 }));
      document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, clientX: 140 }));
      const after = document.querySelector('#detailHeader [data-table-column="memory"]').getBoundingClientRect().width;
      const saved = state.settings.tableColumnWidths.details.memory;
      const source=document.querySelector('#detailHeader [data-table-column="name"]');
      const target=document.querySelector('#detailHeader [data-table-column="pid"]');
      const transfer=new DataTransfer();
      source.dispatchEvent(new DragEvent('dragstart',{bubbles:true,dataTransfer:transfer}));
      const targetRect=target.getBoundingClientRect();
      target.dispatchEvent(new DragEvent('dragover',{bubbles:true,dataTransfer:transfer,clientX:targetRect.right-1}));
      target.dispatchEvent(new DragEvent('drop',{bubbles:true,dataTransfer:transfer,clientX:targetRect.right-1}));
      const savedOrder=[...state.settings.detailColumns];
      const dragged=savedOrder.indexOf('name')===savedOrder.indexOf('pid')+1;
      const draggableTables=['processHeader','historyHeader','detailHeader'].every((id)=>[...document.querySelectorAll('#'+id+' th')].every((node)=>node.draggable));
      await new Promise((resolve)=>setTimeout(resolve,100));
      const persisted=(await window.pulse.getUiSettings()).detailColumns;
      const dragPersisted=JSON.stringify(persisted)===JSON.stringify(savedOrder);
      return { opened, options, expectedOptions:detailColumnDefinitions.length, added, before, after, saved, dragged, savedOrder, draggableTables, dragPersisted };
    })()`);
    assert(details.opened && details.options === details.expectedOptions && details.added && details.saved > details.before + 20 && details.after > details.before + 20 && details.dragged && details.draggableTables && details.dragPersisted, `Details column test failed: ${JSON.stringify(details)}`);

    await evaluate(`navigate('history')`);
    await delay(250);
    const history = await evaluate(`(() => {
      const defaultHeaders = [...document.querySelectorAll('#historyHeader th')].map((node) => node.dataset.tableColumn);
      const sortKeys = [];
      for (const key of ['name', 'cpuSeconds', 'peakMemory', 'network']) {
        document.querySelector('#historyHeader [data-sort="' + key + '"]').click();
        sortKeys.push(state.historySort.key);
      }
      const header = document.querySelector('#historyHeader th');
      header.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 320, clientY: 230 }));
      const opened = state.columnManagerTable === 'history' && !document.querySelector('#columnManager').classList.contains('hidden');
      const options = document.querySelectorAll('#columnOptions .column-option').length;
      const pid = document.querySelector('[data-column-id="pid"] input');
      pid.checked = true;
      pid.dispatchEvent(new Event('change', { bubbles: true }));
      const added = Boolean(document.querySelector('#historyHeader [data-table-column="pid"]'));
      const peak = document.querySelector('#historyHeader [data-table-column="peakMemory"]');
      const before = peak.getBoundingClientRect().width;
      peak.querySelector('[data-column-resizer]').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: 100 }));
      document.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 145 }));
      document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, clientX: 145 }));
      const after = document.querySelector('#historyHeader [data-table-column="peakMemory"]').getBoundingClientRect().width;
      const saved = state.settings.tableColumnWidths.history.peakMemory;
      return {
        defaultHeaders,
        sortKeys,
        observed: document.querySelector('#historyHeader').textContent.includes('Observed'),
        opened,
        options,
        expectedOptions:historyColumnDefinitions.length,
        added,
        before,
        after,
        saved
      };
    })()`);
    assert(history.defaultHeaders.join(',') === 'name,cpuSeconds,peakMemory,network', `Unexpected App History defaults: ${JSON.stringify(history)}`);
    assert(history.sortKeys.join(',') === 'name,cpuSeconds,peakMemory,network' && !history.observed, `App History sorting/Observed test failed: ${JSON.stringify(history)}`);
    assert(history.opened && history.options === history.expectedOptions && history.added && history.saved > history.before + 20 && history.after > history.before + 20, `App History column test failed: ${JSON.stringify(history)}`);

    console.log(JSON.stringify({ identity, hardware, details, history }, null, 2));
  } finally {
    await evaluate(`(async () => {
      const backup = JSON.parse(${JSON.stringify(backup)});
      state.settings = { ...state.settings, ...backup.settings };
      state.settings.processColumns = normalizeProcessColumns(backup.settings.processColumns);
      state.settings.historyColumns = normalizeTableColumns(backup.settings.historyColumns, 'history');
      state.settings.detailColumns = normalizeTableColumns(backup.settings.detailColumns, 'details');
      state.settings.tableColumnWidths = normalizeTableColumnWidths(backup.settings.tableColumnWidths);
      state.performanceResource = backup.performanceResource;
      state.processFilter = backup.processFilter;
      state.sort = backup.processSort;
      state.historySort = backup.historySort;
      state.detailSort = backup.detailSort;
      localStorage.setItem('pulse.settings', JSON.stringify(state.settings));
      await window.pulse.updateUiSettings(state.settings);
      for (const table of ['processes', 'history', 'details']) renderTableHeader(table);
      renderProcesses();
      renderHistory();
      renderDetails();
      navigate(backup.page);
    })()`);
    socket.close();
  }
}

main().catch((error) => {
  console.error(error.stack || error.message);
  process.exitCode = 1;
});
