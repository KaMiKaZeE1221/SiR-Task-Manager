const { app, BrowserWindow, ipcMain, shell, nativeTheme, Tray, Menu, nativeImage, dialog } = require('electron');
const { execFile, spawn } = require('node:child_process');
const os = require('node:os');
const path = require('node:path');
const fs = require('node:fs');
const crypto = require('node:crypto');
const net = require('node:net');

let mainWindow;
let tray;
let isQuitting = false;
let forceShowOnReady = false;
let lastCpu = os.cpus();
let lastNetworkTotals = null;
let telemetryWorker = null;
let telemetryWorkerBuffer = '';
let telemetryRequestId = 0;
let telemetryWorkerIdleTimer = null;
const telemetryRequests = new Map();
let cachedProcesses = [];
let cachedProcessesAt = 0;
let processAffinityPolicies = {};
let processPriorityPolicies = {};
let schedulingEnforcementTimer = null;
const processSchedulingCache = new Map();
let processIconCacheIndex = null;
let processIconCacheSaveTimer = null;
let processIconOverrides = {};
let staticInfoCache = null;
let externalIpCache = null;
let uiSettings = {};
let networkPolicies = {};
let behavior = {
  minimizeToTray: false,
  startMinimized: false,
  startWithWindows: false,
  autoCheckUpdates: true
};

const jsonFile = (name) => path.join(app.getPath('userData'), name);
const readJson = (name, fallback) => {
  try { return JSON.parse(fs.readFileSync(jsonFile(name), 'utf8')); } catch { return fallback; }
};
const writeJson = (name, value) => {
  fs.mkdirSync(app.getPath('userData'), { recursive: true });
  fs.writeFileSync(jsonFile(name), JSON.stringify(value, null, 2), 'utf8');
};
const uiSettingKeys = new Set([
  'theme', 'accent', 'backgroundColor', 'fontSize', 'tableTextSize', 'navigationTextSize', 'secondaryTextSize', 'sidebarCollapsed',
  'interval', 'confirmEnd', 'pauseWhenHidden', 'alwaysOnTop', 'cpuGraphMode', 'gpuEngineSelections',
  'processColumns', 'historyColumns', 'detailColumns', 'tableColumnWidths', 'lastPage', 'performanceResource',
  'processFilter', 'processSort', 'historySort', 'detailSort', 'networkToolsEnabled',
  'networkAqmProfile', 'networkRefreshInterval', 'networkSort', 'networkStartEngineOnLaunch'
]);
const sanitizeUiSettings = (value) => Object.fromEntries(Object.entries(value || {}).filter(([key]) => uiSettingKeys.has(key)));

const powershell = (script, timeout = 12000) => new Promise((resolve, reject) => {
  execFile(
    'powershell.exe',
    ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', script],
    { encoding: 'utf8', maxBuffer: 24 * 1024 * 1024, windowsHide: true, timeout },
    (error, stdout, stderr) => {
      if (error) {
        const failure = new Error((stderr || error.message || 'PowerShell command failed').trim());
        failure.code = error.code;
        failure.killed = Boolean(error.killed);
        failure.signal = error.signal;
        return reject(failure);
      }
      resolve(stdout.trim());
    }
  );
});

const psJson = async (script, fallback = [], timeout = 12000) => {
  try {
    const output = await powershell(`& { ${script.trim()} } | ConvertTo-Json -Depth 5 -Compress`, timeout);
    if (!output) return fallback;
    return JSON.parse(output.replace(/^\uFEFF/, ''));
  } catch (error) {
    console.error(error.message);
    return fallback;
  }
};

const asArray = (value) => value == null ? [] : Array.isArray(value) ? value : [value];

function stopTelemetryWorker(error = new Error('The telemetry worker stopped.')) {
  clearTimeout(telemetryWorkerIdleTimer);
  telemetryWorkerIdleTimer = null;
  const worker = telemetryWorker;
  telemetryWorker = null;
  telemetryWorkerBuffer = '';
  for (const request of telemetryRequests.values()) {
    clearTimeout(request.timer);
    request.reject(error);
  }
  telemetryRequests.clear();
  if (worker && !worker.killed) worker.kill();
}

function scheduleTelemetryWorkerIdleStop() {
  clearTimeout(telemetryWorkerIdleTimer);
  telemetryWorkerIdleTimer = setTimeout(() => {
    telemetryWorkerIdleTimer = null;
    if (!telemetryRequests.size) stopTelemetryWorker();
  }, 30000);
  telemetryWorkerIdleTimer.unref?.();
}

function ensureTelemetryWorker() {
  if (telemetryWorker && !telemetryWorker.killed) return telemetryWorker;
  const workerPath = app.isPackaged
    ? path.join(process.resourcesPath, 'app.asar.unpacked', 'src', 'telemetry-worker.ps1')
    : path.join(__dirname, 'telemetry-worker.ps1');
  const worker = spawn('powershell.exe', [
    '-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', workerPath
  ], { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
  telemetryWorker = worker;
  telemetryWorkerBuffer = '';
  worker.stdout.setEncoding('utf8');
  worker.stdout.on('data', (chunk) => {
    telemetryWorkerBuffer += chunk;
    let newline = telemetryWorkerBuffer.indexOf('\n');
    while (newline >= 0) {
      const line = telemetryWorkerBuffer.slice(0, newline).trim();
      telemetryWorkerBuffer = telemetryWorkerBuffer.slice(newline + 1);
      if (line) {
        try {
          const response = JSON.parse(line.replace(/^\uFEFF/, ''));
          const pending = telemetryRequests.get(Number(response.id));
          if (pending) {
            telemetryRequests.delete(Number(response.id));
            clearTimeout(pending.timer);
            if (response.ok) pending.resolve(response.data || {});
            else pending.reject(new Error(response.error || 'The telemetry worker could not collect live data.'));
            scheduleTelemetryWorkerIdleStop();
          }
        } catch (error) {
          console.error(`Telemetry worker returned invalid data: ${error.message}`);
        }
      }
      newline = telemetryWorkerBuffer.indexOf('\n');
    }
  });
  worker.stdin.on('error', () => {});
  worker.stderr.on('data', (chunk) => {
    const message = String(chunk || '').trim();
    if (message) console.error(`Telemetry worker: ${message}`);
  });
  worker.once('error', (error) => {
    if (telemetryWorker === worker) stopTelemetryWorker(error);
  });
  worker.once('exit', (code) => {
    if (telemetryWorker === worker) stopTelemetryWorker(new Error(`The telemetry worker exited with code ${code}.`));
  });
  return worker;
}

function requestTelemetry(options = {}, timeout = 12000) {
  return new Promise((resolve, reject) => {
    clearTimeout(telemetryWorkerIdleTimer);
    telemetryWorkerIdleTimer = null;
    const worker = ensureTelemetryWorker();
    const id = ++telemetryRequestId;
    const timer = setTimeout(() => {
      telemetryRequests.delete(id);
      reject(new Error('The telemetry worker timed out.'));
      stopTelemetryWorker(new Error('The telemetry worker was restarted after a timeout.'));
    }, timeout);
    telemetryRequests.set(id, { resolve, reject, timer });
    worker.stdin.write(`${JSON.stringify({ id, ...options })}\n`, 'utf8', (error) => {
      if (!error) return;
      const pending = telemetryRequests.get(id);
      if (!pending) return;
      telemetryRequests.delete(id);
      clearTimeout(timer);
      reject(error);
    });
  });
}

function syncSchedulingEnforcementTimer() {
  clearInterval(schedulingEnforcementTimer);
  schedulingEnforcementTimer = null;
  if (!Object.keys(processAffinityPolicies).length && !Object.keys(processPriorityPolicies).length) return;
  const enforce = () => {
    if (isQuitting || (!Object.keys(processAffinityPolicies).length && !Object.keys(processPriorityPolicies).length)) return;
    requestTelemetry({
      schedulingOnly: true,
      affinityPolicies: Object.values(processAffinityPolicies),
      priorityPolicies: Object.values(processPriorityPolicies)
    }, 8000).catch(() => {});
  };
  schedulingEnforcementTimer = setInterval(enforce, 5000);
  schedulingEnforcementTimer.unref?.();
  enforce();
}
const safePid = (value) => {
  const pid = Number(value);
  if (!Number.isInteger(pid) || pid <= 0) throw new Error('Invalid process identifier.');
  return pid;
};
const affinityPolicyId = (programPath) => crypto.createHash('sha256').update(path.resolve(String(programPath)).toLowerCase()).digest('hex').slice(0, 24);
const affinityCoreCount = () => Math.max(1, Math.min(64, os.cpus().length));
const affinityMaskFromCores = (values) => {
  const coreCount = affinityCoreCount();
  const cores = [...new Set(asArray(values).map(Number).filter((core) => Number.isInteger(core) && core >= 0 && core < coreCount))].sort((a, b) => a - b);
  if (!cores.length) throw new Error('Select at least one logical processor.');
  return { cores, mask: cores.reduce((value, core) => value | (1n << BigInt(core)), 0n) };
};
const affinityCoresFromMask = (value) => {
  const mask = BigInt.asUintN(64, BigInt(value));
  return Array.from({ length: affinityCoreCount() }, (_, core) => core).filter((core) => (mask & (1n << BigInt(core))) !== 0n);
};
const sanitizeAffinityPolicies = (value) => {
  const result = {};
  for (const policy of Object.values(value || {})) {
    try {
      if (!policy?.path || !fs.existsSync(policy.path)) continue;
      const mask = BigInt(policy.mask);
      if (mask <= 0n || mask > ((1n << BigInt(affinityCoreCount())) - 1n)) continue;
      const normalizedPath = path.resolve(policy.path);
      const id = affinityPolicyId(normalizedPath);
      result[id] = { id, path: normalizedPath, name: path.basename(normalizedPath), mask: mask.toString(), cores: affinityCoresFromMask(mask) };
    } catch {}
  }
  return result;
};
const allowedPriorities = new Set(['Idle', 'BelowNormal', 'Normal', 'AboveNormal', 'High']);
const sanitizePriorityPolicies = (value) => {
  const result = {};
  for (const policy of Object.values(value || {})) {
    try {
      if (!policy?.path || !fs.existsSync(policy.path) || !allowedPriorities.has(policy.priority)) continue;
      const normalizedPath = path.resolve(policy.path);
      const id = affinityPolicyId(normalizedPath);
      result[id] = { id, path: normalizedPath, name: path.basename(normalizedPath), priority: policy.priority };
    } catch {}
  }
  return result;
};
const psQuote = (value) => `'${String(value).replaceAll("'", "''")}'`;
const taskManagerIfeoKey = 'Registry::HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe';
const taskManagerReplacementFlag = '--task-manager-replacement';
const pulseExecutable = () => process.env.PORTABLE_EXECUTABLE_FILE || process.execPath;
const pulseTaskManagerCommand = () => `"${pulseExecutable()}" ${taskManagerReplacementFlag}`;
const systemMonitorRepository = 'https://github.com/KaMiKaZeE1221/SiR-System-Monitor';
const findSystemMonitor = () => [
  process.env.ProgramFiles && path.join(process.env.ProgramFiles, 'SiR System Monitor', 'SiR System Monitor.exe'),
  process.env['ProgramFiles(x86)'] && path.join(process.env['ProgramFiles(x86)'], 'SiR System Monitor', 'SiR System Monitor.exe'),
  process.env.LOCALAPPDATA && path.join(process.env.LOCALAPPDATA, 'Programs', 'SiR System Monitor', 'SiR System Monitor.exe')
].find((candidate) => candidate && fs.existsSync(candidate)) || null;
const networkEnginePackagePath = (name) => path.join(
  app.isPackaged ? path.join(process.resourcesPath, 'network-engine') : path.join(__dirname, '..', 'native', 'network-engine', 'build', 'x64', 'Release'),
  name
);
const networkEnginePolicyFile = () => jsonFile('network-engine-policies.tsv');
const networkEnginePipe = '\\\\.\\pipe\\PulseNetworkControl';
const winDivertDriverSha256 = '8DA085332782708D8767BCACE5327A6EC7283C17CFB85E40B03CD2323A90DDC2';
const networkPolicyId = (programPath) => crypto.createHash('sha256').update(String(programPath).toLowerCase()).digest('hex').slice(0, 16);
const networkPolicyNames = (id) => ({ firewallPrefix: `PulseNet-${id}`, upload: `PulseNet-${id}-Upload`, priority: `PulseNet-${id}-Priority` });

const delay = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

function writeNetworkEnginePolicies(policies = networkPolicies) {
  fs.mkdirSync(app.getPath('userData'), { recursive: true });
  const lines = Object.values(policies)
    .filter((policy) => Number(policy?.uploadBps) > 0 || Number(policy?.downloadBps) > 0)
    .map((policy) => `${Buffer.from(String(policy.path).toLowerCase(), 'utf8').toString('hex')}\t${Math.max(0, Math.round(Number(policy.uploadBps) || 0))}\t${Math.max(0, Math.round(Number(policy.downloadBps) || 0))}`);
  fs.writeFileSync(networkEnginePolicyFile(), `${lines.join('\n')}${lines.length ? '\n' : ''}`, 'utf8');
  return lines.length;
}

function sendNetworkEngineCommandOnce(command, timeout = 1500) {
  return new Promise((resolve, reject) => {
    let settled = false;
    let response = '';
    const socket = net.createConnection(networkEnginePipe);
    const finish = (error, value) => {
      if (settled) return;
      settled = true;
      socket.destroy();
      error ? reject(error) : resolve(value);
    };
    const finishResponse = () => {
      try {
        const result = JSON.parse(response.trim());
        if (!result.ok) return finish(new Error(result.error || 'The WinDivert packet engine rejected the command.'));
        finish(null, result);
      } catch { finish(new Error('The WinDivert packet engine returned an invalid response.')); }
    };
    socket.setTimeout(timeout, () => finish(new Error('The WinDivert packet engine did not respond.')));
    socket.on('connect', () => socket.write(`${command}\n`));
    socket.on('data', (chunk) => { response += chunk.toString('utf8'); });
    socket.on('end', finishResponse);
    socket.on('error', (error) => {
      if (error.code === 'EPIPE' && response.trim()) finishResponse();
      else finish(error);
    });
  });
}

async function sendNetworkEngineCommand(command, timeout = 1500) {
  let lastError;
  for (let attempt = 0; attempt < 6; attempt += 1) {
    try { return await sendNetworkEngineCommandOnce(command, timeout); }
    catch (error) {
      lastError = error;
      if (!['EBUSY', 'EPIPE', 'ENOENT'].includes(error?.code) || attempt === 5) throw error;
      await delay(20 * (attempt + 1));
    }
  }
  throw lastError;
}

async function getNetworkEngineRuntimeStatus() {
  try { return await sendNetworkEngineCommand('STATUS', 500); }
  catch { return null; }
}

function networkEngineConfigFromSettings(settings = uiSettings) {
  const profile = ['latency', 'balanced', 'throughput'].includes(settings.networkAqmProfile)
    ? settings.networkAqmProfile : 'balanced';
  return {
    profile,
    ...(profile === 'latency'
      ? { targetMs: 5, intervalMs: 2000, dropSpacingMs: 1000, burstMs: 2, bufferMs: 500 }
      : profile === 'throughput'
        ? { targetMs: 10, intervalMs: 10000, dropSpacingMs: 5000, burstMs: 10, bufferMs: 4000 }
        : { targetMs: 5, intervalMs: 5000, dropSpacingMs: 2500, burstMs: 5, bufferMs: 2000 })
  };
}

async function syncNetworkEngineConfig() {
  const config = networkEngineConfigFromSettings();
  try {
    await sendNetworkEngineCommand(`CONFIG\t${config.targetMs}\t${config.intervalMs}\t${config.dropSpacingMs}\t${config.burstMs}\t${config.bufferMs}`);
    return true;
  } catch { return false; }
}

async function getNetworkTraffic() {
  if (!uiSettings.networkToolsEnabled) return { running: false, items: [] };
  try {
    const result = await sendNetworkEngineCommand('TRAFFIC', 1500);
    return {
      running: true,
      intervalMs: Number(result.intervalMs || 0),
      items: (Array.isArray(result.items) ? result.items : []).map((item) => ({
        path: Buffer.from(String(item.pathHex || ''), 'hex').toString('utf8'),
        uploadBps: Number(item.uploadBps || 0),
        downloadBps: Number(item.downloadBps || 0),
        uploadBytes: Number(item.uploadBytes || 0),
        downloadBytes: Number(item.downloadBytes || 0)
      })).filter((item) => item.path)
    };
  } catch { return { running: false, items: [] }; }
}

function networkEngineStartCommand() {
  const executable = networkEnginePackagePath('PulseNetworkEngine.exe');
  return `Start-Process -FilePath ${psQuote(executable)} -ArgumentList @('--policies',${psQuote(networkEnginePolicyFile())},'--parent-pid','${process.pid}') -WindowStyle Hidden`;
}

function networkEngineUnloadCommand() {
  const driverPath = networkEnginePackagePath('WinDivert64.sys');
  return `$pulseExpected=${psQuote(driverPath)}; $pulseDriver=Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'" -ErrorAction SilentlyContinue; if($pulseDriver -and ([string]$pulseDriver.PathName).EndsWith($pulseExpected,[StringComparison]::OrdinalIgnoreCase)){ & sc.exe stop WinDivert | Out-Null; Start-Sleep -Milliseconds 500; & sc.exe delete WinDivert | Out-Null }`;
}

async function waitForNetworkEngine(timeout = 10000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const status = await getNetworkEngineRuntimeStatus();
    if (status?.running) return status;
    await delay(200);
  }
  throw new Error('The WinDivert packet engine did not start. Windows may have blocked the driver or administrator approval was cancelled.');
}

async function syncNetworkEngine({ start = false, elevatedCommands = [], policies = networkPolicies } = {}) {
  const policyCount = writeNetworkEnginePolicies(policies);
  let runtime = await getNetworkEngineRuntimeStatus();
  if (!runtime && start) {
    await runElevatedPowerShell(
      [...elevatedCommands, networkEngineStartCommand()].join('; '),
      'Applying network controls'
    );
    runtime = await waitForNetworkEngine();
  } else if (elevatedCommands.length) {
    await runElevatedPowerShell(elevatedCommands.join('; '), 'Applying network controls');
  }
  if (runtime) {
    await syncNetworkEngineConfig();
    await sendNetworkEngineCommand(`SYNC\t${networkEnginePolicyFile()}`);
  }
  return { runtime, policyCount };
}

async function stopNetworkEngine() {
  try { await sendNetworkEngineCommand('STOP', 1500); } catch {}
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {
    if (!await getNetworkEngineRuntimeStatus()) return;
    await delay(100);
  }
  throw new Error('The WinDivert packet engine did not stop cleanly.');
}

async function getNetworkDriverStatus() {
  const executablePath = networkEnginePackagePath('PulseNetworkEngine.exe');
  const dllPath = networkEnginePackagePath('WinDivert.dll');
  const driverPath = networkEnginePackagePath('WinDivert64.sys');
  let signature = 'Missing';
  if (fs.existsSync(driverPath)) {
    try {
      const digest = crypto.createHash('sha256').update(fs.readFileSync(driverPath)).digest('hex').toUpperCase();
      signature = digest === winDivertDriverSha256 ? 'Valid' : 'Hash mismatch';
    } catch { signature = 'Unknown'; }
  }
  const packagePresent = fs.existsSync(executablePath) && fs.existsSync(dllPath) && fs.existsSync(driverPath);
  const packageReady = packagePresent && signature === 'Valid';
  const runtime = await getNetworkEngineRuntimeStatus();
  const running = Boolean(runtime?.running);
  const service = await psJson(`
    $driver=Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'" -ErrorAction SilentlyContinue
    if($driver){[pscustomobject]@{state=[string]$driver.State;path=[string]$driver.PathName}}
  `, null, 5000);
  const serviceOwned = Boolean(service?.path) && String(service.path).toLowerCase().endsWith(driverPath.toLowerCase());
  return {
    backend: 'WinDivert',
    installed: serviceOwned,
    running,
    state: running ? 'Running' : serviceOwned ? `Driver ${service.state || 'loaded'}` : packageReady ? 'Ready' : 'Unavailable',
    packagePresent,
    packageReady,
    signature,
    version: '2.2.2',
    policies: Number(runtime?.policies || 0),
    queuedBytes: Number(runtime?.queuedBytes || 0),
    queueMode: runtime?.queueMode || 'FQ-CoDel',
    captureMode: runtime?.captureMode || 'idle',
    captureActive: Boolean(runtime?.captureActive),
    unmanagedBypass: runtime?.unmanagedBypass !== false,
    capturePorts: Number(runtime?.capturePorts || 0),
    captureFilterBytes: Number(runtime?.captureFilterBytes || 0),
    captureRebuildFailures: Number(runtime?.captureRebuildFailures || 0),
    activeShapers: Number(runtime?.activeShapers || 0),
    activeFlows: Number(runtime?.activeFlows || 0),
    droppedPackets: Number(runtime?.droppedPackets || 0),
    aqmDroppedPackets: Number(runtime?.aqmDroppedPackets || 0),
    coalescedPackets: Number(runtime?.coalescedPackets || 0),
    routeCacheHits: Number(runtime?.routeCacheHits || 0),
    routeCacheMisses: Number(runtime?.routeCacheMisses || 0),
    sendFailures: Number(runtime?.sendFailures || 0),
    observedFlows: Number(runtime?.observedFlows || 0),
    payloadPackets: Number(runtime?.payloadPackets || 0),
    mappedPackets: Number(runtime?.mappedPackets || 0),
    policyMatchedPackets: Number(runtime?.policyMatchedPackets || 0),
    receiveBatches: Number(runtime?.receiveBatches || 0),
    receivedPackets: Number(runtime?.receivedPackets || 0),
    receiveWorkers: Number(runtime?.receiveWorkers || 0),
    averageBatchSize: Number(runtime?.averageBatchSize || 0),
    schedulerBatches: Number(runtime?.schedulerBatches || 0),
    scheduledPackets: Number(runtime?.scheduledPackets || 0),
    fastPathPackets: Number(runtime?.fastPathPackets || 0),
    queuedPolicyPackets: Number(runtime?.queuedPolicyPackets || 0),
    schedulerWorkers: Number(runtime?.schedulerWorkers || 0),
    averageSchedulerBatchSize: Number(runtime?.averageSchedulerBatchSize || 0),
    coDelTargetMs: Number(runtime?.coDelTargetMs || 0),
    coDelIntervalMs: Number(runtime?.coDelIntervalMs || 0),
    dropSpacingMs: Number(runtime?.dropSpacingMs || 0),
    pacingBurstMs: Number(runtime?.pacingBurstMs || 0),
    bufferWindowMs: Number(runtime?.bufferWindowMs || 0),
    aqmProfile: networkEngineConfigFromSettings().profile,
    capabilities: {
      connectionControl: true,
      lanWanBlocking: true,
      uploadShaping: packageReady,
      downloadShaping: packageReady,
      priority: true
    }
  };
}

async function installNetworkDriver() {
  const status = await getNetworkDriverStatus();
  if (!status.packagePresent) throw new Error('This Pulse build does not contain the WinDivert packet engine.');
  if (!status.packageReady) throw new Error(`Windows cannot load the bundled WinDivert driver because its signature is ${status.signature.toLowerCase()}.`);
  if (!status.running) await syncNetworkEngine({ start: true });
  const updated = await getNetworkDriverStatus();
  if (!updated.running) throw new Error('The WinDivert packet engine did not start.');
  return updated;
}

async function uninstallNetworkDriver() {
  await stopNetworkEngine();
  let status = await getNetworkDriverStatus();
  if (status.installed) {
    await runElevatedPowerShell(networkEngineUnloadCommand());
    status = await getNetworkDriverStatus();
  }
  return status;
}

async function getNetworkConnections() {
  if (!uiSettings.networkToolsEnabled) return [];
  return asArray(await psJson(`
    $processes=@{}
    $windowPids=[System.Collections.Generic.HashSet[int]]::new()
    Get-Process -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | ForEach-Object { [void]$windowPids.Add([int]$_.Id) }
    Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | ForEach-Object {
      $processName=[IO.Path]::GetFileNameWithoutExtension([string]$_.Name)
      $processes[[int]$_.ProcessId]=[pscustomobject]@{
        pid=[int]$_.ProcessId; parentPid=[int]$_.ParentProcessId; name=$processName
        path=[string]$_.ExecutablePath; isApp=$windowPids.Contains([int]$_.ProcessId)
      }
    }
    $rootCache=@{}
    $appRootBoundaries=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    @('explorer','services','svchost','wininit','winlogon','taskhostw','sihost','cmd','powershell','pwsh') | ForEach-Object { [void]$appRootBoundaries.Add($_) }
    function Resolve-AppRoot([int]$processId) {
      if($rootCache.ContainsKey($processId)){return $rootCache[$processId]}
      $owner=$processes[$processId]
      if(!$owner){return $null}
      $root=$owner; $current=$owner; $visited=[System.Collections.Generic.HashSet[int]]::new()
      while($current -and $visited.Add([int]$current.pid)) {
        if($current.isApp -and $current.name -notmatch '(?i)(helper|renderer|webview|crashpad)'){$root=$current; break}
        $parent=$processes[[int]$current.parentPid]
        if(!$parent){break}
        if($appRootBoundaries.Contains([string]$parent.name)){break}
        $root=$parent
        $current=$parent
      }
      $rootCache[$processId]=$root
      return $root
    }
    $rows=@()
    Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object OwningProcess -gt 0 | ForEach-Object {
      $owner=$processes[[int]$_.OwningProcess]
      $root=Resolve-AppRoot([int]$_.OwningProcess)
      $rows += [pscustomobject]@{
        protocol='TCP'; pid=[int]$_.OwningProcess; processName=$(if($owner){$owner.name}else{'System'}); path=$(if($owner){$owner.path}else{''}); isApp=$(if($owner){$owner.isApp}else{$false})
        parentPid=$(if($owner){[int]$owner.parentPid}else{0}); rootPid=$(if($root){[int]$root.pid}else{[int]$_.OwningProcess}); rootName=$(if($root){$root.name}else{$(if($owner){$owner.name}else{'System'})}); rootPath=$(if($root){$root.path}else{$(if($owner){$owner.path}else{''})}); rootIsApp=$(if($root){$root.isApp}else{$false})
        localAddress=[string]$_.LocalAddress; localPort=[int]$_.LocalPort; remoteAddress=[string]$_.RemoteAddress; remotePort=[int]$_.RemotePort; state=[string]$_.State
      }
    }
    Get-NetUDPEndpoint -ErrorAction SilentlyContinue | Where-Object OwningProcess -gt 0 | ForEach-Object {
      $owner=$processes[[int]$_.OwningProcess]
      $root=Resolve-AppRoot([int]$_.OwningProcess)
      $rows += [pscustomobject]@{
        protocol='UDP'; pid=[int]$_.OwningProcess; processName=$(if($owner){$owner.name}else{'System'}); path=$(if($owner){$owner.path}else{''}); isApp=$(if($owner){$owner.isApp}else{$false})
        parentPid=$(if($owner){[int]$owner.parentPid}else{0}); rootPid=$(if($root){[int]$root.pid}else{[int]$_.OwningProcess}); rootName=$(if($root){$root.name}else{$(if($owner){$owner.name}else{'System'})}); rootPath=$(if($root){$root.path}else{$(if($owner){$owner.path}else{''})}); rootIsApp=$(if($root){$root.isApp}else{$false})
        localAddress=[string]$_.LocalAddress; localPort=[int]$_.LocalPort; remoteAddress=''; remotePort=0; state='Endpoint'
      }
    }
    $rows | Sort-Object processName,protocol,localPort | Select-Object -First 2500
  `, [], 10000));
}

function normalizeNetworkPolicy(value) {
  const programPath = path.resolve(String(value?.path || ''));
  if (!programPath || path.extname(programPath).toLowerCase() !== '.exe' || !fs.existsSync(programPath)) throw new Error('Select a running application with an accessible executable path.');
  const block = ['none', 'lan', 'wan', 'both'].includes(value?.block) ? value.block : 'none';
  const priority = ['low', 'normal', 'high'].includes(value?.priority) ? value.priority : 'normal';
  const uploadBps = Math.max(0, Math.min(10_000_000_000, Math.round(Number(value?.uploadBps || 0))));
  const downloadBps = Math.max(0, Math.min(10_000_000_000, Math.round(Number(value?.downloadBps || 0))));
  return { id: networkPolicyId(programPath), path: programPath, name: path.basename(programPath), block, priority, uploadBps, downloadBps };
}

async function removeNetworkPolicyRules(policy, unloadEngine = false) {
  const names = networkPolicyNames(policy.id);
  await runElevatedPowerShell(`
    Get-NetFirewallRule -Group 'Pulse Network Control' -ErrorAction SilentlyContinue | Where-Object DisplayName -Like ${psQuote(`${names.firewallPrefix}-*`)} | Remove-NetFirewallRule -ErrorAction SilentlyContinue
    Remove-NetQosPolicy -Name ${psQuote(names.upload)} -Confirm:$false -ErrorAction SilentlyContinue
    Remove-NetQosPolicy -Name ${psQuote(names.priority)} -Confirm:$false -ErrorAction SilentlyContinue
    ${unloadEngine ? networkEngineUnloadCommand() : ''}
  `, 'Removing network controls');
}

function networkPolicyRuleCommands(policy) {
  const names = networkPolicyNames(policy.id);
  const address = policy.block === 'lan' ? 'LocalSubnet' : policy.block === 'wan' ? 'Internet' : policy.block === 'both' ? 'Any' : null;
  const dscp = policy.priority === 'high' ? 46 : policy.priority === 'low' ? 8 : 0;
  const commands = [
    `Get-NetFirewallRule -Group 'Pulse Network Control' -ErrorAction SilentlyContinue | Where-Object DisplayName -Like ${psQuote(`${names.firewallPrefix}-*`)} | Remove-NetFirewallRule -ErrorAction SilentlyContinue`,
    `Remove-NetQosPolicy -Name ${psQuote(names.upload)} -Confirm:$false -ErrorAction SilentlyContinue`,
    `Remove-NetQosPolicy -Name ${psQuote(names.priority)} -Confirm:$false -ErrorAction SilentlyContinue`
  ];
  if (address) {
    commands.push(`New-NetFirewallRule -DisplayName ${psQuote(`${names.firewallPrefix}-Outbound`)} -Group 'Pulse Network Control' -Direction Outbound -Action Block -Program ${psQuote(policy.path)} -RemoteAddress ${psQuote(address)} -Profile Any -ErrorAction Stop | Out-Null`);
    commands.push(`New-NetFirewallRule -DisplayName ${psQuote(`${names.firewallPrefix}-Inbound`)} -Group 'Pulse Network Control' -Direction Inbound -Action Block -Program ${psQuote(policy.path)} -RemoteAddress ${psQuote(address)} -Profile Any -ErrorAction Stop | Out-Null`);
  }
  if (dscp) commands.push(`New-NetQosPolicy -Name ${psQuote(names.priority)} -AppPathNameMatchCondition ${psQuote(policy.path)} -DSCPAction ${dscp} -PolicyStore ActiveStore -ErrorAction Stop | Out-Null`);
  return commands;
}

async function applyNetworkPolicies(values) {
  const policies = asArray(values).map(normalizeNetworkPolicy);
  if (!policies.length) return [];
  const driver = await getNetworkDriverStatus();
  if (policies.some((policy) => policy.uploadBps || policy.downloadBps) && !driver.packageReady) throw new Error('Bandwidth limiting requires the bundled signed WinDivert packet engine.');
  const updatedPolicies = { ...networkPolicies };
  const commands = [];
  for (const policy of policies) {
    const key = policy.path.toLowerCase();
    const previousPolicy = networkPolicies[key];
    updatedPolicies[key] = policy;
    const rulesChanged = (previousPolicy?.block || 'none') !== policy.block ||
      (previousPolicy?.priority || 'normal') !== policy.priority;
    if (rulesChanged) commands.push(...networkPolicyRuleCommands(policy));
  }
  const needsEngine = Object.values(updatedPolicies).some((item) => Number(item.uploadBps) > 0 || Number(item.downloadBps) > 0);
  try {
    await syncNetworkEngine({ start: needsEngine, elevatedCommands: commands, policies: updatedPolicies });
  } catch (error) {
    writeNetworkEnginePolicies(networkPolicies);
    throw error;
  }
  networkPolicies = updatedPolicies;
  writeJson('network-policies.json', updatedPolicies);
  return policies;
}

async function applyNetworkPolicy(value) {
  return (await applyNetworkPolicies([value]))[0];
}

async function removeNetworkPolicy(programPath) {
  const key = String(programPath || '').toLowerCase();
  const policy = networkPolicies[key];
  if (!policy) return true;
  const updatedPolicies = { ...networkPolicies };
  delete updatedPolicies[key];
  if (policy.block !== 'none' || policy.priority !== 'normal') {
    await removeNetworkPolicyRules(policy, false);
  }
  const { policyCount } = await syncNetworkEngine({ policies: updatedPolicies });
  if (!policyCount) writeNetworkEnginePolicies(updatedPolicies);
  networkPolicies = updatedPolicies;
  writeJson('network-policies.json', updatedPolicies);
  return true;
}

async function removeNetworkPolicies(programPaths) {
  const keys = [...new Set(asArray(programPaths).map((value) => String(value || '').toLowerCase()).filter(Boolean))];
  const policies = keys.map((key) => networkPolicies[key]).filter(Boolean);
  if (!policies.length) return true;
  const updatedPolicies = { ...networkPolicies };
  for (const key of keys) delete updatedPolicies[key];
  const commands = policies
    .filter((policy) => policy.block !== 'none' || policy.priority !== 'normal')
    .flatMap((policy) => networkPolicyRuleCommands({ ...policy, block: 'none', priority: 'normal' }));
  await syncNetworkEngine({ elevatedCommands: commands, policies: updatedPolicies });
  networkPolicies = updatedPolicies;
  writeJson('network-policies.json', updatedPolicies);
  return true;
}

async function clearNetworkPolicies() {
  const policies = Object.values(networkPolicies);
  const driverStatus = await getNetworkDriverStatus();
  await stopNetworkEngine();
  if (policies.length || driverStatus.running || driverStatus.installed) {
    await runElevatedPowerShell(`
      Get-NetFirewallRule -Group 'Pulse Network Control' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
      Get-NetQosPolicy -ErrorAction SilentlyContinue | Where-Object Name -Like 'PulseNet-*-Upload' | Remove-NetQosPolicy -Confirm:$false -ErrorAction SilentlyContinue
      Get-NetQosPolicy -ErrorAction SilentlyContinue | Where-Object Name -Like 'PulseNet-*-Priority' | Remove-NetQosPolicy -Confirm:$false -ErrorAction SilentlyContinue
      ${networkEngineUnloadCommand()}
    `);
  }
  networkPolicies = {};
  writeJson('network-policies.json', networkPolicies);
  writeNetworkEnginePolicies(networkPolicies);
  return true;
}

async function closeTcpConnection(value) {
  if (value?.protocol !== 'TCP' || net.isIP(value.localAddress) !== 4 || net.isIP(value.remoteAddress) !== 4) throw new Error('Only established IPv4 TCP connections can be closed without the driver.');
  const localPort = Number(value.localPort);
  const remotePort = Number(value.remotePort);
  if (![localPort, remotePort].every((port) => Number.isInteger(port) && port > 0 && port <= 65535)) throw new Error('Invalid TCP connection ports.');
  const script = `
    Add-Type -TypeDefinition @'
using System;
using System.Net;
using System.Runtime.InteropServices;
public static class PulseTcpControl {
  [StructLayout(LayoutKind.Sequential)] public struct MIB_TCPROW { public uint state, localAddress, localPort, remoteAddress, remotePort; }
  [DllImport("iphlpapi.dll")] static extern uint SetTcpEntry(ref MIB_TCPROW row);
  static uint Address(string value) => BitConverter.ToUInt32(IPAddress.Parse(value).GetAddressBytes(), 0);
  static uint Port(int value) => (uint)IPAddress.HostToNetworkOrder((short)value) & 0xffff;
  public static void Close(string localAddress, int localPort, string remoteAddress, int remotePort) {
    var row=new MIB_TCPROW { state=12, localAddress=Address(localAddress), localPort=Port(localPort), remoteAddress=Address(remoteAddress), remotePort=Port(remotePort) };
    var result=SetTcpEntry(ref row); if(result!=0) throw new InvalidOperationException("SetTcpEntry failed with code " + result);
  }
}
'@
    [PulseTcpControl]::Close(${psQuote(value.localAddress)},${localPort},${psQuote(value.remoteAddress)},${remotePort})
  `;
  await runElevatedPowerShell(script);
  return true;
}

async function getTaskManagerReplacementStatus() {
  if (process.platform !== 'win32') return { available: false, enabled: false, conflict: false, message: 'This option is only available on Windows.' };
  let debuggerValue = '';
  try {
    debuggerValue = await powershell(`$value=(Get-ItemProperty -LiteralPath ${psQuote(taskManagerIfeoKey)} -ErrorAction SilentlyContinue).Debugger; if($value){[Console]::Out.Write([string]$value)}`);
  } catch {}
  const managed = debuggerValue.includes(taskManagerReplacementFlag);
  const enabled = managed;
  const conflict = Boolean(debuggerValue) && !managed;
  const available = app.isPackaged;
  const message = conflict
    ? 'Another Task Manager debugger or replacement is already configured.'
    : !available
      ? 'Install or run a packaged Pulse build to use this option.'
      : enabled
        ? (debuggerValue === pulseTaskManagerCommand() ? 'Pulse currently replaces Windows Task Manager.' : 'A different Pulse installation currently replaces Windows Task Manager.')
        : 'Windows Task Manager is currently the default.';
  return { available, enabled, conflict, message };
}

async function runElevatedPowerShell(script, operation = 'Administrator operation') {
  const operationId = crypto.randomUUID();
  const scriptPath = jsonFile(`elevated-${operationId}.ps1`);
  const resultPath = jsonFile(`elevated-result-${operationId}.txt`);
  const errorPath = jsonFile(`elevated-error-${operationId}.txt`);
  const wrappedScript = `
    $ErrorActionPreference='Stop'
    try {
      ${script}
      [IO.File]::WriteAllText(${psQuote(resultPath)},'0',[Text.Encoding]::UTF8)
      exit 0
    } catch {
      $detail=[string]$_.Exception.Message
      if($_.InvocationInfo.PositionMessage){$detail += [Environment]::NewLine + [string]$_.InvocationInfo.PositionMessage}
      [IO.File]::WriteAllText(${psQuote(errorPath)},$detail,[Text.Encoding]::UTF8)
      [IO.File]::WriteAllText(${psQuote(resultPath)},'1',[Text.Encoding]::UTF8)
      exit 1
    }
  `;
  fs.mkdirSync(app.getPath('userData'), { recursive: true });
  fs.writeFileSync(scriptPath, `\ufeff${wrappedScript}`, 'utf8');
  const launcher = `Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -Verb RunAs -ArgumentList @('-NoLogo','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',${psQuote(scriptPath)}) -WindowStyle Hidden | Out-Null`;
  try {
    await powershell(launcher, 30000);
    const deadline = Date.now() + 120000;
    while (!fs.existsSync(resultPath) && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (!fs.existsSync(resultPath)) {
      const timeout = new Error(`${operation} timed out while waiting for Windows administrator completion.`);
      timeout.killed = true;
      throw timeout;
    }
    if (fs.readFileSync(resultPath, 'utf8').replace(/^\uFEFF/, '').trim() !== '0') {
      let detail = '';
      try { detail = fs.readFileSync(errorPath, 'utf8').replace(/^\uFEFF/, '').trim(); } catch {}
      throw new Error(detail || `${operation} failed in the elevated process.`);
    }
  }
  catch (error) {
    let detail = '';
    try { detail = fs.readFileSync(errorPath, 'utf8').trim(); } catch {}
    const rawMessage = String(detail || error.message || 'Unknown elevation error').trim();
    try {
      fs.appendFileSync(
        jsonFile('pulse-diagnostics.log'),
        `[${new Date().toISOString()}] ${operation}\n${rawMessage}\n\n`,
        'utf8'
      );
    } catch {}
    const lowerMessage = rawMessage.toLowerCase();
    if (lowerMessage.includes('canceled') || lowerMessage.includes('cancelled') ||
        lowerMessage.includes('operation was canceled by the user')) {
      throw new Error(`${operation} was cancelled at the Windows administrator prompt.`);
    }
    if (error.killed || lowerMessage.includes('timed out') ||
        lowerMessage.includes('etimedout') || lowerMessage.includes('killed')) {
      throw new Error(`${operation} timed out. Please try again and approve the Windows administrator prompt.`);
    }
    if (!detail && (lowerMessage.includes('command failed:') ||
        lowerMessage.includes('-encodedcommand'))) {
      throw new Error(`${operation} failed before Windows returned a useful error. The full diagnostic was saved to pulse-diagnostics.log.`);
    }
    throw new Error(rawMessage);
  } finally {
    try { fs.unlinkSync(scriptPath); } catch {}
    try { fs.unlinkSync(resultPath); } catch {}
    try { fs.unlinkSync(errorPath); } catch {}
  }
}

async function setTaskManagerReplacement(enabled) {
  if (!app.isPackaged) throw new Error('Task Manager replacement is only available in a packaged Pulse build.');
  const status = await getTaskManagerReplacementStatus();
  if (enabled && status.conflict) throw new Error(status.message);
  const script = enabled
    ? `$key=${psQuote(taskManagerIfeoKey)}; New-Item -Path $key -Force | Out-Null; New-ItemProperty -LiteralPath $key -Name 'Debugger' -PropertyType String -Value ${psQuote(pulseTaskManagerCommand())} -Force | Out-Null`
    : `$key=${psQuote(taskManagerIfeoKey)}; $value=(Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).Debugger; if([string]$value -like '*${taskManagerReplacementFlag}*'){Remove-ItemProperty -LiteralPath $key -Name 'Debugger' -Force -ErrorAction SilentlyContinue}`;
  await runElevatedPowerShell(script);
  const updated = await getTaskManagerReplacementStatus();
  if (updated.enabled !== Boolean(enabled)) throw new Error('Windows did not apply the Task Manager replacement setting.');
  return updated;
}

function cpuUsage() {
  const current = os.cpus();
  let idleDelta = 0;
  let totalDelta = 0;
  const cores = [];
  for (let i = 0; i < current.length; i += 1) {
    const now = current[i].times;
    const previous = (lastCpu[i] || current[i]).times;
    const nowTotal = Object.values(now).reduce((sum, n) => sum + n, 0);
    const previousTotal = Object.values(previous).reduce((sum, n) => sum + n, 0);
    const coreIdle = now.idle - previous.idle;
    const coreTotal = nowTotal - previousTotal;
    idleDelta += coreIdle;
    totalDelta += coreTotal;
    cores.push(coreTotal ? Math.max(0, Math.min(100, (1 - coreIdle / coreTotal) * 100)) : 0);
  }
  lastCpu = current;
  return { total: totalDelta ? Math.max(0, Math.min(100, (1 - idleDelta / totalDelta) * 100)) : 0, cores };
}

async function getLiveTelemetry({ includeProcessGpu = false, includeGpuEngines = false } = {}) {
  const script = `
    $includeProcessGpu=${includeProcessGpu ? '$true' : '$false'}
    $includeGpuEngines=${includeGpuEngines ? '$true' : '$false'}
    $pool=[runspacefactory]::CreateRunspacePool(1,5)
    $pool.Open()
    function Start-TelemetryTask([scriptblock]$code) {
      $runner=[powershell]::Create()
      $runner.RunspacePool=$pool
      [void]$runner.AddScript($code.ToString())
      [pscustomobject]@{ runner=$runner; handle=$runner.BeginInvoke() }
    }
    function Complete-TelemetryTask($task) {
      try { @($task.runner.EndInvoke($task.handle)) }
      finally { $task.runner.Dispose() }
    }
    $telemetryResult=$null
    try {
      $processTask=Start-TelemetryTask {
        $cores=[Environment]::ProcessorCount
        $appPids=[System.Collections.Generic.HashSet[int]]::new()
        Get-Process -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | ForEach-Object { [void]$appPids.Add([int]$_.Id) }
        $processes=@(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -ErrorAction SilentlyContinue |
          Where-Object { $_.IDProcess -gt 0 -and $_.Name -notin @('_Total','Idle') } |
          ForEach-Object {
            [pscustomobject]@{
              pid=[int]$_.IDProcess; name=[string]$_.Name
              cpu=[math]::Round(([double]$_.PercentProcessorTime / [math]::Max(1,$cores)),1)
              memory=[double]$_.WorkingSetPrivate; read=[double]$_.IOReadBytesPersec; write=[double]$_.IOWriteBytesPersec
              networkWeight=[double]$_.IOOtherBytesPersec; threads=[int]$_.ThreadCount; handles=[int]$_.HandleCount
              isApp=$appPids.Contains([int]$_.IDProcess) -or [string]$_.Name -match '^steam(?:#[0-9]+)?$'
            }
          })
        $received=0L; $sent=0L
        [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
          Where-Object { $_.OperationalStatus -eq 'Up' -and $_.NetworkInterfaceType -ne 'Loopback' } |
          ForEach-Object { $stats=$_.GetIPv4Statistics(); $received += [int64]$stats.BytesReceived; $sent += [int64]$stats.BytesSent }
        [pscustomobject]@{ processes=$processes; receivedTotal=$received; sentTotal=$sent }
      }
      $memoryTask=Start-TelemetryTask {
        $memory=Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory -ErrorAction SilentlyContinue | Select-Object -First 1
        [pscustomobject]@{ available=[double]$memory.AvailableBytes; cached=[double]$memory.CacheBytes; committed=[double]$memory.CommittedBytes; commitLimit=[double]$memory.CommitLimit; pagedPool=[double]$memory.PoolPagedBytes; nonPagedPool=[double]$memory.PoolNonpagedBytes }
      }
      $processorTask=Start-TelemetryTask {
        $processors=@(Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -ErrorAction SilentlyContinue)
        $processor=$processors | Where-Object Name -eq '_Total' | Select-Object -First 1
        $cores=@($processors |
          Where-Object Name -match '^\\d+,\\d+$' |
          Sort-Object @{Expression={[int](($_.Name -split ',')[0])}},@{Expression={[int](($_.Name -split ',')[1])}} |
          ForEach-Object { [math]::Max(0,[math]::Min(100,[double]$_.PercentProcessorUtility)) })
        [pscustomobject]@{
          cpuClock=[double]$processor.ProcessorFrequency
          cpu=[math]::Max(0,[math]::Min(100,[double]$processor.PercentProcessorUtility))
          cpuCores=$cores
        }
      }
      $diskTask=Start-TelemetryTask {
        $disks=@(Get-CimInstance Win32_PerfFormattedData_PerfDisk_LogicalDisk -ErrorAction SilentlyContinue |
          Where-Object { $_.Name -ne '_Total' -and $_.Name -match '^[A-Z]:$' } |
          ForEach-Object { [pscustomobject]@{ name=$_.Name; activity=[math]::Min(100,[double]$_.PercentDiskTime); read=[double]$_.DiskReadBytesPersec; write=[double]$_.DiskWriteBytesPersec; queue=[double]$_.CurrentDiskQueueLength } })
        [pscustomobject]@{ disks=$disks }
      }
      $gpuProcessTask=$null
      if($includeProcessGpu -or $includeGpuEngines) {
        $gpuProcessTask=Start-TelemetryTask {
          $counters=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
            ForEach-Object {
              if($_.Name -match '^pid_(\\d+).*_phys_(\\d+)_eng_\\d+_engtype_(.+)$') {
                [pscustomobject]@{ pid=[int]$matches[1]; phys=[int]$matches[2]; type=[string]$matches[3]; value=[double]$_.UtilizationPercentage }
              }
            })
          $usage=@($counters | Group-Object pid |
            ForEach-Object { [pscustomobject]@{ pid=[int]$_.Name; gpu=[math]::Max(0,[math]::Min(100,[double](($_.Group | Measure-Object value -Maximum).Maximum))) } })
          $engineUsage=@($counters | Group-Object phys,type | ForEach-Object {
            $first=$_.Group | Select-Object -First 1
            $total=[double](($_.Group | Measure-Object value -Sum).Sum)
            [pscustomobject]@{ phys=[int]$first.phys; name=[string]$first.type; value=[math]::Max(0,[math]::Min(100,$total)) }
          })
          $adapters=@($engineUsage | Group-Object phys | Sort-Object {[int]$_.Name} | ForEach-Object {
            $engines=@($_.Group | Sort-Object name | Select-Object name,value)
            [pscustomobject]@{ index=[int]$_.Name; utilization=[math]::Max(0,[math]::Min(100,[double](($engines | Measure-Object value -Maximum).Maximum))); engines=$engines }
          })
          [pscustomobject]@{ processGpu=$usage; gpuEngines=$adapters }
        }
      }
      $processResult=Complete-TelemetryTask $processTask | Select-Object -First 1
      $memoryResult=Complete-TelemetryTask $memoryTask | Select-Object -First 1
      $processorResult=Complete-TelemetryTask $processorTask | Select-Object -First 1
      $diskResult=Complete-TelemetryTask $diskTask | Select-Object -First 1
      $gpuProcessResult=if($gpuProcessTask){Complete-TelemetryTask $gpuProcessTask | Select-Object -First 1}else{$null}
      $telemetryResult=[pscustomobject]@{
        processes=@($processResult.processes); disks=@($diskResult.disks)
        processGpu=@($gpuProcessResult.processGpu)
        gpuEngines=@($gpuProcessResult.gpuEngines)
        receivedTotal=[int64]$processResult.receivedTotal; sentTotal=[int64]$processResult.sentTotal
        cpuClock=[double]$processorResult.cpuClock; cpu=[double]$processorResult.cpu; cpuCores=@($processorResult.cpuCores); memory=$memoryResult
      }
    } finally {
      $pool.Close()
      $pool.Dispose()
    }
    $telemetryResult`;
  const raw = await psJson(script, {});
  const now = Date.now();
  let network = { received: 0, sent: 0 };
  if (lastNetworkTotals) {
    const seconds = Math.max(0.1, (now - lastNetworkTotals.time) / 1000);
    network = {
      received: Math.max(0, (Number(raw.receivedTotal || 0) - lastNetworkTotals.received) / seconds),
      sent: Math.max(0, (Number(raw.sentTotal || 0) - lastNetworkTotals.sent) / seconds)
    };
  }
  lastNetworkTotals = { received: Number(raw.receivedTotal || 0), sent: Number(raw.sentTotal || 0), time: now };
  const processes = asArray(raw.processes);
  const gpuByPid = new Map(asArray(raw.processGpu).filter(Boolean).map((entry) => [Number(entry.pid), Number(entry.gpu || 0)]));
  const totalWeight = processes.reduce((sum, process) => sum + Math.max(0, Number(process.networkWeight || 0)), 0);
  for (const process of processes) {
    const share = totalWeight ? Math.max(0, Number(process.networkWeight || 0)) / totalWeight : 0;
    process.networkReceived = network.received * share;
    process.networkSent = network.sent * share;
    process.network = process.networkReceived + process.networkSent;
    process.gpu = gpuByPid.get(Number(process.pid)) || 0;
    delete process.networkWeight;
  }
  return {
    processes, network, disks: asArray(raw.disks), gpuEngines: asArray(raw.gpuEngines).filter(Boolean), memoryStats: raw.memory || {}, cpuClock: Number(raw.cpuClock || 0),
    cpu: Number.isFinite(Number(raw.cpu)) ? Math.max(0, Math.min(100, Number(raw.cpu))) : null,
    cpuCores: asArray(raw.cpuCores).map(Number).filter(Number.isFinite).map((value) => Math.max(0, Math.min(100, value)))
  };
}

async function getLiveTelemetryOptimized({ includeProcessGpu = false, includeProcessScheduling = false, includeGpuEngines = false, page = 'processes' } = {}) {
  const processPage = ['processes', 'details', 'history'].includes(page);
  const includeProcesses = processPage || !cachedProcesses.length || Date.now() - cachedProcessesAt >= 5000;
  const raw = await requestTelemetry({
    includeProcesses,
    includeProcessGpu: includeProcesses && includeProcessGpu,
    includeProcessScheduling: includeProcesses && includeProcessScheduling,
    includeGpuEngines,
    includeDisks: page === 'performance'
  });
  const now = Date.now();
  let network = { received: 0, sent: 0 };
  if (lastNetworkTotals) {
    const seconds = Math.max(0.1, (now - lastNetworkTotals.time) / 1000);
    network = {
      received: Math.max(0, (Number(raw.receivedTotal || 0) - lastNetworkTotals.received) / seconds),
      sent: Math.max(0, (Number(raw.sentTotal || 0) - lastNetworkTotals.sent) / seconds)
    };
  }
  lastNetworkTotals = { received: Number(raw.receivedTotal || 0), sent: Number(raw.sentTotal || 0), time: now };

  if (includeProcesses) {
    const processes = asArray(raw.processes);
    const gpuByPid = new Map(asArray(raw.processGpu).filter(Boolean).map((entry) => [Number(entry.pid), Number(entry.gpu || 0)]));
    const totalWeight = processes.reduce((sum, process) => sum + Math.max(0, Number(process.networkWeight || 0)), 0);
    for (const process of processes) {
      if (/^steam(?:#\d+)?$/i.test(String(process.name || ''))) process.isApp = true;
      const share = totalWeight ? Math.max(0, Number(process.networkWeight || 0)) / totalWeight : 0;
      process.networkReceived = network.received * share;
      process.networkSent = network.sent * share;
      process.network = process.networkReceived + process.networkSent;
      process.gpu = gpuByPid.get(Number(process.pid)) || 0;
      delete process.networkWeight;
    }
    cachedProcesses = processes;
    cachedProcessesAt = now;
  }

  return {
    processes: cachedProcesses,
    network,
    disks: asArray(raw.disks).filter(Boolean),
    gpuEngines: asArray(raw.gpuEngines).filter(Boolean),
    memoryStats: raw.memory || {},
    cpuClock: Number(raw.cpuClock || 0),
    cpu: Number.isFinite(Number(raw.cpu)) ? Math.max(0, Math.min(100, Number(raw.cpu))) : null,
    cpuCores: asArray(raw.cpuCores).map(Number).filter(Number.isFinite).map((value) => Math.max(0, Math.min(100, value)))
  };
}

async function getStaticInfo() {
  if (staticInfoCache && asArray(staticInfoCache.gpu).length && asArray(staticInfoCache.disks).length) return staticInfoCache;
  const infoPromise = psJson(`
    $os = Get-CimInstance Win32_OperatingSystem
    $cs = Get-CimInstance Win32_ComputerSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $memoryModules = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue)
    $adapters = @([System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
      Where-Object { $_.OperationalStatus -eq 'Up' -and $_.NetworkInterfaceType -ne 'Loopback' } |
      ForEach-Object {
        $adapter=$_; $properties=$adapter.GetIPProperties()
        $ipv4=$properties.UnicastAddresses | Where-Object { $_.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork -and -not [System.Net.IPAddress]::IsLoopback($_.Address) } | Select-Object -First 1
        $gateway=$properties.GatewayAddresses | Where-Object { $_.Address.AddressFamily -eq [System.Net.Sockets.AddressFamily]::InterNetwork } | Select-Object -First 1
        [pscustomobject]@{ name=$adapter.Name; description=$adapter.Description; speed=[double]$adapter.Speed; type=$adapter.NetworkInterfaceType.ToString(); mac=$adapter.GetPhysicalAddress().ToString(); ipv4=$(if($ipv4){$ipv4.Address.ToString()}else{''}); gateway=$(if($gateway){$gateway.Address.ToString()}else{''}); dns=@($properties.DnsAddresses | ForEach-Object ToString) }
      })
    [pscustomobject]@{
      machine=$env:COMPUTERNAME
      os=$os.Caption
      osVersion=$os.Version
      cpu=$cpu.Name
      cores=[int]$cpu.NumberOfCores
      logical=[int]$cpu.NumberOfLogicalProcessors
      maxClock=[int]$cpu.MaxClockSpeed
      memory=[pscustomobject]@{ speed=[int](($memoryModules | Measure-Object ConfiguredClockSpeed -Maximum).Maximum); slotsUsed=$memoryModules.Count; manufacturer=($memoryModules | Select-Object -First 1 -ExpandProperty Manufacturer) }
      manufacturer=$cs.Manufacturer
      model=$cs.Model
      adapters=$adapters
    }
  `, {}, 8000);
  const gpuPromise = psJson(`
    $videoRegistry = @(Get-ChildItem 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Video\\*\\0000' -ErrorAction SilentlyContinue | ForEach-Object { Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue })
    $gpu = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ForEach-Object {
      $controller=$_; $registry=$videoRegistry | Where-Object DriverDesc -eq $controller.Name | Select-Object -First 1
      $memory=[double]$registry.'HardwareInformation.qwMemorySize'; if($memory -le 0){$memory=[double]$controller.AdapterRAM}
      [pscustomobject]@{ name=$controller.Name; memory=$memory; driver=$controller.DriverVersion; resolution=$(if($controller.CurrentHorizontalResolution){\"$($controller.CurrentHorizontalResolution) x $($controller.CurrentVerticalResolution)\"}else{''}); refreshRate=[int]$controller.CurrentRefreshRate }
    })
    if(-not $gpu.Count){
      $gpu = @($videoRegistry | Where-Object DriverDesc | ForEach-Object {
        [pscustomobject]@{ name=$_.DriverDesc; memory=[double]$_.'HardwareInformation.qwMemorySize'; driver=$_.DriverVersion; resolution=''; refreshRate=0 }
      })
    }
    $gpu
  `, [], 8000);
  const disksPromise = psJson(`
    $disks = @(Get-CimInstance Win32_LogicalDisk -Filter \"DriveType=3\" -ErrorAction SilentlyContinue | ForEach-Object {
      $logical=$_
      $partition=Get-CimAssociatedInstance -InputObject $logical -Association Win32_LogicalDiskToPartition -ErrorAction SilentlyContinue | Select-Object -First 1
      $physical=if($partition){Get-CimAssociatedInstance -InputObject $partition -Association Win32_DiskDriveToDiskPartition -ErrorAction SilentlyContinue | Select-Object -First 1}else{$null}
      [pscustomobject]@{ name=$logical.DeviceID; label=$logical.VolumeName; size=[double]$logical.Size; free=[double]$logical.FreeSpace; filesystem=$logical.FileSystem; model=$physical.Model; diskNumber=$physical.Index }
    })
    if(-not $disks.Count){
      $disks = @([System.IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq [System.IO.DriveType]::Fixed } | ForEach-Object {
        $drive=$_
        [pscustomobject]@{ name=$drive.Name.TrimEnd('\\'); label=$(if($drive.IsReady){$drive.VolumeLabel}else{''}); size=$(if($drive.IsReady){[double]$drive.TotalSize}else{0}); free=$(if($drive.IsReady){[double]$drive.AvailableFreeSpace}else{0}); filesystem=$(if($drive.IsReady){$drive.DriveFormat}else{''}); model=''; diskNumber=$null }
      })
    }
    $disks
  `, [], 8000);
  const externalIpPromise = (async () => {
    if (externalIpCache) return externalIpCache;
    try {
      const response = await fetch('https://api.ipify.org?format=json', { signal: AbortSignal.timeout(4500), headers: { 'User-Agent': 'Pulse-System-Monitor' } });
      if (!response.ok) return null;
      externalIpCache = (await response.json()).ip || null;
      return externalIpCache;
    } catch { return null; }
  })();
  const [freshInfo, freshGpu, freshDisks, externalIp] = await Promise.all([infoPromise, gpuPromise, disksPromise, externalIpPromise]);
  const info = {
    ...(staticInfoCache || {}),
    ...(!Array.isArray(freshInfo) && freshInfo ? freshInfo : {}),
    gpu: asArray(freshGpu).length ? asArray(freshGpu) : asArray(staticInfoCache?.gpu),
    disks: asArray(freshDisks).length ? asArray(freshDisks) : asArray(staticInfoCache?.disks)
  };
  if (Object.keys(info).length) {
    info.lanIp = asArray(info.adapters).find((adapter) => adapter.ipv4)?.ipv4 || Object.values(os.networkInterfaces()).flat().find((address) => address?.family === 'IPv4' && !address.internal)?.address || null;
    info.wanIp = externalIp || staticInfoCache?.wanIp || null;
  }
  staticInfoCache = info;
  return staticInfoCache;
}

function createTray() {
  if (tray) return;
  let image = nativeImage.createFromPath(path.join(__dirname, '..', 'assets', 'pulse-mark.png'));
  if (!image.isEmpty()) image = image.resize({ width: 18, height: 18 });
  tray = new Tray(image);
  tray.setToolTip('Pulse system intelligence');
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: 'Open Pulse', click: () => { mainWindow?.show(); mainWindow?.focus(); } },
    { type: 'separator' },
    { label: 'Quit', click: () => { isQuitting = true; app.quit(); } }
  ]));
  tray.on('double-click', () => { mainWindow?.show(); mainWindow?.focus(); });
}

function applyLoginSettings() {
  if (!app.isPackaged) return;
  app.setLoginItemSettings({
    openAtLogin: Boolean(behavior.startWithWindows),
    path: process.env.PORTABLE_EXECUTABLE_FILE || process.execPath,
    args: behavior.startMinimized ? ['--start-minimized'] : []
  });
}

function showMainWindow() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

function createWindow() {
  nativeTheme.themeSource = 'dark';
  mainWindow = new BrowserWindow({
    width: 1440,
    height: 900,
    minWidth: 1040,
    minHeight: 680,
    backgroundColor: '#0b0d10',
    title: 'Pulse',
    icon: nativeImage.createFromPath(path.join(__dirname, '..', 'assets', 'pulse-mark.png')),
    frame: false,
    show: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true
    }
  });
  mainWindow.on('minimize', (event) => {
    if (!behavior.minimizeToTray) return;
    event.preventDefault();
    createTray();
    mainWindow.hide();
  });
  mainWindow.on('close', (event) => {
    if (isQuitting || !behavior.minimizeToTray) return;
    event.preventDefault();
    createTray();
    mainWindow.hide();
  });
  mainWindow.loadFile(path.join(__dirname, 'renderer', 'index.html'));
  mainWindow.once('ready-to-show', () => {
    const taskManagerLaunch = process.argv.includes(taskManagerReplacementFlag) || forceShowOnReady;
    const startsMinimized = !taskManagerLaunch && (behavior.startMinimized || process.argv.includes('--start-minimized'));
    if (!startsMinimized) mainWindow.show();
    else if (behavior.minimizeToTray) createTray();
    else { mainWindow.show(); mainWindow.minimize(); }
  });
  if (process.argv.includes('--dev')) mainWindow.webContents.openDevTools({ mode: 'detach' });
}

const hasSingleInstanceLock = app.requestSingleInstanceLock();
if (!hasSingleInstanceLock) app.quit();
else app.on('second-instance', (_event, commandLine) => {
  forceShowOnReady = true;
  showMainWindow();
});

if (hasSingleInstanceLock) app.whenReady().then(() => {
  behavior = { ...behavior, ...readJson('behavior.json', {}) };
  uiSettings = sanitizeUiSettings(readJson('ui-settings.json', {}));
  networkPolicies = readJson('network-policies.json', {});
  processAffinityPolicies = sanitizeAffinityPolicies(readJson('process-affinity.json', {}));
  processPriorityPolicies = sanitizePriorityPolicies(readJson('process-priority.json', {}));
  processIconOverrides = readJson('process-icon-overrides.json', {});
  syncSchedulingEnforcementTimer();
  applyLoginSettings();
  createWindow();
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});
app.on('before-quit', () => {
  isQuitting = true;
  clearInterval(schedulingEnforcementTimer);
  schedulingEnforcementTimer = null;
  if (processIconCacheSaveTimer) {
    clearTimeout(processIconCacheSaveTimer);
    processIconCacheSaveTimer = null;
    writeJson('process-icon-cache.json', processIconCacheIndex || {});
  }
  stopTelemetryWorker();
});
app.on('window-all-closed', () => { if (process.platform !== 'darwin' && !behavior.minimizeToTray) app.quit(); });

ipcMain.handle('window:action', (_, action) => {
  if (!mainWindow) return;
  if (action === 'minimize') mainWindow.minimize();
  else if (action === 'maximize') mainWindow.isMaximized() ? mainWindow.unmaximize() : mainWindow.maximize();
  else if (action === 'close') mainWindow.close();
});
ipcMain.handle('window:always-on-top', (_, enabled) => mainWindow?.setAlwaysOnTop(Boolean(enabled)));
ipcMain.handle('app:get-behavior', () => ({ ...behavior, version: app.getVersion(), packaged: app.isPackaged }));
ipcMain.handle('app:get-ui-settings', () => ({ ...uiSettings }));
ipcMain.handle('app:update-ui-settings', async (_, updates) => {
  const safeUpdates = sanitizeUiSettings(updates);
  if (JSON.stringify(safeUpdates).length > 64 * 1024) throw new Error('The UI settings payload is too large.');
  uiSettings = { ...uiSettings, ...safeUpdates };
  writeJson('ui-settings.json', uiSettings);
  if (Object.hasOwn(safeUpdates, 'networkAqmProfile')) await syncNetworkEngineConfig();
  return { ...uiSettings };
});
ipcMain.handle('app:get-task-manager-replacement', () => getTaskManagerReplacementStatus());
ipcMain.handle('app:set-task-manager-replacement', (_, enabled) => setTaskManagerReplacement(Boolean(enabled)));
ipcMain.handle('app:update-behavior', (_, updates) => {
  const allowed = ['minimizeToTray', 'startMinimized', 'startWithWindows', 'autoCheckUpdates'];
  for (const key of allowed) if (key in (updates || {})) behavior[key] = Boolean(updates[key]);
  writeJson('behavior.json', behavior);
  applyLoginSettings();
  if (behavior.minimizeToTray) createTray();
  return { ...behavior };
});
ipcMain.handle('app:check-updates', () => ({
  current: app.getVersion(),
  status: 'current',
  message: 'You are running the latest locally installed Pulse preview.'
}));
ipcMain.handle('companion:status', () => ({ installed: Boolean(findSystemMonitor()), repository: systemMonitorRepository }));
ipcMain.handle('companion:open', () => {
  const executable = findSystemMonitor();
  if (!executable) return { installed: false, repository: systemMonitorRepository };
  const child = spawn(executable, [], { detached: true, stdio: 'ignore', windowsHide: false });
  child.unref();
  return { installed: true };
});
ipcMain.handle('companion:repository', async () => { await shell.openExternal(systemMonitorRepository); return true; });

ipcMain.handle('network:list', () => getNetworkConnections());
ipcMain.handle('network:traffic', () => getNetworkTraffic());
ipcMain.handle('network:policies', () => Object.values(networkPolicies));
ipcMain.handle('network:policy-apply', (_, value) => applyNetworkPolicy(value));
ipcMain.handle('network:policies-apply', (_, values) => applyNetworkPolicies(values));
ipcMain.handle('network:policy-remove', (_, programPath) => removeNetworkPolicy(programPath));
ipcMain.handle('network:policies-remove', (_, programPaths) => removeNetworkPolicies(programPaths));
ipcMain.handle('network:policies-clear', () => clearNetworkPolicies());
ipcMain.handle('network:close', (_, value) => closeTcpConnection(value));
ipcMain.handle('network:driver-status', () => getNetworkDriverStatus());
ipcMain.handle('network:driver-install', () => installNetworkDriver());
ipcMain.handle('network:driver-uninstall', () => uninstallNetworkDriver());

ipcMain.handle('system:static-info', () => getStaticInfo());
ipcMain.handle('system:gpu-metrics', async () => asArray(await psJson(`
  $libraryPaths = @(
    (Join-Path $env:ProgramFiles 'SiR System Monitor\\resources\\sensor-host\\LibreHardwareMonitorLib.dll'),
    (Join-Path \${env:ProgramFiles(x86)} 'SiR System Monitor\\resources\\sensor-host\\LibreHardwareMonitorLib.dll')
  )
  $libraryPath = $libraryPaths | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
  $result=@()
  if($libraryPath) {
    $computer=$null
    try {
      [Environment]::CurrentDirectory=Split-Path $libraryPath
      Add-Type -Path $libraryPath -ErrorAction Stop
      $computer=New-Object LibreHardwareMonitor.Hardware.Computer
      $computer.IsGpuEnabled=$true; $computer.Open()
      foreach($gpu in $computer.Hardware | Where-Object { $_.HardwareType.ToString() -match '^Gpu' }) {
        $gpu.Update(); $sensors=@($gpu.Sensors)
        function Value-Of($sensorType,$patterns) {
          $match=$sensors | Where-Object { $_.SensorType.ToString() -eq $sensorType -and $_.Name -match $patterns } | Select-Object -First 1
          if($match){[double]$match.Value}else{0}
        }
        $total=Value-Of 'SmallData' 'GPU Memory Total|Dedicated Memory Total'
        $used=Value-Of 'SmallData' 'D3D Dedicated Memory Used|GPU Memory Used'
        $free=Value-Of 'SmallData' 'D3D Dedicated Memory Free|GPU Memory Free'
        $engines=@($sensors |
          Where-Object { $_.SensorType.ToString() -eq 'Load' -and $null -ne $_.Value } |
          Group-Object Name |
          ForEach-Object {
            [pscustomobject]@{
              name=[string]$_.Name
              value=[double](($_.Group | Measure-Object Value -Maximum).Maximum)
            }
          } |
          Sort-Object Name)
        $loads=@($engines | Where-Object { $_.name -match 'GPU Core|D3D 3D' } | ForEach-Object { [double]$_.value })
        $result += [pscustomobject]@{
          name=$gpu.Name; total=$total*1MB; used=$used*1MB; free=$free*1MB
          utilization=$(if($loads.Count){[double](($loads | Measure-Object -Maximum).Maximum)}else{0})
          engines=$engines
          power=(Value-Of 'Power' 'GPU Package|GPU Power'); coreClock=(Value-Of 'Clock' '^GPU Core$|GPU Core Clock'); memoryClock=(Value-Of 'Clock' '^GPU Memory$|GPU Memory Clock')
        }
      }
    } catch {} finally { if($computer){$computer.Close()} }
  }
  $result`)));

const processIconCacheDirectory = () => path.join(app.getPath('userData'), 'process-icon-cache');
const processIconOverrideDirectory = () => path.join(app.getPath('userData'), 'process-icon-overrides');
const processIconOverrideKey = (filePath) => crypto.createHash('sha256').update(path.resolve(String(filePath)).toLowerCase()).digest('hex').slice(0, 32);
const processIconOverrideMaxSize = 256;

function normalizeProcessIconOverride(image) {
  if (!image || image.isEmpty()) throw new Error('Custom process icon is empty.');
  const size = image.getSize();
  const largestSide = Math.max(Number(size.width || 0), Number(size.height || 0));
  if (!largestSide || largestSide <= processIconOverrideMaxSize) return image;
  const scale = processIconOverrideMaxSize / largestSide;
  return image.resize({
    width: Math.max(1, Math.round(size.width * scale)),
    height: Math.max(1, Math.round(size.height * scale)),
    quality: 'best'
  });
}

function readProcessIconOverride(filePath) {
  if (!filePath) return null;
  const key = processIconOverrideKey(filePath);
  const entry = processIconOverrides[key];
  if (!entry || entry.targetPath !== path.resolve(filePath).toLowerCase() || !entry.file) return null;
  try {
    const storedPath = path.join(processIconOverrideDirectory(), path.basename(entry.file));
    const image = nativeImage.createFromPath(storedPath);
    const normalizedImage = normalizeProcessIconOverride(image);
    const size = image.getSize();
    if (Math.max(size.width, size.height) > processIconOverrideMaxSize) fs.writeFileSync(storedPath, normalizedImage.toPNG());
    return { key, entry, image: normalizedImage };
  } catch {
    delete processIconOverrides[key];
    writeJson('process-icon-overrides.json', processIconOverrides);
    return null;
  }
}

function storeProcessIconOverride(targetPath, sourcePath, image) {
  const normalizedImage = normalizeProcessIconOverride(image);
  const normalizedTarget = path.resolve(targetPath).toLowerCase();
  const key = processIconOverrideKey(normalizedTarget);
  const directory = processIconOverrideDirectory();
  const filename = `${key}.png`;
  fs.mkdirSync(directory, { recursive: true });
  const target = path.join(directory, filename);
  const temporary = `${target}.${process.pid}.tmp`;
  fs.writeFileSync(temporary, normalizedImage.toPNG());
  try { fs.unlinkSync(target); } catch {}
  fs.renameSync(temporary, target);
  processIconOverrides[key] = { targetPath: normalizedTarget, sourcePath: path.resolve(sourcePath), file: filename, updatedAt: Date.now() };
  writeJson('process-icon-overrides.json', processIconOverrides);
  return { key, entry: processIconOverrides[key], image: normalizedImage };
}

function removeProcessIconOverride(targetPath) {
  if (!targetPath) return false;
  const key = processIconOverrideKey(targetPath);
  const entry = processIconOverrides[key];
  if (!entry) return false;
  try { fs.unlinkSync(path.join(processIconOverrideDirectory(), path.basename(entry.file || ''))); } catch {}
  delete processIconOverrides[key];
  writeJson('process-icon-overrides.json', processIconOverrides);
  return true;
}

function loadProcessIconCacheIndex() {
  if (processIconCacheIndex) return processIconCacheIndex;
  processIconCacheIndex = readJson('process-icon-cache.json', {});
  if (!processIconCacheIndex || typeof processIconCacheIndex !== 'object' || Array.isArray(processIconCacheIndex)) processIconCacheIndex = {};
  fs.mkdirSync(processIconCacheDirectory(), { recursive: true });
  return processIconCacheIndex;
}

function scheduleProcessIconCacheSave() {
  clearTimeout(processIconCacheSaveTimer);
  processIconCacheSaveTimer = setTimeout(() => {
    processIconCacheSaveTimer = null;
    writeJson('process-icon-cache.json', processIconCacheIndex || {});
  }, 500);
  processIconCacheSaveTimer.unref?.();
}

function removeCachedProcessIcon(entry) {
  if (!entry?.file) return;
  try { fs.unlinkSync(path.join(processIconCacheDirectory(), path.basename(entry.file))); } catch {}
}

function pruneProcessIconCache() {
  const index = loadProcessIconCacheIndex();
  const now = Date.now();
  const maximumAge = 90 * 24 * 60 * 60 * 1000;
  const maximumEntries = 512;
  const maximumBytes = 32 * 1024 * 1024;
  const entries = [];
  let totalBytes = 0;
  for (const [key, entry] of Object.entries(index)) {
    const filePath = path.join(processIconCacheDirectory(), path.basename(entry?.file || ''));
    let size = 0;
    try { size = fs.statSync(filePath).size; }
    catch { delete index[key]; continue; }
    if (now - Number(entry.lastAccess || 0) > maximumAge) {
      removeCachedProcessIcon(entry);
      delete index[key];
      continue;
    }
    totalBytes += size;
    entries.push({ key, entry, size });
  }
  entries.sort((a, b) => Number(a.entry.lastAccess || 0) - Number(b.entry.lastAccess || 0));
  while (entries.length > maximumEntries || totalBytes > maximumBytes) {
    const oldest = entries.shift();
    removeCachedProcessIcon(oldest.entry);
    delete index[oldest.key];
    totalBytes -= oldest.size;
  }
  const referencedFiles = new Set(Object.values(index).map((entry) => path.basename(entry.file || '')).filter(Boolean));
  for (const file of fs.readdirSync(processIconCacheDirectory(), { withFileTypes: true })) {
    if (!file.isFile() || referencedFiles.has(file.name)) continue;
    try { fs.unlinkSync(path.join(processIconCacheDirectory(), file.name)); } catch {}
  }
  scheduleProcessIconCacheSave();
}

function processIconFingerprint(filePath) {
  try {
    const stat = fs.statSync(filePath);
    return `${stat.size}:${Math.trunc(stat.mtimeMs)}`;
  } catch { return null; }
}

function readCachedProcessIcon(filePath) {
  const normalizedPath = path.resolve(filePath).toLowerCase();
  const key = crypto.createHash('sha256').update(normalizedPath).digest('hex').slice(0, 32);
  const fingerprint = processIconFingerprint(filePath);
  if (!fingerprint) return { key, fingerprint: null, image: null };
  const index = loadProcessIconCacheIndex();
  const entry = index[key];
  if (!entry || entry.path !== normalizedPath || entry.fingerprint !== fingerprint) {
    if (entry) {
      removeCachedProcessIcon(entry);
      delete index[key];
      scheduleProcessIconCacheSave();
    }
    return { key, fingerprint, image: null };
  }
  try {
    const image = nativeImage.createFromPath(path.join(processIconCacheDirectory(), path.basename(entry.file)));
    if (image.isEmpty()) throw new Error('Cached icon is empty.');
    entry.lastAccess = Date.now();
    scheduleProcessIconCacheSave();
    return { key, fingerprint, image };
  } catch {
    removeCachedProcessIcon(entry);
    delete index[key];
    scheduleProcessIconCacheSave();
    return { key, fingerprint, image: null };
  }
}

function storeCachedProcessIcon(filePath, key, fingerprint, image) {
  if (!fingerprint || !image || image.isEmpty()) return;
  const index = loadProcessIconCacheIndex();
  const normalizedPath = path.resolve(filePath).toLowerCase();
  const filename = `${key}.png`;
  const previous = index[key];
  if (previous?.file && previous.file !== filename) removeCachedProcessIcon(previous);
  const target = path.join(processIconCacheDirectory(), filename);
  const temporary = `${target}.${process.pid}.tmp`;
  try {
    fs.writeFileSync(temporary, image.toPNG());
    try { fs.unlinkSync(target); } catch {}
    fs.renameSync(temporary, target);
    index[key] = { path: normalizedPath, fingerprint, file: filename, lastAccess: Date.now() };
    scheduleProcessIconCacheSave();
  } catch {
    try { fs.unlinkSync(temporary); } catch {}
  }
}

function processIconImageFingerprint(image) {
  if (!image || image.isEmpty()) return null;
  try {
    const normalized = image.resize({ width: 32, height: 32, quality: 'best' });
    return crypto.createHash('sha256').update(normalized.toPNG()).digest('hex');
  } catch { return null; }
}

let genericProcessIconFingerprintPromise = null;
function getGenericProcessIconFingerprint() {
  if (genericProcessIconFingerprintPromise) return genericProcessIconFingerprintPromise;
  genericProcessIconFingerprintPromise = (async () => {
    const stub = path.join(app.getPath('temp'), `pulse-generic-icon-${process.pid}.exe`);
    try {
      fs.writeFileSync(stub, Buffer.alloc(0));
      return processIconImageFingerprint(await app.getFileIcon(stub, { size: 'normal' }));
    } catch { return null; }
    finally { try { fs.unlinkSync(stub); } catch {} }
  })();
  return genericProcessIconFingerprintPromise;
}

function discardCachedProcessIcon(cached) {
  if (!cached?.key) return;
  const index = loadProcessIconCacheIndex();
  const entry = index[cached.key];
  if (!entry) return;
  removeCachedProcessIcon(entry);
  delete index[cached.key];
  scheduleProcessIconCacheSave();
}

function packagedApplicationIcon(filePath) {
  const normalized = path.resolve(filePath);
  const marker = `${path.sep}WindowsApps${path.sep}`.toLowerCase();
  const markerIndex = normalized.toLowerCase().indexOf(marker);
  if (markerIndex < 0) return null;
  const remainder = normalized.slice(markerIndex + marker.length);
  const packageName = remainder.split(path.sep)[0];
  if (!packageName) return null;
  const packageRoot = normalized.slice(0, markerIndex + marker.length + packageName.length);
  const manifestPath = path.join(packageRoot, 'AppxManifest.xml');
  try {
    const manifest = fs.readFileSync(manifestPath, 'utf8');
    const logos = [...manifest.matchAll(/(?:Square44x44Logo|Square150x150Logo|Logo)\s*=\s*["']([^"']+)["']/gi)].map((match) => match[1]);
    for (const logo of logos) {
      const direct = path.resolve(packageRoot, logo.replaceAll('/', path.sep));
      const directory = path.dirname(direct);
      const extension = path.extname(direct);
      const stem = path.basename(direct, extension);
      const candidates = [direct];
      if (fs.existsSync(directory)) {
        candidates.push(...fs.readdirSync(directory)
          .filter((name) => name.toLowerCase().startsWith(`${stem.toLowerCase()}.`) && /\.(png|jpe?g|ico)$/i.test(name))
          .sort((left, right) => Number(/targetsize-(\d+)/i.exec(right)?.[1] || /scale-(\d+)/i.exec(right)?.[1] || 0) - Number(/targetsize-(\d+)/i.exec(left)?.[1] || /scale-(\d+)/i.exec(left)?.[1] || 0))
          .map((name) => path.join(directory, name)));
      }
      for (const candidate of candidates) {
        const image = nativeImage.createFromPath(candidate);
        if (!image.isEmpty()) return image;
      }
    }
  } catch {}
  return null;
}

async function resolveProcessFileIcon(filePath, genericFingerprint) {
  if (!filePath || !fs.existsSync(filePath)) return null;
  const cached = readCachedProcessIcon(filePath);
  if (path.basename(filePath).toLowerCase() === 'pulse.exe') {
    const image = nativeImage.createFromPath(path.join(__dirname, '..', 'assets', 'pulse-mark.png'));
    if (!image.isEmpty()) {
      if (!cached.image || processIconImageFingerprint(cached.image) !== processIconImageFingerprint(image)) {
        storeCachedProcessIcon(filePath, cached.key, cached.fingerprint, image);
      }
      return image;
    }
  }
  if (cached.image && processIconImageFingerprint(cached.image) !== genericFingerprint) return cached.image;
  if (cached.image) discardCachedProcessIcon(cached);
  let image = null;
  try { image = await app.getFileIcon(filePath, { size: 'normal' }); } catch {}
  if (!image || image.isEmpty() || processIconImageFingerprint(image) === genericFingerprint) image = packagedApplicationIcon(filePath);
  if (!image || image.isEmpty() || processIconImageFingerprint(image) === genericFingerprint) return null;
  storeCachedProcessIcon(filePath, cached.key, cached.fingerprint, image);
  return image;
}

async function getWindowProcessIcons(values) {
  const pids = [...new Set(asArray(values).map(Number).filter((pid) => Number.isInteger(pid) && pid > 0))].slice(0, 100);
  if (!pids.length) return {};
  const rows = asArray(await psJson(`
    Add-Type -AssemblyName System.Drawing
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PulseWindowIcon {
  [DllImport("user32.dll", CharSet=CharSet.Auto, SetLastError=true)]
  public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint message, IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out IntPtr result);
  [DllImport("user32.dll", EntryPoint="GetClassLongPtrW", SetLastError=true)]
  public static extern IntPtr GetClassLongPtr(IntPtr hWnd, int index);
  [DllImport("user32.dll", EntryPoint="GetClassLongW", SetLastError=true)]
  public static extern uint GetClassLong32(IntPtr hWnd, int index);
}
'@
    $rows=@()
    foreach($processId in @(${pids.join(',')})) {
      $process=Get-Process -Id $processId -ErrorAction SilentlyContinue
      $window=if($process){[IntPtr]$process.MainWindowHandle}else{[IntPtr]::Zero}
      if($window -eq [IntPtr]::Zero){continue}
      $icon=[IntPtr]::Zero
      foreach($kind in @(0,2,1)) {
        $answer=[IntPtr]::Zero
        [void][PulseWindowIcon]::SendMessageTimeout($window,0x7F,[IntPtr]$kind,[IntPtr]::Zero,2,200,[ref]$answer)
        if($answer -ne [IntPtr]::Zero){$icon=$answer;break}
      }
      if($icon -eq [IntPtr]::Zero) {
        $icon=if([IntPtr]::Size -eq 8){[PulseWindowIcon]::GetClassLongPtr($window,-14)}else{[IntPtr][PulseWindowIcon]::GetClassLong32($window,-14)}
      }
      if($icon -eq [IntPtr]::Zero) {
        $icon=if([IntPtr]::Size -eq 8){[PulseWindowIcon]::GetClassLongPtr($window,-34)}else{[IntPtr][PulseWindowIcon]::GetClassLong32($window,-34)}
      }
      if($icon -eq [IntPtr]::Zero){continue}
      $bitmap=$null; $stream=$null
      try {
        $bitmap=[System.Drawing.Icon]::FromHandle($icon).ToBitmap()
        $stream=[System.IO.MemoryStream]::new()
        $bitmap.Save($stream,[System.Drawing.Imaging.ImageFormat]::Png)
        $rows += [pscustomobject]@{pid=[int]$processId;icon=('data:image/png;base64,'+[Convert]::ToBase64String($stream.ToArray()))}
      } catch {} finally {
        if($stream){$stream.Dispose()}
        if($bitmap){$bitmap.Dispose()}
      }
    }
    $rows`, []));
  return Object.fromEntries(rows.filter((row) => row?.icon).map((row) => [Number(row.pid), row.icon]));
}

ipcMain.handle('icons:processes', async (_, values) => {
  const requests = new Map();
  for (const value of asArray(values)) {
    const pid = Number(typeof value === 'object' ? value?.pid : value);
    if (!Number.isInteger(pid) || pid <= 0 || requests.has(pid)) continue;
    requests.set(pid, { pid, isApp: Boolean(typeof value === 'object' && value?.isApp) });
    if (requests.size >= 300) break;
  }
  const pids = [...requests.keys()];
  if (!pids.length) return {};
  const appPids = pids.filter((pid) => requests.get(pid)?.isApp);
  const windowIcons = await getWindowProcessIcons(appPids);
  const genericFingerprint = await getGenericProcessIconFingerprint();
  const result = {};
  const rows = asArray(await psJson(`
    $wanted=@(${pids.join(',')})
    $rows=@()
    foreach($processId in $wanted) {
      $paths=[System.Collections.Generic.List[string]]::new()
      try {
        $direct=[string](Get-Process -Id $processId -ErrorAction Stop).Path
        if($direct){[void]$paths.Add($direct)}
      } catch {}
      $current=Get-CimInstance Win32_Process -Filter "ProcessId=$processId" -ErrorAction SilentlyContinue
      $visited=[System.Collections.Generic.HashSet[int]]::new()
      for($depth=0; $current -and $depth -lt 6 -and $visited.Add([int]$current.ProcessId); $depth++) {
        $candidate=[string]$current.ExecutablePath
        if($candidate -and -not $paths.Contains($candidate)){[void]$paths.Add($candidate)}
        if([int]$current.ParentProcessId -le 0){break}
        $parentId=[int]$current.ParentProcessId
        $current=Get-CimInstance Win32_Process -Filter "ProcessId=$parentId" -ErrorAction SilentlyContinue
      }
      $rows += [pscustomobject]@{pid=[int]$processId;path=$(if($paths.Count){$paths[0]}else{''});paths=@($paths)}
    }
    $rows`));
  const sharedWindowIcons = new Map();
  for (const row of rows) {
    const windowData = windowIcons[row.pid];
    const windowImage = windowData ? nativeImage.createFromDataURL(windowData) : null;
    if (!row.path || !windowImage || windowImage.isEmpty() || processIconImageFingerprint(windowImage) === genericFingerprint) continue;
    sharedWindowIcons.set(path.resolve(row.path).toLowerCase(), windowData);
  }
  await Promise.all(rows.map(async (row) => {
    try {
      for (const candidate of asArray(row.paths || row.path)) {
        const override = readProcessIconOverride(candidate);
        if (!override) continue;
        result[row.pid] = override.image.toDataURL();
        return;
      }
      const windowData = windowIcons[row.pid] || (row.path ? sharedWindowIcons.get(path.resolve(row.path).toLowerCase()) : null);
      const windowImage = windowData ? nativeImage.createFromDataURL(windowData) : null;
      if (windowImage && !windowImage.isEmpty() && processIconImageFingerprint(windowImage) !== genericFingerprint) {
        result[row.pid] = windowData;
        if (row.path) {
          const cached = readCachedProcessIcon(row.path);
          if (!cached.image || processIconImageFingerprint(cached.image) !== processIconImageFingerprint(windowImage)) {
            storeCachedProcessIcon(row.path, cached.key, cached.fingerprint, windowImage);
          }
        }
        return;
      }
      for (const candidate of asArray(row.paths || row.path)) {
        const image = await resolveProcessFileIcon(candidate, genericFingerprint);
        if (!image) continue;
        result[row.pid] = image.toDataURL();
        break;
      }
    } catch {}
  }));
  pruneProcessIconCache();
  const unresolved = appPids.filter((pid) => !result[pid]);
  if (unresolved.length) {
    const retryIcons = await getWindowProcessIcons(unresolved);
    for (const [pid, data] of Object.entries(retryIcons)) {
      const image = nativeImage.createFromDataURL(data);
      if (!image.isEmpty() && processIconImageFingerprint(image) !== genericFingerprint) result[pid] = data;
    }
  }
  return result;
});

ipcMain.handle('icons:files', async (_, values) => {
  const paths = [...new Set(asArray(values).filter((value) => typeof value === 'string' && value.length < 2048))].slice(0, 150);
  const result = {};
  await Promise.all(paths.map(async (filePath) => {
    try {
      if (!fs.existsSync(filePath)) return;
      const isImage = /\.(png|jpe?g|bmp|webp)$/i.test(filePath);
      const image = isImage ? nativeImage.createFromPath(filePath) : await app.getFileIcon(filePath, { size: 'small' });
      if (!image.isEmpty()) result[filePath] = image.toDataURL();
    } catch {}
  }));
  return result;
});
ipcMain.handle('system:snapshot', async (_, options = {}) => {
  const page = ['processes', 'performance', 'history', 'details'].includes(options?.page) ? options.page : 'processes';
  const { processes, network, disks, gpuEngines, memoryStats, cpuClock, cpu: utilityCpu, cpuCores: utilityCores } = await getLiveTelemetryOptimized({
    page,
    includeProcessGpu: Boolean(options?.includeProcessGpu),
    includeProcessScheduling: Boolean(options?.includeProcessScheduling),
    includeGpuEngines: Boolean(options?.includeGpuEngines)
  });
  const totalMemory = os.totalmem();
  const freeMemory = Number(memoryStats.available || 0) || os.freemem();
  const fallbackCpu = cpuUsage();
  const hasUtility = Number.isFinite(utilityCpu);
  return {
    timestamp: Date.now(),
    cpu: hasUtility ? utilityCpu : fallbackCpu.total,
    cpuCores: utilityCores.length ? utilityCores : fallbackCpu.cores,
    cpuSource: hasUtility ? 'Windows Processor Utility' : 'CPU time fallback',
    cpuClock,
    memory: {
      total: totalMemory, used: totalMemory - freeMemory, free: freeMemory,
      cached: Number(memoryStats.cached || 0), committed: Number(memoryStats.committed || 0), commitLimit: Number(memoryStats.commitLimit || 0),
      pagedPool: Number(memoryStats.pagedPool || 0), nonPagedPool: Number(memoryStats.nonPagedPool || 0)
    },
    network,
    disks,
    gpuEngines,
    uptime: os.uptime(),
    processes
  };
});

function enrichProcessScheduling(result, pid) {
  if (!result?.mask) throw new Error('Windows did not expose processor affinity for this process. It may require administrator access.');
  const unsignedMask = BigInt.asUintN(64, BigInt(result.mask));
  const programPath = String(result.path || '');
  const id = programPath ? affinityPolicyId(programPath) : null;
  const affinityPolicy = id ? processAffinityPolicies[id] : null;
  const priorityPolicy = id ? processPriorityPolicies[id] : null;
  return {
    ...result,
    pid,
    name: String(result.name || `Process ${pid}`),
    path: programPath,
    priority: allowedPriorities.has(result.priority) ? result.priority : 'Normal',
    logicalProcessors: affinityCoreCount(),
    systemLogicalProcessors: os.cpus().length,
    cores: affinityCoresFromMask(unsignedMask),
    mask: unsignedMask.toString(),
    affinityPersistent: Boolean(affinityPolicy),
    priorityPersistent: Boolean(priorityPolicy),
    persistent: Boolean(affinityPolicy),
    persistentMask: affinityPolicy?.mask || null,
    persistentPriority: priorityPolicy?.priority || null
  };
}

async function getProcessScheduling(value, force = false) {
  const pid = safePid(value);
  const cached = processSchedulingCache.get(pid);
  if (!force && cached && Date.now() - cached.time < 2000) return cached.value;
  const result = await psJson(`
    $process=Get-Process -Id ${pid} -ErrorAction Stop
    $cim=Get-CimInstance Win32_Process -Filter "ProcessId=${pid}" -ErrorAction SilentlyContinue
    [pscustomobject]@{
      pid=${pid}; name=[string]$process.ProcessName
      path=$(if($cim.ExecutablePath){[string]$cim.ExecutablePath}else{try{[string]$process.Path}catch{''}})
      priority=[string]$process.PriorityClass
      mask=$process.ProcessorAffinity.ToInt64().ToString()
    }`, null);
  const valueWithPolicies = enrichProcessScheduling(result, pid);
  processSchedulingCache.set(pid, { time: Date.now(), value: valueWithPolicies });
  return valueWithPolicies;
}

async function setProcessScheduling(value = {}) {
  const pid = safePid(value.pid);
  const { cores, mask } = affinityMaskFromCores(value.cores);
  const priority = String(value.priority || 'Normal');
  if (!allowedPriorities.has(priority)) throw new Error('Unsupported priority level.');
  const detail = await getProcessScheduling(pid, true);
  if ((value.persistentAffinity || value.persistentPriority) && !detail.path) {
    throw new Error('Windows did not expose this executable path, so Pulse cannot save persistent scheduling rules for it.');
  }
  const signedMask = BigInt.asIntN(64, mask);
  await powershell(`$process=Get-Process -Id ${pid} -ErrorAction Stop; $process.ProcessorAffinity=[IntPtr]::new([long]${signedMask.toString()}); $process.PriorityClass=${psQuote(priority)}`);
  if (detail.path) {
    const id = affinityPolicyId(detail.path);
    if (value.persistentAffinity) processAffinityPolicies[id] = { id, path: detail.path, name: path.basename(detail.path), mask: mask.toString(), cores };
    else delete processAffinityPolicies[id];
    if (value.persistentPriority) processPriorityPolicies[id] = { id, path: detail.path, name: path.basename(detail.path), priority };
    else delete processPriorityPolicies[id];
  }
  writeJson('process-affinity.json', processAffinityPolicies);
  writeJson('process-priority.json', processPriorityPolicies);
  processSchedulingCache.delete(pid);
  syncSchedulingEnforcementTimer();
  return getProcessScheduling(pid, true);
}

async function setProcessAffinity(value = {}) {
  const detail = await getProcessScheduling(value.pid);
  return setProcessScheduling({
    pid: value.pid,
    cores: value.cores,
    priority: detail.priority,
    persistentAffinity: Boolean(value.persistent),
    persistentPriority: detail.priorityPersistent
  });
}

async function getProcessDetails(value) {
  const pid = safePid(value);
  const result = await psJson(`
    $p = Get-CimInstance Win32_Process -Filter \"ProcessId=${pid}\" -ErrorAction SilentlyContinue
    $gp = Get-Process -Id ${pid} -ErrorAction SilentlyContinue
    if ($gp) {
      $owner = if($p){Invoke-CimMethod -InputObject $p -MethodName GetOwner -ErrorAction SilentlyContinue}else{$null}
      [pscustomobject]@{
        pid=${pid}; parentPid=$(if($p){[int]$p.ParentProcessId}else{0}); name=$(if($p.Name){$p.Name}else{$gp.ProcessName})
        path=$(if($p.ExecutablePath){$p.ExecutablePath}else{try{$gp.Path}catch{''}}); commandLine=$(if($p){$p.CommandLine}else{''})
        user=$(if($owner.User){\"$($owner.Domain)\\$($owner.User)\"}else{''})
        priority=[string]$gp.PriorityClass
        mask=$gp.ProcessorAffinity.ToInt64().ToString()
        startTime=$(try{$gp.StartTime.ToString('o')}catch{$null})
        description=$(try{$gp.Description}catch{''})
      }
    }`, null);
  if (!result) throw new Error('The process is no longer running or access was denied.');
  const detail = enrichProcessScheduling(result, pid);
  const iconOverride = detail.path ? readProcessIconOverride(detail.path) : null;
  detail.iconOverride = Boolean(iconOverride);
  detail.iconOverrideSource = iconOverride?.entry?.sourcePath || null;
  processSchedulingCache.set(pid, { time: Date.now(), value: detail });
  return detail;
}

ipcMain.handle('process:details', (_, value) => getProcessDetails(value));
ipcMain.handle('process:icon-choose', async (_, value) => {
  const detail = await getProcessDetails(value);
  if (!detail.path) throw new Error('Windows did not expose this executable path, so Pulse cannot save a custom icon for it.');
  const selection = await dialog.showOpenDialog(mainWindow, {
    title: `Choose an icon for ${path.basename(detail.path)}`,
    properties: ['openFile'],
    filters: [
      { name: 'Icons and applications', extensions: ['png', 'jpg', 'jpeg', 'bmp', 'webp', 'ico', 'exe', 'dll', 'lnk'] },
      { name: 'All files', extensions: ['*'] }
    ]
  });
  if (selection.canceled || !selection.filePaths[0]) return { canceled: true };
  const sourcePath = selection.filePaths[0];
  const isImage = /\.(png|jpe?g|bmp|webp|ico)$/i.test(sourcePath);
  const image = isImage ? nativeImage.createFromPath(sourcePath) : await app.getFileIcon(sourcePath, { size: 'normal' });
  if (!image || image.isEmpty()) throw new Error('Pulse could not extract an icon from that file.');
  const stored = storeProcessIconOverride(detail.path, sourcePath, image);
  return { canceled: false, targetPath: detail.path, icon: stored.image.toDataURL(), override: true, sourcePath };
});
ipcMain.handle('process:icon-reset', async (_, value) => {
  const detail = await getProcessDetails(value);
  if (!detail.path) throw new Error('Windows did not expose this executable path.');
  removeProcessIconOverride(detail.path);
  return { targetPath: detail.path, override: false };
});

ipcMain.handle('process:end', async (_, { pid: value, tree }) => {
  const pid = safePid(value);
  if (pid === process.pid) throw new Error('Pulse cannot end itself from this view.');
  await new Promise((resolve, reject) => execFile('taskkill.exe', ['/PID', String(pid), '/F', ...(tree ? ['/T'] : [])], { windowsHide: true }, (error, stdout, stderr) => error ? reject(new Error((stderr || stdout || error.message).trim())) : resolve()));
  return true;
});

ipcMain.handle('process:priority', async (_, { pid: value, priority }) => {
  const detail = await getProcessScheduling(value);
  await setProcessScheduling({ pid: value, cores: detail.cores, priority, persistentAffinity: detail.affinityPersistent, persistentPriority: false });
  return true;
});
ipcMain.handle('process:scheduling-get', (_, value) => getProcessScheduling(value));
ipcMain.handle('process:scheduling-set', (_, value) => setProcessScheduling(value));
ipcMain.handle('process:affinity-get', (_, value) => getProcessScheduling(value));
ipcMain.handle('process:affinity-set', (_, value) => setProcessAffinity(value));

ipcMain.handle('process:open-location', async (_, value) => {
  const pid = safePid(value);
  const result = await psJson(`$p=Get-CimInstance Win32_Process -Filter \"ProcessId=${pid}\"; [pscustomobject]@{path=$p.ExecutablePath}`, null);
  if (!result?.path) throw new Error('Windows did not expose this process path. Try running Pulse as administrator.');
  shell.showItemInFolder(result.path);
  return true;
});
ipcMain.handle('process:search-online', (_, name) => shell.openExternal(`https://www.bing.com/search?q=${encodeURIComponent(`${String(name)} Windows process`)}`));

ipcMain.handle('services:list', async () => asArray(await psJson(`
  Get-CimInstance Win32_Service | ForEach-Object { [pscustomobject]@{
    name=$_.Name; displayName=$_.DisplayName; status=$_.State; startType=$_.StartMode
    pid=[int]$_.ProcessId; description=$_.Description; account=$_.StartName
  }} | Sort-Object displayName`)));

ipcMain.handle('service:control', async (_, { name, action }) => {
  const allowedActions = new Set(['start', 'stop', 'restart']);
  if (!allowedActions.has(action)) throw new Error('Unsupported service action.');
  const quoted = psQuote(name);
  const script = action === 'restart'
    ? `Restart-Service -Name ${quoted} -Force -ErrorAction Stop`
    : `${action === 'start' ? 'Start' : 'Stop'}-Service -Name ${quoted} -ErrorAction Stop`;
  await powershell(script, 30000);
  return true;
});

ipcMain.handle('users:list', async () => asArray(await psJson(`
  $computer=$env:COMPUTERNAME
  $names=@($env:USERNAME)
  try {
    $names += Get-CimInstance Win32_LoggedOnUser -ErrorAction Stop | ForEach-Object { $_.Antecedent.Name }
  } catch {}
  try {
    $names += (& quser.exe 2>$null | Select-Object -Skip 1 | ForEach-Object { (($_ -replace '^>','').Trim() -split '\\s+')[0] })
  } catch {}
  $names | Where-Object { $_ -and $_ -notmatch '^(DWM-|UMFD-|SYSTEM$|LOCAL SERVICE$|NETWORK SERVICE$)' } |
    Sort-Object @{Expression={ if($_ -eq $env:USERNAME){0}else{1} }}, @{Expression={$_}} -Unique | ForEach-Object {
      $name=$_
      $account=Get-CimInstance Win32_UserAccount -Filter \"Name='$($name.Replace(\"'\",\"''\"))'\" -ErrorAction SilentlyContinue | Select-Object -First 1
      $isCurrent=$name -eq $env:USERNAME
      $sid=if($isCurrent){[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value}else{$account.SID}
      $picture=$null
      if($sid) {
        $pictureKey='Registry::HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users\\' + $sid
        $pictureProps=Get-ItemProperty $pictureKey -ErrorAction SilentlyContinue
        $picture=$pictureProps.Image1080; if(!$picture){$picture=$pictureProps.Image448}; if(!$picture){$picture=$pictureProps.Image240}
      }
      [pscustomobject]@{ name=$name; fullName=$account.FullName; domain=$(if($account.Domain){$account.Domain}else{$computer}); status=$(if($isCurrent){'Current user'}else{'Active'}); type=$(if($account.LocalAccount -or !$account){'Local'}else{'Domain'}); imagePath=$picture; isCurrent=$isCurrent; sid=$sid }
    }`)));

ipcMain.handle('task:run', async (_, { command, asAdmin }) => {
  const value = String(command || '').trim();
  if (!value) throw new Error('Enter a command or application name.');
  if (asAdmin) {
    await powershell(`Start-Process -FilePath 'cmd.exe' -ArgumentList @('/d','/s','/c',${psQuote(value)}) -Verb RunAs`);
  } else {
    const child = spawn(value, { shell: true, detached: true, stdio: 'ignore', windowsHide: false });
    child.unref();
  }
  return true;
});
