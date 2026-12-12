#!/usr/bin/env node
'use strict';

// Zero-dependency shim: npm needs a JS entry, the real program is ciacco.exe.
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const exe = path.join(__dirname, 'ciacco.exe');
const result = spawnSync(exe, process.argv.slice(2), { stdio: 'inherit' });

if (result.error) {
  console.error(`ciacco: no pude ejecutar ${exe}: ${result.error.message}`);
  process.exit(3);
}
process.exit(result.status === null ? 1 : result.status);
