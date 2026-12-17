const { app, BrowserWindow } = require('electron');
const fs = require('node:fs');
const path = require('node:path');

app.whenReady().then(async () => {
  const window = new BrowserWindow({
    width: 256,
    height: 256,
    show: false,
    transparent: true,
    frame: false,
    webPreferences: { offscreen: true }
  });
  await window.loadFile(path.join(__dirname, '..', 'assets', 'pulse-mark.svg'));
  const image = await window.webContents.capturePage();
  fs.writeFileSync(path.join(__dirname, '..', 'assets', 'pulse-mark.png'), image.resize({ width: 256, height: 256 }).toPNG());
  window.destroy();
  app.quit();
});
