const http = require('node:http');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawn } = require('node:child_process');
const expectedVersion = require('../package.json').version;

const port = Number(process.env.PULSE_DEBUG_PORT || 9237);
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const assert = (condition, message) => { if (!condition) throw new Error(message); };
const getJson = (url) => new Promise((resolve, reject) => {
  http.get(url, (response) => {
    let body = '';
    response.on('data', (chunk) => { body += chunk; });
    response.on('end', () => { try { resolve(JSON.parse(body)); } catch (error) { reject(error); } });
  }).on('error', reject);
});

async function connect() {
  let targets = [];
  for (let attempt = 0; attempt < 100; attempt += 1) {
    try { targets = await getJson(`http://127.0.0.1:${port}/json`); } catch {}
    if (targets.some((entry) => entry.title === 'Pulse' && entry.type === 'page')) break;
    await delay(100);
  }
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
  return { socket, evaluate };
}

async function main() {
  const helperDirectory = fs.mkdtempSync(path.join(os.tmpdir(), 'pulse-scheduling-'));
  const helperExecutable = path.join(helperDirectory, 'PulseSchedulingHelper.exe');
  fs.copyFileSync(process.execPath, helperExecutable);
  const helper = spawn(helperExecutable, ['-e', 'setInterval(()=>{},1000)'], { windowsHide: true, stdio: 'ignore' });
  const { socket, evaluate } = await connect();
  const pid = helper.pid;
  try {
    const startup = await evaluate(`navigate('processes'); (async()=>{const deadline=performance.now()+15000; while((!state.snapshot||!state.behavior.version)&&performance.now()<deadline) await new Promise(r=>setTimeout(r,100)); return {snapshot:Boolean(state.snapshot),version:state.behavior.version};})()`);
    assert(startup.snapshot && startup.version === expectedVersion, `Pulse ${expectedVersion} did not initialise correctly: ${JSON.stringify(startup)}`);
    const backup = await evaluate(`JSON.stringify({columns:state.settings.processColumns,widths:state.settings.tableColumnWidths.processes})`);
    const columns = await evaluate(`(async()=>{applyTableColumns('processes',[...state.settings.processColumns.filter(id=>!['priority','affinity'].includes(id)),'priority','affinity']); await refreshSnapshot(true); const deadline=performance.now()+15000; while(!state.snapshot.processes.some(p=>p.priority&&p.affinityMask)&&performance.now()<deadline) await new Promise(r=>setTimeout(r,100)); return {headers:[...document.querySelectorAll('#processHeader th')].map(node=>node.dataset.tableColumn), rows:state.snapshot.processes.filter(p=>p.priority&&p.affinityMask).length};})()`);
    assert(columns.headers.includes('priority') && columns.headers.includes('affinity'), `Scheduling columns are missing: ${JSON.stringify(columns)}`);
    assert(columns.rows > 0, 'The process snapshot did not include priority and affinity values.');

    const initial = await evaluate(`window.pulse.getProcessScheduling(${pid})`);
    const modal = await evaluate(`(async()=>{const promise=openAffinityModal(${pid}); const immediate=!document.querySelector('#affinityModal').classList.contains('hidden'); await promise; return {immediate,path:state.affinityTarget.path,priority:document.querySelector('#affinityPriority').value,cores:document.querySelectorAll('#affinityCores input').length};})()`);
    assert(modal.immediate && modal.path && modal.cores > 0, `The scheduling dialog did not open immediately with live data: ${JSON.stringify(modal)}`);
    const applied = await evaluate(`(async()=>{document.querySelectorAll('#affinityCores input').forEach((input,index)=>{input.checked=index===0}); document.querySelector('#affinityPriority').value='BelowNormal'; document.querySelector('#persistentAffinity').checked=true; document.querySelector('#persistentPriority').checked=true; await applyAffinitySelection(); return window.pulse.getProcessScheduling(${pid});})()`);
    assert(applied.priority === 'BelowNormal' && applied.cores.length === 1 && applied.cores[0] === 0 && applied.affinityPersistent && applied.priorityPersistent, `Scheduling was not applied and saved: ${JSON.stringify(applied)}`);

    const overrideCore = initial.logicalProcessors > 1 ? 1 : 0;
    execFileSync('powershell.exe', ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', `$p=Get-Process -Id ${pid} -ErrorAction Stop; $p.PriorityClass='Normal'; $p.ProcessorAffinity=[IntPtr]::new([long]${1 << overrideCore})`], { windowsHide: true });
    await delay(6500);
    const restored = await evaluate(`window.pulse.getProcessScheduling(${pid})`);
    assert(restored.priority === 'BelowNormal' && restored.cores.length === 1 && restored.cores[0] === 0, `Persistent scheduling was not restored: ${JSON.stringify(restored)}`);

    const properties = await evaluate(`(async()=>{const promise=showProcessDetails(${pid}); const immediate=!document.querySelector('#detailModal').classList.contains('hidden'); await promise; const entries=Object.fromEntries([...document.querySelectorAll('#detailList>div')].map(node=>[node.querySelector('dt').textContent,node.querySelector('dd').textContent])); const deadline=performance.now()+8000; while(!document.querySelector('#detailAvatar img')&&performance.now()<deadline) await new Promise(r=>setTimeout(r,100)); return {immediate,entries,icon:Boolean(document.querySelector('#detailAvatar img'))};})()`);
    assert(properties.immediate && properties.icon && properties.entries['CPU affinity'] && properties.entries['CPU affinity'] !== 'Unavailable', `Process properties are incomplete: ${JSON.stringify(properties)}`);

    const networkTraffic = await evaluate(`(()=>{
      const backup={enabled:state.settings.networkToolsEnabled,driver:state.networkDriver,connections:state.networkConnections,traffic:state.networkTraffic,snapshot:state.snapshot,search:state.search,limit:state.networkLimit};
      state.settings.networkToolsEnabled=true; state.networkDriver={...state.networkDriver,running:true}; state.search=''; state.networkLimit=30;
      state.networkConnections=[
        {pid:900001,rootPid:900001,processName:'Managed.exe',rootName:'Managed.exe',path:'C:\\\\Managed.exe',rootPath:'C:\\\\Managed.exe',isApp:true,rootIsApp:true,protocol:'TCP',localAddress:'127.0.0.1',localPort:1001,remoteAddress:'127.0.0.1',remotePort:2001,state:'Established'},
        {pid:900002,rootPid:900002,processName:'Bypass.exe',rootName:'Bypass.exe',path:'C:\\\\Bypass.exe',rootPath:'C:\\\\Bypass.exe',isApp:true,rootIsApp:true,protocol:'TCP',localAddress:'127.0.0.1',localPort:1002,remoteAddress:'127.0.0.1',remotePort:2002,state:'Established'}
      ];
      state.networkTraffic=[{path:'C:\\\\Managed.exe',downloadBps:1024,uploadBps:512,downloadBytes:4096,uploadBytes:2048}];
      state.snapshot={processes:[{pid:900001,networkReceived:9999,networkSent:9999},{pid:900002,networkReceived:2048,networkSent:256}]};
      renderNetworkConnections();
      const result=Object.fromEntries(state.networkRenderedGroups.map(group=>[group.name,{download:group.download,upload:group.upload}]));
      Object.assign(state,{networkDriver:backup.driver,networkConnections:backup.connections,networkTraffic:backup.traffic,snapshot:backup.snapshot,search:backup.search,networkLimit:backup.limit}); state.settings.networkToolsEnabled=backup.enabled;
      return result;
    })()`);
    assert(networkTraffic['Managed.exe']?.download === 1024 && networkTraffic['Managed.exe']?.upload === 512 && networkTraffic['Bypass.exe']?.download === 2048 && networkTraffic['Bypass.exe']?.upload === 256, `Packet-engine traffic fallback regressed: ${JSON.stringify(networkTraffic)}`);

    const steamGrouping = await evaluate(`(async()=>{
      await window.pulse.updateUiSettings({networkToolsEnabled:true});
      const connections=await window.pulse.getNetworkConnections();
      await window.pulse.updateUiSettings({networkToolsEnabled:false});
      const steam=connections.filter(item=>/^steam/i.test(item.processName)||/^steam/i.test(item.rootName));
      return {count:steam.length,roots:[...new Set(steam.map(item=>item.rootName))],explorerRoots:steam.filter(item=>/^explorer$/i.test(item.rootName)).length};
    })()`);
    if (steamGrouping.count) assert(!steamGrouping.explorerRoots && steamGrouping.roots.some((name) => /^steam$/i.test(name)), `Steam was grouped under the Windows shell: ${JSON.stringify(steamGrouping)}`);

    await evaluate(`(async()=>{const initial=${JSON.stringify(initial)}; await window.pulse.setProcessScheduling({pid:${pid},cores:initial.cores,priority:initial.priority,persistentAffinity:false,persistentPriority:false}); return true;})()`);
    await evaluate(`(()=>{const backup=JSON.parse(${JSON.stringify(backup)}); state.settings.processColumns=normalizeProcessColumns(backup.columns); state.settings.tableColumnWidths.processes=backup.widths||{}; saveSettings(); renderTableHeader('processes'); renderProcesses(); return true;})()`);
    console.log(JSON.stringify({ columns, modal, applied: { priority: applied.priority, cores: applied.cores }, restored: { priority: restored.priority, cores: restored.cores }, properties, networkTraffic, steamGrouping }, null, 2));
  } finally {
    try {
      if (!helper.killed) helper.kill();
      await Promise.race([new Promise((resolve) => helper.once('exit', resolve)), delay(2000)]);
    } catch {}
    socket.close();
    try { fs.rmSync(helperDirectory, { recursive: true, force: true }); } catch {}
  }
}

main().catch((error) => { console.error(error.stack || error.message); process.exitCode = 1; });
