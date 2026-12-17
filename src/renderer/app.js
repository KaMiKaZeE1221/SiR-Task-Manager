const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const esc = (value = '') => String(value).replace(/[&<>'"]/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', "'": '&#39;', '"': '&quot;' }[char]));
const fontSizeSteps = new Set(['4', '6', '8', '10', '12', '14', '16']);
const legacyFontSizeMap = { compact: '4', default: '12', large: '16', xlarge: '16', 22: '16', 30: '16', 38: '16', 46: '16' };
const normalizeFontSize = (value) => fontSizeSteps.has(String(value)) ? String(value) : (legacyFontSizeMap[value] || '12');
const pageSize = 20;

const processColumnDefinitions = [
  { id: 'name', label: 'Name', required: true, width: 320 }, { id: 'pid', label: 'PID', width: 90 }, { id: 'cpu', label: 'CPU', numeric: true, width: 88 },
  { id: 'gpu', label: 'GPU', numeric: true, width: 88 }, { id: 'memory', label: 'Memory', numeric: true, width: 112 }, { id: 'disk', label: 'Disk', numeric: true, width: 122 },
  { id: 'read', label: 'Disk read', numeric: true, width: 104 }, { id: 'write', label: 'Disk write', numeric: true, width: 104 },
  { id: 'network', label: 'Network', numeric: true, width: 122 }, { id: 'threads', label: 'Threads', numeric: true, width: 92 },
  { id: 'handles', label: 'Handles', numeric: true, width: 92 }, { id: 'priority', label: 'Priority', width: 108 },
  { id: 'affinity', label: 'CPU affinity', width: 150 }, { id: 'status', label: 'Status', width: 90, sortable: false }
];
const defaultProcessColumns = ['name', 'pid', 'cpu', 'gpu', 'memory', 'disk', 'network', 'status'];
const historyColumnDefinitions = [
  { id: 'name', label: 'Name', required: true, width: 320 }, { id: 'cpuSeconds', label: 'CPU time', numeric: true, width: 130 },
  { id: 'peakMemory', label: 'Peak memory', numeric: true, width: 140 }, { id: 'network', label: 'Network', numeric: true, width: 130 },
  { id: 'pid', label: 'Latest PID', numeric: true, width: 100 }, { id: 'memory', label: 'Current memory', numeric: true, width: 140 },
  { id: 'peakGpu', label: 'Peak GPU', numeric: true, width: 110 }, { id: 'disk', label: 'Disk total', numeric: true, width: 130 },
  { id: 'read', label: 'Disk read', numeric: true, width: 125 }, { id: 'write', label: 'Disk write', numeric: true, width: 125 }
];
const defaultHistoryColumns = ['name', 'cpuSeconds', 'peakMemory', 'network'];
const detailColumnDefinitions = [
  { id: 'name', label: 'Name', required: true, width: 300 }, { id: 'pid', label: 'PID', numeric: true, width: 90 },
  { id: 'cpu', label: 'CPU', numeric: true, width: 90 }, { id: 'gpu', label: 'GPU', numeric: true, width: 90 },
  { id: 'memory', label: 'Memory', numeric: true, width: 120 }, { id: 'disk', label: 'Disk', numeric: true, width: 125 },
  { id: 'read', label: 'Disk read', numeric: true, width: 110 }, { id: 'write', label: 'Disk write', numeric: true, width: 110 },
  { id: 'network', label: 'Network', numeric: true, width: 125 }, { id: 'threads', label: 'Threads', numeric: true, width: 95 },
  { id: 'handles', label: 'Handles', numeric: true, width: 95 }, { id: 'priority', label: 'Priority', width: 108 },
  { id: 'affinity', label: 'CPU affinity', width: 150 },
  { id: 'status', label: 'Status', width: 90, sortable: false }
];
const defaultDetailColumns = ['name', 'pid', 'cpu', 'memory', 'threads', 'handles', 'priority'];
const tableDefinitions = { processes: processColumnDefinitions, history: historyColumnDefinitions, details: detailColumnDefinitions };
const tableDefaults = { processes: defaultProcessColumns, history: defaultHistoryColumns, details: defaultDetailColumns };
const tableSettingsKeys = { processes: 'processColumns', history: 'historyColumns', details: 'detailColumns' };
function normalizeTableColumns(columns, table) {
  const definitions = tableDefinitions[table];
  const defaults = tableDefaults[table];
  const ids = new Set(definitions.map((column) => column.id));
  const normalized = [...new Set(Array.isArray(columns) ? columns.filter((id) => ids.has(id)) : defaults)];
  if (!normalized.includes('name')) normalized.unshift('name');
  return normalized.length > 1 ? normalized : [...defaults];
}
function normalizeProcessColumns(columns) {
  return normalizeTableColumns(columns, 'processes');
}
function normalizeTableColumnWidths(widths) {
  const source = widths && typeof widths === 'object' && !Array.isArray(widths) ? widths : {};
  return Object.fromEntries(Object.entries(tableDefinitions).map(([table, definitions]) => {
    const allowed = new Set(definitions.map((column) => column.id));
    const values = source[table] && typeof source[table] === 'object' ? source[table] : {};
    return [table, Object.fromEntries(Object.entries(values).filter(([id, width]) => allowed.has(id) && Number.isFinite(Number(width))).map(([id, width]) => [id, Math.max(70, Math.min(480, Math.round(Number(width))))]))];
  }));
}

function normalizeGpuEngineSelections(selections) {
  if (!selections || typeof selections !== 'object' || Array.isArray(selections)) return {};
  return Object.fromEntries(Object.entries(selections).filter(([index, values]) => /^\d+$/.test(index) && Number(index) < 32 && Array.isArray(values)).map(([index, values]) => [index, values.slice(0, 3).map((value) => typeof value === 'string' ? value.slice(0, 160) : '')]));
}

function normalizeSort(sort, definitions, fallback) {
  const allowed = new Set(definitions.filter((column) => column.sortable !== false).map((column) => column.id));
  return {
    key: allowed.has(sort?.key) ? sort.key : fallback.key,
    direction: Number(sort?.direction) === 1 ? 1 : -1
  };
}

const state = {
  page: 'processes',
  snapshot: null,
  staticInfo: {},
  selectedPid: null,
  detailTarget: null,
  detailPath: null,
  detailIconOverride: false,
  affinityTarget: null,
  selectedService: null,
  search: '',
  sort: { key: 'cpu', direction: -1 },
  refreshing: false,
  timer: null,
  refreshGeneration: 0,
  interval: 2000,
  history: new Map(),
  series: { cpu: [], cpuCores: [], memory: [], network: [], networkDown: [], networkUp: [], disks: {}, gpu: {}, gpuEngines: {} },
  processIcons: new Map(),
  processIconNames: new Map(),
  iconAttempts: new Map(),
  iconRefreshes: 0,
  expandedProcessGroups: new Set(),
  processRows: new Map(),
  renderQueued: false,
  fileIcons: new Map(),
  gpuMetrics: [],
  gpuRefreshing: false,
  gpuEngineSelections: {},
  nativeGpuEngineNames: {},
  lastGpuRefresh: 0,
  networkConnections: [],
  networkTraffic: [],
  networkPolicies: [],
  networkDriver: { installed: false, running: false, packagePresent: false, packageReady: false, capabilities: {} },
  networkLoading: false,
  networkLastRefresh: 0,
  networkRenderedGroups: [],
  networkExpandedGroup: null,
  networkSort: { key: 'network', direction: -1 },
  networkLimit: pageSize,
  selectedNetworkApp: null,
  processFilter: 'all',
  backgroundProcessLimit: pageSize,
  historySort: { key: 'cpuSeconds', direction: -1 },
  detailSort: { key: 'name', direction: 1 },
  columnManagerTable: 'processes',
  performanceResource: 'cpu',
  cpuGraphMode: 'overall',
  services: [],
  serviceLimit: pageSize,
  historyLimit: pageSize,
  detailLimit: pageSize,
  loaded: { users: false, services: false },
  taskManagerReplacement: { available: false, enabled: false, conflict: false, message: 'Checking Windows configuration…' },
  settings: { confirmEnd: true, pauseWhenHidden: true, theme: 'dark', accent: '#6fe4b5', backgroundColor: '#090b0e', fontSize: '12', tableTextSize: '12', navigationTextSize: '12', secondaryTextSize: '12', sidebarCollapsed: false, cpuGraphMode: 'overall', networkToolsEnabled: false, networkStartEngineOnLaunch: false, networkAqmProfile: 'balanced', networkRefreshInterval: 2500, networkSort: { key: 'network', direction: -1 }, processColumns: [...defaultProcessColumns], historyColumns: [...defaultHistoryColumns], detailColumns: [...defaultDetailColumns], tableColumnWidths: normalizeTableColumnWidths({}) },
  behavior: { minimizeToTray: false, startMinimized: false, startWithWindows: false, autoCheckUpdates: true }
};
const livePages = new Set(['processes', 'performance', 'network', 'history', 'details']);
const searchablePages = new Set(['processes', 'network', 'history', 'details', 'services']);

const pageMeta = {
  processes: ['SYSTEM ACTIVITY', 'Processes', 'Search processes'],
  performance: ['LIVE TELEMETRY', 'Performance', 'Search resources'],
  network: ['CONNECTION INTELLIGENCE', 'Network', 'Search applications, addresses, or ports'],
  history: ['SESSION INSIGHTS', 'App history', 'Search history'],
  users: ['ACTIVE SESSIONS', 'Users', 'Search users'],
  details: ['ADVANCED VIEW', 'Details', 'Search details'],
  services: ['WINDOWS SERVICES', 'Services', 'Search services'],
  settings: ['PREFERENCES', 'Settings', 'Search settings']
};

const formatBytes = (bytes, decimals = 1) => {
  const value = Number(bytes || 0);
  if (!value) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const index = Math.max(0, Math.min(units.length - 1, Math.floor(Math.log(Math.abs(value)) / Math.log(1024))));
  return `${(value / 1024 ** index).toFixed(index > 1 ? decimals : 0)} ${units[index]}`;
};
const formatRate = (bytes) => `${formatBytes(bytes)}/s`;
const formatLinkSpeed = (bits) => {
  const value = Number(bits || 0);
  if (!value) return '—';
  if (value >= 1e9) return `${(value / 1e9).toFixed(value >= 10e9 ? 0 : 1)} Gbps`;
  if (value >= 1e6) return `${(value / 1e6).toFixed(0)} Mbps`;
  return `${(value / 1e3).toFixed(0)} Kbps`;
};
const formatDuration = (seconds) => {
  const value = Math.max(0, Number(seconds || 0));
  const days = Math.floor(value / 86400);
  const hours = Math.floor((value % 86400) / 3600);
  const minutes = Math.floor((value % 3600) / 60);
  return days ? `${days}d ${hours}h` : hours ? `${hours}h ${minutes}m` : `${minutes}m`;
};
const friendlyName = (name = '') => String(name).replace(/#\d+$/, '').replace(/\.exe$/i, '').replace(/[_-]+/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
const processInitial = (name = '') => friendlyName(name).charAt(0).toUpperCase() || '?';
const iconMarkup = (name, dataUrl) => dataUrl ? `<img src="${esc(dataUrl)}" alt="">` : esc(processInitial(name));
const formatPriority = (value) => ({ BelowNormal: 'Below normal', AboveNormal: 'Above normal' }[value] || value || 'Unavailable');
function formatAffinity(mask, logicalProcessors = Number(state.staticInfo.logical || navigator.hardwareConcurrency || 1)) {
  try {
    const count = Math.max(1, Math.min(64, Number(logicalProcessors) || 1));
    const value = BigInt.asUintN(64, BigInt(mask));
    const cores = Array.from({ length: count }, (_, core) => core).filter((core) => (value & (1n << BigInt(core))) !== 0n);
    if (!cores.length) return 'Unavailable';
    if (cores.length === count) return `All ${count} cores`;
    const ranges = [];
    for (const core of cores) {
      const last = ranges.at(-1);
      if (last && core === last[1] + 1) last[1] = core;
      else ranges.push([core, core]);
    }
    return ranges.map(([start, end]) => start === end ? `CPU ${start}` : `CPU ${start}–${end}`).join(', ');
  } catch { return 'Unavailable'; }
}

function makePath(values, width, height, max = 100, area = false) {
  if (!values.length) return '';
  const points = values.map((value, index) => {
    const x = values.length === 1 ? width : index * width / (values.length - 1);
    const y = height - Math.max(0, Math.min(max, value)) / max * height;
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  return `${area ? `M0,${height} L` : 'M'}${points.join(' L')} ${area ? `L${width},${height} Z` : ''}`;
}

function toast(message, type = 'success') {
  const element = document.createElement('div');
  element.className = `toast ${type}`;
  let cleanMessage = String(message || '')
    .replace(/^Error invoking remote method '[^']+':\s*Error:\s*/i, '')
    .replace(/^Error:\s*/i, '')
    .trim();
  if (/^Command failed:.*-EncodedCommand/is.test(cleanMessage)) {
    cleanMessage = 'The Windows administrator operation failed. The full diagnostic was saved to pulse-diagnostics.log.';
  }
  element.textContent = cleanMessage;
  element.title = cleanMessage;
  $('#toasts').append(element);
  setTimeout(() => element.remove(), type === 'error' ? 12000 : 3600);
}

function showAlert(message) {
  $('#alertText').textContent = message;
  $('#alert').classList.remove('hidden');
}

async function loadSettings() {
  let localSettings = {};
  try {
    localSettings = JSON.parse(localStorage.getItem('pulse.settings') || '{}');
  } catch {}
  let profileSettings = {};
  try { profileSettings = await window.pulse.getUiSettings(); } catch {}
  const saved = { ...localSettings, ...profileSettings };
  try {
    Object.assign(state.settings, saved);
    state.settings.processColumns = normalizeProcessColumns(saved.processColumns);
    state.settings.historyColumns = normalizeTableColumns(saved.historyColumns, 'history');
    state.settings.detailColumns = normalizeTableColumns(saved.detailColumns, 'details');
    state.settings.tableColumnWidths = normalizeTableColumnWidths(saved.tableColumnWidths);
    state.settings.gpuEngineSelections = normalizeGpuEngineSelections(saved.gpuEngineSelections);
    state.gpuEngineSelections = structuredClone(state.settings.gpuEngineSelections);
    state.cpuGraphMode = saved.cpuGraphMode === 'cores' ? 'cores' : 'overall';
    state.settings.cpuGraphMode = state.cpuGraphMode;
    state.interval = Number(saved.interval ?? 2000);
    state.page = pageMeta[saved.lastPage] ? saved.lastPage : 'processes';
    state.performanceResource = typeof saved.performanceResource === 'string' && /^(cpu|memory|network|disk-\d+|gpu-\d+)$/.test(saved.performanceResource) ? saved.performanceResource : 'cpu';
    state.processFilter = ['all', 'apps', 'background'].includes(saved.processFilter) ? saved.processFilter : 'all';
    state.sort = normalizeSort(saved.processSort, processColumnDefinitions, { key: 'cpu', direction: -1 });
    state.historySort = normalizeSort(saved.historySort, historyColumnDefinitions, { key: 'cpuSeconds', direction: -1 });
    state.detailSort = normalizeSort(saved.detailSort, detailColumnDefinitions, { key: 'name', direction: 1 });
    state.settings.networkAqmProfile = ['latency', 'balanced', 'throughput'].includes(saved.networkAqmProfile) ? saved.networkAqmProfile : 'balanced';
    state.settings.networkRefreshInterval = [1000, 2500, 5000].includes(Number(saved.networkRefreshInterval)) ? Number(saved.networkRefreshInterval) : 2500;
    state.networkSort = ['network', 'endpoints', 'name'].includes(saved.networkSort?.key)
      ? { key: saved.networkSort.key, direction: saved.networkSort.key === 'name' ? 1 : -1 }
      : { key: 'network', direction: -1 };
    state.settings.networkSort = { ...state.networkSort };
  } catch {}
  state.settings.accent = normalizeHexColor(state.settings.accent) || '#6fe4b5';
  state.settings.backgroundColor = normalizeHexColor(state.settings.backgroundColor) || (state.settings.theme === 'light' ? '#f3f5f6' : '#090b0e');
  applyTheme(state.settings.theme, false);
  applyAccent(state.settings.accent, false);
  applyBackground(state.settings.backgroundColor, false);
  applyFontSize(state.settings.fontSize || 'default', false);
  for (const area of ['table', 'navigation', 'secondary']) applyTextAreaSize(area, state.settings[`${area}TextSize`] || 'default', false);
  applySidebar(Boolean(state.settings.sidebarCollapsed), false);
  $('#refreshSpeed').value = String(state.interval);
  $('#confirmEnd').checked = state.settings.confirmEnd !== false;
  $('#pauseWhenHidden').checked = state.settings.pauseWhenHidden !== false;
  $('#alwaysOnTop').checked = Boolean(state.settings.alwaysOnTop);
  $('#fontSize').value = state.settings.fontSize || 'default';
  $('#tableTextSize').value = state.settings.tableTextSize || 'default';
  $('#navigationTextSize').value = state.settings.navigationTextSize || 'default';
  $('#secondaryTextSize').value = state.settings.secondaryTextSize || 'default';
  $('#collapseSidebar').checked = Boolean(state.settings.sidebarCollapsed);
  $('#networkToolsEnabled').checked = Boolean(state.settings.networkToolsEnabled);
  $('#networkStartEngineOnLaunch').checked = Boolean(state.settings.networkStartEngineOnLaunch);
  $('#networkStartEngineOnLaunch').disabled = !state.settings.networkToolsEnabled;
  $('#networkAqmProfile').value = state.settings.networkAqmProfile;
  $('#networkRefreshInterval').value = String(state.settings.networkRefreshInterval);
  $('#networkSort').value = state.networkSort.key;
  $$('[data-process-filter]').forEach((button) => button.classList.toggle('active', button.dataset.processFilter === state.processFilter));
  if (!Object.keys(profileSettings).length && Object.keys(localSettings).length) window.pulse.updateUiSettings(state.settings).catch(() => {});
}

function saveSettings() {
  state.settings.interval = state.interval;
  state.settings.confirmEnd = $('#confirmEnd').checked;
  state.settings.pauseWhenHidden = $('#pauseWhenHidden').checked;
  state.settings.alwaysOnTop = $('#alwaysOnTop').checked;
  state.settings.cpuGraphMode = state.cpuGraphMode;
  state.settings.gpuEngineSelections = normalizeGpuEngineSelections(state.gpuEngineSelections);
  state.settings.lastPage = state.page;
  state.settings.performanceResource = state.performanceResource;
  state.settings.processFilter = state.processFilter;
  state.settings.processSort = { ...state.sort };
  state.settings.historySort = { ...state.historySort };
  state.settings.detailSort = { ...state.detailSort };
  state.settings.networkSort = { ...state.networkSort };
  localStorage.setItem('pulse.settings', JSON.stringify(state.settings));
  return window.pulse.updateUiSettings(state.settings).catch(() => {});
}

function normalizeHexColor(value) {
  let colour = String(value || '').trim();
  if (!colour.startsWith('#')) colour = `#${colour}`;
  if (/^#[0-9a-f]{3}$/i.test(colour)) colour = `#${[...colour.slice(1)].map((part) => part + part).join('')}`;
  return /^#[0-9a-f]{6}$/i.test(colour) ? colour.toLowerCase() : null;
}

function mixHexColors(base, target, amount) {
  const source = base.match(/\w\w/g).map((part) => parseInt(part, 16));
  const destination = target.match(/\w\w/g).map((part) => parseInt(part, 16));
  return `#${source.map((channel, index) => Math.round(channel + ((destination[index] - channel) * amount)).toString(16).padStart(2, '0')).join('')}`;
}

function createBackgroundPalette(background, theme) {
  const channels = background.match(/\w\w/g).map((part) => parseInt(part, 16));
  if (theme === 'light') {
    return {
      '--bg': background,
      '--sidebar': mixHexColors(background, '#ffffff', 0.86),
      '--surface': mixHexColors(background, '#ffffff', 0.93),
      '--surface-2': mixHexColors(background, '#ffffff', 0.84),
      '--surface-3': mixHexColors(background, '#ffffff', 0.74),
      '--border': 'rgba(18,32,43,.12)',
      '--border-strong': 'rgba(18,32,43,.21)',
      '--text': '#14202a',
      '--muted': '#5f6d79',
      '--muted-2': '#87929b',
      '--shadow': '0 18px 50px rgba(20,32,42,.16)'
    };
  }
  const vivid = Math.max(...channels) >= 48;
  return {
    '--bg': background,
    '--sidebar': vivid ? mixHexColors(background, '#000000', 0.78) : mixHexColors(background, '#000000', 0.16),
    '--surface': vivid ? mixHexColors(background, '#000000', 0.68) : mixHexColors(background, '#ffffff', 0.035),
    '--surface-2': vivid ? mixHexColors(background, '#000000', 0.59) : mixHexColors(background, '#ffffff', 0.065),
    '--surface-3': vivid ? mixHexColors(background, '#000000', 0.5) : mixHexColors(background, '#ffffff', 0.105),
    '--border': 'rgba(255,255,255,.10)',
    '--border-strong': 'rgba(255,255,255,.17)',
    '--text': '#f0f3f5',
    '--muted': '#a1adba',
    '--muted-2': '#71808e',
    '--shadow': '0 18px 50px rgba(0,0,0,.34)'
  };
}

function setThemeState(theme) {
  const normalized = theme === 'light' ? 'light' : 'dark';
  state.settings.theme = normalized;
  document.body.dataset.theme = normalized;
  $$('[data-theme-choice]').forEach((button) => button.classList.toggle('active', button.dataset.themeChoice === normalized));
}

function applyTheme(theme, persist = true) {
  setThemeState(theme);
  applyBackground(state.settings.backgroundColor || (state.settings.theme === 'light' ? '#f3f5f6' : '#090b0e'), false, false);
  if (persist) saveSettings();
}

function applyAccent(accent, persist = true) {
  const normalized = normalizeHexColor(accent);
  if (!normalized) {
    if (persist) toast('Enter a valid hex colour, for example #6FE4B5.', 'error');
    return false;
  }
  const rgb = normalized.match(/\w\w/g).map((part) => parseInt(part, 16)).join(', ');
  state.settings.accent = normalized;
  document.documentElement.style.setProperty('--accent', normalized);
  document.documentElement.style.setProperty('--accent-rgb', rgb);
  $$('[data-accent]').forEach((button) => button.classList.toggle('active', button.dataset.accent === normalized));
  if ($('#accentColorPicker')) $('#accentColorPicker').value = normalized;
  if ($('#accentHex')) $('#accentHex').value = normalized.toUpperCase();
  if (persist) saveSettings();
  return true;
}

function applyBackground(background, persist = true, adaptTheme = false) {
  const normalized = normalizeHexColor(background);
  if (!normalized) {
    if (persist) toast('Enter a valid hex colour, for example #090B0E.', 'error');
    return false;
  }
  state.settings.backgroundColor = normalized;
  if (adaptTheme) {
    const [red, green, blue] = normalized.match(/\w\w/g).map((part) => parseInt(part, 16));
    const luminance = (0.2126 * red + 0.7152 * green + 0.0722 * blue) / 255;
    setThemeState(luminance > 0.55 ? 'light' : 'dark');
  }
  const palette = createBackgroundPalette(normalized, state.settings.theme);
  for (const [property, value] of Object.entries(palette)) {
    document.documentElement.style.setProperty(property, value);
    document.body.style.setProperty(property, value);
  }
  $$('[data-background]').forEach((button) => button.classList.toggle('active', button.dataset.background === normalized));
  if ($('#backgroundColorPicker')) $('#backgroundColorPicker').value = normalized;
  if ($('#backgroundHex')) $('#backgroundHex').value = normalized.toUpperCase();
  if (persist) saveSettings();
  return true;
}

function applyFontSize(size, persist = true) {
  state.settings.fontSize = normalizeFontSize(size);
  document.documentElement.dataset.fontSize = state.settings.fontSize;
  document.documentElement.style.setProperty('--pulse-overall-font-size', `${state.settings.fontSize}px`);
  if (persist) saveSettings();
}

function applyTextAreaSize(area, size, persist = true) {
  const value = normalizeFontSize(size);
  state.settings[`${area}TextSize`] = value;
  document.documentElement.dataset[`${area}TextSize`] = value;
  document.documentElement.style.setProperty(`--pulse-${area}-font-size`, `${value}px`);
  if (persist) saveSettings();
}

function applySidebar(collapsed, persist = true) {
  state.settings.sidebarCollapsed = Boolean(collapsed);
  $('.app-shell').classList.toggle('sidebar-collapsed', state.settings.sidebarCollapsed);
  $('#collapseSidebar').checked = state.settings.sidebarCollapsed;
  $('#sidebarToggle').textContent = state.settings.sidebarCollapsed ? '☷' : '☰';
  $('#sidebarToggle').title = state.settings.sidebarCollapsed ? 'Expand navigation' : 'Collapse navigation';
  if (persist) saveSettings();
}

async function loadBehavior() {
  try {
    const [appBehavior, replacement] = await Promise.all([window.pulse.getBehavior(), window.pulse.getTaskManagerReplacement()]);
    state.behavior = { ...state.behavior, ...appBehavior };
    state.taskManagerReplacement = replacement;
    for (const key of ['minimizeToTray', 'startMinimized', 'startWithWindows', 'autoCheckUpdates']) $(`#${key}`).checked = Boolean(state.behavior[key]);
    $('#aboutVersion').textContent = `Preview ${state.behavior.version}`;
    $('#updateStatus').textContent = `Pulse Preview ${state.behavior.version} is installed`;
    renderTaskManagerReplacementStatus();
    if (state.behavior.autoCheckUpdates) {
      const result = await window.pulse.checkForUpdates();
      $('#updateStatus').textContent = `Pulse ${state.behavior.version} · ${result.message}`;
    }
  } catch (error) { console.warn(error); }
}

function renderTaskManagerReplacementStatus() {
  const status = state.taskManagerReplacement;
  const control = $('#replaceTaskManager');
  control.checked = Boolean(status.enabled);
  control.disabled = Boolean(status.conflict) || (!status.available && !status.enabled);
  $('#taskManagerReplacementStatus').textContent = status.conflict || !status.available
    ? status.message
    : status.enabled
      ? 'Ctrl+Shift+Esc and Windows Task Manager launch actions now open Pulse.'
      : 'Use Pulse for Task Manager shortcuts and launch actions. Administrator approval is required.';
}

async function refreshSnapshot(force = false) {
  if (state.refreshing) {
    if (force) state.refreshPending = true;
    return;
  }
  if ((!force && state.interval === 0) || (!force && !livePages.has(state.page)) || (!force && state.settings.pauseWhenHidden && document.hidden)) return;
  state.refreshing = true;
  const requestPage = state.page;
  try {
    if (requestPage === 'network') {
      if (state.settings.networkToolsEnabled) await loadNetworkConnections();
      return;
    }
    const includeGpuEngines = state.page === 'performance' && state.performanceResource.startsWith('gpu-');
    const includeProcessGpu = (state.page === 'processes' && state.settings.processColumns.includes('gpu'))
      || (state.page === 'details' && state.settings.detailColumns.includes('gpu'))
      || (state.page === 'history' && state.settings.historyColumns.includes('peakGpu'));
    const includeProcessScheduling = (state.page === 'processes' && state.settings.processColumns.some((id) => id === 'priority' || id === 'affinity'))
      || (state.page === 'details' && state.settings.detailColumns.some((id) => id === 'priority' || id === 'affinity'));
    const snapshot = await window.pulse.getSnapshot({ page: requestPage, includeProcessGpu, includeProcessScheduling, includeGpuEngines });
    if (state.page !== requestPage || !livePages.has(state.page)) return;
    state.snapshot = snapshot;
    if (['processes', 'details', 'history'].includes(state.page)) reconcileProcessIconCache(snapshot.processes);
    if (snapshot.gpuEngines?.length) applyNativeGpuMetrics(snapshot.gpuEngines);
    updateSeries(snapshot);
    if (state.page === 'history') updateHistory(snapshot);
    if (state.page === 'performance' && state.performanceResource.startsWith('gpu-')) renderPerformance();
    else queueLiveRender();
    if (['processes', 'details', 'history'].includes(state.page)) refreshProcessIcons(visibleProcessesForIcons(snapshot.processes));
    if (['processes', 'performance'].includes(state.page) && Date.now() - state.lastGpuRefresh >= 60000) refreshGpuMetrics();
    $('#alert').classList.add('hidden');
  } catch (error) {
    showAlert(`Live data could not be refreshed: ${error.message}`);
  } finally {
    state.refreshing = false;
    if (state.refreshPending) {
      state.refreshPending = false;
      requestAnimationFrame(() => refreshSnapshot(true));
    }
  }
}

async function runScheduledRefresh(generation) {
  const started = performance.now();
  await refreshSnapshot();
  if (generation !== state.refreshGeneration || state.interval <= 0) return;
  const elapsed = performance.now() - started;
  state.timer = setTimeout(() => runScheduledRefresh(generation), Math.max(0, state.interval - elapsed));
}

function scheduleRefresh() {
  clearTimeout(state.timer);
  state.timer = null;
  const generation = ++state.refreshGeneration;
  if (state.interval > 0) state.timer = setTimeout(() => runScheduledRefresh(generation), 0);
}

function updateSeries(snapshot) {
  const memoryPercent = snapshot.memory.total ? snapshot.memory.used / snapshot.memory.total * 100 : 0;
  const networkRate = Number(snapshot.network.received || 0) + Number(snapshot.network.sent || 0);
  state.series.cpu.push(snapshot.cpu);
  state.series.memory.push(memoryPercent);
  state.series.network.push(networkRate);
  state.series.networkDown.push(Number(snapshot.network.received || 0));
  state.series.networkUp.push(Number(snapshot.network.sent || 0));
  (snapshot.cpuCores || []).forEach((value, index) => {
    const series = state.series.cpuCores[index] ||= [];
    series.push(Number(value || 0));
    while (series.length > 60) series.shift();
  });
  for (const disk of snapshot.disks || []) {
    const series = state.series.disks[disk.name] ||= [];
    series.push(Number(disk.activity || 0));
    while (series.length > 60) series.shift();
  }
  [state.series.cpu, state.series.memory, state.series.network, state.series.networkDown, state.series.networkUp].forEach((series) => { while (series.length > 60) series.shift(); });
}

function updateHistory(snapshot) {
  for (const process of snapshot.processes || []) {
    const key = friendlyName(process.name);
    const existing = state.history.get(key) || { name: key, cpuSeconds: 0, peakMemory: 0, memory: 0, peakGpu: 0, network: 0, read: 0, write: 0 };
    const seconds = Math.max(1, state.interval / 1000);
    existing.cpuSeconds += Number(process.cpu || 0) / 100 * seconds;
    existing.peakMemory = Math.max(existing.peakMemory, Number(process.memory || 0));
    existing.memory = Number(process.memory || 0);
    existing.peakGpu = Math.max(existing.peakGpu, Number(process.gpu || 0));
    existing.network += Number(process.network || 0) * seconds;
    existing.read += Number(process.read || 0) * seconds;
    existing.write += Number(process.write || 0) * seconds;
    existing.disk = existing.read + existing.write;
    existing.pid = Number(process.pid);
    state.history.set(key, existing);
  }
}

function renderLiveViews() {
  if (!state.snapshot) return;
  if (state.page === 'processes') { renderSummary(); renderProcesses(); }
  else if (state.page === 'details') renderDetails();
  else if (state.page === 'performance') renderPerformance();
  else if (state.page === 'network') renderNetworkConnections();
  else if (state.page === 'history') renderHistory();
}

function queueLiveRender() {
  if (state.renderQueued) return;
  state.renderQueued = true;
  requestAnimationFrame(() => {
    state.renderQueued = false;
    renderLiveViews();
  });
}

async function refreshProcessIcons(processes = []) {
  if (state.iconRefreshes) return;
  const candidates = [];
  for (const process of processes) {
    const pid = Number(process.pid);
    const identity = String(process.name || '').replace(/#\d+$/, '').toLowerCase();
    if (state.processIconNames.has(pid) && state.processIconNames.get(pid) !== identity) {
      state.processIcons.delete(pid);
      state.iconAttempts.delete(pid);
    }
    state.processIconNames.set(pid, identity);
    const attempts = state.iconAttempts.get(pid) || 0;
    const isApp = Boolean(process.isApp);
    if (!state.processIcons.has(pid) && attempts < (isApp ? 3 : 1)) candidates.push({ pid, attempts, isApp });
  }
  candidates.sort((a, b) => a.attempts - b.attempts);
  const batch = candidates.slice(0, 24);
  const pids = batch.map((entry) => entry.pid);
  pids.forEach((pid) => state.iconAttempts.set(pid, (state.iconAttempts.get(pid) || 0) + 1));
  if (!pids.length) return;
  state.iconRefreshes += 1;
  try {
    const icons = await window.pulse.getProcessIcons(batch.map(({ pid, isApp }) => ({ pid, isApp })));
    const resolved = Object.entries(icons || {});
    resolved.forEach(([pid, data]) => state.processIcons.set(Number(pid), data));
    if (resolved.length) queueLiveRender();
  } catch (error) { console.warn(error); }
  finally { state.iconRefreshes = Math.max(0, state.iconRefreshes - 1); }
}

function processIconFamily(pid) {
  const selected = state.snapshot?.processes?.find((process) => Number(process.pid) === Number(pid));
  const identity = String(selected?.name || '').replace(/#\d+$/, '').toLowerCase();
  if (!identity) return selected ? [selected] : [];
  return (state.snapshot?.processes || []).filter((process) => String(process.name || '').replace(/#\d+$/, '').toLowerCase() === identity);
}

async function refreshProcessIconFamily(pid, icon = null) {
  const family = processIconFamily(pid);
  if (!family.length) return;
  for (const process of family) {
    const processPid = Number(process.pid);
    if (icon) state.processIcons.set(processPid, icon);
    else state.processIcons.delete(processPid);
    state.iconAttempts.delete(processPid);
  }
  queueLiveRender();
  if (!icon) {
    for (let attempt = 0; state.iconRefreshes && attempt < 12; attempt += 1) await new Promise((resolve) => setTimeout(resolve, 50));
    await refreshProcessIcons(family);
  }
  if (state.detailTarget === Number(pid)) {
    const selected = family.find((process) => Number(process.pid) === Number(pid)) || family[0];
    $('#detailAvatar').innerHTML = iconMarkup(selected.name, state.processIcons.get(Number(pid)) || icon);
  }
}

function updateDetailIconControls({ available = false, override = false, sourcePath = '' } = {}) {
  state.detailIconOverride = Boolean(override);
  $('#chooseProcessIcon').disabled = !available;
  $('#resetProcessIcon').disabled = !available || !override;
  const status = $('#detailIconStatus');
  const sourceName = String(sourcePath || '').split(/[\\/]/).pop();
  status.textContent = !available ? 'Executable path unavailable' : override ? `Custom icon${sourceName ? ` · ${sourceName}` : ''}` : 'Automatic detection';
  status.title = sourcePath || status.textContent;
}

function reconcileProcessIconCache(processes = []) {
  const livePids = new Set(processes.map((process) => Number(process.pid)));
  for (const pid of state.processIconNames.keys()) {
    if (livePids.has(pid)) continue;
    state.processIconNames.delete(pid);
    state.processIcons.delete(pid);
    state.iconAttempts.delete(pid);
  }
}

function visibleProcessesForIcons(processes = []) {
  if (state.page === 'processes') {
    const { apps, background } = groupedProcessView();
    const visibleApps = apps.flatMap((process) => [
      process,
      ...(state.expandedProcessGroups.has(Number(process.pid)) ? process.childProcesses : [])
    ]);
    return [...visibleApps, ...background.slice(0, state.backgroundProcessLimit)];
  }
  if (state.page === 'details') return detailProcesses().slice(0, state.detailLimit);
  if (state.page === 'history') {
    const visiblePids = new Set([...state.history.values()].sort((a, b) => b.cpuSeconds - a.cpuSeconds).slice(0, state.historyLimit).map((entry) => Number(entry.pid)));
    return processes.filter((process) => visiblePids.has(Number(process.pid)));
  }
  return [];
}

async function refreshGpuMetrics() {
  if (state.gpuRefreshing) return;
  state.gpuRefreshing = true;
  state.lastGpuRefresh = Date.now();
  try {
    const sensorMetrics = await window.pulse.getGpuMetrics();
    const nativeMetrics = state.page === 'performance' ? (state.snapshot?.gpuEngines || []) : [];
    const previousMetrics = state.gpuMetrics;
    const count = Math.max(sensorMetrics.length, previousMetrics.length, nativeMetrics.length);
    state.gpuMetrics = Array.from({ length: count }, (_, index) => {
      const metric = sensorMetrics[index] || previousMetrics[index] || { name: state.staticInfo.gpu?.[index]?.name || `GPU ${index}` };
      if (!nativeMetrics[index]) return metric;
      const engines = nativeGpuEngines(index, nativeMetrics[index]);
      return { ...metric, utilization: Number(engines[0]?.value ?? nativeMetrics[index].utilization ?? 0), engines };
    });
    (state.staticInfo.gpu || []).forEach((gpu, index) => {
      const metrics = gpuMetrics(index, gpu);
      if (!nativeMetrics.length) recordGpuSample(index, metrics);
      const value = $(`[data-resource="gpu-${index}"] b`);
      if (value) value.textContent = `${metrics.utilization.toFixed(0)}%`;
    });
    if (state.page === 'performance') renderPerformance();
    if (state.page === 'processes') renderSummary();
  } catch (error) { console.warn(error); }
  finally { state.gpuRefreshing = false; }
}

function recordGpuSample(index, metrics) {
  const series = state.series.gpu[index] ||= [];
  series.push(Number(metrics.utilization || 0));
  while (series.length > 60) series.shift();
  const engineSeries = state.series.gpuEngines[index] ||= {};
  for (const engine of metrics.engines || []) {
    const values = engineSeries[engine.name] ||= [];
    values.push(Number(engine.value || 0));
    while (values.length > 60) values.shift();
  }
}

function nativeGpuEngines(index, adapter) {
  const latest = Array.isArray(adapter?.engines) ? adapter.engines.map((engine) => ({ name: String(engine.name || 'GPU engine'), value: Number(engine.value || 0) })) : [];
  const known = state.nativeGpuEngineNames[index] ||= new Set();
  latest.forEach((engine) => known.add(engine.name));
  const current = new Map(latest.map((engine) => [engine.name, engine.value]));
  const core = latest.find((engine) => /^3D$/i.test(engine.name)) || latest.find((engine) => /(?:^|\s)3D(?:\s|$)|Graphics/i.test(engine.name));
  return [
    { name: 'GPU Core', value: Number(core?.value ?? adapter?.utilization ?? 0) },
    ...[...known].filter((name) => !/^GPU Core$/i.test(name)).map((name) => ({ name, value: current.get(name) || 0 }))
  ];
}

function applyNativeGpuMetrics(adapters = []) {
  for (const adapter of adapters || []) {
    const index = Number(adapter.index || 0);
    const current = state.gpuMetrics[index] || { name: state.staticInfo.gpu?.[index]?.name || `GPU ${index}` };
    const engines = nativeGpuEngines(index, adapter);
    const metrics = { ...current, utilization: Number(engines[0]?.value ?? adapter.utilization ?? 0), engines };
    state.gpuMetrics[index] = metrics;
    recordGpuSample(index, metrics);
    const value = $(`[data-resource="gpu-${index}"] b`);
    if (value) value.textContent = `${metrics.utilization.toFixed(0)}%`;
  }
}

function gpuMetrics(index, gpu) {
  const all = state.gpuMetrics || [];
  const metric = all.find((item) => gpu?.name && (item.name.includes(gpu.name) || gpu.name.includes(item.name))) || (all.length === 1 ? all[0] : null);
  const total = Number(metric?.total || gpu?.memory || 0);
  const used = Number(metric?.used || 0);
  const free = Number(metric?.free || (metric ? Math.max(0, total - used) : 0));
  return {
    available: Boolean(metric), utilization: Number(metric?.utilization || 0), total, used, free,
    power: Number(metric?.power || 0), coreClock: Number(metric?.coreClock || 0), memoryClock: Number(metric?.memoryClock || 0),
    engines: Array.isArray(metric?.engines) ? metric.engines.map((engine) => ({ name: String(engine.name || 'GPU engine'), value: Number(engine.value || 0) })) : []
  };
}

function renderSummary() {
  const { cpu, memory, network, processes, timestamp } = state.snapshot;
  const memoryPercent = memory.total ? memory.used / memory.total * 100 : 0;
  const gpu = state.staticInfo.gpu?.[0];
  const graphics = gpuMetrics(0, gpu);
  $('#summaryCpu').textContent = `${cpu.toFixed(0)}%`;
  $('#summaryCpuDetail').textContent = state.snapshot.cpuClock ? `${(state.snapshot.cpuClock / 1000).toFixed(2)} GHz current clock` : 'Clock unavailable';
  $('#summaryMemory').textContent = `${memoryPercent.toFixed(0)}%`;
  $('#summaryMemoryDetail').textContent = `Used ${formatBytes(memory.used)} · Free ${formatBytes(memory.free)}`;
  $('#summaryGpu').textContent = graphics.available ? `${Math.max(0, Math.min(100, graphics.utilization)).toFixed(0)}%` : '—';
  $('#summaryGpuDetail').textContent = graphics.available ? `Used ${formatBytes(graphics.used)} · Free ${formatBytes(graphics.free)}` : 'VRAM usage unavailable';
  $('#summaryNetwork').textContent = `↓ ${formatRate(network.received)}`;
  $('#summaryNetworkDetail').textContent = `↑ ${formatRate(network.sent)}`;
  $('#processCount').textContent = processes.length;
  $('#lastUpdated').textContent = `Updated ${new Date(timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}`;
  const networkMax = Math.max(1024, ...state.series.network);
  for (const [name, max, values] of [['Cpu', 100, state.series.cpu], ['Memory', 100, state.series.memory], ['Gpu', 100, state.series.gpu[0] || [graphics.utilization]], ['Network', networkMax, state.series.network]]) {
    $(`#summary${name}Line`).setAttribute('d', makePath(values, 160, 38, max));
    $(`#summary${name}Area`).setAttribute('d', makePath(values, 160, 38, max, true));
  }
}

function searchedProcesses() {
  const list = [...(state.snapshot?.processes || [])];
  const query = state.search.toLowerCase();
  return query ? list.filter((process) => friendlyName(process.name).toLowerCase().includes(query) || String(process.pid).includes(query)) : list;
}

function sortProcesses(processes, sort) {
  const { key, direction } = sort;
  return processes.sort((a, b) => {
    const valueFor = (process) => {
      if (key === 'name') return friendlyName(process.name).toLowerCase();
      if (key === 'disk') return Number(process.read) + Number(process.write);
      if (key === 'network') return Number(process.networkReceived) + Number(process.networkSent);
      if (key === 'priority') return ({ Idle: 0, BelowNormal: 1, Normal: 2, AboveNormal: 3, High: 4 }[process.priority] ?? -1);
      if (key === 'affinity') {
        try { return BigInt(process.affinityMask || 0).toString(2).replace(/0/g, '').length; } catch { return 0; }
      }
      return Number(process[key] || 0);
    };
    const first = valueFor(a);
    const second = valueFor(b);
    return (first > second ? 1 : first < second ? -1 : 0) * direction;
  });
}

function filteredProcesses() {
  const searched = searchedProcesses();
  const filtered = state.processFilter === 'apps' ? searched.filter((process) => process.isApp) : state.processFilter === 'background' ? searched.filter((process) => !process.isApp) : searched;
  return sortProcesses(filtered, state.sort);
}

function groupedProcessView() {
  const processes = [...(state.snapshot?.processes || [])];
  const byPid = new Map(processes.map((process) => [Number(process.pid), process]));
  const childrenByApp = new Map();
  const groupedChildPids = new Set();
  for (const process of processes) {
    if (process.isApp) continue;
    let parentPid = Number(process.parentPid || 0);
    const visited = new Set([Number(process.pid)]);
    for (let depth = 0; parentPid > 0 && depth < 12 && !visited.has(parentPid); depth += 1) {
      visited.add(parentPid);
      const parent = byPid.get(parentPid);
      if (!parent) break;
      if (parent.isApp) {
        if (!childrenByApp.has(parentPid)) childrenByApp.set(parentPid, []);
        childrenByApp.get(parentPid).push(process);
        groupedChildPids.add(Number(process.pid));
        break;
      }
      parentPid = Number(parent.parentPid || 0);
    }
  }
  const query = state.search.trim().toLowerCase();
  const matches = (process) => !query || friendlyName(process.name).toLowerCase().includes(query) || String(process.pid).includes(query);
  const apps = processes.filter((process) => process.isApp).map((process) => {
    const children = childrenByApp.get(Number(process.pid)) || [];
    const members = [process, ...children];
    return {
      ...process,
      cpu: Math.min(100, members.reduce((total, item) => total + Number(item.cpu || 0), 0)),
      gpu: Math.max(0, ...members.map((item) => Number(item.gpu || 0))),
      memory: members.reduce((total, item) => total + Number(item.memory || 0), 0),
      read: members.reduce((total, item) => total + Number(item.read || 0), 0),
      write: members.reduce((total, item) => total + Number(item.write || 0), 0),
      networkReceived: members.reduce((total, item) => total + Number(item.networkReceived || 0), 0),
      networkSent: members.reduce((total, item) => total + Number(item.networkSent || 0), 0),
      threads: members.reduce((total, item) => total + Number(item.threads || 0), 0),
      handles: members.reduce((total, item) => total + Number(item.handles || 0), 0),
      childProcesses: sortProcesses([...children], state.sort),
      processCount: members.length
    };
  }).filter((process) => matches(process) || process.childProcesses.some(matches));
  const background = processes.filter((process) => !process.isApp && !groupedChildPids.has(Number(process.pid)) && matches(process));
  return {
    apps: state.processFilter === 'background' ? [] : sortProcesses(apps, state.sort),
    background: state.processFilter === 'apps' ? [] : sortProcesses(background, state.sort)
  };
}

function detailProcesses() {
  return sortProcesses(searchedProcesses(), state.detailSort);
}

function tableSortState(table) {
  return table === 'history' ? state.historySort : table === 'details' ? state.detailSort : state.sort;
}

function selectedTableColumns(table) {
  return state.settings[tableSettingsKeys[table]];
}

function tableColumnWidth(table, column) {
  return Number(state.settings.tableColumnWidths?.[table]?.[column.id] || column.width || 110);
}

function tableHeaderMarkup(table, column) {
  const sort = tableSortState(table);
  const sorted = sort.key === column.id ? ` sorted ${sort.direction === 1 ? 'ascending' : 'descending'}` : '';
  const sortable = column.sortable !== false ? ' sortable' : '';
  const sortAttribute = column.sortable === false ? '' : ` data-sort="${column.id}"`;
  const processAttribute = table === 'processes' ? ` data-process-column="${column.id}"` : '';
  const title = table === 'processes' && column.id === 'network' ? ' title="Estimated from measured adapter totals"' : '';
  let content = esc(column.label);
  if (table !== 'history' && column.id === 'network') content = `<span class="network-heading-down">↓</span><span class="network-heading-up">↑</span> ${esc(column.label)}`;
  if (table !== 'history' && column.id === 'disk') content = `<span class="disk-heading-read">↓</span><span class="disk-heading-write">↑</span> ${esc(column.label)}`;
  return `<th draggable="true" data-table-column="${column.id}"${processAttribute}${sortAttribute} class="${column.numeric ? 'number ' : ''}${sortable}${sorted}"${title}><span class="column-label">${content}</span><span class="column-resizer" data-column-resizer aria-hidden="true"></span></th>`;
}

function processHeaderMarkup(column) {
  return tableHeaderMarkup('processes', column);
}

function renderTableHeader(table) {
  const columns = selectedTableColumns(table).map((id) => tableDefinitions[table].find((column) => column.id === id)).filter(Boolean);
  const header = $(`#${table === 'processes' ? 'processHeader' : table === 'history' ? 'historyHeader' : 'detailHeader'}`);
  const tableElement = $(`#${table === 'processes' ? 'processTable' : table === 'history' ? 'historyTable' : 'detailTable'}`);
  header.innerHTML = columns.map((column) => tableHeaderMarkup(table, column)).join('');
  columns.forEach((column) => { $(`[data-table-column="${column.id}"]`, header).style.width = `${tableColumnWidth(table, column)}px`; });
  const totalWidth = columns.reduce((sum, column) => sum + tableColumnWidth(table, column), 0);
  const customized = Object.keys(state.settings.tableColumnWidths?.[table] || {}).length > 0;
  tableElement.style.width = customized ? `${totalWidth}px` : '100%';
  tableElement.style.minWidth = `${totalWidth}px`;
}

function renderProcessHeader() {
  renderTableHeader('processes');
}

function processCellTemplate(id) {
  if (id === 'name') return '<td data-process-cell="name"><div class="process-name"><button class="process-group-toggle is-placeholder" type="button" tabindex="-1" aria-hidden="true">›</button><span class="process-icon"></span><span class="process-text"><strong></strong><span></span></span></div></td>';
  if (id === 'cpu') return '<td data-process-cell="cpu" class="number"><span class="cpu-value"></span></td>';
  if (id === 'disk') return '<td data-process-cell="disk" class="number io-cell disk-cell"><span class="disk-read"></span><span class="disk-write"></span></td>';
  if (id === 'network') return '<td data-process-cell="network" class="number io-cell network-cell"><span class="network-down"></span><span class="network-up"></span></td>';
  if (id === 'status') return '<td data-process-cell="status"><span class="status-pill good">Running</span></td>';
  return `<td data-process-cell="${id}" class="${['pid','gpu','memory','disk','read','write','threads','handles'].includes(id) ? 'number' : ''}"></td>`;
}

function updateProcessRow(row, process) {
  const pid = Number(process.pid);
  const writeText = (element, value) => {
    const text = String(value);
    if (element && element.textContent !== text) element.textContent = text;
  };
  row.dataset.pid = String(pid);
  row.dataset.processGroup = process.isProcessChild ? 'app-child' : process.isApp ? 'apps' : 'background';
  row.classList.toggle('process-child-row', Boolean(process.isProcessChild));
  row.classList.toggle('selected', pid === state.selectedPid);
  for (const id of state.settings.processColumns) {
    const cell = $(`[data-process-cell="${id}"]`, row);
    if (!cell) continue;
    if (id === 'name') {
      const childCount = process.childProcesses?.length || 0;
      const expanded = childCount > 0 && state.expandedProcessGroups.has(pid);
      const groupToggle = $('.process-group-toggle', cell);
      const canExpand = childCount > 0 && !process.isProcessChild;
      groupToggle.classList.toggle('is-placeholder', !canExpand);
      groupToggle.classList.toggle('expanded', expanded);
      groupToggle.disabled = !canExpand;
      groupToggle.tabIndex = canExpand ? 0 : -1;
      groupToggle.setAttribute('aria-hidden', String(!canExpand));
      if (canExpand) {
        groupToggle.setAttribute('aria-expanded', String(expanded));
        groupToggle.setAttribute('aria-label', `${expanded ? 'Hide' : 'Show'} ${childCount} child process${childCount === 1 ? '' : 'es'}`);
        groupToggle.title = groupToggle.getAttribute('aria-label');
      } else {
        groupToggle.removeAttribute('aria-expanded');
        groupToggle.removeAttribute('aria-label');
        groupToggle.title = '';
      }
      const icon = state.processIcons.get(pid);
      const iconSignature = `${process.name}|${icon ? 'resolved' : 'fallback'}`;
      const iconElement = $('.process-icon', cell);
      if (iconElement.dataset.signature !== iconSignature) {
        iconElement.dataset.signature = iconSignature;
        iconElement.innerHTML = iconMarkup(process.name, icon);
      }
      writeText($('.process-text strong', cell), friendlyName(process.name));
      const secondary = process.isProcessChild
        ? `${process.name} · child process · ${process.threads || 0} threads`
        : childCount > 0
          ? `${process.processCount} processes · ${process.threads || 0} threads`
          : `${process.name} · ${process.threads || 0} threads`;
      writeText($('.process-text span', cell), secondary);
    } else if (id === 'pid') writeText(cell, pid);
    else if (id === 'cpu') writeText($('.cpu-value', cell), `${Number(process.cpu || 0).toFixed(1)}%`);
    else if (id === 'gpu') writeText(cell, `${Number(process.gpu || 0).toFixed(1)}%`);
    else if (id === 'memory') writeText(cell, formatBytes(process.memory));
    else if (id === 'disk') { writeText($('.disk-read', cell), formatRate(process.read)); writeText($('.disk-write', cell), formatRate(process.write)); }
    else if (id === 'read') writeText(cell, formatRate(process.read));
    else if (id === 'write') writeText(cell, formatRate(process.write));
    else if (id === 'network') { writeText($('.network-down', cell), formatRate(process.networkReceived)); writeText($('.network-up', cell), formatRate(process.networkSent)); }
    else if (id === 'threads') writeText(cell, Number(process.threads || 0).toLocaleString());
    else if (id === 'handles') writeText(cell, Number(process.handles || 0).toLocaleString());
    else if (id === 'priority') writeText(cell, formatPriority(process.priority));
    else if (id === 'affinity') writeText(cell, formatAffinity(process.affinityMask));
  }
}

function renderTableBody(table) {
  if (table === 'processes') renderProcesses();
  else if (table === 'history') renderHistory();
  else renderDetails();
}

function applyTableColumns(table, columns) {
  state.settings[tableSettingsKeys[table]] = normalizeTableColumns(columns, table);
  saveSettings();
  renderTableHeader(table);
  renderTableBody(table);
  renderColumnManager();
  if (state.page === table && state.settings[tableSettingsKeys[table]].some((id) => id === 'priority' || id === 'affinity')) refreshSnapshot(true);
}

function applyProcessColumns(columns) {
  applyTableColumns('processes', columns);
}

function resetTableColumns(table) {
  state.settings.tableColumnWidths[table] = {};
  applyTableColumns(table, tableDefaults[table]);
}

function renderColumnManager() {
  const table = state.columnManagerTable;
  const selected = selectedTableColumns(table);
  const definitions = tableDefinitions[table];
  const ordered = [...selected.map((id) => definitions.find((column) => column.id === id)), ...definitions.filter((column) => !selected.includes(column.id))].filter(Boolean);
  const label = table === 'processes' ? 'Process' : table === 'history' ? 'App history' : 'Details';
  $('#columnManagerTitle').textContent = `${label} columns`;
  $('#columnManagerHint').textContent = `Right-click any ${label.toLowerCase()} heading to reopen this menu. Drag a heading edge to resize it.`;
  $('#columnOptions').innerHTML = ordered.map((column) => {
    const index = selected.indexOf(column.id);
    const checked = index >= 0;
    return `<div class="column-option" data-column-id="${column.id}"><label><input type="checkbox" ${checked ? 'checked' : ''} ${column.required ? 'disabled' : ''}><span>${esc(column.label)}</span></label><div><button data-column-move="up" ${!checked || index <= 0 ? 'disabled' : ''} aria-label="Move ${esc(column.label)} left">←</button><button data-column-move="down" ${!checked || index >= selected.length - 1 ? 'disabled' : ''} aria-label="Move ${esc(column.label)} right">→</button></div></div>`;
  }).join('');
}

function openColumnManager(table, event) {
  event.preventDefault();
  state.columnManagerTable = table;
  renderColumnManager();
  const menu = $('#columnManager');
  menu.classList.remove('hidden');
  menu.style.left = `${Math.max(8, Math.min(event.clientX, window.innerWidth - 336))}px`;
  menu.style.top = `${Math.max(8, Math.min(event.clientY, window.innerHeight - 510))}px`;
}

function sortTableFromHeader(table, event) {
  if (event.target.closest('[data-column-resizer]') || performance.now() - Number(state.columnResizeFinishedAt || 0) < 180 || performance.now() - Number(state.columnDragFinishedAt || 0) < 180) return;
  const header = event.target.closest('[data-sort]');
  if (!header) return;
  const sort = tableSortState(table);
  const key = header.dataset.sort;
  sort.direction = sort.key === key ? -sort.direction : key === 'name' ? 1 : -1;
  sort.key = key;
  saveSettings();
  renderTableHeader(table);
  renderTableBody(table);
}

function beginColumnDrag(table, event) {
  const header = event.target.closest('th[data-table-column]');
  if (!header || event.target.closest('[data-column-resizer]')) { event.preventDefault(); return; }
  state.columnDrag = { table, id: header.dataset.tableColumn };
  header.classList.add('column-dragging');
  event.dataTransfer.effectAllowed = 'move';
  event.dataTransfer.setData('text/plain', header.dataset.tableColumn);
}

function moveColumnDrag(table, event) {
  if (state.columnDrag?.table !== table) return;
  const target = event.target.closest('th[data-table-column]');
  if (!target || target.dataset.tableColumn === state.columnDrag.id) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = 'move';
  const side = event.clientX >= target.getBoundingClientRect().left + target.getBoundingClientRect().width / 2 ? 'after' : 'before';
  $$('th', target.parentElement).forEach((header) => header.classList.remove('column-drop-before', 'column-drop-after'));
  target.classList.add(side === 'after' ? 'column-drop-after' : 'column-drop-before');
}

function finishColumnDrag(table, event) {
  if (state.columnDrag?.table !== table) return;
  const target = event.target.closest('th[data-table-column]');
  if (!target) return;
  event.preventDefault();
  const columns = [...selectedTableColumns(table)];
  const sourceId = state.columnDrag.id;
  const targetId = target.dataset.tableColumn;
  const sourceIndex = columns.indexOf(sourceId);
  if (sourceIndex < 0 || sourceId === targetId) return clearColumnDrag();
  columns.splice(sourceIndex, 1);
  let targetIndex = columns.indexOf(targetId);
  if (event.clientX >= target.getBoundingClientRect().left + target.getBoundingClientRect().width / 2) targetIndex += 1;
  columns.splice(targetIndex, 0, sourceId);
  state.columnDragFinishedAt = performance.now();
  clearColumnDrag();
  applyTableColumns(table, columns);
}

function clearColumnDrag() {
  state.columnDrag = null;
  $$('.column-dragging,.column-drop-before,.column-drop-after').forEach((header) => header.classList.remove('column-dragging', 'column-drop-before', 'column-drop-after'));
}

function beginColumnResize(table, event) {
  const handle = event.target.closest('[data-column-resizer]');
  if (!handle || event.button !== 0) return;
  event.preventDefault();
  event.stopPropagation();
  const header = handle.closest('th');
  const columnId = header.dataset.tableColumn;
  const startX = event.clientX;
  const startWidth = header.getBoundingClientRect().width;
  const headers = $$('th', header.parentElement);
  const measuredWidths = Object.fromEntries(headers.map((cell) => [cell.dataset.tableColumn, Math.round(cell.getBoundingClientRect().width)]));
  const startTotalWidth = Object.values(measuredWidths).reduce((sum, value) => sum + value, 0);
  headers.forEach((cell) => { cell.style.width = `${measuredWidths[cell.dataset.tableColumn]}px`; });
  const minimum = columnId === 'name' ? 150 : 70;
  let width = Math.round(startWidth);
  document.body.classList.add('column-resizing');
  const move = (moveEvent) => {
    width = Math.max(minimum, Math.min(480, Math.round(startWidth + moveEvent.clientX - startX)));
    header.style.width = `${width}px`;
    const tableElement = header.closest('table');
    const totalWidth = Math.round(startTotalWidth + width - startWidth);
    tableElement.style.width = `${totalWidth}px`;
    tableElement.style.minWidth = `${totalWidth}px`;
  };
  const finish = () => {
    document.removeEventListener('pointermove', move);
    document.removeEventListener('pointerup', finish);
    document.body.classList.remove('column-resizing');
    Object.assign(state.settings.tableColumnWidths[table], measuredWidths, { [columnId]: width });
    state.columnResizeFinishedAt = performance.now();
    saveSettings();
    renderTableHeader(table);
  };
  document.addEventListener('pointermove', move);
  document.addEventListener('pointerup', finish, { once: true });
}

function renderProcesses() {
  const { apps, background } = groupedProcessView();
  const liveAppPids = new Set(apps.map((process) => Number(process.pid)));
  for (const pid of state.expandedProcessGroups) {
    if (!liveAppPids.has(pid)) state.expandedProcessGroups.delete(pid);
  }
  const appRows = apps.flatMap((process) => [
    process,
    ...(state.expandedProcessGroups.has(Number(process.pid))
      ? process.childProcesses.map((child) => ({ ...child, isProcessChild: true, appParentPid: Number(process.pid) }))
      : [])
  ]);
  const visibleBackground = background.slice(0, state.backgroundProcessLimit);
  const groups = [
    ['Apps', appRows, apps.length],
    ['Background processes', visibleBackground, background.length]
  ].filter(([, entries]) => entries.length);
  const pagination = $('#processPagination');
  const hasMoreBackground = visibleBackground.length < background.length;
  pagination.classList.toggle('hidden', !background.length);
  $('#processRange').textContent = `Showing ${visibleBackground.length} of ${background.length} background processes`;
  $('#showMoreBackground').classList.toggle('hidden', !hasMoreBackground);
  $('#showAllBackground').classList.toggle('hidden', !hasMoreBackground);
  const root = $('#processRows');
  if (!apps.length && !background.length) {
    root.innerHTML = `<tr><td colspan="${state.settings.processColumns.length}"><div class="empty-state">No processes match your search.</div></td></tr>`;
    delete root.dataset.layoutSignature;
    state.processRows.clear();
    return;
  }
  const livePids = new Set(groups.flatMap(([, entries]) => entries).map((process) => Number(process.pid)));
  for (const [pid, row] of state.processRows) {
    if (!livePids.has(pid)) { row.remove(); state.processRows.delete(pid); }
  }
  const layoutSignature = `${state.settings.processColumns.join('|')}::${groups.map(([label, entries, total]) => `${label}:${entries.map((process) => process.pid).join(',')}:${total}`).join('::')}`;
  const rebuildLayout = root.dataset.layoutSignature !== layoutSignature;
  const fragment = rebuildLayout ? document.createDocumentFragment() : null;
  for (const [label, entries, total] of groups) {
    if (rebuildLayout) {
      const groupRow = document.createElement('tr');
      groupRow.className = 'process-group-row';
      const visibleCount = label === 'Apps' ? total : entries.length;
      groupRow.innerHTML = `<td colspan="${state.settings.processColumns.length}"><strong>${esc(label)}</strong><span>${visibleCount}${label !== 'Apps' && total > visibleCount ? ` of ${total}` : ''}</span></td>`;
      fragment.append(groupRow);
    }
    for (const process of entries) {
    const pid = Number(process.pid);
    let row = state.processRows.get(pid);
    if (!row) {
      row = document.createElement('tr');
      row.addEventListener('click', () => selectProcess(Number(row.dataset.pid)));
      row.addEventListener('dblclick', () => showProcessDetails(Number(row.dataset.pid)));
      row.addEventListener('contextmenu', (event) => openProcessMenu(event, Number(row.dataset.pid)));
      state.processRows.set(pid, row);
    }
    const signature = state.settings.processColumns.join('|');
    if (row.dataset.columnSignature !== signature) {
      row.dataset.columnSignature = signature;
      row.innerHTML = state.settings.processColumns.map(processCellTemplate).join('');
      $('.process-group-toggle', row)?.addEventListener('click', (event) => {
        event.preventDefault();
        event.stopPropagation();
        const appPid = Number(row.dataset.pid);
        if (!appPid) return;
        if (state.expandedProcessGroups.has(appPid)) state.expandedProcessGroups.delete(appPid);
        else state.expandedProcessGroups.add(appPid);
        const app = groupedProcessView().apps.find((process) => Number(process.pid) === appPid);
        renderProcesses();
        if (state.expandedProcessGroups.has(appPid) && app?.childProcesses?.length) refreshProcessIcons(app.childProcesses);
      });
    }
    updateProcessRow(row, process);
    if (rebuildLayout) fragment.append(row);
    }
  }
  if (rebuildLayout) {
    root.dataset.layoutSignature = layoutSignature;
    root.replaceChildren(fragment);
  }
}

function detailCellMarkup(process, id) {
  const pid = Number(process.pid);
  if (id === 'name') return `<td><div class="process-name"><span class="process-icon">${iconMarkup(process.name, state.processIcons.get(pid))}</span><span class="process-text"><strong>${esc(process.name)}</strong></span></div></td>`;
  if (id === 'pid') return `<td class="number">${pid}</td>`;
  if (id === 'cpu') return `<td class="number">${Number(process.cpu || 0).toFixed(1)}%</td>`;
  if (id === 'gpu') return `<td class="number">${Number(process.gpu || 0).toFixed(1)}%</td>`;
  if (id === 'memory') return `<td class="number">${formatBytes(process.memory)}</td>`;
  if (id === 'disk') return `<td class="number io-cell disk-cell"><span class="disk-read">${formatRate(process.read)}</span><span class="disk-write">${formatRate(process.write)}</span></td>`;
  if (id === 'read') return `<td class="number">${formatRate(process.read)}</td>`;
  if (id === 'write') return `<td class="number">${formatRate(process.write)}</td>`;
  if (id === 'network') return `<td class="number io-cell network-cell"><span class="network-down">${formatRate(process.networkReceived)}</span><span class="network-up">${formatRate(process.networkSent)}</span></td>`;
  if (id === 'threads') return `<td class="number">${Number(process.threads || 0).toLocaleString()}</td>`;
  if (id === 'handles') return `<td class="number">${Number(process.handles || 0).toLocaleString()}</td>`;
  if (id === 'priority') return `<td>${esc(formatPriority(process.priority))}</td>`;
  if (id === 'affinity') return `<td title="${esc(formatAffinity(process.affinityMask))}">${esc(formatAffinity(process.affinityMask))}</td>`;
  if (id === 'status') return '<td><span class="status-pill good">Running</span></td>';
  return '<td>Normal</td>';
}

function renderDetails() {
  const rows = detailProcesses();
  const visible = rows.slice(0, state.detailLimit);
  const columns = state.settings.detailColumns;
  $('#detailRows').innerHTML = visible.length ? visible.map((process) => `<tr data-pid="${process.pid}">${columns.map((id) => detailCellMarkup(process, id)).join('')}</tr>`).join('') : `<tr><td colspan="${columns.length}"><div class="empty-state">No processes match your search.</div></td></tr>`;
  $('#detailRange').textContent = `Showing ${visible.length} of ${rows.length} processes`;
  $('#showMoreDetails').classList.toggle('hidden', visible.length >= rows.length);
  bindProcessRows($('#detailRows'));
}

function selectProcess(pid) {
  state.selectedPid = pid;
  if (state.page === 'processes') {
    for (const [rowPid, row] of state.processRows) row.classList.toggle('selected', rowPid === pid);
  } else if (state.page === 'details') renderDetails();
}

function bindProcessRows(root) {
  $$('tr[data-pid]', root).forEach((row) => {
    row.addEventListener('click', () => { state.selectedPid = Number(row.dataset.pid); if (state.page === 'processes') renderProcesses(); else if (state.page === 'details') renderDetails(); });
    row.addEventListener('dblclick', () => showProcessDetails(Number(row.dataset.pid)));
    row.addEventListener('contextmenu', (event) => openProcessMenu(event, Number(row.dataset.pid)));
  });
}

function updatePerformanceStats(stats) {
  const root = $('#performanceStats');
  const boxes = [...root.children];
  const structureChanged = boxes.length !== stats.length || stats.some(([label], index) => boxes[index]?.firstElementChild?.textContent !== String(label));
  if (structureChanged) {
    root.innerHTML = stats.map(([label, stat]) => `<div class="stat-box"><span>${esc(label)}</span><strong>${esc(stat)}</strong></div>`).join('');
    return;
  }
  stats.forEach(([, stat], index) => {
    const element = boxes[index].lastElementChild;
    const value = String(stat);
    if (element.textContent !== value) element.textContent = value;
  });
}

function renderPerformance() {
  if (!state.snapshot) return;
  const { cpu, memory, network, uptime } = state.snapshot;
  const memoryPercent = memory.total ? memory.used / memory.total * 100 : 0;
  const networkRate = Number(network.received || 0) + Number(network.sent || 0);
  $('#resourceCpuValue').textContent = `${cpu.toFixed(0)}%`;
  $('#resourceMemoryValue').textContent = `${memoryPercent.toFixed(0)}%`;
  $('#resourceMemorySub').textContent = `${formatBytes(memory.used)} / ${formatBytes(memory.total)}`;
  $('#resourceNetworkValue').textContent = formatRate(networkRate);
  (state.staticInfo.disks || []).forEach((disk, index) => {
    const activity = (state.snapshot.disks || []).find((item) => item.name === disk.name);
    const label = $(`#diskActivity${index}`);
    if (label) label.textContent = `${Number(activity?.activity || 0).toFixed(0)}%`;
  });
  const resource = state.performanceResource;
  $$('.resource-item').forEach((item) => item.classList.toggle('active', item.dataset.resource === resource));
  let values = state.series.cpu;
  let max = 100;
  let title = 'CPU';
  let subtitle = state.staticInfo.cpu || 'Overall processor utilization';
  let value = `${cpu.toFixed(0)}%`;
  let unit = 'utilization';
  let selectedGpuIndex = null;
  let selectedGpuMetrics = null;
  let stats = [
    ['Processes', state.snapshot.processes.length], ['Threads', state.snapshot.processes.reduce((sum, p) => sum + Number(p.threads || 0), 0).toLocaleString()],
    ['Handles', state.snapshot.processes.reduce((sum, p) => sum + Number(p.handles || 0), 0).toLocaleString()], ['Up time', formatDuration(uptime)],
    ['Current speed', state.snapshot.cpuClock ? `${(state.snapshot.cpuClock / 1000).toFixed(2)} GHz` : '—'], ['Base speed', `${state.staticInfo.maxClock || '—'} MHz`], ['Cores', state.staticInfo.cores || navigator.hardwareConcurrency], ['Logical processors', state.staticInfo.logical || navigator.hardwareConcurrency]
  ];
  if (resource === 'memory') {
    values = state.series.memory; title = 'Memory'; subtitle = 'Physical memory in use'; value = `${formatBytes(memory.used)}`; unit = `${memoryPercent.toFixed(0)}% used`;
    stats = [['In use', formatBytes(memory.used)], ['Available', formatBytes(memory.free)], ['Committed', `${formatBytes(memory.committed)} / ${formatBytes(memory.commitLimit)}`], ['Total', formatBytes(memory.total)], ['Cached', formatBytes(memory.cached)], ['Paged pool', formatBytes(memory.pagedPool)], ['Non-paged pool', formatBytes(memory.nonPagedPool)], ['Speed', state.staticInfo.memory?.speed ? `${state.staticInfo.memory.speed} MT/s` : '—']];
  } else if (resource === 'network') {
    const adapter = state.staticInfo.adapters?.[0];
    values = state.series.networkDown; max = Math.max(1024, ...values); title = adapter?.type === 'Wireless80211' ? 'Wi-Fi' : 'Ethernet'; subtitle = adapter?.description || 'Active network adapters'; value = formatRate(network.received); unit = `download · upload ${formatRate(network.sent)}`;
    stats = [['Download', formatRate(network.received)], ['Upload', formatRate(network.sent)], ['LAN address', state.staticInfo.lanIp || adapter?.ipv4 || 'Unavailable'], ['WAN address', state.staticInfo.wanIp || 'Unavailable'], ['Adapter', adapter?.name || '—'], ['Link speed', formatLinkSpeed(adapter?.speed)], ['Gateway', adapter?.gateway || '—'], ['Physical address', adapter?.mac ? adapter.mac.match(/.{1,2}/g)?.join('-') : '—']];
  } else if (resource.startsWith('disk-')) {
    const index = Number(resource.split('-')[1]);
    const disk = state.staticInfo.disks?.[index];
    if (disk) {
      const activity = (state.snapshot.disks || []).find((item) => item.name === disk.name) || {};
      const activePercent = Math.min(100, Number(activity.activity || 0));
      values = state.series.disks[disk.name] || [activePercent]; title = `Disk ${disk.name}`; subtitle = disk.model || disk.label || disk.filesystem || 'Local disk'; value = `${activePercent.toFixed(0)}%`; unit = 'active time';
      stats = [['Active time', `${activePercent.toFixed(1)}%`], ['Read speed', formatRate(activity.read)], ['Write speed', formatRate(activity.write)], ['Queue length', Number(activity.queue || 0).toFixed(2)], ['Capacity', formatBytes(disk.size)], ['Free', formatBytes(disk.free)], ['File system', disk.filesystem || '—'], ['Volume', disk.label || '—']];
    }
  } else if (resource.startsWith('gpu-')) {
    const index = Number(resource.split('-')[1]);
    const gpu = state.staticInfo.gpu?.[index];
    if (gpu) {
      const metrics = gpuMetrics(index, gpu);
      selectedGpuIndex = index;
      selectedGpuMetrics = metrics;
      values = state.series.gpu[index] || [metrics.utilization]; title = `GPU ${index}`; subtitle = gpu.name; value = `${metrics.utilization.toFixed(0)}%`; unit = 'utilization';
      stats = [['Utilization', `${metrics.utilization.toFixed(1)}%`], ['Dedicated GPU memory', metrics.available ? `${formatBytes(metrics.used)} / ${formatBytes(metrics.total)}` : formatBytes(metrics.total)], ['GPU memory free', metrics.available ? formatBytes(metrics.free) : 'Unavailable'], ['Power', metrics.power ? `${metrics.power.toFixed(1)} W` : 'Unavailable'], ['Core clock', metrics.coreClock ? `${metrics.coreClock.toFixed(0)} MHz` : '—'], ['Memory clock', metrics.memoryClock ? `${metrics.memoryClock.toFixed(0)} MHz` : '—'], ['Display', gpu.resolution ? `${gpu.resolution}${gpu.refreshRate ? ` @ ${gpu.refreshRate} Hz` : ''}` : '—'], ['Driver version', gpu.driver || '—']];
    }
  }
  $('#performanceTitle').textContent = title; $('#performanceSubtitle').textContent = subtitle; $('#performanceValue').textContent = value; $('#performanceUnit').textContent = unit;
  const linePath = values.length ? makePath(values, 900, 360, max) : '';
  const areaPath = values.length ? makePath(values, 900, 360, max, true) : '';
  if ($('#performanceLine').getAttribute('d') !== linePath) $('#performanceLine').setAttribute('d', linePath);
  if ($('#performanceArea').getAttribute('d') !== areaPath) $('#performanceArea').setAttribute('d', areaPath);
  updatePerformanceStats(stats);
  const showNetworkCharts = resource === 'network';
  const showCoreCharts = resource === 'cpu' && state.cpuGraphMode === 'cores';
  const showGpuCharts = resource.startsWith('gpu-');
  $('#primaryChartCard').classList.toggle('hidden', showNetworkCharts);
  $('#networkCharts').classList.toggle('hidden', !showNetworkCharts);
  $('#cpuGraphToggle').classList.toggle('hidden', resource !== 'cpu');
  $('#coreGraphButton').textContent = `Individual cores (${state.snapshot.cpuCores?.length || state.staticInfo.logical || 0})`;
  $$('[data-cpu-graph]').forEach((button) => button.classList.toggle('active', button.dataset.cpuGraph === state.cpuGraphMode));
  $('#performanceChart').classList.toggle('hidden', showCoreCharts || showGpuCharts);
  $('#performanceChartLabels').classList.toggle('hidden', showCoreCharts || showGpuCharts);
  $('#cpuCoreCharts').classList.toggle('hidden', !showCoreCharts);
  $('#gpuEngineCharts').classList.toggle('hidden', !showGpuCharts);
  if (showCoreCharts) renderCpuCoreCharts();
  if (showGpuCharts && selectedGpuMetrics) renderGpuEngineCharts(selectedGpuIndex, selectedGpuMetrics);
  if (showNetworkCharts) {
    const downMax = Math.max(1024, ...state.series.networkDown); const upMax = Math.max(1024, ...state.series.networkUp);
    $('#networkDownloadLine').setAttribute('d', makePath(state.series.networkDown, 900, 155, downMax));
    $('#networkDownloadArea').setAttribute('d', makePath(state.series.networkDown, 900, 155, downMax, true));
    $('#networkUploadLine').setAttribute('d', makePath(state.series.networkUp, 900, 155, upMax));
    $('#networkUploadArea').setAttribute('d', makePath(state.series.networkUp, 900, 155, upMax, true));
    $('#networkDownloadValue').textContent = formatRate(network.received);
    $('#networkUploadValue').textContent = formatRate(network.sent);
  }
}

function renderCpuCoreCharts() {
  const current = state.snapshot?.cpuCores || [];
  const grid = $('#cpuCoreCharts');
  const columns = Math.min(8, Math.max(2, Math.ceil(Math.sqrt(Math.max(1, current.length)))));
  grid.style.gridTemplateColumns = `repeat(${columns}, minmax(110px, 1fr))`;
  grid.innerHTML = current.map((value, index) => {
    const series = state.series.cpuCores[index] || [value];
    return `<article class="cpu-core-card"><div><span>CPU ${index + 1}</span><strong>${Number(value).toFixed(0)}%</strong></div><svg viewBox="0 0 200 70" preserveAspectRatio="none"><path class="core-area" d="${makePath(series, 200, 70, 100, true)}"></path><path class="core-line" d="${makePath(series, 200, 70, 100)}"></path></svg></article>`;
  }).join('');
}

function renderGpuEngineCharts(index, metrics) {
  const grid = $('#gpuEngineCharts');
  const engines = metrics.engines.filter((engine, position, all) => engine.name && all.findIndex((item) => item.name === engine.name) === position);
  if (!engines.length) {
    grid.innerHTML = '<div class="gpu-engine-empty">GPU engine counters are not exposed by this driver.</div>';
    return;
  }
  const core = engines.find((engine) => /^GPU Core$/i.test(engine.name)) || engines.find((engine) => /GPU Core|D3D 3D/i.test(engine.name)) || engines[0];
  const alternatives = engines.filter((engine) => engine.name !== core.name);
  const preferred = [
    alternatives.find((engine) => /D3D 3D|Graphics/i.test(engine.name)),
    alternatives.find((engine) => /Video Codec|Encode|Decode/i.test(engine.name)),
    alternatives.find((engine) => /GPU Memory|Memory|Copy/i.test(engine.name)),
    ...alternatives
  ].filter((engine, position, all) => engine && all.findIndex((item) => item?.name === engine.name) === position);
  const selections = state.gpuEngineSelections[index] ||= [];
  const resolvedSelections = [];
  for (let slot = 0; slot < 3; slot += 1) {
    const fallback = preferred[slot % Math.max(1, preferred.length)]?.name || core.name;
    if (!selections[slot]) selections[slot] = fallback;
    resolvedSelections[slot] = engines.some((engine) => engine.name === selections[slot]) ? selections[slot] : fallback;
  }
  const cards = [core, ...resolvedSelections.map((name) => engines.find((engine) => engine.name === name) || core)];
  const layoutKey = `${index}|${engines.map((engine) => engine.name).join('|')}|${cards.map((engine) => engine.name).join('|')}`;
  const selectorIsOpen = grid.contains(document.activeElement) && document.activeElement?.matches('select');
  if ((grid.dataset.layoutKey === layoutKey || selectorIsOpen) && grid.querySelectorAll('.gpu-engine-card').length === 4) {
    cards.forEach((engine, slot) => {
      const card = grid.querySelector(`.gpu-engine-${slot}`);
      const values = state.series.gpuEngines[index]?.[engine.name] || [engine.value];
      $('[data-gpu-engine-value]', card).textContent = `${Number(engine.value).toFixed(0)}%`;
      $('.gpu-engine-area', card).setAttribute('d', makePath(values, 420, 125, 100, true));
      $('.gpu-engine-line', card).setAttribute('d', makePath(values, 420, 125, 100));
    });
    return;
  }
  grid.dataset.layoutKey = layoutKey;
  grid.innerHTML = cards.map((engine, slot) => {
    const values = state.series.gpuEngines[index]?.[engine.name] || [engine.value];
    const selector = slot === 0 ? '<span class="gpu-engine-fixed">Primary engine</span>' : `<select aria-label="GPU graph ${slot + 1} counter" data-gpu-index="${index}" data-gpu-engine-slot="${slot}">${engines.map((option) => `<option value="${esc(option.name)}"${option.name === engine.name ? ' selected' : ''}>${esc(option.name)}</option>`).join('')}</select>`;
    return `<article class="gpu-engine-card gpu-engine-${slot}"><header><div><span>${slot === 0 ? 'Core usage' : esc(engine.name)}</span><strong data-gpu-engine-value>${Number(engine.value).toFixed(0)}%</strong></div>${selector}</header><svg viewBox="0 0 420 125" preserveAspectRatio="none"><path class="gpu-engine-area" d="${makePath(values, 420, 125, 100, true)}"></path><path class="gpu-engine-line" d="${makePath(values, 420, 125, 100)}"></path></svg></article>`;
  }).join('');
}

function historyCellMarkup(entry, id) {
  if (id === 'name') return `<td><div class="process-name"><span class="process-icon">${iconMarkup(entry.name, state.processIcons.get(entry.pid))}</span><strong>${esc(entry.name)}</strong></div></td>`;
  if (id === 'cpuSeconds') return `<td class="number">${formatDuration(entry.cpuSeconds)}</td>`;
  if (id === 'peakMemory') return `<td class="number">${formatBytes(entry.peakMemory)}</td>`;
  if (id === 'network') return `<td class="number">${formatBytes(entry.network)}</td>`;
  if (id === 'pid') return `<td class="number">${Number(entry.pid || 0)}</td>`;
  if (id === 'memory') return `<td class="number">${formatBytes(entry.memory)}</td>`;
  if (id === 'peakGpu') return `<td class="number">${Number(entry.peakGpu || 0).toFixed(1)}%</td>`;
  if (id === 'disk') return `<td class="number">${formatBytes(entry.disk)}</td>`;
  if (id === 'read') return `<td class="number">${formatBytes(entry.read)}</td>`;
  if (id === 'write') return `<td class="number">${formatBytes(entry.write)}</td>`;
  return '<td>—</td>';
}

function renderHistory() {
  const query = state.search.toLowerCase();
  const { key, direction } = state.historySort;
  const rows = [...state.history.values()].filter((entry) => entry.name.toLowerCase().includes(query)).sort((a, b) => {
    const first = key === 'name' ? a.name.toLowerCase() : Number(a[key] || 0);
    const second = key === 'name' ? b.name.toLowerCase() : Number(b[key] || 0);
    return (first > second ? 1 : first < second ? -1 : 0) * direction;
  });
  const visible = rows.slice(0, state.historyLimit);
  const columns = state.settings.historyColumns;
  $('#historyRows').innerHTML = visible.length ? visible.map((entry) => `<tr data-history-name="${esc(entry.name)}">${columns.map((id) => historyCellMarkup(entry, id)).join('')}</tr>`).join('') : `<tr><td colspan="${columns.length}"><div class="empty-state">No application history has been recorded yet.</div></td></tr>`;
  $('#historyRange').textContent = `Showing ${visible.length} of ${rows.length} applications`;
  $('#showMoreHistory').classList.toggle('hidden', visible.length >= rows.length);
  $('#showAllHistory').classList.toggle('hidden', visible.length >= rows.length);
}

const networkEndpoint = (address, port) => {
  const value = String(address || '—');
  if (!port) return value;
  return value.includes(':') ? `[${value}]:${port}` : `${value}:${port}`;
};
const networkRateValue = (bits) => {
  const value = Number(bits || 0);
  if (!value) return 'Unlimited';
  return value >= 1e6 ? `${(value / 1e6).toFixed(value % 1e6 ? 1 : 0)} Mbps` : `${(value / 1e3).toFixed(value % 1e3 ? 1 : 0)} Kbps`;
};

function renderNetworkDriverStatus() {
  const driver = state.networkDriver;
  const label = driver.running ? `Active · WinDivert ${driver.version || '2.2.2'}` : driver.packageReady ? 'Ready · signed WinDivert 2.2.2' : driver.packagePresent ? `Package signature: ${driver.signature}` : 'WinDivert package not included';
  $('#networkDriverStatus').textContent = label;
  $('#networkDriverModalStatus').textContent = driver.running
    ? `The WinDivert packet engine is active with ${driver.policies || 0} bandwidth ${driver.policies === 1 ? 'policy' : 'policies'}.`
    : driver.packageReady
      ? 'The official signed WinDivert runtime is ready. Starting the packet engine requires administrator approval.'
      : driver.packagePresent
        ? `The bundled WinDivert driver cannot be loaded because its signature is ${String(driver.signature || 'unknown').toLowerCase()}.`
        : 'No WinDivert runtime is included in this build. You can continue with monitoring-only mode.';
  $('#installNetworkDriver').disabled = !driver.packageReady || driver.running;
  $('#installNetworkDriver').textContent = driver.running ? 'Packet engine active' : 'Enable WinDivert & Network Control';
  $('#uninstallNetworkDriver').classList.toggle('hidden', !driver.running && !driver.installed);
  $('#uninstallNetworkDriver').textContent = driver.running ? 'Stop packet engine' : 'Unload WinDivert driver';
  $('#networkDownloadCap').disabled = !driver.capabilities?.downloadShaping;
  $('#networkDownloadUnit').disabled = !driver.capabilities?.downloadShaping;
  $('#networkDownloadCapability').textContent = driver.capabilities?.downloadShaping ? 'Upload and download caps are enforced by the signed WinDivert packet engine.' : 'Bandwidth caps require the signed WinDivert packet engine.';
  $('#networkCapabilityNotice p').textContent = driver.running
    ? 'WinDivert is active. Per-app upload/download caps, priorities, blocking, and connection control are available.'
    : 'Monitoring, IPv4 TCP termination, firewall rules, and QoS priority work without interception. Per-app bandwidth caps start the signed WinDivert packet engine.';
  renderNetworkEngineTelemetry();
}

function renderNetworkEngineTelemetry() {
  const engine = state.networkDriver || {};
  const routeCacheLookups = Number(engine.routeCacheHits || 0) + Number(engine.routeCacheMisses || 0);
  const routeCacheHitRate = routeCacheLookups > 0 ? Math.round((Number(engine.routeCacheHits || 0) / routeCacheLookups) * 100) : 0;
  $('#networkEngineState').textContent = engine.running ? 'Active' : 'Off';
  $('#networkEngineSummary').textContent = engine.running
    ? engine.captureMode === 'idle'
      ? 'Ready · packet interception idle · unmanaged traffic stays in Windows'
      : `${engine.queueMode || 'FQ-CoDel'} active · ${engine.activeFlows || 0} queued flows · ${formatBytes(engine.queuedBytes || 0)} buffered`
    : 'Packet interception is off; endpoint monitoring remains available';
  const stats = [
    ['Queue mode', engine.running ? (engine.queueMode || 'FQ-CoDel') : 'Off'],
    ['Capture scope', engine.captureMode === 'policy-flows' ? 'Policy flows only' : engine.captureMode === 'fallback-all' ? 'All traffic (fallback)' : 'Idle'],
    ['Unmanaged apps', engine.unmanagedBypass === false ? 'User-mode fallback' : 'Kernel bypass'],
    ['Managed ports', Number(engine.capturePorts || 0).toLocaleString()],
    ['Filter rebuilds failed', Number(engine.captureRebuildFailures || 0).toLocaleString()],
    ['Active flows', Number(engine.activeFlows || 0).toLocaleString()],
    ['Buffered', formatBytes(engine.queuedBytes || 0)],
    ['AQM drops', Number(engine.aqmDroppedPackets || 0).toLocaleString()],
    ['Overflow drops', Math.max(0, Number(engine.droppedPackets || 0) - Number(engine.aqmDroppedPackets || 0)).toLocaleString()],
    ['Route cache', routeCacheLookups > 0 ? `${routeCacheHitRate}% hit` : 'Waiting'],
    ['Send failures', Number(engine.sendFailures || 0).toLocaleString()],
    ['Observed flows', Number(engine.observedFlows || 0).toLocaleString()],
    ['Mapped packets', Number(engine.mappedPackets || 0).toLocaleString()],
    ['Policy packets', Number(engine.policyMatchedPackets || 0).toLocaleString()],
    ['Fast-path packets', Number(engine.fastPathPackets || 0).toLocaleString()],
    ['Queued policy packets', Number(engine.queuedPolicyPackets || 0).toLocaleString()],
    ['Receive workers', Number(engine.receiveWorkers || 0).toLocaleString()],
    ['Shaper workers', Number(engine.schedulerWorkers || 0).toLocaleString()],
    ['Average batch', `${Number(engine.averageBatchSize || 0).toLocaleString()} packets`],
    ['Shaper batch', `${Number(engine.averageSchedulerBatchSize || 0).toLocaleString()} packets`],
    ['CoDel target', engine.coDelTargetMs ? `${engine.coDelTargetMs} ms` : '—'],
    ['Queue profile', friendlyName(engine.aqmProfile || state.settings.networkAqmProfile || 'balanced')]
  ];
  $('#networkEngineStats').innerHTML = stats.map(([label, value]) => `<article><span>${esc(label)}</span><strong>${esc(value)}</strong></article>`).join('');
}

function renderNetworkFeatureState() {
  const enabled = Boolean(state.settings.networkToolsEnabled);
  $('#networkFeatureGate').classList.toggle('hidden', enabled);
  $('#networkWorkspace').classList.toggle('hidden', !enabled);
  $('#networkToolsEnabled').checked = enabled;
  $('#networkStartEngineOnLaunch').checked = Boolean(state.settings.networkStartEngineOnLaunch);
  $('#networkStartEngineOnLaunch').disabled = !enabled;
  $('#networkFeatureStatus').textContent = enabled ? (state.networkDriver.running ? 'On · WinDivert active' : 'On · monitoring only') : 'Off — no connection scanning';
  renderNetworkDriverStatus();
}

async function startPacketEngineOnLaunch(api = window.pulse) {
  if (!state.settings.networkToolsEnabled || !state.settings.networkStartEngineOnLaunch) return false;
  try {
    let status = await api.getNetworkDriverStatus();
    if (!status.running) {
      status = await api.installNetworkDriver();
      toast('WinDivert packet engine started automatically');
    }
    state.networkDriver = status;
    renderNetworkFeatureState();
    return Boolean(status.running);
  } catch (error) {
    toast(`Could not start the packet engine automatically: ${error.message}`, 'error');
    await refreshNetworkDriverStatus();
    return false;
  }
}

function renderNetworkConnections() {
  renderNetworkFeatureState();
  if (!state.settings.networkToolsEnabled) return;
  const query = state.search.toLowerCase();
  const policyMap = new Map(state.networkPolicies.map((policy) => [String(policy.path || '').toLowerCase(), policy]));
  const trafficMap = new Map(state.networkTraffic.map((item) => [String(item.path || '').toLowerCase(), item]));
  const processMap = new Map((state.snapshot?.processes || []).map((process) => [Number(process.pid), process]));
  const groups = new Map();
  state.networkConnections.forEach((connection, connectionIndex) => {
    const haystack = `${connection.rootName} ${connection.rootPath} ${connection.processName} ${connection.path} ${connection.localAddress} ${connection.localPort} ${connection.remoteAddress} ${connection.remotePort} ${connection.protocol} ${connection.state}`.toLowerCase();
    if (query && !haystack.includes(query)) return;
    const rootPath = connection.rootPath || connection.path || '';
    const rootPid = Number(connection.rootPid || connection.pid);
    const key = rootPath ? rootPath.toLowerCase() : `${connection.rootName || connection.processName}|${rootPid}`;
    if (!groups.has(key)) groups.set(key, {
      key,
      name: connection.rootName || connection.processName || 'System',
      path: rootPath,
      pid: rootPid,
      isApp: Boolean(connection.rootIsApp || connection.isApp),
      paths: new Set(),
      pids: new Set(),
      connections: []
    });
    const group = groups.get(key);
    if (connection.path) group.paths.add(String(connection.path));
    if (rootPath) group.paths.add(String(rootPath));
    group.pids.add(Number(connection.pid));
    group.connections.push({ ...connection, connectionIndex });
  });
  const allGroups = [...groups.values()].map((group) => {
    let download = 0;
    let upload = 0;
    let downloadBytes = 0;
    let uploadBytes = 0;
    let hasEngineTraffic = false;
    for (const executablePath of group.paths) {
      const traffic = trafficMap.get(executablePath.toLowerCase());
      if (!traffic) continue;
      hasEngineTraffic = true;
      download += Number(traffic.downloadBps || 0);
      upload += Number(traffic.uploadBps || 0);
      downloadBytes += Number(traffic.downloadBytes || 0);
      uploadBytes += Number(traffic.uploadBytes || 0);
    }
    if (!hasEngineTraffic) {
      for (const pid of group.pids) {
        const process = processMap.get(pid);
        download += Number(process?.networkReceived || 0);
        upload += Number(process?.networkSent || 0);
      }
    }
    const policies = [...group.paths].map((executablePath) => policyMap.get(executablePath.toLowerCase())).filter(Boolean);
    return { ...group, download, upload, downloadBytes, uploadBytes, network: download + upload, policies };
  });
  const compare = (a, b) => {
    if (state.networkSort.key === 'name') return a.name.localeCompare(b.name) * state.networkSort.direction;
    const left = state.networkSort.key === 'endpoints' ? a.connections.length : a.network;
    const right = state.networkSort.key === 'endpoints' ? b.connections.length : b.network;
    return (left - right) * state.networkSort.direction || a.name.localeCompare(b.name);
  };
  const apps = allGroups.filter((group) => group.isApp).sort(compare);
  const background = allGroups.filter((group) => !group.isApp).sort(compare);
  const ordered = [...apps, ...background];
  const visible = ordered.slice(0, state.networkLimit);
  const visibleApps = visible.filter((group) => group.isApp);
  const visibleBackground = visible.filter((group) => !group.isApp);
  state.networkRenderedGroups = visible;
  const tcpCount = state.networkConnections.filter((connection) => connection.protocol === 'TCP').length;
  const udpCount = state.networkConnections.filter((connection) => connection.protocol === 'UDP').length;
  $('#networkConnectionCount').textContent = state.networkConnections.length.toLocaleString();
  $('#networkTcpCount').textContent = tcpCount.toLocaleString();
  $('#networkUdpCount').textContent = udpCount.toLocaleString();
  $('#networkPolicyCount').textContent = state.networkPolicies.length.toLocaleString();
  $('#networkUpdated').textContent = state.networkLastRefresh ? `Updated ${new Date(state.networkLastRefresh).toLocaleTimeString()}` : 'Waiting for data';
  const renderGroup = (group) => {
    const groupIndex = visible.indexOf(group);
    const policy = group.policies[0];
    const traffic = state.networkDriver.running || trafficMap.size ? `↓ ${formatRate(group.download)} · ↑ ${formatRate(group.upload)}` : 'Packet engine off';
    const policyText = policy ? [group.policies.length > 1 ? `${group.policies.length} executables` : '', policy.block !== 'none' ? `Block ${policy.block.toUpperCase()}` : '', policy.uploadBps ? `↑ ${networkRateValue(policy.uploadBps)}` : '', policy.downloadBps ? `↓ ${networkRateValue(policy.downloadBps)}` : '', policy.priority !== 'normal' ? `${friendlyName(policy.priority)} priority` : ''].filter(Boolean).join(' · ') || 'Managed' : '';
    const rows = group.connections.map((connection) => {
      const closable = connection.protocol === 'TCP' && connection.remotePort > 0 && !String(connection.localAddress).includes(':') && !String(connection.remoteAddress).includes(':');
      return `<tr><td><span class="network-chip">${esc(connection.protocol)}</span></td><td title="${esc(networkEndpoint(connection.localAddress, connection.localPort))}">${esc(networkEndpoint(connection.localAddress, connection.localPort))}</td><td title="${esc(networkEndpoint(connection.remoteAddress || '—', connection.remotePort))}">${esc(networkEndpoint(connection.remoteAddress || '—', connection.remotePort))}</td><td>${esc(connection.state || '—')}</td><td>${Number(connection.pid)}</td><td><button class="connection-close" data-network-connection="${connection.connectionIndex}" ${closable ? '' : 'disabled'}>${closable ? 'Close' : '—'}</button></td></tr>`;
    }).join('');
    const expanded = state.networkExpandedGroup === group.key ? 'open' : '';
    const childText = group.pids.size > 1 ? `<span class="network-child-count">${group.pids.size} processes</span>` : '';
    return `<details class="network-app-card" data-network-key="${esc(group.key)}" ${expanded}><summary><div class="network-app-identity"><span class="process-icon">${iconMarkup(group.name, state.processIcons.get(group.pid))}</span><div><strong>${esc(friendlyName(group.name))}</strong><small title="${esc(group.path || `PID ${group.pid}`)}">${esc(group.path || `PID ${group.pid} · protected path`)}</small>${childText}</div></div><div class="network-app-stats"><span class="network-chip">${group.connections.length} endpoint${group.connections.length === 1 ? '' : 's'}</span><span class="network-chip">${esc(traffic)}</span>${policy ? `<span class="network-chip policy" title="${esc(policyText)}">${esc(policyText)}</span>` : ''}</div><button class="button secondary network-manage" data-network-group="${groupIndex}" ${group.paths.size ? '' : 'disabled'}>Manage</button></summary><div class="network-connections"><table class="network-connection-table"><thead><tr><th>Protocol</th><th>Local endpoint</th><th>Remote endpoint</th><th>State</th><th>PID</th><th>Action</th></tr></thead><tbody>${rows}</tbody></table></div></details>`;
  };
  const sections = [];
  if (visibleApps.length) sections.push(`<div class="network-section-heading">Apps <span>${apps.length}</span></div>${visibleApps.map(renderGroup).join('')}`);
  if (visibleBackground.length) sections.push(`<div class="network-section-heading">Background processes <span>${background.length}</span></div>${visibleBackground.map(renderGroup).join('')}`);
  $('#networkAppGroups').innerHTML = sections.length ? sections.join('') : '<div class="empty-state">No matching TCP or UDP endpoints were found.</div>';
  $('#networkRange').textContent = `Showing ${visible.length.toLocaleString()} of ${ordered.length.toLocaleString()} applications`;
  $('#showMoreNetwork').classList.toggle('hidden', visible.length >= ordered.length);
  $('#showAllNetwork').classList.toggle('hidden', visible.length >= ordered.length || state.networkLimit === Number.MAX_SAFE_INTEGER);
}

async function loadNetworkConnections(force = false) {
  renderNetworkFeatureState();
  if (!state.settings.networkToolsEnabled || state.networkLoading) return;
  if (!force && Date.now() - state.networkLastRefresh < Number(state.settings.networkRefreshInterval || 2500)) { renderNetworkConnections(); return; }
  state.networkLoading = true;
  if (!state.networkConnections.length) $('#networkAppGroups').innerHTML = '<div class="loading-state"><span class="spinner"></span>Reading Windows network endpoints…</div>';
  try {
    const [connections, policies, driver, traffic, snapshot] = await Promise.all([
      window.pulse.getNetworkConnections(),
      window.pulse.getNetworkPolicies(),
      window.pulse.getNetworkDriverStatus(),
      window.pulse.getNetworkTraffic(),
      window.pulse.getSnapshot({ page: 'processes', includeProcessGpu: false, includeProcessScheduling: false })
    ]);
    state.networkConnections = connections || [];
    state.networkPolicies = policies || [];
    state.networkDriver = driver || state.networkDriver;
    state.networkTraffic = traffic?.items || [];
    if (snapshot?.processes) state.snapshot = snapshot;
    state.networkLastRefresh = Date.now();
    renderNetworkConnections();
    const processes = [...new Map(state.networkConnections.flatMap((connection) => [
      [Number(connection.pid), { pid: Number(connection.pid), name: connection.processName, isApp: Boolean(connection.isApp) }],
      [Number(connection.rootPid || connection.pid), { pid: Number(connection.rootPid || connection.pid), name: connection.rootName || connection.processName, isApp: Boolean(connection.rootIsApp || connection.isApp) }]
    ])).values()];
    refreshProcessIcons(processes);
  } catch (error) { showAlert(`Network connections could not be loaded: ${error.message}`); }
  finally { state.networkLoading = false; }
}

async function refreshNetworkDriverStatus() {
  try { state.networkDriver = await window.pulse.getNetworkDriverStatus(); }
  catch (error) { console.warn(error); }
  renderNetworkFeatureState();
}

async function showNetworkDriverPrompt() {
  await refreshNetworkDriverStatus();
  $('#networkDriverModal').classList.remove('hidden');
}

async function enableNetworkTools(withDriver) {
  try {
    if (withDriver) state.networkDriver = await window.pulse.installNetworkDriver();
    state.settings.networkToolsEnabled = true;
    await saveSettings();
    $('#networkDriverModal').classList.add('hidden');
    renderNetworkFeatureState();
    await loadNetworkConnections(true);
    toast(withDriver ? 'Network Control enabled with WinDivert' : 'Network Control enabled in monitoring-only mode');
  } catch (error) { toast(error.message, 'error'); await refreshNetworkDriverStatus(); }
}

function openNetworkPolicy(groupIndex) {
  const group = state.networkRenderedGroups[Number(groupIndex)];
  const paths = group ? [...group.paths].filter(Boolean) : [];
  if (!paths.length) return;
  const policy = state.networkPolicies.find((item) => paths.some((executablePath) => String(item.path).toLowerCase() === executablePath.toLowerCase())) || { block: 'none', priority: 'normal', uploadBps: 0, downloadBps: 0 };
  state.selectedNetworkApp = { ...group, paths };
  $('#networkPolicyName').textContent = friendlyName(group.name);
  $('#networkPolicyPath').textContent = paths.length > 1 ? `${paths.length} executables in this process tree` : paths[0];
  $('#networkPolicyAvatar').innerHTML = iconMarkup(group.name, state.processIcons.get(group.pid));
  $('#networkPolicyBlock').value = policy.block || 'none';
  $('#networkPolicyPriority').value = policy.priority || 'normal';
  const uploadUnit = policy.uploadBps >= 1e6 ? 1e6 : 1e3;
  const downloadUnit = policy.downloadBps >= 1e6 ? 1e6 : 1e3;
  $('#networkUploadUnit').value = String(uploadUnit);
  $('#networkDownloadUnit').value = String(downloadUnit);
  $('#networkUploadCap').value = policy.uploadBps ? Number(policy.uploadBps / uploadUnit).toFixed(policy.uploadBps % uploadUnit ? 1 : 0) : '';
  $('#networkDownloadCap').value = policy.downloadBps ? Number(policy.downloadBps / downloadUnit).toFixed(policy.downloadBps % downloadUnit ? 1 : 0) : '';
  $('#removeNetworkPolicy').classList.toggle('hidden', !state.networkPolicies.includes(policy));
  renderNetworkDriverStatus();
  $('#networkPolicyModal').classList.remove('hidden');
}

async function saveNetworkPolicy() {
  const paths = state.selectedNetworkApp?.paths || [];
  if (!paths.length) return;
  const uploadBps = Math.round(Number($('#networkUploadCap').value || 0) * Number($('#networkUploadUnit').value));
  const downloadBps = Math.round(Number($('#networkDownloadCap').value || 0) * Number($('#networkDownloadUnit').value));
  $('#saveNetworkPolicy').disabled = true;
  try {
    const appliedPolicies = await window.pulse.applyNetworkPolicies(paths.map((executablePath) => ({ path: executablePath, block: $('#networkPolicyBlock').value, priority: $('#networkPolicyPriority').value, uploadBps, downloadBps })));
    for (const applied of appliedPolicies) {
      state.networkPolicies = [...state.networkPolicies.filter((item) => String(item.path).toLowerCase() !== String(applied.path).toLowerCase()), applied];
    }
    $('#networkPolicyModal').classList.add('hidden');
    toast(`Network policy applied to ${paths.length} executable${paths.length === 1 ? '' : 's'}`);
    await loadNetworkConnections(true);
  } catch (error) { toast(error.message, 'error'); }
  finally { $('#saveNetworkPolicy').disabled = false; }
}

async function loadStaticInfo(attempt = 0) {
  try {
    state.staticInfo = await window.pulse.getStaticInfo();
    $('#osName').textContent = state.staticInfo.os || 'Windows';
    $('#resourceCpuName').textContent = state.staticInfo.cpu || 'Processor';
    $('#resourceNetworkName').textContent = state.staticInfo.adapters?.[0]?.name || 'Network';
    $('#diskResources').innerHTML = (state.staticInfo.disks || []).map((disk, index) => `<button class="resource-item" data-resource="disk-${index}"><span class="resource-swatch orange"></span><div><strong>Disk ${disk.name}</strong><small>${esc(disk.model || disk.label || disk.filesystem || 'Local disk')}</small></div><b id="diskActivity${index}">0%</b></button>`).join('');
    $('#gpuResources').innerHTML = (state.staticInfo.gpu || []).map((gpu, index) => `<button class="resource-item" data-resource="gpu-${index}"><span class="resource-swatch blue"></span><div><strong>GPU ${index}</strong><small>${esc(gpu.name || 'Graphics adapter')}</small></div><b>Ready</b></button>`).join('');
    bindResourceButtons();
    renderPerformance();
    if (attempt < 2 && (!(state.staticInfo.disks || []).length || !(state.staticInfo.gpu || []).length)) setTimeout(() => loadStaticInfo(attempt + 1), 1500 * (attempt + 1));
  } catch (error) { showAlert(`Some hardware details are unavailable: ${error.message}`); }
}

async function loadUsers() {
  if (state.page === 'users') $('#userCards').innerHTML = '<div class="empty-state"><span class="spinner"></span>Loading active Windows accounts…</div>';
  try {
    const users = await window.pulse.getUsers(); state.loaded.users = true;
    const imagePaths = users.map((user) => user.imagePath).filter(Boolean).filter((value) => !state.fileIcons.has(value));
    if (imagePaths.length) Object.entries(await window.pulse.getFileIcons(imagePaths)).forEach(([filePath, data]) => state.fileIcons.set(filePath, data));
    const primary = users.find((user) => user.isCurrent) || users[0];
    if (primary) {
      $('#accountName').textContent = primary.fullName || primary.name;
      $('#accountInitial').textContent = processInitial(primary.name);
      const image = state.fileIcons.get(primary.imagePath);
      if (image) { $('#accountImage').src = image; $('#accountImage').classList.remove('hidden'); $('#accountInitial').classList.add('hidden'); }
    }
    if (state.page === 'users') $('#userCards').innerHTML = users.length ? users.map((user) => `<article class="user-card"><div class="user-avatar">${iconMarkup(user.name, state.fileIcons.get(user.imagePath))}</div><div><strong>${esc(user.fullName || user.name)}</strong><p>${esc(user.domain)}\\${esc(user.name)} · ${esc(user.type)}</p><span class="status-pill good">${esc(user.status)}</span></div></article>`).join('') : '<div class="empty-state">No interactive user sessions were found.</div>';
  } catch (error) { showAlert(error.message); }
}

async function loadServices(reset = true) {
  $('#serviceRows').innerHTML = '<tr><td colspan="6"><div class="loading-state"><span class="spinner"></span>Reading Windows services…</div></td></tr>';
  try {
    state.services = await window.pulse.getServices(); state.loaded.services = true;
    if (reset) state.serviceLimit = pageSize;
    renderServices();
  } catch (error) { showAlert(error.message); }
}

function renderServices() {
  const query = state.search.toLowerCase();
  const filtered = state.services.filter((service) => !query || service.name.toLowerCase().includes(query) || service.displayName.toLowerCase().includes(query));
  const visible = filtered.slice(0, state.serviceLimit);
  $('#serviceRows').innerHTML = visible.map((service) => `<tr data-service="${esc(service.name)}"><td>${esc(service.name)}</td><td title="${esc(service.description)}">${esc(service.displayName)}</td><td><span class="status-pill ${service.status === 'Running' ? 'good' : ''}">${esc(service.status)}</span></td><td>${esc(service.startType)}</td><td>${service.pid || '—'}</td><td title="${esc(service.account)}">${esc(service.account || '—')}</td></tr>`).join('');
  $('#serviceRange').textContent = `Showing ${visible.length} of ${filtered.length} services`;
  $('#showMoreServices').classList.toggle('hidden', visible.length >= filtered.length);
  $$('tr[data-service]', $('#serviceRows')).forEach((row) => row.addEventListener('dblclick', () => controlService(row.dataset.service, $('td:nth-child(3) .status-pill', row).textContent === 'Running' ? 'stop' : 'start')));
}

async function controlService(name, action) {
  try { await window.pulse.controlService(name, action); toast(`${name}: ${action} command completed`); await loadServices(); }
  catch (error) { toast(`${name}: ${error.message}`, 'error'); }
}

function navigate(page) {
  if (!pageMeta[page]) return;
  state.page = page; state.search = ''; $('#globalSearch').value = '';
  saveSettings();
  if (page === 'services') state.serviceLimit = pageSize;
  if (page === 'history') state.historyLimit = pageSize;
  if (page === 'details') state.detailLimit = pageSize;
  if (page === 'processes') state.backgroundProcessLimit = pageSize;
  if (page === 'network') state.networkLimit = pageSize;
  $$('.nav-item[data-page]').forEach((item) => item.classList.toggle('active', item.dataset.page === page));
  $$('.page').forEach((section) => section.classList.toggle('active', section.id === `page-${page}`));
  const [eyebrow, title, placeholder] = pageMeta[page];
  $('#pageEyebrow').textContent = eyebrow; $('#pageTitle').textContent = title; $('#titleContext').textContent = title; $('#globalSearch').placeholder = placeholder;
  $('#globalSearchBox').classList.toggle('hidden', !searchablePages.has(page));
  if (page === 'network') { renderNetworkFeatureState(); refreshNetworkDriverStatus(); if (state.settings.networkToolsEnabled) loadNetworkConnections(true); }
  else if (page === 'settings') refreshNetworkDriverStatus();
  else if (page === 'users') loadUsers();
  else if (page === 'services' && !state.loaded.services) loadServices();
  else if (page === 'services') renderServices();
  else if (livePages.has(page)) {
    renderLiveViews();
    requestAnimationFrame(() => { if (state.page === page) refreshSnapshot(true); });
  }
}

function updateAffinitySelection() {
  const selected = $$('#affinityCores input:checked').length;
  const total = $$('#affinityCores input').length;
  $('#affinitySelection').textContent = `${selected} of ${total} logical processors selected`;
}

function setAffinitySelection(selected) {
  $$('#affinityCores input').forEach((input) => { input.checked = selected; });
  updateAffinitySelection();
}

function renderSchedulingModal(scheduling) {
  state.affinityTarget = scheduling;
  $('#affinityDescription').textContent = `${friendlyName(scheduling.name)} · PID ${scheduling.pid}`;
  $('#affinityCores').innerHTML = Array.from({ length: scheduling.logicalProcessors }, (_, core) => `
    <label class="affinity-core"><input type="checkbox" value="${core}" ${scheduling.cores.includes(core) ? 'checked' : ''}><span>CPU ${core}</span></label>`).join('');
  $('#affinityPriority').value = scheduling.priority || 'Normal';
  $('#persistentAffinity').checked = Boolean(scheduling.affinityPersistent ?? scheduling.persistent);
  $('#persistentPriority').checked = Boolean(scheduling.priorityPersistent);
  for (const id of ['persistentAffinity', 'persistentPriority']) $(`#${id}`).disabled = !scheduling.path;
  $('#affinityPersistenceHint').textContent = scheduling.path
    ? 'Reapply these processors when Pulse sees this executable again.'
    : 'Persistent affinity is unavailable because Windows did not expose the executable path.';
  $('#priorityPersistenceHint').textContent = scheduling.path
    ? 'Reapply this priority when Pulse sees this executable again.'
    : 'Persistent priority is unavailable because Windows did not expose the executable path.';
  const limited = scheduling.systemLogicalProcessors > scheduling.logicalProcessors;
  $('#affinityNote').textContent = limited
    ? `Windows exposes ${scheduling.systemLogicalProcessors} logical processors across processor groups. Pulse can configure the first ${scheduling.logicalProcessors} for this process.`
    : 'Scheduling changes take effect immediately. Some protected processes may require administrator access.';
  $('#affinityNote').classList.toggle('warning', limited);
  updateAffinitySelection();
}

async function openAffinityModal(pid) {
  const process = state.snapshot?.processes?.find((item) => Number(item.pid) === Number(pid));
  const logicalProcessors = Math.max(1, Math.min(64, Number(state.staticInfo.logical || navigator.hardwareConcurrency || 1)));
  const fullMask = (1n << BigInt(logicalProcessors)) - 1n;
  const provisionalMask = process?.affinityMask || fullMask.toString();
  let provisionalCores;
  try {
    const mask = BigInt(provisionalMask);
    provisionalCores = Array.from({ length: logicalProcessors }, (_, core) => core).filter((core) => (mask & (1n << BigInt(core))) !== 0n);
  } catch { provisionalCores = Array.from({ length: logicalProcessors }, (_, core) => core); }
  renderSchedulingModal({
    pid: Number(pid), name: process?.name || `Process ${pid}`, path: '', priority: process?.priority || 'Normal',
    logicalProcessors, systemLogicalProcessors: Number(state.staticInfo.logical || navigator.hardwareConcurrency || logicalProcessors),
    cores: provisionalCores.length ? provisionalCores : Array.from({ length: logicalProcessors }, (_, core) => core),
    affinityPersistent: false, priorityPersistent: false
  });
  $('#affinityModal').classList.remove('hidden');
  try {
    const scheduling = await window.pulse.getProcessScheduling(pid);
    if (Number(state.affinityTarget?.pid) === Number(pid)) renderSchedulingModal(scheduling);
  } catch (error) { toast(error.message, 'error'); }
}

async function applyAffinitySelection() {
  if (!state.affinityTarget) return;
  const cores = $$('#affinityCores input:checked').map((input) => Number(input.value));
  if (!cores.length) return toast('Select at least one logical processor.', 'error');
  const button = $('#applyAffinity');
  button.disabled = true;
  button.textContent = 'Applying…';
  try {
    const result = await window.pulse.setProcessScheduling({
      pid: state.affinityTarget.pid,
      cores,
      priority: $('#affinityPriority').value,
      persistentAffinity: $('#persistentAffinity').checked,
      persistentPriority: $('#persistentPriority').checked
    });
    state.affinityTarget = result;
    const process = state.snapshot?.processes?.find((item) => Number(item.pid) === Number(result.pid));
    if (process) { process.priority = result.priority; process.affinityMask = result.mask; }
    $('#affinityModal').classList.add('hidden');
    if (state.page === 'processes') renderProcesses(); else if (state.page === 'details') renderDetails();
    const saved = result.affinityPersistent || result.priorityPersistent;
    toast(`Scheduling updated${saved ? ' and saved for this app' : ''}`);
  } catch (error) { toast(error.message, 'error'); }
  finally { button.disabled = false; button.textContent = 'Apply scheduling'; }
}

function openProcessMenu(event, pid) {
  event.preventDefault(); state.selectedPid = pid; if (state.page === 'processes') renderProcesses(); else if (state.page === 'details') renderDetails();
  const menu = $('#contextMenu'); menu.classList.remove('hidden');
  const left = Math.min(event.clientX, window.innerWidth - 218); const top = Math.min(event.clientY, window.innerHeight - 310);
  menu.style.left = `${left}px`; menu.style.top = `${top}px`;
}

async function showProcessDetails(pid) {
  const process = state.snapshot?.processes?.find((item) => Number(item.pid) === Number(pid));
  state.selectedPid = Number(pid);
  state.detailTarget = Number(pid);
  state.detailPath = null;
  const provisionalName = process?.name || `Process ${pid}`;
  $('#detailName').textContent = friendlyName(provisionalName);
  $('#detailDescription').textContent = process?.name || 'Loading process details…';
  $('#detailAvatar').innerHTML = iconMarkup(provisionalName, state.processIcons.get(Number(pid)));
  const provisional = [
    ['Process ID', pid], ['Parent PID', 'Loading…'], ['User', 'Loading…'],
    ['Priority', formatPriority(process?.priority)], ['CPU affinity', formatAffinity(process?.affinityMask)],
    ['Started', 'Loading…'], ['Executable', 'Loading…', true], ['Command line', 'Loading…', true]
  ];
  $('#detailList').innerHTML = provisional.map(([label, value, wide]) => `<div class="${wide ? 'wide' : ''}"><dt>${esc(label)}</dt><dd title="${esc(value)}">${esc(value)}</dd></div>`).join('');
  updateDetailIconControls();
  $('#detailIconStatus').textContent = 'Loading icon settings…';
  $('#detailModal').classList.remove('hidden');
  if (!state.processIcons.get(Number(pid))) {
    window.pulse.getProcessIcons([{ pid: Number(pid), isApp: Boolean(process?.isApp) }]).then((icons) => {
      if (!icons?.[pid]) return;
      state.processIcons.set(Number(pid), icons[pid]);
      if (state.detailTarget === Number(pid)) $('#detailAvatar').innerHTML = iconMarkup(provisionalName, icons[pid]);
    }).catch(() => {});
  }
  try {
    const detail = await window.pulse.getProcessDetails(pid);
    if (state.detailTarget !== Number(pid)) return;
    state.detailPath = detail.path || null;
    updateDetailIconControls({ available: Boolean(detail.path), override: detail.iconOverride, sourcePath: detail.iconOverrideSource });
    $('#detailName').textContent = friendlyName(detail.name); $('#detailDescription').textContent = detail.description || detail.name; $('#detailAvatar').innerHTML = iconMarkup(detail.name, state.processIcons.get(Number(pid)));
    const entries = [['Process ID', detail.pid], ['Parent PID', detail.parentPid], ['User', detail.user || 'Unavailable'], ['Priority', formatPriority(detail.priority)], ['CPU affinity', formatAffinity(detail.mask, detail.logicalProcessors)], ['Started', detail.startTime ? new Date(detail.startTime).toLocaleString() : 'Unavailable'], ['Executable', detail.path || 'Access denied', true], ['Command line', detail.commandLine || 'Unavailable', true]];
    $('#detailList').innerHTML = entries.map(([label, value, wide]) => `<div class="${wide ? 'wide' : ''}"><dt>${esc(label)}</dt><dd title="${esc(value)}">${esc(value)}</dd></div>`).join('');
  } catch (error) { toast(error.message, 'error'); }
}

async function endSelected(tree = false) {
  const pid = state.selectedPid; if (!pid) return toast('Select a process first.', 'error');
  const process = state.snapshot?.processes.find((item) => Number(item.pid) === pid);
  if ($('#confirmEnd').checked && !confirm(`End ${friendlyName(process?.name || `process ${pid}`)}${tree ? ' and its child processes' : ''}?\n\nUnsaved work in this process will be lost.`)) return;
  try { await window.pulse.endProcess(pid, tree); toast(`Process ${pid} ended`); $('#detailModal').classList.add('hidden'); await refreshSnapshot(true); }
  catch (error) { toast(error.message || 'Windows denied the request. Try running Pulse as administrator.', 'error'); }
}

function bindResourceButtons() {
  $$('.resource-item').forEach((button) => {
    if (button.dataset.bound === 'true') return;
    button.dataset.bound = 'true';
    button.addEventListener('click', () => {
      state.performanceResource = button.dataset.resource || 'cpu';
      saveSettings();
      renderPerformance();
      if (state.performanceResource.startsWith('gpu-')) refreshGpuMetrics();
    });
  });
}

function bindEvents() {
  $$('.nav-item[data-page]').forEach((button) => button.addEventListener('click', () => navigate(button.dataset.page)));
  $$('[data-cpu-graph]').forEach((button) => button.addEventListener('click', () => {
    state.cpuGraphMode = button.dataset.cpuGraph;
    $$('[data-cpu-graph]').forEach((item) => item.classList.toggle('active', item === button));
    saveSettings();
    renderPerformance();
  }));
  $('#gpuEngineCharts').addEventListener('change', (event) => {
    const select = event.target.closest('[data-gpu-engine-slot]');
    if (!select) return;
    const selections = state.gpuEngineSelections[Number(select.dataset.gpuIndex)] ||= [];
    selections[Number(select.dataset.gpuEngineSlot) - 1] = select.value;
    saveSettings();
    renderPerformance();
  });
  $$('[data-process-filter]').forEach((button) => button.addEventListener('click', () => {
    state.processFilter = button.dataset.processFilter;
    state.backgroundProcessLimit = pageSize;
    $$('[data-process-filter]').forEach((item) => item.classList.toggle('active', item === button));
    saveSettings();
    renderProcesses();
  }));
  $$('[data-window]').forEach((button) => button.addEventListener('click', () => window.pulse.windowAction(button.dataset.window)));
  $('#globalSearch').addEventListener('input', (event) => {
    state.search = event.target.value.trim();
    if (state.page === 'processes') { state.backgroundProcessLimit = pageSize; renderProcesses(); }
    else if (state.page === 'details') { state.detailLimit = pageSize; renderDetails(); }
    else if (state.page === 'history') { state.historyLimit = pageSize; renderHistory(); }
    else if (state.page === 'network') { state.networkLimit = pageSize; renderNetworkConnections(); }
    else if (state.page === 'services') { state.serviceLimit = pageSize; renderServices(); }
  });
  document.addEventListener('keydown', (event) => {
    if (event.ctrlKey && event.key.toLowerCase() === 'k' && searchablePages.has(state.page)) { event.preventDefault(); $('#globalSearch').focus(); }
    if (event.key === 'Delete' && ['processes','details'].includes(state.page)) endSelected(false);
    if (event.key === 'Escape') { $$('.modal-backdrop').forEach((m) => m.classList.add('hidden')); $('#contextMenu').classList.add('hidden'); $('#columnManager').classList.add('hidden'); }
  });
  document.addEventListener('click', (event) => {
    if (!event.target.closest('#contextMenu')) $('#contextMenu').classList.add('hidden');
    const path = event.composedPath();
    const overCustomHeader = path.some((item) => item?.id && ['processHeader', 'historyHeader', 'detailHeader'].includes(item.id));
    if (!path.includes($('#columnManager')) && !overCustomHeader) $('#columnManager').classList.add('hidden');
  });
  for (const [table, headerId] of [['processes', 'processHeader'], ['history', 'historyHeader'], ['details', 'detailHeader']]) {
    const header = $(`#${headerId}`);
    header.addEventListener('click', (event) => sortTableFromHeader(table, event));
    header.addEventListener('contextmenu', (event) => openColumnManager(table, event));
    header.addEventListener('pointerdown', (event) => beginColumnResize(table, event));
    header.addEventListener('dragstart', (event) => beginColumnDrag(table, event));
    header.addEventListener('dragover', (event) => moveColumnDrag(table, event));
    header.addEventListener('drop', (event) => finishColumnDrag(table, event));
    header.addEventListener('dragend', clearColumnDrag);
  }
  $('#columnOptions').addEventListener('change', (event) => {
    const option = event.target.closest('[data-column-id]');
    if (!option || event.target.type !== 'checkbox') return;
    const id = option.dataset.columnId;
    const table = state.columnManagerTable;
    const selected = selectedTableColumns(table);
    const columns = event.target.checked ? [...selected, id] : selected.filter((column) => column !== id);
    applyTableColumns(table, columns);
  });
  $('#columnOptions').addEventListener('click', (event) => {
    const button = event.target.closest('[data-column-move]');
    const option = event.target.closest('[data-column-id]');
    if (!button || !option || button.disabled) return;
    const table = state.columnManagerTable;
    const columns = [...selectedTableColumns(table)];
    const index = columns.indexOf(option.dataset.columnId);
    const target = index + (button.dataset.columnMove === 'up' ? -1 : 1);
    if (index < 0 || target < 0 || target >= columns.length) return;
    [columns[index], columns[target]] = [columns[target], columns[index]];
    applyTableColumns(table, columns);
  });
  $('#resetProcessColumns').addEventListener('click', () => resetTableColumns(state.columnManagerTable));
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && livePages.has(state.page)) refreshSnapshot(true);
  });
  $('#runTaskButton').addEventListener('click', () => { $('#runModal').classList.remove('hidden'); setTimeout(() => $('#runCommand').focus(), 30); });
  $('#temperatureButton').addEventListener('click', async () => {
    try {
      const result = await window.pulse.openSystemMonitor();
      if (result.installed) toast('SiR System Monitor opened');
      else $('#systemMonitorModal').classList.remove('hidden');
    } catch (error) { toast(error.message, 'error'); }
  });
  $$('[data-close-system-monitor]').forEach((button) => button.addEventListener('click', () => $('#systemMonitorModal').classList.add('hidden')));
  $('#systemMonitorRepository').addEventListener('click', async () => { await window.pulse.openSystemMonitorRepository(); $('#systemMonitorModal').classList.add('hidden'); });
  $$('[data-close-modal]').forEach((button) => button.addEventListener('click', () => $('#runModal').classList.add('hidden')));
  $$('[data-close-detail]').forEach((button) => button.addEventListener('click', () => { state.detailTarget = null; state.detailPath = null; $('#detailModal').classList.add('hidden'); }));
  $('#chooseProcessIcon').addEventListener('click', async () => {
    const pid = state.detailTarget;
    if (!pid) return;
    const button = $('#chooseProcessIcon');
    button.disabled = true;
    try {
      const result = await window.pulse.chooseProcessIcon(pid);
      if (result?.canceled) return;
      await refreshProcessIconFamily(pid, result.icon);
      updateDetailIconControls({ available: true, override: true, sourcePath: result.sourcePath });
      toast('Custom application icon saved');
    } catch (error) { toast(error.message, 'error'); }
    finally { if (state.detailTarget === pid) button.disabled = false; }
  });
  $('#resetProcessIcon').addEventListener('click', async () => {
    const pid = state.detailTarget;
    if (!pid) return;
    const button = $('#resetProcessIcon');
    button.disabled = true;
    try {
      await window.pulse.resetProcessIcon(pid);
      updateDetailIconControls({ available: true, override: false });
      await refreshProcessIconFamily(pid);
      toast('Automatic icon detection restored');
    } catch (error) { toast(error.message, 'error'); }
    finally { if (state.detailTarget === pid) button.disabled = !state.detailIconOverride; }
  });
  $$('[data-close-affinity]').forEach((button) => button.addEventListener('click', () => { state.affinityTarget = null; $('#affinityModal').classList.add('hidden'); }));
  $('#affinityCores').addEventListener('change', updateAffinitySelection);
  $('#selectAllAffinity').addEventListener('click', () => setAffinitySelection(true));
  $('#clearAffinity').addEventListener('click', () => setAffinitySelection(false));
  $('#applyAffinity').addEventListener('click', applyAffinitySelection);
  $('#confirmRun').addEventListener('click', async () => {
    try { await window.pulse.runTask($('#runCommand').value, $('#runAdmin').checked); $('#runModal').classList.add('hidden'); $('#runCommand').value = ''; toast('Task started'); setTimeout(() => refreshSnapshot(true), 700); }
    catch (error) { toast(error.message, 'error'); }
  });
  $('#runCommand').addEventListener('keydown', (event) => { if (event.key === 'Enter') $('#confirmRun').click(); });
  $('#detailEnd').addEventListener('click', () => endSelected(false));
  $('#contextMenu').addEventListener('click', async (event) => {
    const action = event.target.closest('[data-context]')?.dataset.context;
    $('#contextMenu').classList.add('hidden');
    if (action === 'details') showProcessDetails(state.selectedPid); if (action === 'end') endSelected(false); if (action === 'tree') endSelected(true);
    if (action === 'affinity') openAffinityModal(state.selectedPid);
    if (action === 'location') { try { await window.pulse.openFileLocation(state.selectedPid); } catch (error) { toast(error.message, 'error'); } }
    if (action === 'search') { const p = state.snapshot?.processes.find((item) => item.pid === state.selectedPid); window.pulse.searchProcess(p?.name || 'Windows process'); }
  });
  $('#clearHistory').addEventListener('click', () => { state.history.clear(); renderHistory(); toast('App history cleared'); });
  $$('[data-open-settings]').forEach((button) => button.addEventListener('click', () => window.pulse.runTask(`start ms-settings:${button.dataset.openSettings}`)));
  $$('[data-theme-choice]').forEach((button) => button.addEventListener('click', () => applyTheme(button.dataset.themeChoice)));
  $$('[data-accent]').forEach((button) => button.addEventListener('click', () => applyAccent(button.dataset.accent)));
  $$('[data-background]').forEach((button) => button.addEventListener('click', () => applyBackground(button.dataset.background)));
  $('#accentColorPicker').addEventListener('change', (event) => applyAccent(event.target.value));
  $('#backgroundColorPicker').addEventListener('change', (event) => applyBackground(event.target.value));
  $('#applyAccentHex').addEventListener('click', () => applyAccent($('#accentHex').value));
  $('#applyBackgroundHex').addEventListener('click', () => applyBackground($('#backgroundHex').value));
  $('#accentHex').addEventListener('keydown', (event) => { if (event.key === 'Enter') applyAccent(event.target.value); });
  $('#backgroundHex').addEventListener('keydown', (event) => { if (event.key === 'Enter') applyBackground(event.target.value); });
  $('#fontSize').addEventListener('change', (event) => applyFontSize(event.target.value));
  for (const area of ['table', 'navigation', 'secondary']) $(`#${area}TextSize`).addEventListener('change', (event) => applyTextAreaSize(area, event.target.value));
  $('#collapseSidebar').addEventListener('change', (event) => applySidebar(event.target.checked));
  $('#sidebarToggle').addEventListener('click', () => applySidebar(!state.settings.sidebarCollapsed));
  $('#enableNetworkFromPage').addEventListener('click', showNetworkDriverPrompt);
  $('#manageNetworkDriver').addEventListener('click', showNetworkDriverPrompt);
  $('#networkDriverButton').addEventListener('click', showNetworkDriverPrompt);
  $$('[data-close-network-driver]').forEach((button) => button.addEventListener('click', () => { $('#networkDriverModal').classList.add('hidden'); $('#networkToolsEnabled').checked = Boolean(state.settings.networkToolsEnabled); }));
  $('#enableNetworkWithoutDriver').addEventListener('click', () => enableNetworkTools(false));
  $('#installNetworkDriver').addEventListener('click', () => enableNetworkTools(true));
  $('#uninstallNetworkDriver').addEventListener('click', async () => {
    if (!confirm('Stop the WinDivert packet engine?\n\nNetwork monitoring will remain enabled, but application upload and download caps will not be enforced until the engine is started again.')) return;
    $('#uninstallNetworkDriver').disabled = true;
    try {
      state.networkDriver = await window.pulse.uninstallNetworkDriver();
      renderNetworkFeatureState();
      toast('WinDivert stopped; Network Control is using monitoring-only mode');
    } catch (error) { toast(error.message, 'error'); }
    finally { $('#uninstallNetworkDriver').disabled = false; }
  });
  $('#networkToolsEnabled').addEventListener('change', async (event) => {
    if (event.target.checked) { event.target.checked = false; await showNetworkDriverPrompt(); return; }
    if (!confirm('Turn off Network Control and remove every firewall and QoS policy created by Pulse?\n\nThe WinDivert packet engine will also stop.')) { event.target.checked = true; return; }
    event.target.disabled = true;
    try {
      await window.pulse.clearNetworkPolicies();
      state.networkPolicies = [];
      state.settings.networkToolsEnabled = false;
      state.settings.networkStartEngineOnLaunch = false;
      await saveSettings();
      renderNetworkFeatureState();
      toast('Network Control disabled and Pulse policies removed');
    } catch (error) { event.target.checked = true; toast(error.message, 'error'); }
    finally { event.target.disabled = false; }
  });
  $('#refreshNetwork').addEventListener('click', () => loadNetworkConnections(true));
  $('#networkSort').addEventListener('change', (event) => {
    state.networkSort = { key: event.target.value, direction: event.target.value === 'name' ? 1 : -1 };
    state.networkLimit = pageSize;
    saveSettings();
    renderNetworkConnections();
  });
  $('#showMoreNetwork').addEventListener('click', () => { state.networkLimit += pageSize; renderNetworkConnections(); });
  $('#showAllNetwork').addEventListener('click', () => { state.networkLimit = Number.MAX_SAFE_INTEGER; renderNetworkConnections(); });
  $('#networkAppGroups').addEventListener('click', async (event) => {
    const manage = event.target.closest('[data-network-group]');
    if (manage) { event.preventDefault(); openNetworkPolicy(manage.dataset.networkGroup); return; }
    const close = event.target.closest('[data-network-connection]');
    if (!close || close.disabled) return;
    const connection = state.networkConnections[Number(close.dataset.networkConnection)];
    if (!connection || !confirm(`Close this TCP connection?\n\n${networkEndpoint(connection.localAddress, connection.localPort)} → ${networkEndpoint(connection.remoteAddress, connection.remotePort)}`)) return;
    close.disabled = true;
    try { await window.pulse.closeNetworkConnection(connection); toast('TCP connection closed'); await loadNetworkConnections(true); }
    catch (error) { toast(error.message, 'error'); close.disabled = false; }
  });
  $('#networkAppGroups').addEventListener('toggle', (event) => {
    const card = event.target.closest?.('.network-app-card');
    if (!card) return;
    if (card.open) {
      state.networkExpandedGroup = card.dataset.networkKey || null;
      $$('.network-app-card[open]', $('#networkAppGroups')).forEach((other) => { if (other !== card) other.open = false; });
    } else if (state.networkExpandedGroup === card.dataset.networkKey) state.networkExpandedGroup = null;
  }, true);
  $$('[data-close-network-policy]').forEach((button) => button.addEventListener('click', () => $('#networkPolicyModal').classList.add('hidden')));
  $('#saveNetworkPolicy').addEventListener('click', saveNetworkPolicy);
  $('#removeNetworkPolicy').addEventListener('click', async () => {
    const paths = state.selectedNetworkApp?.paths || [];
    if (!paths.length) return;
    $('#removeNetworkPolicy').disabled = true;
    try {
      await window.pulse.removeNetworkPolicies(paths);
      state.networkPolicies = state.networkPolicies.filter((policy) => !paths.some((executablePath) => executablePath.toLowerCase() === String(policy.path).toLowerCase()));
      $('#networkPolicyModal').classList.add('hidden');
      toast('Network policy removed');
      await loadNetworkConnections(true);
    }
    catch (error) { toast(error.message, 'error'); }
    finally { $('#removeNetworkPolicy').disabled = false; }
  });
  $('#refreshSpeed').addEventListener('change', (event) => { state.interval = Number(event.target.value); saveSettings(); scheduleRefresh(); });
  $('#networkAqmProfile').addEventListener('change', async (event) => {
    state.settings.networkAqmProfile = event.target.value;
    await saveSettings();
    await refreshNetworkDriverStatus();
    toast(`Packet queue profile changed to ${event.target.selectedOptions[0]?.textContent || event.target.value}`);
  });
  $('#networkStartEngineOnLaunch').addEventListener('change', async (event) => {
    if (event.target.checked && !state.settings.networkToolsEnabled) {
      event.target.checked = false;
      toast('Enable Network Control before enabling packet-engine startup.', 'error');
      return;
    }
    state.settings.networkStartEngineOnLaunch = event.target.checked;
    await saveSettings();
    toast(event.target.checked ? 'Packet engine will start when Pulse opens' : 'Automatic packet-engine startup disabled');
  });
  $('#networkRefreshInterval').addEventListener('change', (event) => {
    state.settings.networkRefreshInterval = Number(event.target.value);
    state.networkLastRefresh = 0;
    saveSettings();
    if (state.page === 'network') loadNetworkConnections(true);
  });
  $('#alwaysOnTop').addEventListener('change', (event) => { window.pulse.setAlwaysOnTop(event.target.checked); saveSettings(); });
  $('#confirmEnd').addEventListener('change', saveSettings);
  $('#pauseWhenHidden').addEventListener('change', saveSettings);
  $('#replaceTaskManager').addEventListener('change', async (event) => {
    const requested = event.target.checked;
    if (requested && !confirm('Open Pulse whenever Windows would normally open Task Manager?\n\nThis changes a system-wide Windows setting and requires administrator approval. If you use the portable build, turn this option off before moving or deleting Pulse.')) {
      event.target.checked = false;
      return;
    }
    event.target.disabled = true;
    $('#taskManagerReplacementStatus').textContent = requested ? 'Waiting for administrator approval…' : 'Restoring Windows Task Manager…';
    try {
      state.taskManagerReplacement = await window.pulse.setTaskManagerReplacement(requested);
      renderTaskManagerReplacementStatus();
      toast(requested ? 'Pulse now replaces Windows Task Manager' : 'Windows Task Manager restored');
    } catch (error) {
      try { state.taskManagerReplacement = await window.pulse.getTaskManagerReplacement(); } catch {}
      renderTaskManagerReplacementStatus();
      toast(error.message, 'error');
    }
  });
  for (const key of ['minimizeToTray', 'startMinimized', 'startWithWindows', 'autoCheckUpdates']) {
    $(`#${key}`).addEventListener('change', async (event) => {
      state.behavior[key] = event.target.checked;
      try { state.behavior = { ...state.behavior, ...(await window.pulse.updateBehavior({ [key]: event.target.checked })) }; }
      catch (error) { event.target.checked = !event.target.checked; toast(error.message, 'error'); }
    });
  }
  $('#checkUpdates').addEventListener('click', async () => {
    $('#updateStatus').textContent = 'Checking for updates…';
    try { const result = await window.pulse.checkForUpdates(); $('#updateStatus').textContent = `Pulse ${state.behavior.version} · ${result.message}`; toast(result.message); }
    catch (error) { $('#updateStatus').textContent = 'Update check failed'; toast(error.message, 'error'); }
  });
  $('#openWindowsServices').addEventListener('click', () => window.pulse.runTask('services.msc'));
  $('#showMoreServices').addEventListener('click', () => { state.serviceLimit += pageSize; renderServices(); });
  $('#showMoreHistory').addEventListener('click', () => { state.historyLimit += pageSize; renderHistory(); });
  $('#showAllHistory').addEventListener('click', () => { state.historyLimit = Number.MAX_SAFE_INTEGER; renderHistory(); });
  $('#showMoreDetails').addEventListener('click', () => { state.detailLimit += pageSize; renderDetails(); });
  $('#showMoreBackground').addEventListener('click', () => { state.backgroundProcessLimit += pageSize; renderProcesses(); });
  $('#showAllBackground').addEventListener('click', () => { state.backgroundProcessLimit = Number.MAX_SAFE_INTEGER; renderProcesses(); });
  $('#alertClose').addEventListener('click', () => $('#alert').classList.add('hidden'));
  bindResourceButtons();
}

async function init() {
  await loadSettings();
  for (const table of ['processes', 'history', 'details']) renderTableHeader(table);
  bindEvents();
  navigate(state.page);
  scheduleRefresh();
  void startPacketEngineOnLaunch();
  await Promise.allSettled([loadBehavior(), loadStaticInfo(), loadUsers(), refreshSnapshot(true)]);
  window.pulse.setAlwaysOnTop(Boolean(state.settings.alwaysOnTop));
}

init();
