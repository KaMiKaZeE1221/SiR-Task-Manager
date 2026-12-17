const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');

const backupPath = path.join(__dirname, '.smoke-persistence-backup.json');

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

async function main() {
  const stage = process.argv[2];
  assert(['write', 'verify'].includes(stage), 'Use smoke-persistence.js write or verify.');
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

  if (stage === 'write') {
    const result = await evaluate(`(async () => {
      const backup = {
        settings: state.settings,
        page: state.page,
        performanceResource: state.performanceResource,
        processFilter: state.processFilter,
        processSort: state.sort,
        historySort: state.historySort,
        detailSort: state.detailSort
      };
      state.settings.processColumns = ['name', 'gpu', 'cpu', 'memory', 'network'];
      state.settings.historyColumns = ['name', 'network', 'cpuSeconds'];
      state.settings.detailColumns = ['name', 'pid', 'gpu', 'memory', 'handles'];
      state.settings.tableColumnWidths = normalizeTableColumnWidths({
        processes: { name: 333 }, history: { name: 287 }, details: { name: 301 }
      });
      state.page = 'performance';
      state.performanceResource = 'memory';
      state.processFilter = 'apps';
      state.cpuGraphMode = 'cores';
      state.sort = { key: 'memory', direction: -1 };
      state.historySort = { key: 'name', direction: 1 };
      state.detailSort = { key: 'handles', direction: -1 };
      saveSettings();
      await window.pulse.updateUiSettings(state.settings);
      return { backup, profile: await window.pulse.getUiSettings() };
    })()`);
    assert(result.profile.lastPage === 'performance' && result.profile.performanceResource === 'memory' && result.profile.processFilter === 'apps', `The profile was not written: ${JSON.stringify(result)}`);
    fs.writeFileSync(backupPath, JSON.stringify(result.backup), 'utf8');
    console.log(JSON.stringify({ stage, saved: true }));
  } else {
    assert(fs.existsSync(backupPath), 'The persistence test backup is missing.');
    const backup = JSON.parse(fs.readFileSync(backupPath, 'utf8'));
    const result = await evaluate(`(async () => {
      const observed = {
        page: state.page,
        performanceResource: state.performanceResource,
        processFilter: state.processFilter,
        cpuGraphMode: state.cpuGraphMode,
        processColumns: state.settings.processColumns,
        historyColumns: state.settings.historyColumns,
        detailColumns: state.settings.detailColumns,
        widths: state.settings.tableColumnWidths,
        processSort: state.sort,
        historySort: state.historySort,
        detailSort: state.detailSort
      };
      const backup = ${JSON.stringify(backup)};
      if (backup) {
        state.settings = { ...state.settings, ...backup.settings };
        state.page = backup.page;
        state.performanceResource = backup.performanceResource;
        state.processFilter = backup.processFilter;
        state.sort = backup.processSort;
        state.historySort = backup.historySort;
        state.detailSort = backup.detailSort;
        localStorage.setItem('pulse.settings', JSON.stringify(state.settings));
        await window.pulse.updateUiSettings(state.settings);
      }
      return { observed, restored: Boolean(backup) };
    })()`);
    const expected = result.observed;
    assert(expected.page === 'performance' && expected.performanceResource === 'memory' && expected.processFilter === 'apps' && expected.cpuGraphMode === 'cores', `View choices did not survive restart: ${JSON.stringify(result)}`);
    assert(expected.processColumns.join(',') === 'name,gpu,cpu,memory,network' && expected.historyColumns.join(',') === 'name,network,cpuSeconds' && expected.detailColumns.join(',') === 'name,pid,gpu,memory,handles', `Columns did not survive restart: ${JSON.stringify(result)}`);
    assert(expected.widths.processes.name === 333 && expected.widths.history.name === 287 && expected.widths.details.name === 301, `Column widths did not survive restart: ${JSON.stringify(result)}`);
    assert(expected.processSort.key === 'memory' && expected.historySort.key === 'name' && expected.detailSort.key === 'handles' && result.restored, `Sort choices did not survive restart: ${JSON.stringify(result)}`);
    fs.unlinkSync(backupPath);
    console.log(JSON.stringify({ stage, persisted: true, restored: true }));
  }

  socket.close();
}

main().catch((error) => {
  console.error(error.stack || error.message);
  process.exitCode = 1;
});
