const http = require('node:http');
const expectedVersion = require('../package.json').version;

const getJson = (url) => new Promise((resolve, reject) => {
  http.get(url, (response) => {
    let body = '';
    response.on('data', (chunk) => { body += chunk; });
    response.on('end', () => { try { resolve(JSON.parse(body)); } catch (error) { reject(error); } });
  }).on('error', reject);
});

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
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

  await evaluate(`navigate('processes')`);
  await evaluate(`(async () => { const deadline=performance.now()+20000; while(performance.now()<deadline) { const portrait=document.querySelector('#accountImage'); if(state.snapshot && document.querySelectorAll('#processRows tr[data-pid]').length && document.querySelectorAll('#processRows .process-icon img').length && portrait?.naturalWidth>=96) return true; await new Promise((resolve)=>setTimeout(resolve,100)); } return false; })()`);
  const initial = await evaluate(`({
    page: state.page,
    rows: document.querySelectorAll('#processRows tr[data-pid]').length,
    icons: document.querySelectorAll('#processRows .process-icon img').length,
    accentColors: [...document.querySelectorAll('[data-accent]')].map((node) => getComputedStyle(node).backgroundColor),
    collapsed: document.querySelector('.app-shell').classList.contains('sidebar-collapsed'),
    accountImage: !document.querySelector('#accountImage').classList.contains('hidden'),
    accountImageWidth: document.querySelector('#accountImage').naturalWidth,
    summaryOrder: [...document.querySelectorAll('#page-processes .metric-head > span')].map((node) => node.textContent),
    summaryDetails: [...document.querySelectorAll('#page-processes .metric-detail')].map((node) => node.textContent),
    summaryGpuPercent: document.querySelector('#summaryGpu').textContent,
    networkMetrics: ['summaryNetwork','summaryNetworkDetail'].map((id) => { const node=document.getElementById(id); const style=getComputedStyle(node); return { text:node.textContent, fontSize:parseFloat(style.fontSize), fontWeight:Number(style.fontWeight), top:node.getBoundingClientRect().top }; }),
    summaryGraphTops: [...document.querySelectorAll('#page-processes .metric-card .mini-chart')].map((node) => node.getBoundingClientRect().top),
    gpuCorePercent: Math.max(0,Math.min(100,gpuMetrics(0,state.staticInfo.gpu?.[0]).utilization)).toFixed(0)+'%',
    summaryLabelWeights: [...document.querySelectorAll('#page-processes .metric-head > span, #page-processes .metric-detail')].map((node) => Number(getComputedStyle(node).fontWeight)),
    cpuSource: state.snapshot.cpuSource,
    backgroundRows: document.querySelectorAll('#processRows tr[data-process-group="background"]').length,
    backgroundPaging: !document.querySelector('#processPagination').classList.contains('hidden'),
    groups: [...document.querySelectorAll('#processRows .process-group-row strong')].map((node) => node.textContent),
    processColumns: [...document.querySelectorAll('#processHeader th')].map((node) => node.dataset.processColumn),
    processGpuValues: [...document.querySelectorAll('#processRows [data-process-cell="gpu"]')].slice(0, 10).map((node) => node.textContent),
    processGpuTelemetry: state.snapshot.processes.every((process) => Object.hasOwn(process, 'gpu')),
    processParentTelemetry: state.snapshot.processes.every((process) => Object.hasOwn(process, 'parentPid')),
    summaryFontSizes: [...document.querySelectorAll('#page-processes .metric-head > span, #page-processes .metric-detail')].map((node) => parseFloat(getComputedStyle(node).fontSize)),
    searchVisible: !document.querySelector('#globalSearchBox').classList.contains('hidden'),
    removedToolbarControls: !document.querySelector('#refreshButton') && !document.querySelector('#moreButton')
  })`);
  assert(initial.rows > 0, 'The process table did not render.');
  assert(initial.icons > 0, 'No native process icons rendered.');
  assert(initial.accountImage && initial.accountImageWidth >= 96, `The real account portrait did not render (${initial.accountImageWidth}px).`);
  assert(new Set(initial.accentColors).size === 4, 'Accent choices do not show four distinct colours.');
  assert(initial.summaryOrder.join(',') === 'CPU,Memory,GPU,Network', 'Process cards are not ordered CPU, Memory, GPU, Network.');
  assert(initial.summaryDetails.every((value) => value && !value.includes('—')), 'A process summary card is missing its requested detail.');
  assert(Math.abs(parseFloat(initial.summaryGpuPercent) - parseFloat(initial.gpuCorePercent)) <= 5 && /Used .+ · Free /.test(initial.summaryDetails[2]), `The GPU card is not showing core usage with VRAM details: ${JSON.stringify({summaryGpuPercent:initial.summaryGpuPercent,gpuCorePercent:initial.gpuCorePercent,detail:initial.summaryDetails[2]})}`);
  assert(initial.networkMetrics.every((metric) => /B\/s/.test(metric.text)) && initial.networkMetrics[0].fontSize === initial.networkMetrics[1].fontSize && initial.networkMetrics[0].fontWeight === initial.networkMetrics[1].fontWeight && Math.abs(initial.networkMetrics[0].top-initial.networkMetrics[1].top) <= 1, `Download and upload are not aligned or styled equally: ${JSON.stringify(initial.networkMetrics)}`);
  assert(Math.max(...initial.summaryGraphTops)-Math.min(...initial.summaryGraphTops) <= 1, `Process summary graphs do not share a baseline: ${JSON.stringify(initial.summaryGraphTops)}`);
  assert(initial.summaryLabelWeights.every((weight) => weight >= 600), `Process summary labels are not readable enough: ${JSON.stringify(initial.summaryLabelWeights)}`);
  assert(initial.cpuSource === 'Windows Processor Utility', `CPU usage is not using the Task Manager-aligned Windows utility counter: ${initial.cpuSource}`);
  assert(initial.backgroundRows <= 20 && initial.backgroundPaging, `Background processes were not initially limited to 20: ${JSON.stringify(initial)}`);
  assert(initial.groups.includes('Apps') && initial.groups.includes('Background processes'), 'Processes are not grouped into Apps and Background processes.');
  assert(initial.processColumns.join(',') === 'name,pid,cpu,gpu,memory,disk,network,status', `The default process columns are incorrect: ${initial.processColumns}`);
  assert(initial.processGpuValues.length > 0 && initial.processGpuTelemetry, 'Per-process GPU core telemetry did not render.');
  assert(initial.processParentTelemetry, 'Process telemetry did not include parent PID data for app grouping.');
  assert(Math.min(...initial.summaryFontSizes) >= 10, `Process summary typography is still too small: ${initial.summaryFontSizes}`);
  assert(initial.searchVisible && initial.removedToolbarControls, `The Processes search or simplified toolbar is incorrect: ${JSON.stringify({page:initial.page,searchVisible:initial.searchVisible,removedToolbarControls:initial.removedToolbarControls})}`);
  const processGrouping = await evaluate(`(async () => {
    const toggle=document.querySelector('#processRows .process-group-toggle:not(.is-placeholder)');
    if(!toggle) return {available:false};
    const parent=toggle.closest('tr');
    const parentPid=Number(parent.dataset.pid);
    const parentSecondary=parent.querySelector('.process-text span')?.textContent || '';
    toggle.click();
    await new Promise((resolve)=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    const children=[...document.querySelectorAll('#processRows tr[data-process-group="app-child"]')];
    const childPids=children.map((row)=>Number(row.dataset.pid));
    const expanded=document.querySelector('#processRows tr[data-pid="'+parentPid+'"] .process-group-toggle')?.classList.contains('expanded');
    document.querySelector('#processRows tr[data-pid="'+parentPid+'"] .process-group-toggle')?.click();
    const appIconLefts=[...document.querySelectorAll('#processRows tr[data-process-group="apps"] .process-icon')].map((icon)=>Math.round(icon.getBoundingClientRect().left));
    return {available:true,parentPid,parentSecondary,expanded,childCount:children.length,uniqueChildren:new Set(childPids).size,childPids,appIconLefts};
  })()`);
  assert(processGrouping.available && processGrouping.childCount > 0 && processGrouping.childCount === processGrouping.uniqueChildren && /processes/.test(processGrouping.parentSecondary) && new Set(processGrouping.appIconLefts).size === 1, `App child-process grouping or icon alignment failed: ${JSON.stringify(processGrouping)}`);
  const propertiesIconControls = await evaluate(`(async () => {
    const row=document.querySelector('#processRows tr[data-process-group="apps"]');
    if(!row) return {available:false};
    const pid=Number(row.dataset.pid);
    await showProcessDetails(pid);
    const status=document.querySelector('#detailIconStatus');
    const choose=document.querySelector('#chooseProcessIcon');
    const reset=document.querySelector('#resetProcessIcon');
    document.querySelector('[data-close-detail]').click();
    return {available:true,status:status?.textContent || '',choosePresent:Boolean(choose),resetPresent:Boolean(reset),chooseEnabled:!choose?.disabled,closed:document.querySelector('#detailModal').classList.contains('hidden')};
  })()`);
  assert(propertiesIconControls.available && propertiesIconControls.choosePresent && propertiesIconControls.resetPresent && propertiesIconControls.chooseEnabled && propertiesIconControls.closed && !/Loading/.test(propertiesIconControls.status), `Properties icon controls failed: ${JSON.stringify(propertiesIconControls)}`);
  const processPaging = await evaluate(`(() => { const before=document.querySelectorAll('#processRows tr[data-process-group="background"]').length; const button=document.querySelector('#showMoreBackground'); const available=!button.classList.contains('hidden'); if(available) button.click(); const after=document.querySelectorAll('#processRows tr[data-process-group="background"]').length; state.backgroundProcessLimit=pageSize; renderProcesses(); return {before,after,available}; })()`);
  if (processPaging.available) assert(processPaging.after > processPaging.before && processPaging.after <= 40, `Background process paging failed: ${JSON.stringify(processPaging)}`);
  const refreshCadence = await evaluate(`(async () => {
    const originalInterval = state.interval;
    const originalPauseWhenHidden = state.settings.pauseWhenHidden;
    const originalProcessColumns = [...state.settings.processColumns];
    state.settings.pauseWhenHidden = false;
    state.settings.processColumns = originalProcessColumns.filter((column) => column !== 'gpu');
    state.interval = 0;
    scheduleRefresh();
    const settleDeadline = performance.now() + 15000;
    while ((state.refreshing || state.gpuRefreshing || state.iconRefreshes) && performance.now() < settleDeadline) await new Promise((resolve) => setTimeout(resolve, 25));
    state.interval = 1000;
    scheduleRefresh();
    const updates = [];
    let lastTimestamp = state.snapshot.timestamp;
    const started = performance.now();
    while (performance.now() - started < 5600) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      if (state.snapshot.timestamp !== lastTimestamp) {
        updates.push(performance.now() - started);
        lastTimestamp = state.snapshot.timestamp;
      }
    }
    state.interval = originalInterval;
    state.settings.pauseWhenHidden = originalPauseWhenHidden;
    state.settings.processColumns = originalProcessColumns;
    renderProcessHeader();
    renderProcesses();
    scheduleRefresh();
    const gaps = updates.slice(1).map((value, index) => value - updates[index]);
    return { updates, gaps, average: gaps.length ? gaps.reduce((sum, value) => sum + value, 0) / gaps.length : 0 };
  })()`);
  if (process.env.PULSE_SKIP_CADENCE !== '1') assert(refreshCadence.updates.length >= 4 && refreshCadence.updates[0] <= 2200 && refreshCadence.average <= 1300 && refreshCadence.gaps.slice(1).every((gap) => gap <= 2200), `The sustained 1-second refresh cadence drifted: ${JSON.stringify(refreshCadence)}`);
  const processTelemetry = await evaluate(`({
    networkCells: [...document.querySelectorAll('#processRows .network-cell')].slice(0, 20).map((node) => node.textContent),
    diskCells: [...document.querySelectorAll('#processRows .disk-cell')].slice(0, 20).map((node) => node.textContent),
    appIcons: state.snapshot.processes.filter((process) => process.isApp).map((process) => { const pid=Number(process.pid); const icon=state.processIcons.get(pid) || ''; let signature=2166136261; for(let index=0;index<icon.length;index+=1){ signature^=icon.charCodeAt(index); signature=Math.imul(signature,16777619); } return { pid, name:process.name, icon:Boolean(icon), signature:String(icon.length)+':'+String(signature>>>0), attempts:state.iconAttempts.get(pid) || 0 }; }),
    retryCache: state.iconAttempts instanceof Map,
    ioDirections: (() => {
      const down=document.querySelector('.network-down'); const up=document.querySelector('.network-up');
      const read=document.querySelector('.disk-read'); const write=document.querySelector('.disk-write');
      const style=(node) => ({ color:getComputedStyle(node).color, fontSize:parseFloat(getComputedStyle(node).fontSize), arrow:getComputedStyle(node,'::before').content, arrowSize:parseFloat(getComputedStyle(node,'::before').fontSize) });
      return { down:style(down), up:style(up), read:style(read), write:style(write) };
    })(),
    renderMs: (() => { const started = performance.now(); renderProcesses(); return performance.now() - started; })()
  })`);
  assert(processTelemetry.networkCells.length > 0 && processTelemetry.networkCells.every((value) => /B\/s/.test(value) && !value.includes('undefined')), 'Per-process network cells do not show valid download and upload rates.');
  assert(processTelemetry.diskCells.length > 0 && processTelemetry.diskCells.every((value) => (value.match(/B\/s/g) || []).length === 2 && !value.includes('undefined')), 'Per-process disk cells do not show valid read and write rates.');
  assert(processTelemetry.retryCache && processTelemetry.appIcons.length > 0 && processTelemetry.appIcons.every((process) => process.icon), `One or more visible apps did not resolve an icon after bounded retries: ${JSON.stringify(processTelemetry.appIcons)}`);
  const sharedAppIcons = Object.values(processTelemetry.appIcons.reduce((groups, process) => { (groups[process.signature] ||= []).push(process.name); return groups; }, {})).filter((names) => new Set(names.map((name) => name.replace(/#\d+$/,'').toLowerCase())).size >= 3);
  assert(!sharedAppIcons.length, `Unrelated applications are sharing a generic executable icon: ${JSON.stringify(sharedAppIcons)}`);
  const pulseIconConsistency = await evaluate(`(async () => { const processes=state.snapshot.processes.filter((process)=>String(process.name).replace(/#\\d+$/,'').toLowerCase()==='pulse'); const icons=await window.pulse.getProcessIcons(processes.map((process)=>({pid:Number(process.pid),isApp:Boolean(process.isApp)}))); return processes.map((process)=>{ const icon=icons[process.pid] || ''; let signature=2166136261; for(let index=0;index<icon.length;index+=1){signature^=icon.charCodeAt(index);signature=Math.imul(signature,16777619);} return {pid:Number(process.pid),name:process.name,resolved:Boolean(icon),signature:String(icon.length)+':'+String(signature>>>0)}; }); })()`);
  if (pulseIconConsistency.length) assert(pulseIconConsistency.every((process) => process.resolved) && new Set(pulseIconConsistency.map((process) => process.signature)).size === 1, `Pulse application and helper processes do not share the real Pulse icon: ${JSON.stringify(pulseIconConsistency)}`);
  assert(processTelemetry.ioDirections.down.color !== processTelemetry.ioDirections.up.color && processTelemetry.ioDirections.down.color === processTelemetry.ioDirections.read.color && processTelemetry.ioDirections.up.color === processTelemetry.ioDirections.write.color && processTelemetry.ioDirections.down.arrow.includes('↓') && processTelemetry.ioDirections.up.arrow.includes('↑') && processTelemetry.ioDirections.read.arrow.includes('↓') && processTelemetry.ioDirections.write.arrow.includes('↑') && Object.values(processTelemetry.ioDirections).every((item) => item.fontSize >= 12 && item.arrowSize >= 16), `Process I/O direction styling is unclear: ${JSON.stringify(processTelemetry.ioDirections)}`);
  assert(processTelemetry.renderMs < 150, `Incremental process render was too slow (${processTelemetry.renderMs.toFixed(1)} ms).`);
  const tableCustomizationBackup = await evaluate(`JSON.stringify({ processColumns:state.settings.processColumns, historyColumns:state.settings.historyColumns, detailColumns:state.settings.detailColumns, tableColumnWidths:state.settings.tableColumnWidths })`);
  const processColumns = await evaluate(`(() => {
    const first=document.querySelector('#processHeader th');
    first.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:260,clientY:240}));
    const menu=document.querySelector('#columnManager');
    const opened=!menu.classList.contains('hidden');
    const options=document.querySelectorAll('#columnOptions .column-option').length;
    const threads=document.querySelector('[data-column-id="threads"] input');
    threads.checked=true;
    threads.dispatchEvent(new Event('change',{bubbles:true}));
    const added=Boolean(document.querySelector('#processHeader [data-process-column="threads"]'));
    const orderBefore=[...state.settings.processColumns];
    document.querySelector('[data-column-id="threads"] [data-column-move="up"]').click();
    const orderAfter=[...state.settings.processColumns];
    const nameHeader=document.querySelector('#processHeader [data-table-column="name"]');
    const widthBefore=nameHeader.getBoundingClientRect().width;
    nameHeader.querySelector('[data-column-resizer]').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,button:0,clientX:100}));
    document.dispatchEvent(new PointerEvent('pointermove',{bubbles:true,clientX:145}));
    document.dispatchEvent(new PointerEvent('pointerup',{bubbles:true,clientX:145}));
    const widthAfter=document.querySelector('#processHeader [data-table-column="name"]').getBoundingClientRect().width;
    const savedWidth=state.settings.tableColumnWidths.processes.name;
    document.querySelector('#resetProcessColumns').click();
    return {opened,options,added,moved:orderAfter.indexOf('threads')<orderBefore.indexOf('threads'),resized:savedWidth>widthBefore+20,savedWidth,renderedWidth:widthAfter,reset:[...state.settings.processColumns],widthsReset:Object.keys(state.settings.tableColumnWidths.processes).length===0};
  })()`);
  assert(processColumns.opened && processColumns.options === 14 && processColumns.added && processColumns.moved && processColumns.resized && processColumns.savedWidth >= 150 && processColumns.widthsReset && processColumns.reset.join(',') === 'name,pid,cpu,gpu,memory,disk,network,status', `Process column manager failed: ${JSON.stringify(processColumns)}`);

  await evaluate(`navigate('details')`);
  await delay(800);
  const details = await evaluate(`(() => {
    const header=document.querySelector('#detailHeader th');
    header.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:300,clientY:220}));
    const opened=state.columnManagerTable==='details'&&!document.querySelector('#columnManager').classList.contains('hidden');
    const options=document.querySelectorAll('#columnOptions .column-option').length;
    const gpu=document.querySelector('[data-column-id="gpu"] input'); gpu.checked=true; gpu.dispatchEvent(new Event('change',{bubbles:true}));
    const added=Boolean(document.querySelector('#detailHeader [data-table-column="gpu"]'));
    const memory=document.querySelector('#detailHeader [data-table-column="memory"]'); const before=memory.getBoundingClientRect().width;
    memory.querySelector('[data-column-resizer]').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,button:0,clientX:100}));
    document.dispatchEvent(new PointerEvent('pointermove',{bubbles:true,clientX:140})); document.dispatchEvent(new PointerEvent('pointerup',{bubbles:true,clientX:140}));
    const after=document.querySelector('#detailHeader [data-table-column="memory"]').getBoundingClientRect().width; const savedWidth=state.settings.tableColumnWidths.details.memory;
    document.querySelector('#resetProcessColumns').click();
    return { rows:document.querySelectorAll('#detailRows tr[data-pid]').length, more:!document.querySelector('#showMoreDetails').classList.contains('hidden'), opened, options, added, resized:savedWidth>before+20, savedWidth, renderedWidth:after, reset:state.settings.detailColumns.join(','), widthsReset:Object.keys(state.settings.tableColumnWidths.details).length===0 };
  })()`);
  assert(details.rows <= 20, 'The Details view rendered more than 20 initial rows.');
  assert(details.more, 'The Details view did not offer Show more.');
  assert(details.opened && details.options === 14 && details.added && details.resized && details.widthsReset && details.reset === 'name,pid,cpu,memory,threads,handles,priority', `Details column customization failed: ${JSON.stringify(details)}`);

  await evaluate(`navigate('history')`);
  await delay(2500);
  const history = await evaluate(`(() => {
    const defaultHeaders=[...document.querySelectorAll('#historyHeader th')].map((node)=>node.dataset.tableColumn);
    const sortKeys=[];
    for(const key of ['name','cpuSeconds','peakMemory','network']) { document.querySelector('#historyHeader [data-sort="'+key+'"]').click(); sortKeys.push(state.historySort.key); }
    const first=document.querySelector('#historyHeader th'); first.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:320,clientY:230}));
    const opened=state.columnManagerTable==='history'&&!document.querySelector('#columnManager').classList.contains('hidden');
    const options=document.querySelectorAll('#columnOptions .column-option').length;
    const pid=document.querySelector('[data-column-id="pid"] input'); pid.checked=true; pid.dispatchEvent(new Event('change',{bubbles:true}));
    const added=Boolean(document.querySelector('#historyHeader [data-table-column="pid"]'));
    const peak=document.querySelector('#historyHeader [data-table-column="peakMemory"]'); const before=peak.getBoundingClientRect().width;
    peak.querySelector('[data-column-resizer]').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,button:0,clientX:100}));
    document.dispatchEvent(new PointerEvent('pointermove',{bubbles:true,clientX:145})); document.dispatchEvent(new PointerEvent('pointerup',{bubbles:true,clientX:145}));
    const after=document.querySelector('#historyHeader [data-table-column="peakMemory"]').getBoundingClientRect().width; const savedWidth=state.settings.tableColumnWidths.history.peakMemory;
    document.querySelector('#resetProcessColumns').click();
    return { rows:document.querySelectorAll('#historyRows tr[data-history-name]').length, total:state.history.size, more:!document.querySelector('#showMoreHistory').classList.contains('hidden'), showAll:Boolean(document.querySelector('#showAllHistory')), defaultHeaders, observed:document.querySelector('#historyHeader').textContent.includes('Observed'), sortKeys, opened, options, added, resized:savedWidth>before+20, savedWidth, renderedWidth:after, reset:state.settings.historyColumns.join(','), widthsReset:Object.keys(state.settings.tableColumnWidths.history).length===0 };
  })()`);
  assert(history.rows <= 20, 'App history rendered more than 20 initial rows.');
  assert(history.showAll, 'App history does not provide a Show all option.');
  assert(history.defaultHeaders.join(',') === 'name,cpuSeconds,peakMemory,network' && !history.observed && history.sortKeys.join(',') === 'name,cpuSeconds,peakMemory,network', `App history sorting or default columns are incorrect: ${JSON.stringify(history)}`);
  assert(history.opened && history.options === 10 && history.added && history.resized && history.widthsReset && history.reset === 'name,cpuSeconds,peakMemory,network', `App history column customization failed: ${JSON.stringify(history)}`);
  if (history.total > 20) {
    assert(history.more, 'App history did not offer Show more.');
    await evaluate(`document.querySelector('#showMoreHistory').click()`);
    const moreHistory = await evaluate(`document.querySelectorAll('#historyRows tr').length`);
    assert(moreHistory > history.rows && moreHistory <= 40, 'App history Show more did not add the next 20 rows.');
  }
  await evaluate(`(() => { const backup=JSON.parse(${JSON.stringify(tableCustomizationBackup)}); state.settings.processColumns=normalizeProcessColumns(backup.processColumns); state.settings.historyColumns=normalizeTableColumns(backup.historyColumns,'history'); state.settings.detailColumns=normalizeTableColumns(backup.detailColumns,'details'); state.settings.tableColumnWidths=normalizeTableColumnWidths(backup.tableColumnWidths); saveSettings(); for(const table of ['processes','history','details']) renderTableHeader(table); renderProcesses(); renderHistory(); renderDetails(); })()`);

  await evaluate(`navigate('services')`);
  await delay(2500);
  const firstServices = await evaluate(`(() => { const prior=state.settings.tableTextSize; applyTextAreaSize('table','16',false); const status=document.querySelector('#serviceRows .status-pill'); const result={ rows:document.querySelectorAll('#serviceRows tr[data-service]').length, total:state.services.length, more:!document.querySelector('#showMoreServices').classList.contains('hidden'), openButton:Boolean(document.querySelector('#openWindowsServices')), statusFont:status?parseFloat(getComputedStyle(status).fontSize):0 }; applyTextAreaSize('table',prior,false); return result; })()`);
  assert(firstServices.rows <= 20, 'The services view rendered more than 20 initial rows.');
  assert(firstServices.openButton && firstServices.statusFont === 16, `Windows Services action or scalable status text is unavailable: ${JSON.stringify(firstServices)}`);
  if (firstServices.total > 20) assert(firstServices.more, 'The services view did not offer Show more.');
  await evaluate(`document.querySelector('#showMoreServices').click()`);
  const moreServices = await evaluate(`document.querySelectorAll('#serviceRows tr[data-service]').length`);
  if (firstServices.total > 20) assert(moreServices > firstServices.rows && moreServices <= 40, 'Show more did not add the next 20-service page.');

  const networkFeature = await evaluate(`(async () => {
    state.settings.networkToolsEnabled=false;
    await saveSettings();
    navigate('network');
    renderNetworkFeatureState();
    await showNetworkDriverPrompt();
    const prompt={
      warning:document.querySelector('#networkDriverModal .driver-warning').textContent,
      choices:document.querySelectorAll('#networkDriverModal .driver-choice-grid article').length,
      installDisabled:document.querySelector('#installNetworkDriver').disabled,
      driverRunning:Boolean(state.networkDriver.running),
      driverlessButton:Boolean(document.querySelector('#enableNetworkWithoutDriver'))
    };
    await enableNetworkTools(false);
    const deadline=performance.now()+15000;
    while(performance.now()<deadline && !state.networkConnections.length) await new Promise((resolve)=>setTimeout(resolve,200));
    const cards=[...document.querySelectorAll('#networkAppGroups .network-app-card')];
    const initialOpen=cards.filter((card)=>card.open).length;
    const minCollapsedHeight=Math.min(...cards.map((card)=>card.getBoundingClientRect().height));
    cards[0]?.querySelector('summary')?.click();
    await new Promise((resolve)=>setTimeout(resolve,50));
    let currentCards=[...document.querySelectorAll('#networkAppGroups .network-app-card')];
    const expandedHeight=currentCards.find((card)=>card.open)?.getBoundingClientRect().height || 0;
    currentCards[1]?.querySelector('summary')?.click();
    await new Promise((resolve)=>setTimeout(resolve,50));
    currentCards=[...document.querySelectorAll('#networkAppGroups .network-app-card')];
    const active={connections:state.networkConnections.length,groups:currentCards.length,gateHidden:document.querySelector('#networkFeatureGate').classList.contains('hidden'),workspaceVisible:!document.querySelector('#networkWorkspace').classList.contains('hidden'),initialOpen,minCollapsedHeight,expandedHeight,openCount:currentCards.filter((card)=>card.open).length,firstOpen:Boolean(currentCards[0]?.open),secondOpen:Boolean(currentCards[1]?.open)};
    state.settings.networkToolsEnabled=false;
    await saveSettings();
    renderNetworkFeatureState();
    return {prompt,active};
  })()`);
  assert(/signed packet filter/.test(networkFeature.prompt.warning) && networkFeature.prompt.choices === 2 && (!networkFeature.prompt.installDisabled || networkFeature.prompt.driverRunning) && networkFeature.prompt.driverlessButton, `The WinDivert consent prompt is incomplete: ${JSON.stringify(networkFeature)}`);
  assert(networkFeature.active.connections > 0 && networkFeature.active.groups > 0 && networkFeature.active.gateHidden && networkFeature.active.workspaceVisible, `Driverless Network Control did not load endpoints: ${JSON.stringify(networkFeature)}`);
  assert(networkFeature.active.initialOpen <= 1 && networkFeature.active.minCollapsedHeight >= 55 && networkFeature.active.expandedHeight <= 430 && networkFeature.active.openCount === 1 && !networkFeature.active.firstOpen && networkFeature.active.secondOpen, `Network application groups are compressed or expand incorrectly: ${JSON.stringify(networkFeature.active)}`);

  await evaluate(`navigate('performance'); state.performanceResource='cpu'; renderPerformance()`);
  const performanceSizing = await evaluate(`(() => { const layout=document.querySelector('.performance-layout').getBoundingClientRect(); const chart=document.querySelector('#primaryChartCard').getBoundingClientRect(); const resources=document.querySelector('#resourceList'); const active=resources.querySelector('.resource-item.active'); return { layoutHeight: layout.height, available: innerHeight-layout.top, chartHeight: chart.height, searchHidden:document.querySelector('#globalSearchBox').classList.contains('hidden'), resourceBackground:getComputedStyle(resources).backgroundColor, resourceBorder:getComputedStyle(resources).borderTopWidth, activeRadius:getComputedStyle(active).borderRadius, labelSize:parseFloat(getComputedStyle(active.querySelector('strong')).fontSize) }; })()`);
  assert(performanceSizing.layoutHeight >= performanceSizing.available * .88 && performanceSizing.chartHeight > 380, `Performance did not expand into the available window: ${JSON.stringify(performanceSizing)}`);
  assert(performanceSizing.searchHidden && performanceSizing.resourceBackground === 'rgba(0, 0, 0, 0)' && performanceSizing.resourceBorder === '0px' && performanceSizing.activeRadius !== '0px' && performanceSizing.labelSize >= 12, `The simplified Performance toolbar or hardware navigator is incorrect: ${JSON.stringify(performanceSizing)}`);
  const cpuToggle = await evaluate(`(() => { const prior=state.settings.fontSize; applyFontSize('16',false); const toggle=document.querySelector('#cpuGraphToggle'); const result={ visible:!toggle.classList.contains('hidden')&&getComputedStyle(toggle).display!=='none', buttons:document.querySelectorAll('#cpuGraphToggle [data-cpu-graph]').length, label:document.querySelector('#coreGraphButton').textContent, moved:toggle.parentElement.classList.contains('performance-header-actions'), labelFont:parseFloat(getComputedStyle(toggle.querySelector('span')).fontSize), buttonFont:parseFloat(getComputedStyle(toggle.querySelector('button')).fontSize) }; applyFontSize(prior,false); return result; })()`);
  assert(cpuToggle.visible && cpuToggle.buttons === 2 && /Individual cores/.test(cpuToggle.label) && cpuToggle.moved && cpuToggle.labelFont === 16 && cpuToggle.buttonFont === 16, `The CPU graph switch is not moved or font-aware: ${JSON.stringify(cpuToggle)}`);
  const cpuSettingsBackup = await evaluate(`localStorage.getItem('pulse.settings')`);
  await evaluate(`(async () => { document.querySelector('#coreGraphButton').click(); await saveSettings(); })()`);
  const cpuCores = await evaluate(`({ cards: document.querySelectorAll('#cpuCoreCharts .cpu-core-card').length, logical: state.staticInfo.logical || navigator.hardwareConcurrency, sampled: state.snapshot.cpuCores.length, columns: getComputedStyle(document.querySelector('#cpuCoreCharts')).gridTemplateColumns.split(' ').length, visible: !document.querySelector('#cpuCoreCharts').classList.contains('hidden'), mode: state.cpuGraphMode })`);
  assert(cpuCores.visible && cpuCores.mode === 'cores' && cpuCores.cards === cpuCores.sampled && cpuCores.cards === cpuCores.logical && cpuCores.columns >= 2, `Adaptive per-core CPU charts did not render after clicking the switch: ${JSON.stringify(cpuCores)}`);
  const cpuModePersistence = await evaluate(`(async () => {
    const backup=${JSON.stringify(cpuSettingsBackup)};
    const saved=JSON.parse(localStorage.getItem('pulse.settings') || '{}').cpuGraphMode;
    state.cpuGraphMode='overall';
    await loadSettings();
    state.performanceResource='cpu';
    renderPerformance();
    const restored=state.cpuGraphMode;
    const active=document.querySelector('#coreGraphButton').classList.contains('active');
    if (backup === null) localStorage.removeItem('pulse.settings'); else localStorage.setItem('pulse.settings', backup);
    const original=backup ? JSON.parse(backup) : {};
    state.cpuGraphMode=original.cpuGraphMode === 'cores' ? 'cores' : 'overall';
    state.settings.cpuGraphMode=state.cpuGraphMode;
    renderPerformance();
    return {saved,restored,active};
  })()`);
  assert(cpuModePersistence.saved === 'cores' && cpuModePersistence.restored === 'cores' && cpuModePersistence.active, `The selected CPU graph mode was not restored: ${JSON.stringify(cpuModePersistence)}`);

  await evaluate(`state.performanceResource='disk-0'; renderPerformance()`);
  const diskBefore = await evaluate(`document.querySelector('#performanceTitle').textContent`);
  await delay(2500);
  const diskAfter = await evaluate(`document.querySelector('#performanceTitle').textContent`);
  assert(diskBefore.startsWith('Disk ') && diskAfter === diskBefore, 'The selected disk reverted during refresh.');
  const diskActivity = await evaluate(`({ unit: document.querySelector('#performanceUnit').textContent, stats: document.querySelector('#performanceStats').textContent, card: document.querySelector('#diskActivity0').textContent })`);
  assert(diskActivity.unit === 'active time' && /Read speed/.test(diskActivity.stats) && /Write speed/.test(diskActivity.stats), `Disk view is not showing live activity: ${JSON.stringify(diskActivity)}`);

  await evaluate(`state.performanceResource='gpu-0'; renderPerformance()`);
  const gpuBefore = await evaluate(`document.querySelector('#performanceTitle').textContent`);
  await delay(2500);
  const gpuAfter = await evaluate(`document.querySelector('#performanceTitle').textContent`);
  assert(gpuBefore.startsWith('GPU ') && gpuAfter === gpuBefore, 'The selected GPU reverted during refresh.');
  const hardware = await evaluate(`({
    gpuMemory: state.staticInfo.gpu?.[0]?.memory || 0,
    gpuUsed: gpuMetrics(0, state.staticInfo.gpu?.[0]).used,
    gpuFree: gpuMetrics(0, state.staticInfo.gpu?.[0]).free,
    gpuStats: document.querySelector('#performanceStats').textContent,
    lan: state.staticInfo.lanIp,
    wan: state.staticInfo.wanIp
  })`);
  assert(hardware.gpuMemory > 8 * 1024 ** 3, 'GPU VRAM is still reporting the truncated Windows value.');
  assert(/Dedicated GPU memory/.test(hardware.gpuStats), 'The GPU view is missing detailed memory information.');
  assert(hardware.gpuUsed > 0 && hardware.gpuFree > 0, 'GPU used/free VRAM did not load.');
  assert(hardware.lan, 'LAN address was not detected.');
  const gpuEngines = await evaluate(`(() => {
    const cards = [...document.querySelectorAll('#gpuEngineCharts .gpu-engine-card')];
    const selects = [...document.querySelectorAll('#gpuEngineCharts select')];
    const before = selects[0]?.value;
    const alternative = [...(selects[0]?.options || [])].find((option) => option.value !== before);
    if (alternative) { selects[0].value = alternative.value; selects[0].dispatchEvent(new Event('change', { bubbles: true })); }
    return { visible: !document.querySelector('#gpuEngineCharts').classList.contains('hidden'), cards: cards.length, selects: selects.length, firstFixed: !cards[0]?.querySelector('select'), detected: gpuMetrics(0, state.staticInfo.gpu?.[0]).engines.length, options: selects[0]?.options.length || 0, changed: !before || selects[0]?.value !== before || selects[0]?.options.length === 1 };
  })()`);
  assert(gpuEngines.visible && gpuEngines.cards === 4 && gpuEngines.selects === 3 && gpuEngines.firstFixed && gpuEngines.detected > 0 && gpuEngines.options === gpuEngines.detected && gpuEngines.changed, `The four-graph GPU engine selector did not render correctly: ${JSON.stringify(gpuEngines)}`);
  const gpuSelectionPersistence = await evaluate(`(async () => {
    const backup=localStorage.getItem('pulse.settings');
    const select=document.querySelector('#gpuEngineCharts select');
    const next=[...select.options].find((option)=>option.value!==select.value);
    if(!next) return {testable:false};
    select.value=next.value;
    select.dispatchEvent(new Event('change',{bubbles:true}));
    await saveSettings();
    const saved=JSON.parse(localStorage.getItem('pulse.settings')||'{}').gpuEngineSelections?.[select.dataset.gpuIndex]?.[Number(select.dataset.gpuEngineSlot)-1];
    state.gpuEngineSelections={};
    await loadSettings();
    renderPerformance();
    const restored=state.gpuEngineSelections[Number(select.dataset.gpuIndex)]?.[Number(select.dataset.gpuEngineSlot)-1];
    if(backup===null) localStorage.removeItem('pulse.settings'); else localStorage.setItem('pulse.settings',backup);
    return {testable:true,chosen:next.value,saved,restored};
  })()`);
  assert(gpuSelectionPersistence.testable && gpuSelectionPersistence.saved === gpuSelectionPersistence.chosen && gpuSelectionPersistence.restored === gpuSelectionPersistence.chosen, `GPU graph selections did not survive settings reload: ${JSON.stringify(gpuSelectionPersistence)}`);
  const gpuLiveRefresh = await evaluate(`(async () => { const originalInterval=state.interval; const originalPauseWhenHidden=state.settings.pauseWhenHidden; state.settings.pauseWhenHidden=false; state.interval=1000; scheduleRefresh(); const select=document.querySelector('#gpuEngineCharts select'); select.focus(); const line=document.querySelector('.gpu-engine-1 .gpu-engine-line'); const startPath=line.getAttribute('d'); const startLength=(state.series.gpuEngines[0]?.[select.value] || []).length; await new Promise((resolve)=>setTimeout(resolve,3200)); const endLength=(state.series.gpuEngines[0]?.[select.value] || []).length; const endPath=line.getAttribute('d'); const preserved=select===document.querySelector('#gpuEngineCharts select'); state.interval=originalInterval; state.settings.pauseWhenHidden=originalPauseWhenHidden; scheduleRefresh(); return {startLength,endLength,startPath,endPath,preserved}; })()`);
  if (process.env.PULSE_SKIP_CADENCE !== '1') assert(gpuLiveRefresh.preserved && gpuLiveRefresh.endLength >= gpuLiveRefresh.startLength + 2 && gpuLiveRefresh.startPath !== gpuLiveRefresh.endPath, `GPU graphs did not follow the selected refresh rate or preserve the open selector: ${JSON.stringify(gpuLiveRefresh)}`);

  await evaluate(`state.performanceResource='memory'; renderPerformance()`);
  const memoryStats = await evaluate(`document.querySelector('#performanceStats').textContent`);
  assert(/Cached/.test(memoryStats) && /Paged pool/.test(memoryStats) && !memoryStats.includes('—'), 'Memory details still contain missing values.');

  await evaluate(`state.performanceResource='network'; renderPerformance()`);
  const networkStats = await evaluate(`document.querySelector('#performanceStats').textContent`);
  assert(/LAN address/.test(networkStats) && /WAN address/.test(networkStats), 'Network details do not show LAN and WAN fields.');
  const networkCharts = await evaluate(`({ visible: !document.querySelector('#networkCharts').classList.contains('hidden'), cards: document.querySelectorAll('#networkCharts .network-chart-card').length, downloadPath: document.querySelector('#networkDownloadLine').getAttribute('d'), uploadPath: document.querySelector('#networkUploadLine').getAttribute('d') })`);
  assert(networkCharts.visible && networkCharts.cards === 2 && networkCharts.downloadPath && networkCharts.uploadPath, `Download/upload charts did not render: ${JSON.stringify(networkCharts)}`);

  await evaluate(`navigate('users')`);
  await delay(1000);
  const users = await evaluate(`({
    current: state.loaded.users && document.querySelector('#accountName').textContent,
    cards: document.querySelectorAll('#userCards .user-card').length,
    image: !document.querySelector('#accountImage').classList.contains('hidden') && document.querySelector('#accountImage').src.startsWith('data:image')
  })`);
  assert(users.cards > 0 && users.current, `The current Windows user did not render: ${JSON.stringify(users)}`);
  assert(users.image, `The Windows account portrait did not render as an image: ${JSON.stringify(users)}`);

  const companion = await evaluate(`window.pulse.getSystemMonitorStatus()`);
  assert(companion.repository.includes('github.com/KaMiKaZeE1221/SiR-System-Monitor'), 'The SiR System Monitor GitHub fallback is incorrect.');

  await evaluate(`navigate('settings')`);
  const textControls = await evaluate(`(() => { const ids=['fontSize','tableTextSize','navigationTextSize','secondaryTextSize']; const expected=['4','6','8','10','12','14','16']; const controls=ids.map((id) => ({ id, values:[...document.getElementById(id).options].map((option) => option.value), labels:[...document.getElementById(id).options].map((option) => option.textContent.trim()) })); const previous={ font:state.settings.fontSize, table:state.settings.tableTextSize, navigation:state.settings.navigationTextSize, secondary:state.settings.secondaryTextSize }; applyFontSize('16',false); applyTextAreaSize('table','16',false); applyTextAreaSize('navigation','16',false); applyTextAreaSize('secondary','16',false); const sizes={ overall:parseFloat(getComputedStyle(document.querySelector('.setting-row strong')).fontSize), table:parseFloat(getComputedStyle(document.querySelector('.data-table td')).fontSize), navigation:parseFloat(getComputedStyle(document.querySelector('.nav-item')).fontSize), secondary:parseFloat(getComputedStyle(document.querySelector('.setting-row span')).fontSize), switchHeight:document.querySelector('.switch').getBoundingClientRect().height }; const legacy={ overall:(applyFontSize('xlarge',false),document.documentElement.dataset.fontSize), table:(applyTextAreaSize('table','46',false),document.documentElement.dataset.tableTextSize) }; applyFontSize(previous.font,false); applyTextAreaSize('table',previous.table,false); applyTextAreaSize('navigation',previous.navigation,false); applyTextAreaSize('secondary',previous.secondary,false); return { expected, controls, sizes, legacy, pauseWhenHidden:Boolean(document.querySelector('#pauseWhenHidden')), displayedVersion:document.querySelector('#aboutVersion').textContent, runtimeVersion:state.behavior.version, packaged:state.behavior.packaged, taskManagerControl:Boolean(document.querySelector('#replaceTaskManager')), taskManagerStatus:{...state.taskManagerReplacement}, taskManagerMessage:document.querySelector('#taskManagerReplacementStatus').textContent }; })()`);
  assert(textControls.controls.length === 4 && textControls.controls.every((control) => JSON.stringify(control.values) === JSON.stringify(textControls.expected) && control.labels.every((label) => label.endsWith('px'))), `Seven pixel-based font-size choices are unavailable: ${JSON.stringify(textControls.controls)}`);
  assert(['overall','table','navigation','secondary'].every((key) => textControls.sizes[key] === 16) && textControls.sizes.switchHeight === 18, `The 16px font-size choice changed controls or was not applied consistently: ${JSON.stringify(textControls.sizes)}`);
  assert(textControls.legacy.overall === '16' && textControls.legacy.table === '16', `Legacy font-size settings were not migrated: ${JSON.stringify(textControls.legacy)}`);
  assert(textControls.pauseWhenHidden, 'The pause-while-hidden efficiency setting is unavailable.');
  assert(textControls.displayedVersion === `Preview ${textControls.runtimeVersion}` && textControls.runtimeVersion === expectedVersion, `The displayed version is not synchronized with the packaged version: ${JSON.stringify(textControls)}`);
  assert(textControls.taskManagerControl && Boolean(textControls.taskManagerMessage) && textControls.taskManagerStatus.available === Boolean(textControls.packaged), `Task Manager replacement status is unavailable or incorrect: ${JSON.stringify(textControls)}`);
  const timestampBefore = await evaluate(`state.snapshot.timestamp`);
  await delay(2500);
  const timestampAfter = await evaluate(`state.snapshot.timestamp`);
  assert(timestampAfter === timestampBefore, 'Live snapshots continued updating on the Settings page.');

  const result = { initial, processPaging, refreshCadence, processTelemetry, processColumns, details, history, firstServices, moreServices, networkFeature, performanceSizing, cpuToggle, cpuCores, cpuModePersistence, disk: diskAfter, diskActivity, gpu: gpuAfter, hardware, gpuEngines, gpuSelectionPersistence, gpuLiveRefresh, memoryStats, networkCharts, users, companion, textControls, inactiveSnapshotPaused: true };
  socket.close();
  process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
}

main().catch((error) => {
  process.stderr.write(`${error.stack || error.message}\n`);
  process.exitCode = 1;
});
