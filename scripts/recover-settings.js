const fs = require('node:fs');
const path = require('node:path');

const directory = process.argv[2];
if (!directory) throw new Error('Pass the Chromium Local Storage leveldb directory.');

const records = [];
for (const name of fs.readdirSync(directory).filter((file) => /\.(?:log|ldb)$/i.test(file)).sort()) {
  const text = fs.readFileSync(path.join(directory, name)).toString('utf8');
  let start = text.indexOf('{"confirmEnd"');
  while (start >= 0) {
    let depth = 0;
    let quoted = false;
    let escaped = false;
    for (let index = start; index < text.length; index += 1) {
      const character = text[index];
      if (quoted) {
        if (escaped) escaped = false;
        else if (character === '\\') escaped = true;
        else if (character === '"') quoted = false;
      } else if (character === '"') quoted = true;
      else if (character === '{') depth += 1;
      else if (character === '}' && --depth === 0) {
        try { records.push({ file: name, offset: start, value: JSON.parse(text.slice(start, index + 1)) }); } catch {}
        break;
      }
    }
    start = text.indexOf('{"confirmEnd"', start + 1);
  }
}

const requestedIndex = Number(process.argv[3]);
if (Number.isInteger(requestedIndex) && records[requestedIndex]) {
  console.log(JSON.stringify(records[requestedIndex].value, null, 2));
  process.exit(0);
}

for (const [index, record] of records.entries()) {
  const value = record.value;
  console.log(JSON.stringify({
    index,
    file: record.file,
    offset: record.offset,
    processColumns: value.processColumns,
    historyColumns: value.historyColumns,
    detailColumns: value.detailColumns,
    tableColumnWidths: value.tableColumnWidths,
    sidebarCollapsed: value.sidebarCollapsed,
    cpuGraphMode: value.cpuGraphMode,
    gpuEngineSelections: value.gpuEngineSelections,
    lastPage: value.lastPage,
    performanceResource: value.performanceResource,
    processFilter: value.processFilter,
    processSort: value.processSort,
    historySort: value.historySort,
    detailSort: value.detailSort
  }));
}
